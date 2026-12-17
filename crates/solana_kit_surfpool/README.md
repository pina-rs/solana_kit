<!-- {=brandHeader|trim} -->
<p align="center">
  <img src="https://raw.githubusercontent.com/pina-rs/solana_kit/main/assets/brand/solana-kit-mark.png" alt="Solana Kit" width="112" height="112">
</p>
<!-- {/brandHeader} -->

# solana_kit_surfpool

Typed Surfpool cheatcodes for off-chain Solana applications. Use this library to
prepare local account state, control the test clock, query confidential balances,
profile transactions and upload caller-provided program bytes.

The external CLI research target is Surfpool `v1.10.0`, commit
`49dac22bc93f7a52cb855a3d795ab458d73906e5`. Release asset digests are pinned in
[`docs/planning/references.toml`](../../docs/planning/references.toml). The
official Linux x64 archive and extracted binary were verified locally and report
`surfpool 1.10.0`. This target is independent of this SDK crate's version.

All 28 methods from the pinned Dart Surfpool package are represented by public
request types. Requests run through `solana_kit_client::Client` and its existing
transport, correlation IDs, JSON admission, byte limits and depth limits. Supply
the native, browser, WASI or interpreted Wasm transport appropriate to your host.
Futures may retain local `Rc` values. The library starts no executor or retries.

<!-- {=surfpoolFundExample|trim|codeBlock:"rust"} -->

```rust
use solana_kit_client::{Client, Transport};
use solana_kit_core::Address;
use solana_kit_surfpool::{Surfnet, builders::SetAccount};
use solana_kit_surfpool::errors::SurfpoolRpcError;

async fn fund<T: Transport>(rpc: Client<T>, address: Address)
    -> Result<(), SurfpoolRpcError>
{
    let surfnet = Surfnet::new(rpc);
    surfnet.execute(SetAccount::new(address).with_lamports(10_000_000_000)).await?;
    Ok(())
}
```

<!-- {/surfpoolFundExample} -->

`cheatcodes` contains the complete method family. `builders` provides account,
token, reset and stream builders. Numeric requests use `u64`; typed response
integers use `i128` to retain the entire signed and unsigned 64-bit domain on
every host. Open provider objects use exact `serde_json` numbers. Optional
arguments are omitted; explicit `false` and the profiling null placeholder are
retained. Authority clearing sends the provider's literal string `"null"`.

`Response<T>` exposes the decoded value and retains contextual envelope metadata.
Use `into_value()` for the pinned Dart cheatcode convenience behavior. RPC errors
retain the method and the original shared error, including HTTP status, remote
code, original message, raw data and transport source. Error `Debug` and `Display`
include only approved method names, and the implicit error source chain stops at
`SurfpoolRpcError`. Inspect its `cause` field explicitly for original details;
those details can contain sensitive provider values or adapter text.

`SurfnetConfig` preserves upstream defaults and prepares exact CLI arguments
with three explicit, distinct ports plus `--tpu-quic-port 0` by default (or an
explicit non-colliding UDP port via `start_args_with_tpu_quic_port`) so local
Surfpool 1.10.0 instances do not collide on UDP 8004. `DeployOptions` uploads
borrowed bytes in sequence, then registers an optional parsed IDL. Its default
raw chunk is 3 KiB, which fits the client's 8 KiB complete wire budget. Surfpool
1.10.0 caps each HTTP request body at 15 MiB: raw program bytes expand to
exactly twice their length in hex, plus JSON framing.
The Dart default of 15 MiB raw bytes exceeds that server cap after expansion.
Explicit nonzero chunks retain their exact size; callers choosing larger chunks
must fit both the server cap and the client's complete wire budget.

JSON serialization streams hex through the shared client's bounded writer, and
deployment borrows each configured chunk. Wire-budget failures preserve the
original typed `BodyLimit` through the redacted Surfpool error wrapper. All six
native allocation controls pass, including the three observed failures before
the repair. Assertions and thresholds remain unchanged; a later byte-literal
style cleanup emits identical fixture bytes. A failed deployment leaves prior
writes visible and never replays them. The optional `crypto` feature derives
associated token addresses through existing Kit cryptography.

`SurfpoolClient` composes the RPC owner with caller-provided subscriptions and
payer. Host adapters own endpoints, authentication, deadlines and cancellation.
Drop or recover these owners explicitly when their work is finished.

This package contains no CLI launcher, port probe, random keypair generation,
process shutdown, log capture, filesystem artifact discovery or automatic signer
disposal. Those native Dart conveniences still need a separate host layer.
There is no on-chain program implementation: use Pina or the Solana program
libraries for on-chain work. The shared Kit client accepts all HTTP 2xx statuses;
the pinned Dart internal client accepted only 200.

The `tests/support` public API fixtures are also registered in the integrated
conformance suite for native, browser, WASI and interpreted Wasm execution.
Native execution passes 400/400 cases; deliberate fixture corruption passes
399/400 and exits with failure. All preceding 392 report entries remain
byte-identical. Strict Clippy, package tests with cryptography, cancellation
controls and documentation checks pass. Eight actual dependency graphs contain
only the admitted client and cryptography closure across four targets and two
feature selections; both Tokio injection controls are rejected. Current-source
browser, WASI, interpreted Wasm and external server execution remain required.

Source provenance and retained license notices appear in
`THIRD_PARTY_NOTICES.md` and `MIT-DART.txt`. Original Rust code uses the Unlicense.
