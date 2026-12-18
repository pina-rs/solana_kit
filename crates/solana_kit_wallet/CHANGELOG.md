# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## solana_kit_wallet [0.3.4](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_wallet/v0.3.4) (2026-12-18)

### Fixes

#### Preserve trailing whitespace in SIWS challenges

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #229](https://github.com/pina-rs/solana_kit/pull/229)

`SignInPayload::message` keeps trailing whitespace in the final field or resource.
`SignInResult::verify` now rejects a signature for a challenge that differs only
in that whitespace.

## solana_kit_wallet [0.3.3](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_wallet/v0.3.3) (2026-12-11)

### Features

#### Track Kit 8.6.0 and reject small-order signatures

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #212](https://github.com/pina-rs/solana_kit/pull/212)

Ed25519 verification rejects small-order public keys and small-order signature
nonces, including the all-zero address and non-canonical encodings of those
points. Real signatures still verify.

`signers_from_instruction_plan` lists signer addresses on an instruction plan
and skips message packers. `decompile_transaction_config` rebuilds a
version-one config from its mask and values. JSON transaction introspection
reads `transactionConfig` instead of treating it as empty.
`LEGACY_TRANSACTION_SIZE_LIMIT` and `V1_TRANSACTION_SIZE_LIMIT` name the
existing packet limits.

`require_feature_version` accepts a wallet feature at or above the required
dotted version. Browser wallets report `walletFeatureVersionUnsupported`,
`walletInvalidMessageSignature`, and `walletInvalidNumberOfOutputs` when a
feature is too old, a returned signature does not verify, or the wallet
returns the wrong number of outputs.

## solana_kit_wallet [0.3.2](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_wallet/v0.3.2) (2026-12-01)

### Fixes

#### Update SDK cryptography dependencies for wallet consumers

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #206](https://github.com/pina-rs/solana_kit/pull/206)

Upgrade core's Ed25519 and Curve25519 dependencies and the Mobile Wallet
Adapter's P-256 dependency to resolve patched versions for RUSTSEC-2026-0620
and RUSTSEC-2026-0387. Solana address derivation, signature handling, and
Mobile Wallet Adapter wire formats retain their existing behavior.

## solana_kit_wallet [0.3.1](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_wallet/v0.3.1) (2026-11-09)

### Changed

- **No package-specific changes were recorded; `solana_kit_wallet` was updated to 0.3.1.**

## solana_kit_wallet [0.3.0](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_wallet/v0.3.0) (2026-11-08)

### Breaking changes

#### solana_kit_wallet: Wallet Standard and MWA

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #183](https://github.com/pina-rs/solana_kit/pull/183)

Portable Wallet Standard contracts for off-chain applications: typed feature
registries, authorization and signing capabilities, account selection, and
caller-owned cancellation without an executor.

The optional `mwa` feature adds portable association URIs, P-256 association
signing, ES256 JWS, HELLO negotiation, HKDF-SHA256 session keys, AES-128-GCM
frames, ordered sessions, JSON-RPC contracts, and SIWS messages. Returned
signatures remain raw bytes; verification stays the caller's responsibility.

## solana_kit_wallet [0.2.0](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_wallet/v0.2.0) (2026-11-05)

### Breaking changes

#### Add owned browser Wallet Standard discovery, account authorization and Kit signing capabilities.

_Owner:_ Ifiok Jr. · _Introduced in:_ [eb1e6ac](https://github.com/pina-rs/solana_kit/commit/eb1e6ac886f2693c19894268efb6cf88d9d8c97a)

Wallet metadata methods now return owned snapshots so changing backend state never requires an invalid borrowed reference.
Signer capabilities and local/native transaction compositions can preserve a caller-selected failure type while existing default errors retain their native Send behavior.
Browser failures retain their original JavaScript causes behind redacted diagnostics.

### Features

#### Add optional portable Mobile Wallet Adapter association, cryptography, handshake,

_Owner:_ Ifiok Jr. · _Introduced in:_ [2796281](https://github.com/pina-rs/solana_kit/commit/2796281284959ebbf88ca4810563f751f0cd8412)

ordered encryption, JSON-RPC wallet contracts, and SIWS messages with independent
Dart compatibility vectors. Applications supply private scalars, fresh IVs,
transports, and platform handover. The default Wallet Standard graph is unchanged.

#### Connect to an explicit remote MWA reflector

_Owner:_ Ifiok Jr. · _Introduced in:_ [028b8b8](https://github.com/pina-rs/solana_kit/commit/028b8b862b4a41c5c955dff19a00c21b218fe5ed)

Add a caller-owned two-stage remote association: connect once to an explicit
WSS reflector authority with selected TLS roots, validate its LEB128 reflector
ID, return a pending owner with the real remote association URI, then await the
wallet join before HELLO and the existing encrypted `NativeMobileWallet` path.
Offer only the pinned binary and base64 subprotocols, enforce one selected
protocol with no extensions, apply the encoded and decoded frame budgets, and
keep connection, join, operation and approval deadlines finite. No default
reflector, redirect, retry, background task or fallback transport is added.

Expose the existing remote reflector authority validation so a caller can reject
malformed authorities before opening a socket.

- **Add optional wallet view models, browser controller projections, Android Intent.** and entropy assets, and a caller-owned native binary Mobile Wallet Adapter.
  _Owner:_ Ifiok Jr. · _Introduced in:_ [eb1e6ac](https://github.com/pina-rs/solana_kit/commit/eb1e6ac886f2693c19894268efb6cf88d9d8c97a)

#### Add portable off-chain Wallet Standard account and icon metadata, concrete-future

_Owner:_ Ifiok Jr. · _Introduced in:_ [35979c6](https://github.com/pina-rs/solana_kit/commit/35979c616ef1a88b319f04ca9e2d0c138e06a444)

capability traits, and a caller-owned passive registry. Platform discovery,
authorization UI, and mobile wallet bridges remain pending.

Revalidate registration name decisions after reentrant membership or property
changes, deduplicate Rc identity independently, and return a typed error if all
32 observation passes are invalidated. Getters, callbacks, and capture destruction
remain outside registry borrows.

### Fixes

- **Restore the optional MWA feature's no_std + alloc support with dependency-free.** URI validation, preserving strict association URI and reflector authority rules.
  _Owner:_ Ifiok Jr. · _Introduced in:_ [2796281](https://github.com/pina-rs/solana_kit/commit/2796281284959ebbf88ca4810563f751f0cd8412)

#### Correct SIWS JSON interoperability with MWA wallets by encoding and decoding

_Owner:_ Ifiok Jr. · _Introduced in:_ [2796281](https://github.com/pina-rs/solana_kit/commit/2796281284959ebbf88ca4810563f751f0cd8412)

`chainId`, `issuedAt`, `expirationTime`, `notBefore`, and `requestId` in camelCase.
Rust field names and the surrounding MWA envelope keep their existing names.

- **Execute the portable wallet contracts and corrected reentrant registry through.** the shared native, browser, WASI and interpreted guest conformance suite.
  _Owner:_ Ifiok Jr. · _Introduced in:_ [35979c6](https://github.com/pina-rs/solana_kit/commit/35979c616ef1a88b319f04ca9e2d0c138e06a444)
