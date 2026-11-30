package dev.solanakit.wallet

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent

private const val ENCODED_PUBLIC_POINT_LENGTH = 87
private const val URI_BYTE_LIMIT = 4096
private const val ENTROPY_BYTE_LIMIT = 4096
private const val ENTROPY_SAMPLE_BYTES = 32

private val point = "A".repeat(ENCODED_PUBLIC_POINT_LENGTH)
private val query = "association=$point&port=49152&v=v1"
private val uri = "solana-wallet:/v1/associate/local?$query"

private class WalletActivity : Activity() {
    val launches = mutableListOf<Intent>()
    var launchFailure: RuntimeException? = null

    override fun startActivity(intent: Intent) {
        launchFailure?.let { throw it }
        launches.add(intent)
    }
}

private fun expectFailure(
    reason: WalletPlatformError,
    cause: Throwable? = null,
    action: () -> Unit,
) {
    val failure = try {
        action()
        error("Expected $reason")
    } catch (failure: WalletPlatformException) {
        failure
    }

    check(failure.reason == reason)
    check(failure.cause === cause)
}

private fun checkUris() {
    val activity = WalletActivity()
    val platform = AndroidWalletPlatform(ContextWrapper(ContextWrapper(activity)))
    val httpsQuery = query.replace("49152", "65535")
    val https = "https://wallet.example/prefix/v1/associate/local?$httpsQuery"
    val asciiPrefix = "a".repeat(URI_BYTE_LIMIT - https.encodeToByteArray().size)
    val boundary = https.replace("/prefix", "/prefix$asciiPrefix")

    for (valid in listOf(uri, https, boundary)) {
        platform.launch(valid)
    }

    check(activity.launches.map { it.data.toString() } == listOf(uri, https, boundary))
    check(activity.launches.all { it.action == Intent.ACTION_VIEW })

    for (invalid in listOf(
        "",
        "$uri#fragment",
        "$uri&port=49152",
        "$uri&extra=1",
        uri.replace("&v=v1", ""),
        uri.replace("v=v1", "v=v2"),
        uri.replace("49152", "49151"),
        uri.replace("49152", "65536"),
        uri.replace(point, "x"),
        uri.replace("local?", "remote?"),
        uri.replace("solana-wallet:/", "solana-wallet://wallet.example/"),
        "solana-wallet:v1/associate/local?$query",
        https.replace("https:", "http:"),
        https.replace("wallet.example", "user@wallet.example"),
        boundary.replace("/prefix", "/prefixa"),
        boundary.replace("/prefixa", "/prefixé"),
    )) {
        expectFailure(WalletPlatformError.INVALID_ARGUMENT) { platform.launch(invalid) }
    }

    check(activity.launches.size == 3)
    println("PASS local-v1 URI checks and UTF-8 byte limit")
}

private fun checkActivity() {
    val activity = WalletActivity()
    val platform = AndroidWalletPlatform(activity)
    check(platform.available())

    activity.packageManager.handlerVisible = false
    check(!platform.available())
    activity.packageManager.handlerVisible = true

    activity.isFinishing = true
    check(!platform.available())
    expectFailure(WalletPlatformError.UNAVAILABLE) { platform.launch(uri) }
    activity.isFinishing = false

    activity.isDestroyed = true
    check(!platform.available())
    expectFailure(WalletPlatformError.UNAVAILABLE) { platform.launch(uri) }
    activity.isDestroyed = false

    val application = AndroidWalletPlatform(Context())
    check(!application.available())
    expectFailure(WalletPlatformError.UNAVAILABLE) { application.launch(uri) }

    for ((reason, cause) in listOf(
        WalletPlatformError.UNAVAILABLE to ActivityNotFoundException(),
        WalletPlatformError.PERMISSION_DENIED to SecurityException(),
        WalletPlatformError.NATIVE to IllegalStateException(),
    )) {
        activity.launchFailure = cause
        expectFailure(reason, cause) { platform.launch(uri) }
    }

    check(activity.launches.isEmpty())
    platform.close()
    platform.close()
    expectFailure(WalletPlatformError.UNAVAILABLE) { platform.available() }
    expectFailure(WalletPlatformError.UNAVAILABLE) { platform.launch(uri) }
    expectFailure(WalletPlatformError.UNAVAILABLE) { platform.entropy(1) }
    println("PASS Activity lifecycle, launch errors and original causes")
}

private fun checkEntropy() {
    val platform = AndroidWalletPlatform(Context())

    for (count in listOf(1, ENTROPY_SAMPLE_BYTES, ENTROPY_BYTE_LIMIT)) {
        check(platform.entropy(count).size == count)
    }

    for (count in listOf(Int.MIN_VALUE, -1, 0, ENTROPY_BYTE_LIMIT + 1, Int.MAX_VALUE)) {
        expectFailure(WalletPlatformError.INVALID_ARGUMENT) { platform.entropy(count) }
    }

    val first = platform.entropy(ENTROPY_SAMPLE_BYTES)
    val second = platform.entropy(ENTROPY_SAMPLE_BYTES)
    check(!first.contentEquals(second))
    println("PASS SecureRandom output and entropy bounds")
}

fun main() {
    checkUris()
    checkActivity()
    checkEntropy()
}
