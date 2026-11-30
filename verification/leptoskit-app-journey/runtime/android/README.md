# Generated Android plugin sources

This directory stays free of Kotlin sources. `prepare-wallet-rpc` selects the
composed `solana-journey` runtime as the generated app's only Rust service, and
the runtime declares `dev.solanakit.wallet.MwaPlatform` as its Android
dispatcher. The generator still requires an `android/` directory beside the
runtime manifest. The released plugin sources are packaged by the
native-support crate in [`../android-support`](../android-support/README.md).

`prepare-wallet` (the wallet-only runtime) continues to compile its Android
plugin directly from its `solana_kit_leptoskit` 0.2.1 registry dependency.
