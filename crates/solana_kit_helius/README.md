# Helius application client

Typed Helius requests and responses use the executor independent Kit RPC client.
REST operations use a separate caller-owned service adapter. The application owns
approved origins, credentials, deadlines, receive limits and cancellation. No
operation starts a runtime or automatically retries a submission.

Helius v5 Sender is mainnet-only. Map `Service::Sender` to
`https://mainnet.helius-rpc.com` and have the adapter add the project's
`api-key` query parameter. Alternatively, map the request to a trusted HTTPS
proxy that supplies the key server-side. Keep the proxy's path and existing
query parameters in the adapter. Reject devnet and missing authentication
before sending. The portable request never carries a project key.

Use `Route::Fast { swqos_only: false }` for Sender Max or set `swqos_only`
to `true` for SWQOS-only. `Route::FastWithMevProtection` adds
`mev-protect=true` for either tier. Both routes append `/fast` once.
`Route::Root` still posts to the configured root without adding a path or
query. It does not select the gateway's fast route.

`Config::sender_origin()` now returns `None` on devnet. All serialized
`SenderRegion` keys remain valid and resolve to the same mainnet gateway.
Remove calls to `ping_url()` because the gateway has no ping route.

Sender `Submission::wire` takes `SignedWire::new(&bytes)?` from the client crate.
Both bare-string and JSON-RPC successes must parse canonically and equal the
retained primary signature. Envelopes require `jsonrpc: "2.0"` and the exact
request ID. The response is a typed `Acknowledgement(Signature)`. Matching identity
does not prove broadcast, confirmation or finality.

This crate is exclusively for off-chain application code. For Solana on-chain
programs, use Pina or the official Solana program libraries.

The crate covers DAS, ZK compression, enhanced RPC and transactions, wallet
queries, webhooks, authentication, staking preparation and transaction submission.
Optional `crypto` enables caller-key authentication signing. Runtime libraries,
ambient credentials and automatic submission retries are excluded.

`transactions::get_compute_units` simulates caller-owned transaction wire once
through the bounded RPC client, using Base64, blockhash replacement and disabled
signature verification. Supply explicit `ReadConfig` constraints. The result
retains exact `u64` units and the node's evaluation context; zero is valid.
Execution failures, unavailable units and stale contexts have distinct typed
errors with redacted formatting. The all-feature native contracts and concrete
Tokio Send case pass locally, alongside strict Clippy and API documentation.
The compute-estimation phase passed all 49 CI checks, including browser Wasm,
both WASI previews, the production interpreter and installed app journeys.

`transactions::resolve_priority_fee` floors exact decimal rates and applies rate
and total-lamport caps to the same resolved rate. Its checked integer total rounds
up, and both outputs must fit `u64`. Zero units and negative-to-zero fee clamping
retain the source behavior. `transactions::buffer_compute_units` returns a positive
compute limit with the source floor and maximum. Its binary ceiling intentionally
maps 100000 units to 110001 at the default ten percent buffer; a rate of 2000
then costs 221 lamports. Non-finite buffer arithmetic rejects before narrowing.
These pure helpers add no RPC or transaction composition. Their native contract
fixtures, strict Clippy and API documentation pass. Current-source browser, WASI
and production interpreter execution remain required in CI.

`transactions::create_smart_transaction` prepares an **unsigned v0 transaction**.
Supply owned instructions, payer identities, a real simulation blockhash/expiry
and explicit lookup snapshots. It preserves a single caller `RequestHeapFrame`,
rejects duplicate heap-frame requests before I/O, strips other caller Compute
Budget instructions and preflights the draft/final layout, then observes
simulation, recommended account-key pricing and a fresh blockhash in that order.
Final price, limit and any requested heap frame precede ordered user
instructions; all signature slots remain empty. No signer, submitter, lookup
discovery, retry or nonce workflow is added. Typed errors retain their stage and
redact ordinary formatting.

Use `transactions::create_smart_transaction_concurrent` to overlap those three
reads after the same preflight. The blockhash can arrive before simulation
finishes, and even a failed simulation can cost all three calls. Dropping the
future cancels outstanding exchanges. The sequential API stops at each failure.

DAS wire records follow the provider's partial-response contract. Applications
that require complete records can convert `NftEdition`, `TokenAccount` and
`TokenAccountList` through `TryFrom` into `CompleteNftEdition`,
`CompleteTokenAccount` and `CompleteTokenAccountList`. The complete types require
the Dart Kit's mint/edition, account identity/amount and page counts/account list.
`IncompleteDasRecord` distinguishes missing fields from explicit nulls and reports
the position of an incomplete account in a page. Optional metadata retains its
missing/null distinction, and raw amounts remain exact `u64` values.

