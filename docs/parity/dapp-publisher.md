# Publisher attestation and prepared-transaction policy

The immutable reference is Dart Solana Kit revision
`0138bb956d2d81ccc0c56edc602401c0df2f2b46`. Canonical IDs in `capabilities.tsv`
remain unchanged and pending. The package disposition ledger refines ownership
of the publisher package from generic workspace tooling to the unpublished
`solana_kit_dapp_publisher` library and its future optional native CLI.

This source slice implements `attestation.dart:28`, `publication_signer.dart:61`,
`:159`, `:239`, `:354` and `:383` through exact JSON messages, detached signature
verification and typed publication policy. `signPreparedTransaction` at `:136`
becomes caller-owned signing between a private validation seal and verified
attachment. It invokes no signer, network, upload or submission. Core and client
gain no publisher or host dependency. There is no registry reservation or
publication enablement.

Rust deliberately requires a real 32-byte `Hash`, an unsigned 64-bit slot and
exactly 32 ASCII request-id digits. It does not preserve the Dart override's
arbitrary strings, fractional slots or acceptance of a longer unrelated signed
message. Attestation signatures must authenticate the returned exact JSON.

The prepared transaction policy follows the later
[upstream intent validation change](https://github.com/openbudgetfun/solana_kit/commit/4459480176305b1d1f7cd4366f6e4f4d7f146add).
Only legacy and v0 messages without lookups qualify. Release validation binds
the preparation name and URI, the complete Create V1 and Mint V1 payloads,
the pre-signed mint and the publisher's associated token account. Verification
binds Verify(Collection V1) and its authority and collection PDAs. Both paths
check all account positions, effective privileges and signatures, reject
duplicate static keys and limit the optional compute budget prefix to a
100,000 lamport priority fee. The seal cannot establish on-chain account state,
validator acceptance, freshness or economic effects.

Tests use independent ordered JSON, Borsh payloads and all three envelope
layouts without the Kit message compiler or Metadata encoder. They cover v1
rejection, malformed and trailing payloads, stale signatures, occupied slots,
account substitutions and fee boundaries. Deterministic test keys sign
mutations after editing. No separately executed Dart signature oracle has
been produced for these messages.

Root verification unit 840 executed the frozen `cff45f7` producer: all 22 native
test bodies, one Rustdoc example, strict Clippy and documentation checks passed.
That historical result does not qualify the subsequent shared-source refactor.

## Shared conformance

The native test entry points include private assertion source modules, retaining
the same 27 bodies and assertions. `verification/conformance/src/publisher.rs`
includes those exact modules with an unconditional `crypto` dependency and calls
every body in five groups appended after the verified parent's 427-case prefix:

| Group                                                    | Complete bodies | Contracts                                                                          |
| -------------------------------------------------------- | --------------: | ---------------------------------------------------------------------------------- |
| `publisher-attestation-exact-json-and-verified-base64`   |               4 | Ordered JSON, request IDs, signature prefix and signature rejection                |
| `publisher-prepared-three-envelope-bytes-and-signatures` |               3 | Legacy/v0 bytes, existing signatures, completeness, unsigned slots                 |
| `publisher-prepared-policy-invariants-and-rejections`    |              12 | Common expectations, exact templates, privileges, v1 and lookup rejection          |
| `publisher-occupied-signature-preservation`              |               3 | Conflicting occupied bytes, identical complete wire and duplicate signer rejection |
| `publisher-shared-caller-budgets`                        |               5 | Wire, metadata, attestation and priority fee limits, static key reordering         |

Only native test shims select optional crypto; the shared cryptographic bodies
cannot silently disappear through conformance feature mismatches. These bodies
return `Result<(), &'static str>` for their original behavioral conditions.
Fixture construction, SDK failures and mismatched conditions propagate to the
corresponding `CaseResult`; a failed group does not suppress later independent
groups. Native test entry points use Rust's Result-returning test contract.
No unwind catcher, runtime, network or program implementation is duplicated.

Historical verification unit 891 executed the shared-source refactor as
`solana-kit-core-v51` with 432 groups: all 22 native bodies, one Rustdoc example,
strict Clippy and documentation checks passed. The complete suite passed all
432 groups; deliberate corruption passed 431 groups and exited one. Checked-in
golden reports at that checkpoint were copied from those executions. Those
identifiers describe that historical execution, not the current integrated suite
or this subsequent failure-reporting repair.

Two authored conformance unit controls deliberately change the independent
expected attestation literal and require the real shared assertion to return its
specific failure. They then execute later real envelope/policy/occupied/budget
groups and inspect their retained results. The existing workspace CI test command
includes these controls. Root verification unit 1074 historically executed the
integrated `7c3ca424` producer: all 22 policy bodies and the conformance controls
passed natively. Its v53/443 native suite passed every group; deliberate SHA-256
corruption passed 442 groups and exited one. The checked-in reports at that
checkpoint came from that execution; they are not the current reports. Browser,
both WASI targets, production wasmi and three-OS CI remained unqualified for that
producer.

Unit 887 resolved the root and independent wasmi caller graphs through Cargo.
The genuine inventory tool regenerated and checked the canonical ledgers from
the clean pinned Dart checkout. Unit 886 verified exactly 573 owner-only changes;
all declaration IDs, pending states and other fields remain unchanged.

Portable-host execution for the shared publisher policy, portal, workflow and
publication-projection groups is now recorded by the [v58/461 publication runtime receipt](../verification/publication-runtime.md): native, Chrome, both Wasmtime
previews and the pinned LeptosKit host pass 461/461, with the 460/461 deliberate
hash control. The new cross-language Dart signature oracle remains unexecuted.
Source formatting and per-file Monostyle checks establish no behavioral result.

The portal layer and its native verification are documented in [Publisher portal protocol](dapp-publisher-portal.md).
It adds raw wire contracts and explicit retry/upload boundaries without claiming
workflow orchestration. The separate optional [ingestion and hydration layer](dapp-publisher-workflow.md)
now reconciles resumable checkpoints and metadata/media. Transaction/store
completion, a portable funding preflight and the `solana_kit_dapp_publisher_cli`
native binary are implemented. The binary resolves flags/environment, loads a
Solana CLI keypair, performs the funding preflight, uploads a local APK or uses a
remote URL, signs the prepared mint/verification transactions, creates the
attestation and submits store review. A `publisher-cli-v*` workflow uploads
downloadable archives; `cargo install --git` installs from the repository while
the SDK dependency chain remains unpublished.

The same `portal` feature now exposes deterministic normalized projections in
`publication`, including typed bundle/file/media/session/source records, the
wire checkpoint/stage/status translators, and safe progress helpers. That work is
documented in the workflow record, including its deliberate unknown-value,
timestamp, media and diagnostic-redaction deviations. Existing canonical
declaration IDs remain pending; no new canonical verdict is asserted here.
