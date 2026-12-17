//! Offline historical RPC contract fixtures. No provider or clock is involved.

use serde_json::{Value, from_str, json, to_value};
use solana_kit_client::{Error, methods::Method};
use solana_kit_helius::enums::EnhancedCommitment;
use solana_kit_helius::rpc_v2::{
    DataSlice, GetHistoricalAccountInfoConfig as Config, GetHistoricalAccountInfoRequest as Lookup,
    GetHistoricalTokenAccountsByOwnerConfig as PageConfig,
    GetHistoricalTokenAccountsByOwnerRequest as Page, HistoricalAccountData as Data,
    HistoricalAccountEncoding as Encoding, HistoricalAccountQuery as Query,
    HistoricalBinaryEncoding, HistoricalTokenFilter as Filter,
};

const SLOT: u64 = 445_000_000;
const EPOCH: u128 = 18_446_744_073_709_552_000;
const MAX_PAGE_SIZE: u64 = 25_000;
const CURSOR: &str = "mint:A+/=";

fn lookup() -> Lookup {
    Lookup {
        address: "account".into(),
        query: Query::default(),
        config: Config::default(),
    }
}

fn page() -> Page {
    Page {
        owner_address: "owner".into(),
        query: Query::default(),
        config: PageConfig::default(),
    }
}

fn account(data: Value) -> Value {
    json!({
        "lamports": u64::MAX, "owner": "program", "data": data, "executable": false,
        "rentEpoch": EPOCH, "space": 165,
        "lastUpdatedAt": {"slot": SLOT, "transactionIndex": null}
    })
}

fn result(value: Value) -> String {
    json!({"context":{"slot":u64::MAX},"value":value}).to_string()
}

#[test]
fn omitted_options_always_send_empty_objects() {
    assert_eq!(Lookup::NAME, "getHistoricalAccountInfo");
    assert_eq!(Page::NAME, "getHistoricalTokenAccountsByOwner");
    assert_eq!(to_value(lookup()).unwrap(), json!(["account", {}, {}]));
    assert_eq!(to_value(page()).unwrap(), json!(["owner", {}, {}]));
}

#[test]
fn transaction_query_and_slice_stay_in_their_positions() {
    let request = Lookup {
        query: Query::AfterTransaction {
            slot: SLOT,
            transaction_index: 0,
        },
        config: Config {
            encoding: Some(Encoding::Base64Zstd),
            data_slice: Some(DataSlice {
                offset: 8,
                length: 32,
            }),
            commitment: Some(EnhancedCommitment::Confirmed),
            min_context_slot: Some(u64::MAX),
        },
        ..lookup()
    };
    let params = json!(["account", {"slot":SLOT,"transactionIndex":0}, {
        "encoding":"base64+zstd","dataSlice":{"offset":8,"length":32},
        "commitment":"confirmed","minContextSlot":u64::MAX
    }]);
    assert_eq!(to_value(&request).unwrap(), params);
    assert_eq!(from_str::<Lookup>(&params.to_string()).unwrap(), request);
    let wire = result(account(json!(["+/8=", "base64+zstd"])));
    let value = request.decode(&wire).unwrap().value.unwrap();
    assert_eq!(
        value.data,
        Data::Encoded("+/8=".into(), HistoricalBinaryEncoding::Base64Zstd)
    );
    assert!(lookup().decode(&wire).is_err());
}

#[test]
fn owner_filters_and_cursor_share_the_third_argument() {
    let mut request = Page {
        query: Query::EndOfSlot { slot: SLOT },
        config: PageConfig {
            account: Config {
                commitment: Some(EnhancedCommitment::Finalized),
                ..Config::default()
            },
            filter: Some(Filter::ProgramId("program".into())),
            limit: Some(MAX_PAGE_SIZE),
            pagination_key: Some(CURSOR.into()),
        },
        ..page()
    };
    let params = json!(["owner", {"slot":SLOT}, {
        "programId":"program","limit":25000,"paginationKey":CURSOR,"commitment":"finalized"
    }]);
    assert_eq!(to_value(&request).unwrap(), params);
    assert_eq!(from_str::<Page>(&params.to_string()).unwrap(), request);

    request.config.filter = Some(Filter::Mint("mint".into()));
    let config = &to_value(&request).unwrap()[2];
    assert_eq!(config["mint"], "mint");
    assert!(config.get("programId").is_none());
}

