//! Complete normalized catalog and fail-closed malformed-model controls.
use super::*;

#[test]
fn every_instruction_account_tag_and_error_is_present() {
    let root = source().unwrap();
    let program = &root["program"];
    let tags = [0, 1, 2, 3, 4, 5, 6, 7, 9, 10, 11, 228];
    assert_eq!(program["instructions"].as_array().unwrap().len(), 12);
    assert_eq!(program["accounts"].as_array().unwrap().len(), 3);
    assert_eq!(program["errors"].as_array().unwrap().len(), 12);
    assert_eq!(
        program["definedTypes"][0]["type"]["variants"]
            .as_array()
            .unwrap()
            .len(),
        26
    );

    for (node, tag) in program["instructions"].as_array().unwrap().iter().zip(tags) {
        assert_eq!(node["arguments"][0]["defaultValue"]["number"], tag);
        assert!(
            node["accounts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|role| role["isOptional"] == false)
        );
    }

    let rendered = render(&root).unwrap();

    for name in [
        "CredentialCodec",
        "SchemaCodec",
        "AttestationCodec",
        "CloseAttestationEventCodec",
        "CreateSchemaCodec",
        "CreateTokenizedAttestationCodec",
        "AttestationServiceError",
    ] {
        assert!(rendered.contains(name), "{name}");
    }
}

#[test]
fn unknown_roles_fields_types_headers_and_programs_are_rejected() {
    let source = source().unwrap();
    let mut root = source.clone();
    root["program"]["instructions"][0]["accounts"][0]["isSigner"] = json!("guessed");
    assert!(render(&root).is_err());
    root = source.clone();
    root["program"]["instructions"][0]["unexpectedConstraint"] = json!(true);
    assert!(render(&root).is_err());
    root = source.clone();

    root["program"]["accounts"][0]["data"]["fields"][0]["type"] = json!({"kind":"unknownWire"});
    assert!(render(&root).is_err());
    root = source.clone();
    root["program"]["accounts"][1]["discriminators"] =
        root["program"]["accounts"][0]["discriminators"].clone();
    assert!(render(&root).is_err());
    root = source.clone();
    root["program"]["instructions"][1]["arguments"][0]["defaultValue"]["number"] = json!(0);

    assert!(render(&root).is_err());
    root = source.clone();
    root["program"]["publicKey"] = json!("11111111111111111111111111111111");
    assert!(render(&root).is_err());
}

#[test]
fn invalid_model_does_not_replace_existing_output() {
    let destination =
        std::env::temp_dir().join(format!("attestation-invalid-{}.rs", std::process::id()));
    std::fs::write(&destination, "preserved-output").unwrap();
    let mut source = source().unwrap();
    source["program"]["instructions"][0]["arguments"][1]["type"] = json!({"kind":"unknown"});
    let result =
        render(&source).and_then(|output| crate::generate::replace_source(&output, &destination));
    assert!(result.is_err());

    assert_eq!(
        std::fs::read_to_string(&destination).unwrap(),
        "preserved-output"
    );
    assert!(!destination.with_extension("rs.pending").exists());
    std::fs::remove_file(destination).unwrap();
}

#[test]
fn counted_strings_use_the_existing_owned_string_adapter_and_reject_unframed_text() {
    let root = source().unwrap();
    let rendered = render(&root).unwrap();
    assert!(rendered.contains("OwnedString(ByteSizePrefix"));
    let mut unframed = root;
    unframed["program"]["instructions"][1]["arguments"][4]["type"]["item"] =
        json!({"kind":"stringTypeNode","encoding":"utf8"});
    assert!(render(&unframed).is_err());
}

/// Exercise the comparison independently of the byte pin, using CI's verified download.
#[test]
#[ignore = "requires the external SAS_IDL supplied by remaining-programs.yml"]
fn codama_primary_rejects_semantic_drift() {
    let path = std::env::var_os("SAS_IDL").expect("missing SAS_IDL");
    let bytes = std::fs::read(path).unwrap();
    let primary: Value = serde_json::from_slice(&bytes).unwrap();
    oracle::compare(primary.clone()).unwrap();

    reject_instruction_drift(&primary);
    reject_account_and_event_drift(&primary);
    reject_role_drift(&primary);
    reject_truncated_catalogs(&primary);
}

fn reject_replacements(primary: &Value, replacements: &[(&str, Value)]) {
    for (path, replacement) in replacements {
        let mut changed = primary.clone();
        *changed.pointer_mut(path).unwrap() = replacement.clone();
        assert!(
            oracle::compare(changed).is_err(),
            "accepted drift at {path}"
        );
    }
}

fn reject_instruction_drift(primary: &Value) {
    const UNUSED_TAG: u8 = 8;

    reject_replacements(
        primary,
        &[
            ("/version", json!("1.0.0")),
            (
                "/program/publicKey",
                json!("11111111111111111111111111111111"),
            ),
            (
                "/program/instructions/11/arguments/0/defaultValue/number",
                json!(UNUSED_TAG),
            ),
            ("/program/instructions/0/discriminators/0/offset", json!(1)),
            (
                "/program/instructions/1/arguments/3/type/prefix/format",
                json!("u16"),
            ),
            (
                "/program/instructions/5/arguments/2/type/item/type/encoding",
                json!("hex"),
            ),
        ],
    );
}

fn reject_account_and_event_drift(primary: &Value) {
    const UNKNOWN_ERROR_CODE: u32 = 12;

    reject_replacements(
        primary,
        &[
            ("/program/accounts/0/data/fields", json!([{}])),
            (
                "/program/accounts/4/data/fields/5/type/format",
                json!("u64"),
            ),
            ("/program/accounts/5/pda/name", json!("schema")),
            ("/program/accounts/6/data/fields/6/name", json!("revision")),
            (
                "/program/pdas/2/seeds/0/value/string",
                json!("eventAuthority"),
            ),
            ("/program/pdas/6/seeds/3/type/format", json!("u16")),
            (
                "/program/events/0/discriminators/0/constant/value/data",
                json!("e4"),
            ),
            (
                "/program/events/0/data/fields/2/type/prefix/endian",
                json!("be"),
            ),
            ("/program/errors/11/code", json!(UNKNOWN_ERROR_CODE)),
            ("/program/errors/0/name", json!("invalidSchema")),
        ],
    );
}

fn reject_role_drift(primary: &Value) {
    const CREATE_TOKENIZED_ATTESTATION_INDEX: usize = 9;

    reject_replacements(
        primary,
        &[
            (
                "/program/instructions/9/accounts/12/isWritable",
                json!(true),
            ),
            ("/program/instructions/11/accounts/0/isSigner", json!(false)),
        ],
    );

    let mut changed = primary.clone();
    changed["program"]["instructions"][0]["accounts"][0]["isOptional"] = json!(true);
    assert!(oracle::compare(changed).is_err());

    let mut changed = primary.clone();
    changed["program"]["instructions"][CREATE_TOKENIZED_ATTESTATION_INDEX]["accounts"]
        .as_array_mut()
        .unwrap()
        .swap(2, 3);
    assert!(oracle::compare(changed).is_err());
}

fn reject_truncated_catalogs(primary: &Value) {
    for path in [
        "/program/instructions",
        "/program/instructions/11/arguments",
        "/program/instructions/9/accounts",
        "/program/accounts",
        "/program/events",
        "/program/pdas",
        "/program/errors",
    ] {
        let mut changed = primary.clone();
        let nodes = changed.pointer_mut(path).unwrap().as_array_mut().unwrap();
        nodes.pop();
        assert!(
            oracle::compare(changed).is_err(),
            "accepted truncation at {path}"
        );
    }
}