```rust
use solana_kit_helius::das::{CompleteTokenAccountList, TokenAccountList};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let wire: TokenAccountList =
    serde_json::from_str(r#"{"total":0,"limit":0,"token_accounts":[]}"#)?;
let page = CompleteTokenAccountList::try_from(wire)?;
assert!(page.token_accounts.is_empty());
# Ok(())
# }
```

Complete types also deserialize directly, rejecting omitted or null required
fields and incomplete nested accounts. Completeness checks field presence and
types; it does not authenticate provider data or validate on-chain account state.

### Helius v4 batch and account responses

`das::GetAssetBatchRequest` returns `Vec<Option<HeliusAsset>>`. A missing asset
occupies its original position as `None`. Match each `wallet::BatchIdentityResult`
from `GetBatchIdentityRequest` on `Resolved` or `Unresolved`. Resolved entries
contain an `identity` and optional `input_domain`. An unresolved entry retains
the queried domain. Both batches check the result count and input order.

`GetTokenAccountsByOwnerV2Config::with_context` selects the response envelope.
Use `None` to omit the flag. The default `value` array and older `accounts` list
both produce `AccountPage::Plain`. Use `Some(true)` for `AccountPage::WithContext`.
Each page requires a `paginationKey`, with null marking the final page.

### Signup and checkout

Enable `signup` for `auth::auth_signup`. It checks the first developer project
or prepares hosted checkout for a new subscription.
Pre-authenticated callers need no cryptography. Combine `signup` with `crypto`
for encoded-key authentication, supplying Unix milliseconds explicitly. A caller
factory binds the actual returned JWT to its approved Developer service adapter.
Project keys remain separate from bearer tokens. Payment approval and submission
remain with the application.

After submission, borrow a `SignupAndPayResult::Pending` receipt with
`auth::resume_signup_and_pay`. Supply separate checkout and project-discovery
policies, monotonic time and sleep futures. Completion observes the existing
intent and discovers its first project. Checkout timeout preserves the pending
receipt. Borrowing retains it on errors and drop.
See the [completion contract](../../docs/parity/helius-signup-completion.md) for
ownership and verification scope.

Both paths return the project ID even without a key. Read `api_key` and
`endpoints` from `ProvisionedProject::credentials` when it is `Some`. An omitted
or empty key list, or an empty first key ID, yields `None`. Neither path creates
a key. Call `auth::DeveloperCreateApiKey` explicitly to add one.

The `signup` feature composes `checkout` with date parsing; ordinary protocol
clients keep their original dependency graph. Billing windows
require timestamps with explicit RFC3339 offsets. Preview errors propagate, zero
totals are rejected, and no payment-host environment variable is read.

Enable `checkout` for `auth::create_payment`, `auth::upgrade_plan` and
`auth::pay_renewal`. Select a named plan or one exact price through `PaymentPrice`.
An upgrade uses the existing project ID as `CreatePaymentRequest::ref_id`.
A renewal reads one matching pending intent and returns its existing terms.
All three prepare unsigned links; none signs, sends or automatically retries a payment.
Preview failures propagate through `PaymentError`. Signup retains these failures
through `SignupError::Payment` or its original typed service cause.
Checkout adds HTTP URI and percent encoding dependencies without a date parser.

REST adapters implement the shared `solana_kit_client::rest::Transport<Service>`
contract, reexported as `ServiceTransport<Service>`.

The beta RPC V2 historical reads require mainnet and a Business plan or higher.
Helius serves history from slot 444959999 onward. Use `HistoricalAccountQuery`
to select the latest indexed state, the end of a slot or the state just after
a transaction. The response's `context.slot` is the latest indexed slot.
`GetHistoricalAccountInfoRequest` returns `value: None` for an absent account.
`GetHistoricalTokenAccountsByOwnerRequest` reads one page, optionally filtered
by mint or token program. Pin the query slot and pass back `pagination_key`
until it is `None`. A scan of up to 25,000 accounts can yield an empty page
with a cursor. Parsed reads may return Base64 data for individual accounts.

Wallet v1 beta operations use the independently approved `Service::Wallet`
origin. Legacy Enhanced Transactions operations continue to use `Service::Api`.
Wallet display amounts preserve exact JSON decimals; historical queries require
one `BalanceAtPoint` selector. No returned balance is a cryptographic proof.

