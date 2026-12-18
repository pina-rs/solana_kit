<!-- {=brandHeader|trim} -->
<p align="center">
  <img src="https://raw.githubusercontent.com/pina-rs/solana_kit/main/assets/brand/solana-kit-mark.png" alt="Solana Kit" width="112" height="112">
</p>
<!-- {/brandHeader} -->

# solana_kit

An off-chain Rust Solana client SDK for native applications, browser WebAssembly,
WASI, and embedded WebAssembly applications such as LeptosKit.

<!-- {=offchainOnly:"Solana Kit"|trim} -->

Solana Kit is only for off-chain application code. Do not use it in Solana
on-chain programs; use Pina or official Solana program libraries instead.
`no_std + alloc` enables portable clients and does not imply on-chain support.

<!-- {/offchainOnly} -->

## Upstream compatibility

<!-- {=upstreamSummary|trim} -->

- Upstream `@solana/kit` version in the pinned reference: `8.6.0`
- Pinned Dart reference: [`openbudgetfun/solana_kit`](https://github.com/openbudgetfun/solana_kit) at [`0138bb956d2d`](https://github.com/openbudgetfun/solana_kit/tree/0138bb956d2d81ccc0c56edc602401c0df2f2b46)
- This Rust SDK ports that reference; it does not compare itself to `@solana/kit` directly and makes no direct compatibility claim.

<!-- {/upstreamSummary} -->

See [Upstream compatibility](docs/book/reference/upstream-compatibility.md) for
the full reference tables and how to reproduce the check.

### `solana_kit` ↔ `@solana/kit` parity

Each row pairs a `solana_kit` workspace version with the upstream `@solana/kit`
version it is based on. The workspace version is the compatibility marker:
component crates release independently, and the `solana_kit` umbrella crate
remains a dependency-free `0.0.0` name reservation.

<!-- {=upstreamParity|trim} -->

| `solana_kit` workspace | `@solana/kit` | Pinned Dart commit | Released   |
| ---------------------- | ------------- | ------------------ | ---------- |
| `0.2.4`                | `8.6.0`       | `0138bb956d2d`     | 2026-12-18 |
| `0.2.3`                | `8.6.0`       | `0138bb956d2d`     | 2026-12-11 |
| `0.2.2`                | `8.6.0`       | `0138bb956d2d`     | 2026-12-01 |
| `0.2.1`                | `8.5.0`       | `0138bb956d2d`     | 2026-11-09 |
| `0.2.0`                | `8.5.0`       | `0138bb956d2d`     | 2026-11-08 |
| `0.1.1`                | `8.5.0`       | `0138bb956d2d`     | 2026-11-05 |

<!-- {/upstreamParity} -->

### Upstream references

The upstream repositories the workspace is built and verified against, pinned in
[`docs/planning/references.toml`](docs/planning/references.toml). The tables are
rendered by [`mdt`](https://github.com/ifiokjr/mdt) from
[`.templates/upstream.t.md`](.templates/upstream.t.md); do not edit them by
hand. Run `mdt update` after editing the pins, and `mdt check` before pushing.

<!-- {=upstreamPins|trim} -->

| Upstream repository                                                           | Pin                        | Used by                                                                   |
| ----------------------------------------------------------------------------- | -------------------------- | ------------------------------------------------------------------------- |
| [`anza-xyz/kit`](https://github.com/anza-xyz/kit)                             | `v8.6.0`                   | all crates (upstream marker)                                              |
| [`openbudgetfun/solana_kit`](https://github.com/openbudgetfun/solana_kit)     | `0138bb956d2d`             | all crates (comparison baseline)                                          |
| [`pina-rs/wasm_solana`](https://github.com/pina-rs/wasm_solana)               | `6f43f957a069`             | `solana_kit_browser`, `solana_kit_native` (transport research)            |
| [`leptoskit/leptoskit`](https://github.com/leptoskit/leptoskit)               | `45e37b927d56`             | `solana_kit_leptoskit` (released adapter and runtime verification)        |
| [`solana-foundation/surfpool`](https://github.com/solana-foundation/surfpool) | `v1.10.0` (`49dac22bc93f`) | `solana_kit_surfpool`, `solana_kit_native` (external CLI research target) |

<!-- {/upstreamPins} -->

## Publisher CLI

`solana_kit_dapp_publisher_cli` installs the native `solana-kit-publisher`
command:

<!-- {=publisherInstall|trim|codeBlock:"sh"} -->

```sh
cargo install --git https://github.com/pina-rs/solana_kit solana_kit_dapp_publisher_cli
```

<!-- {/publisherInstall} -->

Prebuilt macOS, Linux and Windows archives are uploaded to a draft GitHub release
by the [`publisher CLI`](.github/workflows/publisher-cli.yml) workflow on a
`publisher-cli-v*` tag. See the
[CLI README](crates/solana_kit_dapp_publisher_cli/README.md) for usage.

The first public SDK release is the 0.2.0 crate set (`solana_kit_wallet` 0.3.0).
The first implemented slice is `solana_kit_core` 0.2.0: portable addresses,
hashes, signatures, ordered instructions, account roles, bounded binary codecs,
immutable legacy/v0/v1 transactions, account snapshots, sysvar layouts, program
errors, optional exact fixed points, and deterministic cryptography. The generated
`solana_kit_system` slice adds bounded data codecs, typed account builders and strict
parsers for all fourteen pinned System instructions, nonce account snapshots,
and numeric custom errors. `solana_kit_compute_budget` adds all five concrete
instruction codecs, builders, parsers and instruction-list helpers.
The handwritten `solana_kit_memo` and `solana_kit_associated_token_account`
clients add bounded Memo text/signers and canonical ATA instructions with optional
PDA derivation. Their [runtime receipt](docs/verification/memo-ata-runtime.md)
retains the explicit package-parity limits.
The Attestation Service, Squads V4 and recurring Subscriptions clients provide
portable program types, bounded account/event codecs, strict instruction builders
and optional PDA/default resolution. Their
[verification contract](docs/verification/remaining-program-clients.md) links the
shared original behavior owners, source scope and remaining acceptance work.
`solana_kit_client` adds typed balance, latest-blockhash and full-base64
account reads, all nineteen node metadata operations and all eight economics
operations, nine account and token operations and richer accountInfo,
and all fifteen history, submission, full-result and simulation operations,
through one executor-neutral protocol owner. All 54 catalog methods have typed
implementations. The shared 108-case wallet, transaction/message signer, durable
nonce, Token and confirmation suite has [runtime execution evidence](docs/verification/runtimes.md).
The [Token runtime receipt](docs/verification/token-runtime.md) records its literal
constructor, account, role and error checks on all five hosts.
Nine typed RPC subscription families use a bounded caller-owned connection.
The [confirmation receipt](docs/verification/transaction-confirmation.md) records
portable policy, cancellation, awaited cleanup and exact submission guards.
Observation adapters and their cleanup deadlines remain caller-owned.
Their [portable protocol receipt](docs/verification/subscription-runtime.md)
establishes memory-frame execution, without a WebSocket transport claim.
The published `solana_kit` 0.0.0 umbrella remains a dependency-free name
reservation with no SDK APIs. This bounded codec slice leaves Phase 2
incomplete; see its [capability receipt](docs/verification/core-codecs.md).
The [transaction ledger](docs/parity/message-transactions.md) records 46 partial
and 700 pending capabilities; Phase 3 remains incomplete.
The [offchain message receipt](docs/parity/offchain-messages.md) records bounded
V0/V1 application messages and signing envelopes. Its 83 IDs remain partial.
The [account/sysvar receipt](docs/verification/accounts-sysvars.md) maps 151
declarations and retains all 78 unresolved declarations explicitly.
The [fixed-point receipt](docs/parity/fixed-points.md) maps 121 bounded equivalents
and retains five remaining declarations out of 126 canonical IDs.
The [System client receipt](docs/verification/system-client.md) records 173
implemented mappings and 68 partial or pending declarations. Validator execution
and durable nonce transaction journeys remain unfinished.

Sixteen portable RPC protocol groups execute with memory transports on every core
host. The native adapter provides bounded HTTP/1 and TLS with caller-owned
Tokio execution, deadlines, cancellation and authentication. Its
[native networking receipt](docs/verification/native-http.md) records actual local
server journeys. The explicit `solana_kit_browser` adapter provides bounded Window
Fetch HTTP with local futures, deadlines, cancellation, and caller authentication.
Its caller-owned Window WebSocket adds bounded text queues, explicit close and
cancellation, and typed subscription frames. The
[WebSocket receipt](docs/verification/browser-websocket.md) records actual Chrome
execution with both supported compilers and independent public lifecycle controls.
Trusted-positive WSS remains unverified.
Its [integration receipt](docs/verification/browser-http-integration.md) records
actual Chrome journeys. The optional `solana_kit_leptoskit` adapter, now
maintained in the [LeptosKit workspace](https://github.com/leptoskit/leptoskit), provides
headless interpreted HTTP through fixed host-owned services, real guest wake and
cancellation, and awaited native teardown. Its
[actual-host receipt](docs/verification/leptoskit-http.md) records both stable and
MSRV guest execution. The [public WASI HTTP adapter](crates/solana_kit_wasi/README.md)
has separate capability and network evidence. WASI sockets, browser workers,
remaining subscription conveniences and installed application journeys remain
separate work; see the
[RPC receipt](docs/parity/rpc-foundation.md) and
[node operation receipt](docs/verification/rpc-node.md) and
[economics runtime receipt](docs/verification/rpc-economics.md) and
[complete catalog runtime receipt](docs/verification/rpc-history.md).

- [Delivery plan](docs/planning/plan.md)
- [Architecture and API proposal](docs/architecture/design.md)
- [Reference findings and reuse decisions](docs/planning/reference-findings.md)
- [Package parity ledger](docs/planning/parity.tsv)
- [Pinned reference sources](docs/planning/references.toml)
- [Tasks](docs/planning/tasks.md) and [decision trail](docs/planning/decisions.tsv)
- [Reproducible planning checks](docs/planning/verification.md)
- [Core API and feature guide](crates/solana_kit_core/README.md)

Crates will use underscore names, including `solana_kit` for the umbrella crate
and `solana_kit_*` for its components. The target is the entire Dart Solana Kit
ecosystem, delivered in independently verified phases. Package boundaries and
APIs will follow Rust's ownership model and dependency needs.

Released under [Unlicense](LICENSE). Reused third-party material retains its
required license and notices.

Monostyle enforces readability and complexity scores of at least 90. Run
`monostyle check . --fail-under 90` before sharing changes. Normal scoring rules
apply to authored and generated code.

Shared documentation lives in `.templates/*.t.md` and is synchronized by
[mdt](https://github.com/ifiokjr/mdt). Run `mdt update` after editing a provider
or its data, and `mdt check` before pushing; CI runs the same check.
