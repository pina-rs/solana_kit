package dev.solanakit.wallet

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import java.lang.ref.WeakReference
import java.security.SecureRandom

/** The Android failure category an application can handle. */
enum class WalletPlatformError {
    INVALID_ARGUMENT,
    UNAVAILABLE,
    PERMISSION_DENIED,
    NATIVE,
}

/** A platform failure with its original Android or provider cause, when present. */
class WalletPlatformException(
    val reason: WalletPlatformError,
    cause: Throwable? = null,
) : RuntimeException(reason.name, cause)

/** Android foreground handover. The SDK's Rust code owns the wallet session. */
class AndroidWalletPlatform(context: Context) {
    private val activity = WeakReference(foregroundActivity(context))
    private val random = SecureRandom()
    private var closed = false

    /** Checks for a usable Activity and a visible solana-wallet handler. */
    @Synchronized
    fun available(): Boolean {
        requireOpen()

        val current = activity.get() ?: return false

        if (current.isFinishing || current.isDestroyed) return false

        return platformCall {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse("solana-wallet:/"))
            current.packageManager.resolveActivity(
                intent,
                PackageManager.MATCH_DEFAULT_ONLY,
            ) != null
        }
    }

    /** Starts the wallet from the foreground Activity after validating a local-v1 URI. */
    @Synchronized
    fun launch(uri: String) {
        requireOpen()
        requireWallet(
            uri.length in 1..MAX_URI_BYTES && uri.encodeToByteArray().size <= MAX_URI_BYTES,
        )
        val association = Uri.parse(uri)
        validateAssociation(association)
        val current = activity.get()
            ?: throw WalletPlatformException(WalletPlatformError.UNAVAILABLE)

        if (current.isFinishing || current.isDestroyed) {
            throw WalletPlatformException(WalletPlatformError.UNAVAILABLE)
        }

        platformCall { current.startActivity(Intent(Intent.ACTION_VIEW, association)) }
    }

    /** Returns 1 to 4096 bytes from the Android SecureRandom provider. */
    @Synchronized
    fun entropy(count: Int): ByteArray {
        requireOpen()
        requireWallet(count in 1..MAX_ENTROPY_BYTES)
        val output = ByteArray(count)

        try {
            random.nextBytes(output)
        } catch (error: RuntimeException) {
            output.fill(0)
            throw WalletPlatformException(WalletPlatformError.NATIVE, error)
        }

        return output
    }

    /** Invalidates this instance and clears its weak Activity reference. */
    @Synchronized
    fun close() {
        closed = true
        activity.clear()
    }

    private fun requireOpen() {
        if (closed) throw WalletPlatformException(WalletPlatformError.UNAVAILABLE)
    }

    private inline fun <T> platformCall(action: () -> T): T = try {
        action()
    } catch (error: ActivityNotFoundException) {
        throw WalletPlatformException(WalletPlatformError.UNAVAILABLE, error)
    } catch (error: SecurityException) {
        throw WalletPlatformException(WalletPlatformError.PERMISSION_DENIED, error)
    } catch (error: RuntimeException) {
        throw WalletPlatformException(WalletPlatformError.NATIVE, error)
    }
}

private const val MAX_URI_BYTES = 4096
private const val MAX_ENTROPY_BYTES = 4096

internal fun requireWallet(valid: Boolean) {
    if (!valid) throw WalletPlatformException(WalletPlatformError.INVALID_ARGUMENT)
}
