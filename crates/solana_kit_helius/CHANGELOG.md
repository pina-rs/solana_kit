# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## solana_kit_helius [0.2.0](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_helius/v0.2.0) (2027-01-02)

### Breaking changes

#### Track Helius SDK 5.0.2 heap frames, webhooks and polling

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #250](https://github.com/pina-rs/solana_kit/pull/250)

`create_smart_transaction` and `create_smart_transaction_concurrent` now keep a
single caller `RequestHeapFrame` instruction in both the simulation wire and
the final unsigned transaction. Duplicate `RequestHeapFrame` instructions
reject before any RPC call through `SmartTransactionError::DuplicateRequestHeapFrame`.
Other caller Compute Budget instructions stay stripped.

`webhooks::Webhook` no longer declares `auth_header`, because webhook responses
never return that secret. Store the value when you send it on
`CreateWebhookRequest` or `UpdateWebhookParameters`. Legacy responses carrying
`authHeader` still decode.

Checkout and signup provisioning polling now perform one final read after a
capped wait reaches the deadline, without adding an extra wait if a timer fires
early.

#### Use the Helius v5 mainnet Sender gateway

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #227](https://github.com/pina-rs/solana_kit/pull/227)

Configure the Sender adapter to add a project API key at
`https://mainnet.helius-rpc.com/fast` or use a trusted HTTPS proxy.
`Config::sender_origin()` now returns an optional origin and yields
`None` on devnet. Legacy regions share the gateway. Remove calls to
`ping_url()` because the gateway has no ping route.

Handle `Route::FastWithMevProtection` in exhaustive matches to support
MEV protection with either Sender tier. Add `top_level_instruction: None`
to existing transfer query configs or set it to `Some(true)` to exclude
inner transfers.

#### Handle keyless Helius projects and partial batch results

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #226](https://github.com/pina-rs/solana_kit/pull/226)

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

### Features

#### Overlap smart transaction reads

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #236](https://github.com/pina-rs/solana_kit/pull/236)

Use `transactions::create_smart_transaction_concurrent` to simulate, estimate
priority fees and fetch a fresh blockhash concurrently. The existing
`create_smart_transaction` still runs each step in order and stops on failure.

#### Read historical Helius accounts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #237](https://github.com/pina-rs/solana_kit/pull/237)

Read an account or one page of an owner's token accounts at a slot or just
after a transaction. An absent account returns `None`. Follow the page cursor
even on an empty page. These beta methods require a Business plan or higher
on mainnet and cover slots starting at 444959999.

#### Filter address history and preconfirmation streams

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #235](https://github.com/pina-rs/solana_kit/pull/235)

Call `with_token_transfer` to narrow transaction history by counterparty,
direction, mint and raw amount. Deserialize filtered requests as
`TokenTransferHistory`. The original history filter now rejects unknown keys
so it cannot silently drop a transfer constraint.

Use `Subscribe::dedicated` to send server filters on a separate connection
and opt into slot creation and freeze events locally. Existing unfiltered
subscriptions keep their transaction response type and byte limit.

#### Bound automatic Helius Sender tips

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #234](https://github.com/pina-rs/solana_kit/pull/234)

Use `sender::tip::determine_tip_lamports` with a caller-provided Jito floor.
It applies the Sender Max or SWQOS-only minimum and a default ceiling of
10,000,000 lamports. A lower ceiling than the tier minimum fails before
feed access. An unavailable or invalid floor falls back to the minimum.

### Fixes

#### Track Helius SDK 5.0.1 request and simulation rules

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #245](https://github.com/pina-rs/solana_kit/pull/245)

`create_smart_transaction` now simulates the same price-then-limit prefix the
final unsigned transaction uses. Small batches no longer under-count the two
maintained Compute Budget instructions.

`rpc_v2::GetTransfersByAddressConfig` accepts `min_context_slot`. DAS assets
already retain JSON `null` for `royalty.target`, `ownership.delegate` and
`supply.edition_nonce`.

#### Reserve signature slots for smart transaction signers

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #230](https://github.com/pina-rs/solana_kit/pull/230)

`create_smart_transaction` now requires a signature for each supplied signer
referenced by a user instruction. Simulation and the final unsigned transaction
use the same signer accounts. Duplicate addresses share a slot, and unused
signers add no accounts.

#### Track Kit 8.7.0 request options and decode rules

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #242](https://github.com/pina-rs/solana_kit/pull/242)

