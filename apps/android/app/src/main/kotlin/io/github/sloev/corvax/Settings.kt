package io.github.sloev.corvax

import android.content.Context
import android.content.SharedPreferences
import android.os.SystemClock

/** What the user chose. */
class Settings(private val context: Context) {
    private val p: SharedPreferences = context.getSharedPreferences("settings", Context.MODE_PRIVATE)
    var paused get() = p.getBoolean("paused", false); set(v) = p.edit().putBoolean("paused", v).apply()
    var atBoot get() = p.getBoolean("atBoot", true); set(v) = p.edit().putBoolean("atBoot", v).apply()
    /** AUTO, TELL or OFF. */
    var updates get() = p.getInt("updates", AUTO); set(v) = p.edit().putInt("updates", v).apply()
    /** The last thing the updater had to say. */
    var updateNote get() = p.getString("updateNote", "") ?: ""; set(v) = p.edit().putString("updateNote", v).apply()
    /** The version that ran last: Android doesn't always tell an app that it was updated. */
    private var version get() = p.getInt("version", 0); set(v) = p.edit().putInt("version", v).apply()
    /** Whether the phone kept CORVAX from starting by itself. Some makers do, unless the user allows it. */
    var blocked get() = p.getBoolean("blocked", false); set(v) = p.edit().putBoolean("blocked", v).apply()
    /** The start of the phone in which CORVAX ran last. */
    private var boot get() = p.getInt("boot", 0); set(v) = p.edit().putInt("boot", v).apply()
    private val thisBoot get() = android.provider.Settings.Global.getInt(context.contentResolver, android.provider.Settings.Global.BOOT_COUNT, 0)
    fun ran() { if (boot != thisBoot) boot = thisBoot }
    /** Whether it should be running now. */
    val wanted get() = !paused && (atBoot || boot == thisBoot)
    /** The user opened the app: did it have to be started by hand? */
    fun opened() {
        val missed = atBoot && !paused && boot != 0 && boot != thisBoot && SystemClock.elapsedRealtime() > 180000
        if (updated() || missed) blocked = true
    }
    /** Called whenever a part of the app starts. True the first time after an update. */
    fun updated(): Boolean {
        val last = version
        if (last == BuildConfig.VERSION_CODE) return false
        version = BuildConfig.VERSION_CODE
        // before 0.3.1 the version wasn't kept
        if (last == 0 && updateNote.isEmpty()) return false
        updateNote = "Updated to ${BuildConfig.VERSION_NAME}"
        return true
    }
    /** Whether the user was asked about notifications. */
    var asked get() = p.getBoolean("asked", false); set(v) = p.edit().putBoolean("asked", v).apply()
    companion object { const val AUTO = 0; const val TELL = 1; const val OFF = 2 }
}
