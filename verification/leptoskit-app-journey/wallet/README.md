# Generated wallet application source

This compatibility fixture adapts a real LeptosKit 0.4.0 generator workspace
using registry-published Solana Kit dependencies. The Rust preparer
changes the generated app's source and ordinary Cargo dependencies; it retains the generated
macOS, Android and iOS hosts, ABI entry points, service scheduler and registrants.
It does not supply a handwritten host mislabeled as generated.

The app owns one local executor and one bridge event receiver. Its real buttons
create or load a wallet, review a signature, approve or reject the matching review,
save privately, create a separate private copy, cancel and disconnect. Local keys
use host entropy. There is no fixed test seed. A signature is independently
verified against the exact displayed message before success is shown. Android
also calls the real availability/Intent path, binary association, authorization
and message signing. Other platforms offer the local wallet and no MWA capability.

Both persistence actions are explicit and never overwrite an existing file.
The private copy stays in the app sandbox; it is not an off-device recovery backup.
Uninstalling an app can remove both files. No secret bytes appear in UI or receipts.
Native errors stay in the service's bounded original-cause journal; guest errors
stay in the app's redacted observer slot. Unrelated bridge events are retained in
a bounded application queue, not consumed by a second Events receiver.

The selected runtime is `solana-wallet`. It installs Rust
`wallet_service::from_app_dirs`, Android `dev.solanakit.wallet.MwaPlatform`, and
copies the standalone Android wallet Kotlin from `solana_kit_native` 0.2.2 via
`android-source-dependencies`. Their actual bridge names are distinct:
`solana-wallet-session` and `solana-wallet-platform`. The released adapter 0.4.0
and generated app select the LeptosKit 0.4.0 release, which supports hybrid
registration, Android source dependencies, and Android action/scheme visibility
queries. Exact registry dependencies give every framework package the same Rust
crate identity. Cargo patch and replace tables are rejected.

`prepare-wallet-rpc` instead selects the private [composed runtime](../runtime/README.md)
for local-wallet HTTP, WebSocket and timer journeys. It retains the generated
hosts and existing approval controls. Its local-wallet panel adds balance reads
and an explicit review for a one-million-lamport transfer to a public test
recipient on the host's local validator. The controller freezes the message,
verifies the host-produced signature, submits once, reconciles typed status and
lifetime observations, then checks the recipient balance independently. Rejection
does not submit. Cancellation after submission preserves its uncertain outcome
and signature. Ordinary RPC failures retain the selected key; cancellation
disposes it. A host without RPC shows that capability as unavailable.

**Watch account updates** uses the granted `solana.socket` service and the public
SDK's typed account and processed-slot subscriptions. A dedicated public probe account
keeps subscription credits separate from wallet and transfer effects. The app
can hold one genuine decoded update across acknowledged cancellation, then pass
it through the same delivery reducer to verify that its invalidated generation
cannot change the visible balance. Slot updates continue through the same event
router after account cancellation. An explicit observation reads the confirmed
probe balance through SDK HTTP, then publishes the first actual socket slot beyond
that context. Background traffic drains without rebuilding the native panel.
All exits attempt both unsubscribe operations
and actual socket close before returning to the wallet panel.

The application owns one bounded RPC action queue per selected wallet. Old
callbacks cannot reach a replacement wallet. The complete panel scrolls so its
actions and long transaction receipts remain reachable on smaller surfaces.
The guest sources are ordinary Rust files under `guest/`; the quality gate scores
them directly before they are copied into the generated workspace.

The original runtime remains the fixture
for Android external wallet availability and Intent dispatch.

Use the CLI built from that verified framework source:

```sh
leptoskit new "$PROJECT" --name solana_wallet_app --platform native --native-target macos
cargo run --locked --manifest-path "$SDK/Cargo.toml" --package solana_kit_xtask \
  -- prepare-wallet "$PROJECT"
cd "$PROJECT"
leptoskit build --platform macos
leptoskit build --platform android
leptoskit build --platform ios
```

Custom generator names, including hyphenated names, are supported. The preparer reads
`leptoskit.toml` and the generated root and member manifests to find the actual
`_app`, `_backend` and `_shared` crates rather than assuming the example name.
It never rewrites the generated native bundle identities, so the public CLI
remains the only owner of those platform files.

The preparer checks the framework and adapter dependency pins and the actual
generated member layout before writing any files. It retains target-specific host dependency
sections and fails on unknown template shapes or existing source overrides.
Repeated preparation preserves every generated file byte for byte. Source
preparation does not establish guest compilation or an installed application run.

These source flows do not establish installed application acceptance. Full D1–D9,
A1–A9 and I1–I9 still require actual RPC funding, transactions, confirmation,
subscription, cancellation and replacement/unload evidence
through the existing client transport owners. This source is exclusively an off-chain client;
on-chain applications use Pina or official Solana program libraries.