Callers can now send the kit 8.7.0 request options:

- `getProgramAccounts` accepts `sortResults`.
- `getSignatureStatuses` accepts `commitment` and `minContextSlot`.
- `getBlocks` and `getBlocksWithLimit` accept `minContextSlot`.
- `requestAirdrop` accepts `recentBlockhash`.
- `getLeaderSchedule` accepts `keyByVoteAccount`.
- `getTransaction` and `getBlock` accept `instructionDataEncoding`.
- `simulateTransaction` accepts `innerInstructionsEncoding`.

Raw instruction data may be a base58 string or a tagged `[data, encoding]` tuple.

##### Decode and diagnostics

Decoding a legacy or version-zero message rejects duplicate signer addresses.
Publication validation now rejects those wires at decode instead of a later
signer-set check. Version-one duplicate addresses still report `InvalidV1Limits`.

Agave 4.4 and later report `jsonRpcServerErrorLeaderScheduleIdentityNotFound`
(`-32022`) when a requested leader-schedule identity is absent. Client
diagnostics keep the node's message for that code.

#### Emit current Stake IDL account lists

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #247](https://github.com/pina-rs/solana_kit/pull/247)

Stake instruction builders now follow the current Stake JS IDL. Clock,
StakeHistory, Rent, and `STAKE_CONFIG` accounts are no longer fields on the
public `…Accounts` structs, so callers stop supplying those sysvars when they
build initialize, authorize, delegate, withdraw, deactivate, or merge
instructions. Parsers still decode instruction data from older invocations
that listed those extra accounts.

Helius staking helpers emit the same current lists.

##### Migration

Remove `rent_sysvar`, `clock_sysvar`, `stake_history`, and `unused` from Stake
account constructors. `InitializeAccounts` now takes only `stake`.
`DelegateStakeAccounts` now takes `stake`, `vote`, and `stake_authority`.

## solana_kit_helius [0.1.5](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_helius/v0.1.5) (2026-12-11)

### Changed

- **No package-specific changes were recorded; `solana_kit_helius` was updated to 0.1.5.**

## solana_kit_helius [0.1.4](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_helius/v0.1.4) (2026-12-01)

### Changed

- **No package-specific changes were recorded; `solana_kit_helius` was updated to 0.1.4.**

## solana_kit_helius [0.1.3](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_helius/v0.1.3) (2026-11-09)

### Changed

- **No package-specific changes were recorded; `solana_kit_helius` was updated to 0.1.3.**

## solana_kit_helius [0.1.2](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_helius/v0.1.2) (2026-11-08)

### Changed

- **No package-specific changes were recorded; `solana_kit_helius` was updated to 0.1.2.**

## solana_kit_helius [0.1.1](https://github.com/pina-rs/solana_kit/releases/tag/solana_kit_helius/v0.1.1) (2026-11-05)

### Features

