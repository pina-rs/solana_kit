# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## solana_kit_mpl_token_metadata [0.2.0](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_mpl_token_metadata/v0.2.0) (2027-01-02)

### Breaking changes

#### Add Token Metadata error 203

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #249](https://github.com/pina-rs/solana_kit/pull/249)

Sync `MplTokenMetadataError` with upstream `metaplex-foundation/mpl-token-metadata`
commit `99fe7d181c` (mainnet immutability branch sync).

`MplTokenMetadataError::from_code(203)` now decodes to
`MplTokenMetadataError::MasterEditionIsNotMutable`, returning code `203` and
message `"Master edition is not mutable"`. All 203 errors from the pinned Dart
fixture (`0..=202`) keep their existing variants, codes, and messages, and codes
`204` and above remain `MplTokenMetadataError::Unknown`.

##### Migration

`MplTokenMetadataError` gains the `MasterEditionIsNotMutable` variant. Update
exhaustive matches on `MplTokenMetadataError` to handle the new variant or add a
wildcard arm, and update any code that expected `203` to decode as
`MplTokenMetadataError::Unknown(203)`.

## solana_kit_mpl_token_metadata [0.1.5](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_mpl_token_metadata/v0.1.5) (2026-12-11)

### Changed

- **No package-specific changes were recorded; `solana_kit_mpl_token_metadata` was updated to 0.1.5.**

## solana_kit_mpl_token_metadata [0.1.4](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_mpl_token_metadata/v0.1.4) (2026-12-01)

### Changed

- **No package-specific changes were recorded; `solana_kit_mpl_token_metadata` was updated to 0.1.4.**

## solana_kit_mpl_token_metadata [0.1.3](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_mpl_token_metadata/v0.1.3) (2026-11-09)

### Changed

- **No package-specific changes were recorded; `solana_kit_mpl_token_metadata` was updated to 0.1.3.**

## solana_kit_mpl_token_metadata [0.1.2](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_mpl_token_metadata/v0.1.2) (2026-11-08)

### Changed

- **No package-specific changes were recorded; `solana_kit_mpl_token_metadata` was updated to 0.1.2.**

## solana_kit_mpl_token_metadata [0.1.1](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_mpl_token_metadata/v0.1.1) (2026-11-05)

### Features

#### Add off-chain Account Compression, MPL Core, Token Metadata and Bubblegum client

_Owner:_ Ifiok Jr. · _Introduced in:_ [3439aab](https://github.com/pina-rs/solana_kit/commit/3439aab2ee34cccdea643654b3e2fa09a36d8af7)

models, codecs and builders. Keep normal publication disabled while their complete
runtime, dependency and downstream-consumer requirements are verified.
