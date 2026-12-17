//! Server filter wire names, defaults, source exclusions and size boundaries.

use serde_json::{Value, json};
use solana_kit_client::subscriptions::{Budget, Failure};
use solana_kit_helius::preconf::{Filter, InstructionFilter, Memcmp, Options, Subscribe};

const MAX_ACCOUNTS: usize = 10_000;
const MAX_DATA_SIZE: usize = 4096;
const MAX_COMPARISON: usize = 128;

pub(super) fn open(filter: Option<Filter>, slots: bool) -> solana_kit_helius::preconf::Stream {
    Subscribe {
        max_frame_bytes: 184,
    }
    .dedicated(Options { filter, slots }, 1, Budget::default(), 100)
    .expect("valid subscription")
}

fn exact(filter: Option<Value>, slots: bool) {
    let typed = filter
        .clone()
        .map(|value| serde_json::from_value(value).unwrap());
    let mut stream = open(typed, slots);
    let bytes = stream.connection().outbound().expect("one request");
    let request: Value = serde_json::from_slice(&bytes).unwrap();
    let expected = json!({
        "jsonrpc":"2.0", "id":1, "method":"preconfSubscribe", "params":filter.as_slice()
    });
    assert_eq!(request, expected);
}

pub(super) fn vectors() {
    exact(None, false);
    exact(None, true);
    exact(Some(json!({})), false);
    exact(Some(json!({"includeSource":[]})), false);
    exact(Some(json!({"includeBam":false})), true);

    exact(
        Some(json!({
            "includeSource":["helius"], "failed":false, "regionInclude":["ewr","fra"],
            "accountInclude":["9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM"],
            "instructions":[{
                "programId":"6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P",
                "memcmp":[{"offset":0,"bytes":"66063d1201daebea","encoding":"hex"}]
            }]
        })),
        true,
    );
    exact(
        Some(json!({
            "includeSource":["bam"], "regionInclude":["future"], "failed":true,
            "accountExclude":["a"], "accountRequired":["b"], "signerInclude":["c"],
            "signerExclude":["d"], "signatures":["s"],
            "instructions":[{"programId":"p","dataSize":MAX_DATA_SIZE,"memcmp":[
                {"offset":0,"bytes":"1"}, {"offset":1,"bytes":"1","encoding":"base58"},
                {"offset":2,"bytes":"AQ==","encoding":"base64"}
            ]}]
        })),
        false,
    );

    invalid();
    boundaries();
}

fn invalid() {
    assert!(serde_json::from_str::<InstructionFilter>(r#"["p"]"#).is_err());
    assert!(serde_json::from_str::<Memcmp>(r#"[0,"1"]"#).is_err());

    for value in [
        json!([]),
        json!({"instructions":[["p"]]}),
        json!({"instructions":[{"programId":"p","memcmp":[[0,"1"]]}]}),
        json!({"slots":true}),
        json!({"includeSource":["other"]}),
        json!({"failed":1}),
        json!({"instructions":[{"dataSize":0}]}),
        json!({"instructions":[{"programId":"p","memcmp":[
            {"offset":0,"bytes":"1","encoding":"utf8"}
        ]}]}),
    ] {
        assert!(serde_json::from_value::<Filter>(value).is_err());
    }

    let filter = serde_json::from_value(json!({"includeBam":false,"includeSource":[]})).unwrap();
    let options = Options {
        filter: Some(filter),
        slots: false,
    };
    let subscribe = Subscribe {
        max_frame_bytes: 184,
    };
    assert!(matches!(
        subscribe.dedicated(options, 1, Budget::default(), 100),
        Err(Failure::Protocol(solana_kit_client::Error::Schema(_)))
    ));
}

fn boundaries() {
    let lists = [
        ("signerExclude", MAX_ACCOUNTS),
        ("accountInclude", MAX_ACCOUNTS),
        ("signatures", 1_000),
    ];

    for (name, maximum) in lists {
        check(json!({(name):vec!["a";maximum]}), true);
        check(json!({(name):vec!["a";maximum+1]}), false);
    }

    let instruction = json!({"programId":"p","dataSize":MAX_DATA_SIZE});
    check(json!({"instructions":vec![&instruction;16]}), true);
    check(json!({"instructions":vec![&instruction;17]}), false);
    check(
        json!({"instructions":[{"programId":"p","dataSize":MAX_DATA_SIZE + 1}]}),
        false,
    );

    comparisons("1".repeat(MAX_COMPARISON), "base58", 4, true);
    comparisons("1".repeat(MAX_COMPARISON + 1), "base58", 1, false);
    comparisons("1".into(), "base58", 5, false);
    comparisons("0".into(), "base58", 1, false);
    comparisons(String::new(), "hex", 1, false);
    comparisons("ff".repeat(MAX_COMPARISON + 1), "hex", 1, false);
    comparisons("zz".into(), "hex", 1, false);
    comparisons("!".into(), "base64", 1, false);
}

fn comparisons(bytes: String, encoding: &str, count: usize, valid: bool) {
    let rule = json!({"offset":0,"bytes":bytes,"encoding":encoding});
    check(
        json!({"instructions":[{"programId":"p","memcmp":vec![rule;count]}]}),
        valid,
    );
}

fn check(value: Value, valid: bool) {
    let filter: Filter = serde_json::from_value(value).unwrap();
    assert_eq!(filter.validate().is_ok(), valid);
}