#[test]
fn absent_account_and_non_transaction_writes_are_explicit_nulls() {
    let absent = lookup().decode(&result(Value::Null)).unwrap();
    assert_eq!(absent.context.slot, u64::MAX);
    assert_eq!(absent.value, None);
    assert_eq!(to_value(absent).unwrap()["value"], Value::Null);

    let wire = result(account(json!(["AAE=", "base64"])));
    let response = lookup().decode(&wire).unwrap();
    let value = response.value.as_ref().unwrap();
    assert_eq!(value.lamports, u64::MAX);
    assert_eq!(value.rent_epoch, EPOCH);
    assert_eq!(value.last_updated_at.slot, SLOT);
    assert_eq!(value.last_updated_at.transaction_index, None);
    assert_eq!(
        to_value(response).unwrap(),
        from_str::<Value>(&wire).unwrap()
    );
}

#[test]
fn parsed_page_preserves_large_numbers_and_base64_fallback() {
    let mut request = page();
    request.config.account.encoding = Some(Encoding::JsonParsed);
    let mut parsed = account(json!({
        "program":"spl-token","parsed":{"amount":EPOCH},"space":165
    }));
    parsed["lastUpdatedAt"]["transactionIndex"] = json!(u64::MAX);
    let wire = result(json!({
        "accounts":[
            {"pubkey":"A","account":parsed},
            {"pubkey":"B","account":account(json!(["AAE=", "base64"]))}
        ],
        "paginationKey":CURSOR
    }));
    let response = request.decode(&wire).unwrap();
    assert_eq!(response.value.pagination_key.as_deref(), Some(CURSOR));

    let first = &response.value.accounts[0].account;
    assert_eq!(first.last_updated_at.transaction_index, Some(u64::MAX));
    assert!(matches!(first.data, Data::Parsed(_)));
    assert_eq!(
        to_value(response).unwrap(),
        from_str::<Value>(&wire).unwrap()
    );
    assert!(page().decode(&wire).is_err());
}

#[test]
fn an_empty_page_can_continue_or_end_the_scan() {
    for cursor in [Some(CURSOR), Some(""), None] {
        let wire = result(json!({"accounts":[], "paginationKey":cursor}));
        let response = page().decode(&wire).unwrap();
        assert!(response.value.accounts.is_empty());
        assert_eq!(response.value.pagination_key.as_deref(), cursor);
        assert_eq!(
            to_value(response).unwrap(),
            from_str::<Value>(&wire).unwrap()
        );
    }
}

#[test]
fn invalid_combinations_fail_before_transport() {
    let mut request = page();
    request.config.limit = Some(0);
    assert!(to_value(&request).is_err());
    request.config.limit = Some(MAX_PAGE_SIZE + 1);
    assert!(to_value(&request).is_err());
    request.config.limit = Some(1);
    assert!(to_value(&request).is_ok());
    request.config.account.encoding = Some(Encoding::JsonParsed);

    request.config.account.data_slice = Some(DataSlice {
        offset: 0,
        length: 1,
    });
    assert!(to_value(&request).is_err());
    assert!(
        to_value(Lookup {
            config: request.config.account,
            ..lookup()
        })
        .is_err()
    );
}

#[test]
fn malformed_params_cannot_silently_broaden_a_read() {
    for params in [
        r#"["a",null,{}]"#,
        r#"["a",{},null]"#,
        r#"["a",[],{}]"#,
        r#"["a",{},[]]"#,
        r#"["a",{"transactionIndex":1},{}]"#,
        r#"["a",{"slot":1,"slot":2},{}]"#,
        r#"["a",{"slot":null},{}]"#,
        r#"["a",{"slot":1,"transactionIndex":null},{}]"#,
        r#"["a",{},{"encoding":"base58"}]"#,
        r#"["a",{},{"encoding":{"base64":null}}]"#,
        r#"["a",{},{"commitment":"processed"}]"#,
        r#"["a",{},{"dataSlice":[0,1]}]"#,
        r#"["a",{},{"encoding":"jsonParsed","dataSlice":{"offset":0,"length":1}}]"#,
        r#"["a",{},{"mint":"m","programId":"p"}]"#,
        r#"["a",{},{"limit":0}]"#,
        r#"["a",{},{"mint":"a","mint":"b"}]"#,
        r#"["a",{},{"paginationKey":null}]"#,
    ] {
        assert!(from_str::<Page>(params).is_err(), "{params}");
        assert!(from_str::<Lookup>(params).is_err(), "{params}");
    }
}

fn malformed<M: Method>(method: &M, wire: &str) {
    assert!(
        matches!(method.decode(wire), Err(Error::Schema(_))),
        "{wire}"
    );
}