Webhook management uses `Service::Webhooks`, independently approved for the
provider's `api-mainnet.helius-rpc.com` origin. Wire keys retain `webhookID` and
`webhookURL`. `Webhook` responses omit `authHeader`, so store that secret when
setting it on create or update requests. Updates keep the route identity outside
their partial JSON body. Provider errors remain inspectable as bounded, redacted
`Error::Provider` values. Delete success returns `true` after a successful HTTP
acknowledgment; malformed nonempty JSON remains an error under the shared
admission policy.

Staking preparation reuses Kit System and Stake builders. The application supplies
the new stake account and its signer, owns RPC and execution, and decides whether
to submit the prepared transaction. Set `StakeRequest::validator_vote` to choose a
validator vote account; `None` delegates to `HELIUS_VALIDATOR`. Stake-account
discovery checks the withdrawal authority and preserves the evaluation context
and account metadata.

`staking::get_withdrawable_amount` reads the stake account, Clock, Rent and Stake
History in one standard `getMultipleAccounts` evaluation. It returns distinct
partial-withdrawal and full-close limits after checking the proposed authority,
lockup and history-based activation. The current program uses live rent and
exact integer thresholds of 1 or 2; other rent configurations are rejected.
Supply the deployed program's rate-change epoch explicitly (`Some(0)` for the
pinned current integer rules). Older deployments may use different rent rules.

The bundled read requires a matching clock/context slot and complete recent
history. These checks detect inconsistency rather than authenticating a node.
The full 512-entry history alone occupies 16,392 bytes before base64 encoding.
Configure the transport and shared client's receive budgets for the bundled
response, such as 64 KiB for an ordinary 200-byte stake allocation. The query's
per-account decode limits do not raise those separate receive budgets.
Signer identities remain proposals; destination checks, actual signatures,
submission-time state and execution still belong to the application. No
unverified provider withdrawal REST route or hidden extra bank read is used.

```rust
use solana_kit_helius::{
    service::{Error, Service, ServiceClient, ServiceTransport},
    webhooks::GetAllWebhooks,
};

async fn load<T: ServiceTransport<Service>>(services: &ServiceClient<T>) -> Result<(), Error> {
    let webhooks = services.call(GetAllWebhooks {}).await?;
    // The application decides how to display or store the response.
    let _ = webhooks;
    Ok(())
}
```

## History and preconfirmation filters

`GetTransactionsForAddressRequest::with_token_transfer` combines a transfer
predicate with the existing history settings and filters. Amount bounds use
raw integer units. Deserialize requests containing `filters.tokenTransfer`
as `TokenTransferHistory`. The original `TransactionFilters` rejects unknown
keys to prevent silently broadening a query.

```rust
use solana_kit_helius::rpc_v2::{
    GetTransactionsForAddressRequest, TokenTransferFilter, TransferComparisonFilter,
    TransferDirection,
};

let request = GetTransactionsForAddressRequest {
    address: "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM".into(),
    config: None,
};
let incoming = request.with_token_transfer(TokenTransferFilter {
    direction: Some(TransferDirection::In),
    amount: Some(TransferComparisonFilter { gte: Some(1_000_000), ..Default::default() }),
    ..Default::default()
});
```

`preconf::Subscribe { max_frame_bytes }` keeps its transaction-only decoder.
For server filtering or bank lifecycle events, use one dedicated socket per
stream. Binary frames carry no subscription ID. Kit sends `[filter]` when
provided and keeps its existing `[]` for unfiltered requests. Slot delivery
is local and adds no wire parameter.

```rust
use solana_kit_client::subscriptions::Budget;
use solana_kit_helius::preconf::{Filter, Options, Source, Subscribe};

# fn main() -> Result<(), Box<dyn std::error::Error>> {
let filter = Filter {
    include_source: Some(vec![Source::Helius]),
    failed: Some(false),
    ..Default::default()
};
let options = Options { filter: Some(filter), slots: true };
let mut stream = Subscribe { max_frame_bytes: 4096 }
    .dedicated(options, 1, Budget::default(), 100)?;
let subscribe_frame = stream.connection().outbound().expect("subscribe request");
# Ok(())
# }
```

Drive the connection with the socket's text and binary frames and monotonic
ticks. Drain `stream.next_event()` for `Event::Transaction` and, when enabled,
`Event::Slot`. Malformed or oversized frames fail the connection. A frozen bank
can still be followed by transactions for that slot. These events provide
early signals without a finality guarantee.

This draft remains unpublished. Source coverage and the runtime evidence
are recorded in `docs/parity/helius.md` in the repository. The pinned Dart API
defines the porting scope; live provider compatibility needs separate evidence.
