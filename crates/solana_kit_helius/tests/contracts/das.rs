//! DAS requests and results follow independently pinned provider wire schemas.

mod required;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::value::RawValue;
use solana_kit_client::methods::Method;
use solana_kit_helius::das::*;

#[derive(Deserialize)]
struct Fixture {
    method: String,
    params: Box<RawValue>,
    result: Box<RawValue>,
}

fn contract<Operation: Method + DeserializeOwned>(fixture: &Fixture)
where
    Operation::Response: Serialize,
{
    super::rpc::vector::<Operation>(&fixture.method, fixture.params.get(), fixture.result.get());
}

type WireContract = (&'static str, fn(&Fixture));

const CONTRACTS: &[WireContract] = &[
    ("getAsset", contract::<GetAssetRequest>),
    ("getAssetBatch", contract::<GetAssetBatchRequest>),
    ("getAssetProof", contract::<GetAssetProofRequest>),
    ("getAssetProofBatch", contract::<GetAssetProofBatchRequest>),
    (
        "getAssetsByAuthority",
        contract::<GetAssetsByAuthorityRequest>,
    ),
    ("getAssetsByCreator", contract::<GetAssetsByCreatorRequest>),
    ("getAssetsByGroup", contract::<GetAssetsByGroupRequest>),
    ("getAssetsByOwner", contract::<GetAssetsByOwnerRequest>),
    ("getNftEditions", contract::<GetNftEditionsRequest>),
    (
        "getSignaturesForAsset",
        contract::<GetSignaturesForAssetRequest>,
    ),
    ("getTokenAccounts", contract::<GetTokenAccountsRequest>),
    ("searchAssets", contract::<SearchAssetsRequest>),
];

/// Every DAS method preserves independent requests and response metadata without rounding.
pub fn vectors() {
    let fixtures: Vec<Fixture> = serde_json::from_str(include_str!("../fixtures/das-methods.json"))
        .expect("literal DAS contracts");
    assert_eq!(fixtures.len(), 12);
    assert_eq!(CONTRACTS.len(), fixtures.len());

    for ((name, execute), fixture) in CONTRACTS.iter().zip(&fixtures) {
        assert_eq!(*name, fixture.method);
        execute(fixture);
    }

    malformed_parameters();
    malformed_results();
    asset_batches_and_interfaces();
    required::fields();
}

fn reject<Operation: DeserializeOwned>(inputs: &[&str]) {
    for input in inputs {
        assert!(
            serde_json::from_str::<Operation>(input).is_err(),
            "accepted {input}"
        );
    }
}

fn malformed_parameters() {
    reject::<GetAssetRequest>(&[
        r#"{"id":"a","displayOptions":false}"#,
        r#"{"id":"a","options":false}"#,
        r#"{"id":"a","options":{"showFungible":1}}"#,
        r#"{"id":"a","options":{"showFungibe":true}}"#,
    ]);
    reject::<GetAssetsByOwnerRequest>(&[
        r#"{"ownerAddress":"a","sortDirection":"asc"}"#,
        r#"{"ownerAddress":"a","sortBy":"recent_action"}"#,
        r#"{"ownerAddress":"a","sortBy":{"sortBy":"id"}}"#,
        r#"{"ownerAddress":"a","sortBy":{"sortBy":"id","sortDirection":"up"}}"#,
    ]);
    reject::<SearchAssetsRequest>(&[
        r#"{"grouping":"collection"}"#,
        r#"{"grouping":["collection"]}"#,
        r#"{"grouping":["collection","a","b"]}"#,
        r#"{"ownerType":"other"}"#,
        r#"{"royaltyAmount":-1}"#,
    ]);
    reject::<GetTokenAccountsRequest>(&[
        r#"{"cursor":1}"#,
        r#"{"options":{"showZeroBalance":"false"}}"#,
    ]);
}

fn malformed_results() {
    let editions: GetNftEditionsRequest =
        serde_json::from_str(r#"{"mint":"m"}"#).expect("edition request");

    for result in [
        "[]",
        r#"{"editions":{}}"#,
        r#"{"supply":-1}"#,
        r#"{"editions":[{"edition":1.5}]}"#,
    ] {
        assert!(editions.decode(result).is_err(), "accepted {result}");
    }

    let tokens: GetTokenAccountsRequest =
        serde_json::from_str("{}").expect("unfiltered token request");

    for result in [
        "[]",
        r#"{"token_accounts":false}"#,
        r#"{"token_accounts":[{"amount":18446744073709551616}]}"#,
        r#"{"token_accounts":[{"amount":-1}]}"#,
        r#"{"last_indexed_slot":"1"}"#,
    ] {
        assert!(tokens.decode(result).is_err(), "accepted {result}");
    }

    super::rpc::vector::<GetNftEditionsRequest>("getNftEditions", r#"{"mint":"m"}"#, "{}");
    super::rpc::vector::<GetTokenAccountsRequest>("getTokenAccounts", "{}", "{}");
}

fn asset_batches_and_interfaces() {
    use solana_kit_helius::enums::HeliusAssetInterface;
    let request: GetAssetBatchRequest =
        serde_json::from_str(r#"{"ids":["a","b"]}"#).expect("batch request");
    let result = request
        .decode(r#"[null,{"id":"b"}]"#)
        .expect("missing first asset");
    assert!(result[0].is_none());
    assert_eq!(result[1].as_ref().expect("second asset").id, "b");
    for malformed in [
        "[null]",
        "[null,{}]",
        "[null,1]",
        r#"[null,{"id":"a"}]"#,
        r#"[{"id":"b"},{"id":"a"}]"#,
    ] {
        assert!(request.decode(malformed).is_err(), "accepted {malformed}");
    }
    for (variant, wire) in [
        (HeliusAssetInterface::LegacyNft, "LEGACY_NFT"),
        (HeliusAssetInterface::MplCoreGroup, "MplCoreGroup"),
        (HeliusAssetInterface::MplBubblegumV2, "MplBubblegumV2"),
    ] {
        assert_eq!(variant.as_str(), wire);
        assert_eq!(serde_json::to_value(variant).expect("interface"), wire);
        assert_eq!(
            serde_json::from_value::<HeliusAssetInterface>(wire.into()).expect("interface"),
            variant
        );
    }
    assert_eq!(
        serde_json::from_str::<HeliusAssetInterface>(r#""Legacy_NFT""#).expect("legacy spelling"),
        HeliusAssetInterface::LegacyNft
    );
    assert!(serde_json::from_str::<HeliusAssetInterface>(r#""legacy_nft""#).is_err());
}
