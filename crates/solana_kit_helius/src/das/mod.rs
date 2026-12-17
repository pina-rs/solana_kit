//! The twelve pinned Digital Asset Standard operations.

mod assets;
mod complete;
mod metadata;
mod options;
mod requests;

pub use assets::*;
pub use complete::*;
pub use metadata::*;
pub use options::*;
pub use requests::*;

method!(GetAssetRequest, "getAsset", HeliusAsset);
method!(
    GetAssetBatchRequest,
    "getAssetBatch",
    Vec<Option<HeliusAsset>>,
    |request, assets| {
        request.ids.len() == assets.len()
            && request
                .ids
                .iter()
                .zip(assets)
                .all(|(id, asset)| asset.as_ref().is_none_or(|asset| &asset.id == id))
    }
);
method!(GetAssetProofRequest, "getAssetProof", AssetProof);
method!(
    GetAssetProofBatchRequest,
    "getAssetProofBatch",
    std::collections::BTreeMap<String, AssetProof>
);
method!(
    GetAssetsByAuthorityRequest,
    "getAssetsByAuthority",
    AssetList
);
method!(GetAssetsByCreatorRequest, "getAssetsByCreator", AssetList);
method!(GetAssetsByGroupRequest, "getAssetsByGroup", AssetList);
method!(GetAssetsByOwnerRequest, "getAssetsByOwner", AssetList);
method!(
    GetNftEditionsRequest,
    "getNftEditions",
    NftEditionList,
    object
);
method!(
    GetSignaturesForAssetRequest,
    "getSignaturesForAsset",
    AssetSignatureList
);
method!(
    GetTokenAccountsRequest,
    "getTokenAccounts",
    TokenAccountList,
    object
);
method!(SearchAssetsRequest, "searchAssets", AssetList);
