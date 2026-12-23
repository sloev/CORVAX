package io.github.sloev.corvax

import android.content.Context
import android.content.SharedPreferences

/** What the user chose. */
class Settings(context: Context) {
    private val p: SharedPreferences = context.getSharedPreferences("settings", Context.MODE_PRIVATE)
    var paused get() = p.getBoolean("paused", false); set(v) = p.edit().putBoolean("paused", v).apply()
    var atBoot get() = p.getBoolean("atBoot", true); set(v) = p.edit().putBoolean("atBoot", v).apply()
    /** AUTO, TELL or OFF. */
    var updates get() = p.getInt("updates", AUTO); set(v) = p.edit().putInt("updates", v).apply()
    /** The last thing the updater had to say. */
    var updateNote get() = p.getString("updateNote", "") ?: ""; set(v) = p.edit().putString("updateNote", v).apply()
    /** The version that ran last: Android doesn't always tell an app that it was updated. */
    private var version get() = p.getInt("version", 0); set(v) = p.edit().putInt("version", v).apply()
    /** Called whenever a part of the app starts. */
    fun updated() {
        val last = version
        if (last == BuildConfig.VERSION_CODE) return
        version = BuildConfig.VERSION_CODE
        if (last != 0 || updateNote.isNotEmpty()) updateNote = "Updated to ${BuildConfig.VERSION_NAME}"
    }
    /** Whether the user was asked about notifications. */
    var asked get() = p.getBoolean("asked", false); set(v) = p.edit().putBoolean("asked", v).apply()
    companion object { const val AUTO = 0; const val TELL = 1; const val OFF = 2 }
}
