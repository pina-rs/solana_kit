# Connect an Android wallet

Use the Kotlin platform class for Android wallet discovery and Intent launch.
Enable the `mwa` feature on [`solana_kit_native`](../README.md) to run the
Mobile Wallet Adapter association and session in Rust.

## Add the Kotlin sources

Copy the three `.kt` files in this directory into
`app/src/main/java/dev/solanakit/wallet/` in a Kotlin-enabled Android app.
Get the files from the same SDK Git revision as your Rust dependency, or from
the `android/` directory in the published `solana_kit_native` crate archive.
With a registry dependency, run `cargo vendor --locked vendor` and find them
under `vendor/solana_kit_native/android/`. Cargo does not compile Kotlin.
You can also add the directory as an Android module source root.

Add the following entries directly under `<manifest>` in your app's
`AndroidManifest.xml`. The query makes wallet handlers visible to
`available()` on Android 11 and later. The network permission allows the
Rust process to open the wallet's loopback WebSocket.

```xml
<uses-permission android:name="android.permission.INTERNET" />
<queries>
    <intent>
        <action android:name="android.intent.action.VIEW" />
        <data android:scheme="solana-wallet" />
    </intent>
</queries>
```

## Launch from an Activity

Create one `AndroidWalletPlatform(this)` for the Activity that owns handover.
Call `available()` and `launch(uri)` on the main thread after the user opts in.
`available()` checks for a usable Activity and a visible handler for the
standard `solana-wallet` scheme. For a wallet-specific HTTPS URI, launch that
URI and handle a missing handler from the launch itself. Call `close()` when
the Activity is destroyed and create a new instance with the new Activity
after recreation. The platform holds a weak reference to the Activity.

```kotlin
import dev.solanakit.wallet.AndroidWalletPlatform
import dev.solanakit.wallet.WalletPlatformException

// In the Activity, keep this instance until onDestroy.
val platform = AndroidWalletPlatform(this)

// Once your native code has prepared the local association:
try {
    platform.launch(associationUri)
} catch (error: WalletPlatformException) {
    // Cancel the pending Rust association. Handle error.reason in your UI.
    // error.cause holds the original Android exception when present.
}
```

`launch` accepts the local-v1 association URI produced by the Rust SDK, with
a maximum of 4096 UTF-8 bytes. For host entropy, `entropy(count)` returns 1 to
4096 bytes from `SecureRandom`; it also works with a non-Activity context.
`close()` is idempotent. Subsequent calls fail with `UNAVAILABLE`. A successful
launch means Android accepted the Intent. The user still authorizes requests
in the wallet.

## Keep the association in Rust

Use your application's JNI binding to pass the URI into Kotlin and signal
launch success or failure back to Rust. Run connection work on your app's Tokio
runtime with I/O and timers enabled.

```rust
use solana_kit_native::{
    keys::NativeEntropy,
    mwa::{MwaConfig, MwaError, NativeAssociation, NativeMobileWallet},
};

async fn prepare() -> Result<(NativeAssociation, String), MwaError> {
    let pending = NativeAssociation::generate(NativeEntropy::default()).await?;
    let uri = pending.uri(None)?;
    Ok((pending, uri))
}

async fn connect(pending: NativeAssociation) -> Result<NativeMobileWallet, MwaError> {
    pending.connect(MwaConfig::default()).await
}
```

Keep `pending` in native state while Kotlin calls `launch`. Once launch
succeeds, move the pending association into `connect` on your runtime.
Drop it if launch fails or the user cancels. Use `NativeMobileWallet::call`
with the typed MWA methods from `solana_kit_wallet`. Keep the session in Rust
and close it when the user disconnects or the flow ends.
