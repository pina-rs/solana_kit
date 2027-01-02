---
solana_kit_mpl_token_metadata: major
---

# Add Token Metadata error 203

Sync `MplTokenMetadataError` with upstream `metaplex-foundation/mpl-token-metadata`
commit `99fe7d181c` (mainnet immutability branch sync).

`MplTokenMetadataError::from_code(203)` now decodes to
`MplTokenMetadataError::MasterEditionIsNotMutable`, returning code `203` and
message `"Master edition is not mutable"`. All 203 errors from the pinned Dart
fixture (`0..=202`) keep their existing variants, codes, and messages, and codes
`204` and above remain `MplTokenMetadataError::Unknown`.

## Migration

`MplTokenMetadataError` gains the `MasterEditionIsNotMutable` variant. Update
exhaustive matches on `MplTokenMetadataError` to handle the new variant or add a
wildcard arm, and update any code that expected `203` to decode as
`MplTokenMetadataError::Unknown(203)`.
