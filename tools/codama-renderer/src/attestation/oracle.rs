//! Read-only Codama comparison. No primary bytes enter the source model or emitted output.
use super::{PROGRAM, schema, source};
use crate::schema::Error;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const IDL_SHA: &str = "f0526b4ffe636c5d7be94a02bc05973682da170147c956aab3496548229e68de";

pub(super) fn audit(path: &Path) -> Result<(), Error> {
    let bytes = fs::read(path)?;

    if format!("{:x}", Sha256::digest(&bytes)) != IDL_SHA {
        return Err("private primary IDL pin drift".into());
    }

    compare(serde_json::from_slice(&bytes)?)?;
    println!(
        "Attestation Codama IDL matches 12 instructions, 73 roles, three account layouts, seven PDAs, the close event and 12 error identities"
    );
    Ok(())
}

fn items<'a>(node: &'a Value, key: &str) -> Result<&'a [Value], Error> {
    node[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("missing Attestation {key}").into())
}

pub(super) fn compare(mut primary: Value) -> Result<(), Error> {
    if primary["kind"] != "rootNode"
        || primary["standard"] != "codama"
        || primary["version"] != "1.6.0"
        || primary["additionalPrograms"] != json!([])
    {
        return Err("Attestation primary root identity drift".into());
    }

    let program = primary
        .get_mut("program")
        .ok_or("missing primary program")?;
    if program["kind"] != "programNode"
        || program["name"] != "solana_attestation_service"
        || program["publicKey"] != PROGRAM
        || program["version"] != "2.0.0"
        || program["constants"] != json!([])
        || program["definedTypes"] != json!([])
    {
        return Err("Attestation primary program identity or inventory drift".into());
    }

    let model = source()?;
    let model = &model["program"];
    instructions(model, program)?;
    accounts(model, program)?;
    event(model, program)?;
    errors(model, program)
}

/// Codama uses byte strings for counted octets and the two counted u8 enum layouts.
fn primary_fields(fields: &[Value]) -> Vec<Value> {
    let mut fields = fields.to_vec();
    let count = json!({"kind":"prefixedCountNode","prefix":schema::number("u32")});
    let octets = json!({"kind":"arrayTypeNode","count":count,"item":schema::number("u8")});
    let layout = json!({"kind":"arrayTypeNode","count":count,
        "item":{"kind":"definedTypeLinkNode","name":"SchemaDataType"}});
    for field in &mut fields {
        if field["type"] == octets || (field["name"] == "layout" && field["type"] == layout) {
            field["type"] = json!({"kind":"sizePrefixTypeNode","prefix":schema::number("u32"),
                "type":{"kind":"bytesTypeNode"}});
        }
    }
    fields
}

fn instructions(model: &Value, program: &mut Value) -> Result<(), Error> {
    let layout = &model["definedTypes"][0];
    if layout["name"] != "SchemaDataType"
        || layout["type"]["kind"] != "enumTypeNode"
        || layout["type"]["size"] != schema::number("u8")
        || items(&layout["type"], "variants")?
            .iter()
            .any(|variant| variant["kind"] != "enumEmptyVariantTypeNode")
    {
        return Err("Attestation layout must encode one byte per schema tag".into());
    }

    let expected = items(model, "instructions")?;
    let actual = program["instructions"]
        .as_array_mut()
        .ok_or("missing primary instructions")?;
    if expected.len() != 12 || actual.len() != expected.len() {
        return Err("Attestation instruction catalog drift".into());
    }

    let mut roles = 0;
    for (instruction, primary) in expected.iter().zip(actual) {
        let accounts = primary
            .get_mut("accounts")
            .and_then(Value::as_array_mut)
            .ok_or("missing primary roles")?;
        roles += accounts.len();
        for role in accounts {
            // Rust requires explicit accounts. Codama's resolver defaults and docs are metadata.
            let role = role.as_object_mut().ok_or("invalid primary role")?;
            role.remove("docs");
            role.remove("defaultValue");
            role.entry("isOptional").or_insert(json!(false));
        }
        let expected = json!({
            "kind":"instructionNode", "name":instruction["name"],
            "accounts":instruction["accounts"], "discriminators":instruction["discriminators"],
            "arguments":primary_fields(items(instruction,"arguments")?)
        });
        if *primary != expected {
            return Err(format!("Attestation instruction differs: {}", instruction["name"]).into());
        }
    }
    if roles != 73 {
        return Err("Attestation role count drift".into());
    }
    Ok(())
}

fn record(data: &Value) -> Result<Value, Error> {
    Ok(json!({"kind":"structTypeNode","fields":primary_fields(items(data,"fields")?)}))
}

