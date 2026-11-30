package android.app

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager

open class Activity : Context() {
    var isFinishing = false
    var isDestroyed = false
    val packageManager = PackageManager()

    open fun startActivity(intent: Intent) = Unit
}
