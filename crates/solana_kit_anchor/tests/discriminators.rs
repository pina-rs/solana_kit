use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use solana_kit_anchor::{Coder, Error, Idl, Limits, Value, Values};

const LIMITS: Limits = Limits::new(4096, 1024, 32);

#[test]
fn both_parsers_require_nonempty_integer_byte_arrays_in_every_section() {
    for section in ["instructions", "accounts", "events"] {
        for invalid in [
            json!(null),
            json!([]),
            json!(1),
            json!("1"),
            json!({}),
            json!([0, -1]),
            json!([0, 256]),
            json!([0, 1.5]),
            json!([0, 1.0]),
            json!([0, "1"]),
            json!([0, null]),
            json!([0, true]),
        ] {
            let document = json!({section: [{"name": "Item", "discriminator": invalid}]});
            assert!(
                matches!(Idl::from_value(&document, LIMITS), Err(Error::Idl(_))),
                "{document}"
            );
            assert!(
                matches!(
                    Idl::parse(&document.to_string(), LIMITS),
                    Err(Error::Idl(_))
                ),
                "{document}"
            );
        }
    }
}

fn idl(prefix: &[u8]) -> Idl {
    let entry = json!({"name": "Item", "discriminator": prefix});
    Idl::from_value(
        &json!({
            "address": "11111111111111111111111111111111",
            "instructions": [entry],
            "accounts": [entry],
            "events": [entry],
            "types": [{"name": "Item", "type": {"kind": "struct"}}],
        }),
        LIMITS,
    )
    .unwrap()
}

fn logs(payload: &[u8]) -> [String; 3] {
    [
        "Program 11111111111111111111111111111111 invoke [1]".into(),
        format!("Program data: {}", STANDARD.encode(payload)),
        "Program 11111111111111111111111111111111 success".into(),
    ]
}

fn assert_unmatched(coder: &Coder<'_>, payload: &[u8]) {
    assert!(matches!(
        coder.decode_instruction("Item", payload),
        Err(Error::Discriminator { .. })
    ));
    assert!(matches!(
        coder.decode_account("Item", payload),
        Err(Error::Discriminator { .. })
    ));
    assert!(coder.decode_event_logs(&logs(payload)).unwrap().is_empty());
}

#[test]
fn custom_prefixes_round_trip_and_require_every_byte() {
    let bytes = [0, 255, 0, 255, 0, 255, 0, 255, 0];

    for length in [1, 2, 7, 8, 9] {
        let prefix = &bytes[..length];
        let idl = idl(prefix);
        let coder = Coder::new(&idl, LIMITS);
        let value = Value::Struct(Values::new());
        assert_eq!(
            coder.encode_instruction("Item", &Values::new()).unwrap(),
            prefix
        );
        assert_eq!(
            coder.decode_instruction("Item", prefix).unwrap().consumed,
            length
        );
        assert_eq!(coder.encode_account("Item", &value).unwrap(), prefix);
        assert_eq!(coder.decode_account("Item", prefix).unwrap().data, value);

        let events = coder.decode_event_logs(&logs(prefix)).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].name, "Item");

        let mut wrong = prefix.to_vec();
        wrong[length - 1] ^= 1;

        for payload in [&prefix[..length - 1], &wrong] {
            assert_unmatched(&coder, payload);
        }
    }
}

#[test]
fn empty_prefixes_in_manually_edited_entries_cannot_identify_payloads() {
    let mut idl = idl(&[1]);
    idl.instructions
        .get_mut("Item")
        .unwrap()
        .discriminator
        .clear();
    idl.accounts.get_mut("Item").unwrap().discriminator.clear();
    idl.events[0].discriminator.clear();

    let coder = Coder::new(&idl, LIMITS);
    assert!(matches!(
        coder.encode_instruction("Item", &Values::new()),
        Err(Error::Idl(_))
    ));

    let account = coder.encode_account("Item", &Value::Struct(Values::new()));
    assert!(
        matches!(account, Err(Error::Field { source, .. }) if matches!(*source, Error::Idl(_)))
    );

    for payload in [&[][..], &[1, 2]] {
        assert_unmatched(&coder, payload);
    }
}