/// The first four account nodes only declare PDAs. The IDL omits the three
/// serialized account tags defined in program/src/state/discriminator.rs.
fn accounts(model: &Value, program: &Value) -> Result<(), Error> {
    let pdas = pda_recipes();
    if program["pdas"] != pdas {
        return Err("Attestation PDA seed contract differs".into());
    }
    let accounts = items(program, "accounts")?;
    let concrete = items(model, "accounts")?;
    if accounts.len() != 7 || concrete.len() != 3 {
        return Err("Attestation account catalog drift".into());
    }
    for (account, pda) in accounts.iter().zip(items(program, "pdas")?) {
        let name = pda["name"].as_str().ok_or("missing PDA name")?;
        let data = match name {
            "schemaMint" | "attestationMint" | "eventAuthority" | "sasAuthority" => {
                schema::record("")?
            }
            "attestation" => account_data(&concrete[2], "Attestation", 2)?,
            "credential" => account_data(&concrete[0], "Credential", 0)?,
            "schema" => account_data(&concrete[1], "Schema", 1)?,
            _ => return Err("unknown Attestation account".into()),
        };
        if *account
            != json!({"kind":"accountNode","name":name,"data":data,
            "pda":{"kind":"pdaLinkNode","name":name}})
        {
            return Err(format!("Attestation account differs: {name}").into());
        }
    }
    Ok(())
}

fn account_data(account: &Value, name: &str, tag: u8) -> Result<Value, Error> {
    if account["name"] != name || account["discriminators"] != schema::header(tag) {
        return Err(format!("Attestation account prefix differs: {name}").into());
    }
    record(&account["data"])
}

/// Mirror the seven public PDA helpers, including raw UTF-8 names and a u8 version.
fn pda_recipes() -> Value {
    let key = json!({"kind":"publicKeyTypeNode"});
    let text = json!({"kind":"stringTypeNode","encoding":"utf8"});
    let pda = |name: &str, domain: &str, variables: &[(&str, &Value)]| {
        let mut seeds = vec![json!({"kind":"constantPdaSeedNode","type":text,
            "value":{"kind":"stringValueNode","string":domain}})];
        seeds.extend(
            variables
                .iter()
                .map(|(name, ty)| json!({"kind":"variablePdaSeedNode","name":name,"type":ty})),
        );
        json!({"kind":"pdaNode","name":name,"seeds":seeds})
    };
    json!([
        pda("schemaMint", "schemaMint", &[("schema", &key)]),
        pda(
            "attestationMint",
            "attestationMint",
            &[("attestation", &key)]
        ),
        pda("eventAuthority", "__event_authority", &[]),
        pda("sasAuthority", "sas", &[]),
        pda(
            "attestation",
            "attestation",
            &[("credential", &key), ("schema", &key), ("nonce", &key)]
        ),
        pda(
            "credential",
            "credential",
            &[("authority", &key), ("name", &text)]
        ),
        pda(
            "schema",
            "schema",
            &[
                ("credential", &key),
                ("name", &text),
                ("version", &schema::number("u8"))
            ]
        )
    ])
}

fn event(model: &Value, program: &Value) -> Result<(), Error> {
    let event = &model["definedTypes"][1];
    let envelope = json!([{"kind":"constantDiscriminatorNode","offset":0,
        "constant":{"kind":"constantValueNode","type":{"kind":"bytesTypeNode"},
            "value":{"kind":"bytesValueNode","encoding":"base16","data":"e445a52e51cb9a1d"}}}]);
    if event["name"] != "CloseAttestationEvent"
        || program["events"]
            != json!([{"kind":"eventNode","name":"closeAttestationEvent",
            "discriminators":envelope,"data":record(&event["type"])?}])
    {
        return Err("Attestation close event differs".into());
    }
    Ok(())
}

fn errors(model: &Value, program: &Value) -> Result<(), Error> {
    let expected = items(model, "errors")?;
    let actual = items(program, "errors")?;
    if expected.len() != 12 || actual.len() != expected.len() {
        return Err("Attestation error catalog drift".into());
    }
    for (error, primary) in expected.iter().zip(actual) {
        let mut name = error["name"]
            .as_str()
            .ok_or("missing model error name")?
            .to_owned();
        name.get_mut(..1)
            .ok_or("invalid model error name")?
            .make_ascii_lowercase();
        if primary["kind"] != "errorNode"
            || primary["name"] != name
            || primary["code"] != error["code"]
        {
            return Err(format!("Attestation error differs: {name}").into());
        }
    }
    Ok(())
}
