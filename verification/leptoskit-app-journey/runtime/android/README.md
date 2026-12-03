# Generated Android plugin sources

`prepare-wallet-rpc` selects the composed `solana-journey` runtime as the
generated app's only Rust service, and the runtime declares
`dev.solanakit.wallet.MwaPlatform` as its Android dispatcher alongside
`android-source-dependencies = ["solana_kit_native"]`.

The LeptosKit 0.4.0 generator copies `AndroidWalletPlatform.kt`,
`AssociationUri.kt`, and `ForegroundActivity.kt` directly from the resolved
registry `solana_kit_native` 0.2.2 dependency. Because `leptoskit_cli` rejects
another runtime plugin (`solana_kit_leptoskit`) as an Android source dependency,
this directory holds the thin `MwaPlatform.kt` bridge wrapper for
`solana-journey` directly, eliminating the earlier `android-support` crate.

`prepare-wallet` (the wallet-only runtime) compiles `MwaPlatform.kt` directly
from its `solana_kit_leptoskit` 0.4.0 registry dependency and pulls the shared
platform Kotlin from `solana_kit_native` 0.2.2 through the adapter's
`android-source-dependencies`.
