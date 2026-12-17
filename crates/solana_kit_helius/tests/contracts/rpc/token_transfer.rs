//! Helius SDK v5.0.0 getTransactionsForAddress.test.ts and raw-amount boundaries.

use serde_json::{Value, json};
use solana_kit_client::methods::Method;
use solana_kit_helius::rpc_v2::{
    GetTransactionsForAddressRequest, TokenTransferFilter, TokenTransferHistory,
    TransferComparisonFilter, TransferDirection,
};

const COUNTERPARTY: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
const FRACTIONAL_AMOUNT: f64 = 1.25;
const MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

pub(super) fn history() {
    let request = GetTransactionsForAddressRequest {
        address: "a".into(),
        config: None,
    };
    assert_eq!(serde_json::to_value(&request).unwrap(), json!(["a"]));

    let method = request.with_token_transfer(TokenTransferFilter {
        with_address: Some(COUNTERPARTY.into()),
        direction: Some(TransferDirection::In),
        mint: Some(MINT.into()),
        amount: Some(TransferComparisonFilter {
            gte: Some(1_000_000),
            lt: Some(5_000_000),
            ..Default::default()
        }),
    });
    let params = json!(["a", {"filters":{"tokenTransfer":{
        "with": COUNTERPARTY, "direction":"in", "mint":MINT,
        "amount":{"gte":1_000_000,"lt":5_000_000}
    }}}]);
    assert_eq!(TokenTransferHistory::NAME, "getTransactionsForAddress");
    assert_eq!(serde_json::to_value(&method).unwrap(), params);
    assert_eq!(
        serde_json::from_value::<TokenTransferHistory>(params.clone()).unwrap(),
        method
    );
    assert!(serde_json::from_value::<GetTransactionsForAddressRequest>(params).is_err());
    assert!(
        method
            .decode(r#"{"data":[],"paginationToken":null}"#)
            .is_ok()
    );
    combined();
    invalid();
}

fn combined() {
    let original = json!(["a", {"limit":2, "transactionDetails":"full", "encoding":"base64",
        "filters":{"slot":{"eq":5},"status":"failed","tokenAccounts":"all"}}]);
    let request: GetTransactionsForAddressRequest =
        serde_json::from_value(original.clone()).unwrap();
    let mut expected = original;
    let filter = json!({"direction":"out", "amount":{"gt":0,"lte":u64::MAX}});
    expected[1]["filters"]["tokenTransfer"] = filter.clone();
    let method = request.with_token_transfer(serde_json::from_value(filter).unwrap());
    assert_eq!(serde_json::to_value(&method).unwrap(), expected);
    assert_eq!(
        serde_json::from_value::<TokenTransferHistory>(expected).unwrap(),
        method
    );
    let full = r#"{"data":[{"slot":1,"transactionIndex":0,"transaction":["AA==","base64"],"meta":null,"blockTime":null}],"paginationToken":null}"#;
    assert!(method.decode(full).is_ok());
    assert!(method.decode(&full.replace("base64", "base58")).is_err());
    let any = json!(["a", {"filters":{"tokenTransfer":{"direction":"any"}}}]);
    let method: TokenTransferHistory = serde_json::from_value(any.clone()).unwrap();
    assert_eq!(serde_json::to_value(method).unwrap(), any);
}

fn invalid() {
    for predicate in [
        Value::Null,
        json!([]),
        json!({"direction":"both"}),
        json!({"amount":[]}),
        json!({"amount":[1]}),
        json!({"amount":{"eq":1}}),
        json!({"amount":{"gt":-1}}),
        json!({"amount":{"lt":FRACTIONAL_AMOUNT}}),
        json!({"amount":{"gte":"5"}}),
        json!({"with":true}),
        json!({"mint":1}),
    ] {
        let params = json!(["a",{"filters":{"tokenTransfer":predicate}}]);
        assert!(serde_json::from_value::<TokenTransferHistory>(params).is_err());
    }

    assert!(serde_json::from_str::<TokenTransferFilter>("[]").is_err());
    assert!(serde_json::from_str::<TransferComparisonFilter>("[1]").is_err());

    let unknown = r#"["a",{"filters":{"tokenTransfer":{"direction":"in"},"typo":true}}]"#;
    assert!(serde_json::from_str::<TokenTransferHistory>(unknown).is_err());
}