- **Assess stake withdrawal from coherent account snapshots.** Add disjoint partial and full-close limits with history-based stake exposure, lockups and proposed authorities. Read Stake, Clock, Rent and History together through the standard RPC client with exact integer rent and cancellation propagation; do not use an unverified provider REST route.
  _Owner:_ Ifiok Jr. · _Introduced in:_ [fd5c8c1](https://github.com/pina-rs/solana_kit/commit/fd5c8c1637bc08691bc707ba6329dfd93348d2e6)

#### Add complete DAS application records

_Owner:_ Ifiok Jr. · _Introduced in:_ [6907c4d](https://github.com/pina-rs/solana_kit/commit/6907c4dc3bb4d674ec009b26aa313052df90fcc3)

Require the Dart Kit's edition, token-account and page fields through explicit
complete types and fallible conversions. Preserve partial provider wire models,
exact integer amounts, optional metadata and indexed missing/null errors.

#### Add executor-neutral Helius RPC and REST operations, typed wire models,

_Owner:_ Ifiok Jr. · _Introduced in:_ [0406bf9](https://github.com/pina-rs/solana_kit/commit/0406bf965d7daa7d59bf63f7993dee8de38cb1ba)

bounded pagination, subscription bridges and caller-timed checkout observation.
Reuse Kit REST adapters and JSON admission. Keep normal publication disabled.
Align provider DAS option objects, edition pages, search filters and indexed metadata.
Use the Wallet v1 service with typed pages, exact decimals and one historical selector.
Build staking instructions locally and prepare transactions with caller-owned signing.
Discover typed Helius stake accounts with contextual RPC reads and bounded decoding.
Align all six webhook endpoints with primary wire casing, partial updates and provider errors.
Require object representations for declarative response models at every nesting level.

#### Estimate exact compute units from transaction wire

_Owner:_ Ifiok Jr. · _Introduced in:_ [6cdff7c](https://github.com/pina-rs/solana_kit/commit/6cdff7c8821bf44966f8d2af171764e01258f85e)

Add `transactions::get_compute_units` for one bounded simulation of caller-owned
transaction bytes with explicit read constraints. Preserve exact `u64` units and
evaluation context, including a valid zero report. Surface execution failure,
missing or null units, stale context and shared RPC errors through typed,
redacted errors.

#### Add unsigned checkout creation, project plan changes and pending-intent renewals

_Owner:_ Ifiok Jr. · _Introduced in:_ [a4fc982](https://github.com/pina-rs/solana_kit/commit/a4fc982567b181fdd3704b73030410d7bd4bc000)

behind a smaller checkout feature. Signup composes it with date parsing.
Support named plans or explicit prices, optional contact
data and positive quantities. Share checkout preparation with unified signup.
Keep payment input failures in PaymentError and SignupError::Payment, retaining
original service errors. Reject mismatched renewal identities, dot-segment IDs and zero totals;
propagate preview failures without retrying initialization or submitting funds.

#### Resolve exact priority fees and buffered compute units

_Owner:_ Ifiok Jr. · _Introduced in:_ [fb8ffdf](https://github.com/pina-rs/solana_kit/commit/fb8ffdf31ce8b62919eb91104e1d4336c212e0f8)

Add pure `transactions::resolve_priority_fee` with exact decimal flooring,
consistent rate and total caps, checked rounded-up lamports and typed wire-range
errors. Add `transactions::buffer_compute_units` with the source binary ceiling,
positive floor and runtime maximum, rejecting non-finite buffer arithmetic.

#### Add signup payment completion behind the existing signup feature.

Resume a

_Owner:_ Ifiok Jr. · _Introduced in:_ [94c00ac](https://github.com/pina-rs/solana_kit/commit/94c00ac97b23ef2511ad4353d7a12b2a0d1d354e)

caller-submitted payment receipt through checkout observation, bounded first-project
discovery, and existing API-key provisioning. Preserve pending receipts on timeout,
errors and cancellation. Keep approval, signing, submission, JWT binding, time and
transport deadlines with the application.

#### Add optional unified signup with caller-owned JWT binding, time and transport.

_Owner:_ Ifiok Jr. · _Introduced in:_ [31cb66c](https://github.com/pina-rs/solana_kit/commit/31cb66c60aafa802f214e7c9135579f855e915c7)

Reuse existing project keys or create one key, and prepare hosted checkout for new
subscriptions without signing or sending payments. Validate encoded signing keys,
billing windows and payment links. Propagate preview failures and reject zero totals.
Keep HTTP and date parsing dependencies behind the signup feature.

#### Prepare unsigned Helius smart transactions

_Owner:_ Ifiok Jr. · _Introduced in:_ [fdbc492](https://github.com/pina-rs/solana_kit/commit/fdbc492e2d6633d3b77fa0ac62cbee4a11bc90da)

Add `transactions::create_smart_transaction` with caller-owned instructions,
payer identities, simulation lifetime and lookup snapshots. Simulate before
recommended account-key pricing and final blockhash refresh; reuse exact buffer
and fee caps, then compile unsigned v0 price/limit instructions with the real
refreshed expiry. Preserve typed failures and cancellation without signing or
submitting the transaction.

Reconcile the retained producer against current client/signup/TLS interfaces;
preserve its shared behavioral predicates through fallible source bodies and
append one group without changing the accepted prefix. Native-only capture emits
actual executed outcomes for root-owned golden regeneration; normal verification
continues to require exact goldens. All new execution remains pending Root/CI.

#### Choose the validator for local staking preparation

_Owner:_ Ifiok Jr. · _Introduced in:_ [e2e8532](https://github.com/pina-rs/solana_kit/commit/e2e8532e191825dccd72bb7f1866303a8ef366e3)

Add `StakeRequest::validator_vote` for caller-selected validator vote accounts.
Use `None` in existing request literals to retain the Helius validator default.
Instruction and transaction preparation preserve the selection with the same
RPC reads and required owner and new stake-account signatures.