#[test]
fn malformed_envelopes_and_cursors_are_schema_errors() {
    for wire in [
        r#"[{"slot":1},null]"#,
        r#"{"context":[1],"value":null}"#,
        r#"{"context":{"slot":1}}"#,
        r#"{"context":{"slot":1},"value":null,"value":null}"#,
        r#"{"context":{"slot":1,"slot":2},"value":null}"#,
    ] {
        malformed(&lookup(), wire);
    }

    for value in [
        json!(null),
        json!([[], null]),
        json!({"accounts":[]}),
        json!({"paginationKey":null}),
        json!({"accounts":[],"paginationKey":false}),
        json!({"accounts":{},"paginationKey":null}),
        json!({"accounts":[["A",account(json!(["", "base64"]))]],"paginationKey":null}),
    ] {
        malformed(&page(), &result(value));
    }
    malformed(
        &page(),
        r#"{"context":{"slot":1},"value":{
        "accounts":[],"paginationKey":"k","paginationKey":null}}"#,
    );
}

#[test]
fn required_account_fields_cannot_be_omitted_or_coerced() {
    let value = account(json!(["", "base64"]));

    for key in value.as_object().unwrap().keys() {
        let mut missing = value.clone();
        missing.as_object_mut().unwrap().remove(key);
        malformed(&lookup(), &result(missing));
    }

    for position in [
        json!([1, null]),
        json!({"slot":1}),
        json!({"slot":1,"transactionIndex":"0"}),
    ] {
        let mut bad = value.clone();
        bad["lastUpdatedAt"] = position;
        malformed(&lookup(), &result(bad));
    }

    for (key, wrong) in [
        ("rentEpoch", json!("1")),
        ("lamports", json!(0.5)),
        ("owner", json!(1)),
        ("executable", json!(0)),
        ("space", json!(-1)),
    ] {
        let mut bad = value.clone();
        bad[key] = wrong;
        malformed(&lookup(), &result(bad));
    }
    malformed(
        &lookup(),
        &result(json!([1,"p",["","base64"],false,1,1,{"slot":1,"transactionIndex":0}])),
    );
}

#[test]
fn data_requires_an_encoded_pair_or_typed_parser_metadata() {
    let mut request = lookup();
    request.config.encoding = Some(Encoding::JsonParsed);

    for data in [
        json!("bytes"),
        json!([]),
        json!(["x"]),
        json!(["x", "base64", 0]),
        json!([1, "base64"]),
        json!(["x", "base58"]),
        json!(["x",{"base64":null}]),
        json!(["x", "jsonParsed"]),
        json!(["spl-token", {}, 1]),
        json!({"program":"p","space":1}),
        json!({"program":"p","parsed":{},"space":"1"}),
    ] {
        malformed(&request, &result(account(data)));
    }
}

#[test]
fn the_client_preserves_unavailable_history_errors_and_rejects_duplicate_payload_keys() {
    use futures::executor::block_on;
    use solana_kit_client::{Client, Limits, Reply, Request, Transport, TransportError};
    use std::future::{Ready, ready};

    struct Fixture(&'static str);

    impl Transport for Fixture {
        type Exchange<'a> = Ready<Result<Reply, TransportError>>;

        fn exchange(&self, request: Request) -> Self::Exchange<'_> {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            assert_eq!(body["method"], "getHistoricalAccountInfo");
            assert_eq!(body["params"][1], json!({"slot":400000000}));
            ready(Ok(Reply {
                status: 200,
                body: format!(r#"{{"jsonrpc":"2.0","id":1,{}}}"#, self.0).into_bytes(),
            }))
        }
    }

    let mut request = lookup();
    request.query = Query::EndOfSlot { slot: 400_000_000 };
    request.config.encoding = Some(Encoding::JsonParsed);
    let unavailable =
        Fixture(r#""error":{"code":-32018,"message":"Account history not available"}"#);
    let client = Client::new(unavailable, Limits::default());
    let error = block_on(client.call(request.clone())).unwrap_err();
    assert!(matches!(error, Error::Remote(remote) if remote.code == -32018));

    let duplicate = Fixture(
        r#""result":{"context":{"slot":1},"value":{
        "owner":"p","lamports":1,"rentEpoch":0,"space":1,"executable":false,
        "data":{"program":"p","space":1,"parsed":{"n":1,"n":2}},
        "lastUpdatedAt":{"slot":1,"transactionIndex":null}}}"#,
    );
    let client = Client::new(duplicate, Limits::default());
    assert!(matches!(
        block_on(client.call(request)),
        Err(Error::Json(_))
    ));
}
