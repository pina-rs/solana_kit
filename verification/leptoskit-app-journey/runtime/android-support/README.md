# Composed runtime Android support

The composed `solana-journey` runtime installs the released wallet service, so
its generated Android app needs the matching MWA platform plugin compiled
into the same application. The generator accepts Android sources only from the
selected runtime package and its declared native-support dependencies.

This private package supplies those sources under
[`android/`](android/) as byte-for-byte copies of the Kotlin from the
[`solana_kit_leptoskit` 0.2.1 crate](https://crates.io/crates/solana_kit_leptoskit/0.2.1).
The generated-wallet CI workflow compares them with the registry package before
building the fixture.

`prepare-wallet-rpc` selects `solana-journey`; the runtime declares the
`dev.solanakit.wallet.MwaPlatform` dispatcher and the `solana-wallet` view
intent query. `prepare-wallet` (the wallet-only runtime) keeps its original
single-package Android plugin path and does not use this support package.
