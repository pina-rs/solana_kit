package android.content.pm

import android.content.Intent

class PackageManager {
    var handlerVisible = true

    fun resolveActivity(intent: Intent, flags: Int): Any? {
        check(intent.action == Intent.ACTION_VIEW)
        check(intent.data.toString() == "solana-wallet:/")
        check(flags == MATCH_DEFAULT_ONLY)
        return if (handlerVisible) this else null
    }

    companion object {
        const val MATCH_DEFAULT_ONLY = 0x00010000
    }
}
