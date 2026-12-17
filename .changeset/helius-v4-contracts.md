---
solana_kit_helius: major
---

# Handle keyless Helius projects and partial batch results

Signup and payment completion never create API keys. Replace direct access to
`ProvisionedProject.api_key` and `.endpoints` with a match on `.credentials`.
`Some(ProjectCredentials)` carries both values. When it is `None`, use
`DeveloperCreateApiKey` only if your application chooses to create a key.

`GetAssetBatchRequest` now returns `Vec<Option<HeliusAsset>>`. Wallet batch
lookups return `Vec<BatchIdentityResult>`. Match `Resolved` or `Unresolved` at
each input position. A resolved entry exposes the original `Identity` through
`.identity`. Both batch operations reject missing or mismatched positions.

Add `with_context: None` to exhaustive `GetTokenAccountsByOwnerV2Config`
literals to preserve the default request. Direct value arrays and flat account
lists both decode as `AccountPage::Plain`. Explicit context requests require a
contextual page.

Handle `MplCoreGroup` and `MplBubblegumV2` in exhaustive matches on
`HeliusAssetInterface`. `LegacyNft` emits `LEGACY_NFT` and still reads `Legacy_NFT`.
