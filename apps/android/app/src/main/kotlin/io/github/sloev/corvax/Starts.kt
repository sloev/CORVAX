package io.github.sloev.corvax

import android.app.ActivityManager
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS
import android.provider.Settings.Global
import org.json.JSONArray
import org.json.JSONObject

/** What made CORVAX start. The words follow "Started". */
enum class Why(val words: String) {
    BOOT("by itself, after the phone restarted"), UPDATE("by itself, after an update"), CHECK("by its own check, every 15 minutes"),
    ANDROID("again by Android, which had stopped it"), HAND("when you opened it")
}
/** NEW: it hasn't happened since CORVAX began to keep track, so nobody can know. */
enum class Works { YES, NO, NEW }

/**
 * Whether CORVAX starts by itself, from what really happened. Android can't tell whether the phone's maker lets an app
 * start: there is no way to ask. So this writes down which of Android's messages arrived, and every start.
 */
class Starts(private val context: Context) {
    private val p = context.getSharedPreferences("starts", Context.MODE_PRIVATE)
    private val boot get() = Global.getInt(context.contentResolver, Global.BOOT_COUNT, 0)
    private val updatedAt get() = context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime

    /** Installed after the phone started, so this start of the phone can't have started CORVAX. */
    val newSinceRestart get() = context.packageManager.getPackageInfo(context.packageName, 0).firstInstallTime > System.currentTimeMillis() - SystemClock.elapsedRealtime()

    /** Called whenever a part of the app starts, with the version and the start of the phone in which it ran last, or 0. */
    fun keepTrack(version: Int, lastBoot: Int) = synchronized(LOCK) {
        val e = p.edit()
        if (!p.contains("firstBoot")) e.putInt("firstBoot", if (lastBoot != 0) lastBoot else boot)
        if (version != 0 && version != BuildConfig.VERSION_CODE) e.putInt("versionBefore", version)
        e.apply()
    }
    /** One of Android's messages arrived, whether or not CORVAX may start now. */
    fun heard(why: Why) { if (why == Why.BOOT) p.edit().putInt("heardBoot", boot).apply() else p.edit().putInt("heardVersion", BuildConfig.VERSION_CODE).apply() }

    fun afterRestart() = when {
        p.getInt("heardBoot", -1) == boot -> Works.YES
        // Android sends its message when the phone has been unlocked, and some time later
        p.getInt("firstBoot", boot) == boot || SystemClock.elapsedRealtime() < 180000 -> Works.NEW
        else -> Works.NO
    }
    fun afterUpdate() = when {
        p.getInt("heardVersion", -1) == BuildConfig.VERSION_CODE -> Works.YES
        !p.contains("versionBefore") || System.currentTimeMillis() - updatedAt < 60000 -> Works.NEW
        else -> Works.NO
    }
    /** The phone kept CORVAX from starting, and the user hasn't put the warning away. A later restart or update may bring it back. */
    fun warn(atBoot: Boolean) = (afterUpdate() == Works.NO || atBoot && afterRestart() == Works.NO) && p.getString("seen", "") != now
    fun seen() = p.edit().putString("seen", now).apply()
    private val now get() = "$boot ${BuildConfig.VERSION_CODE}"

    // ---- every start ----
    /** Times in milliseconds since 1970. `after` is how long that was after the restart or the update, when it is the first one since. */
    class Start(private val j: JSONObject) {
        val at get() = j.getLong("at")
        val why get() = runCatching { Why.valueOf(j.getString("why")) }.getOrDefault(Why.ANDROID)
        val afterRestart get() = j.optLong("afterRestart", -1)
        val afterUpdate get() = j.optLong("afterUpdate", -1)
        /** How long it took to be ready for websites, and until the first one was connected. -1: not yet. */
        val ready get() = j.optLong("ready", -1)
        val connected get() = j.optLong("connected", -1)
        val error: String get() = j.optString("error")
    }
    private fun list() = runCatching { JSONArray(p.getString("list", "[]")) }.getOrElse { JSONArray() }
    /** The newest first. */
    fun all() = synchronized(LOCK) { list() }.let { l -> (l.length() - 1 downTo 0).map { Start(l.getJSONObject(it)) } }
    fun began(why: Why) = synchronized(LOCK) {
        val l = list(); val last = l.optJSONObject(l.length() - 1); val at = System.currentTimeMillis()
        val j = JSONObject().put("at", at).put("why", why.name).put("boot", boot).put("version", BuildConfig.VERSION_CODE)
        val firstBoot = p.getInt("firstBoot", boot)
        if ((last?.optInt("boot") ?: firstBoot) != boot) j.put("afterRestart", SystemClock.elapsedRealtime())
        else if ((last?.optInt("version") ?: p.getInt("versionBefore", BuildConfig.VERSION_CODE)) != BuildConfig.VERSION_CODE) j.put("afterUpdate", at - updatedAt)
        l.put(j)
        while (l.length() > KEEP) l.remove(0)
        p.edit().putString("list", l.toString()).apply()
    }
    private fun last(change: (JSONObject, Long) -> Unit) = synchronized(LOCK) {
        val l = list(); val j = l.optJSONObject(l.length() - 1) ?: return@synchronized
        change(j, System.currentTimeMillis() - j.getLong("at"))
        p.edit().putString("list", l.toString()).apply()
    }
    fun ready(error: String) = last { j, took -> if (error.isEmpty()) j.put("ready", took) else j.put("error", error) }
    fun connected() = last { j, took -> if (!j.has("connected")) j.put("connected", took) }

    companion object {
        private val LOCK = Any()
        private const val KEEP = 20
        /** "12 s", "21 min" or "3 h" */
        fun span(ms: Long) = when { ms < 1000 -> "less than 1 s"; ms < 120000 -> "${ms / 1000} s"; ms < 7200000 -> "${ms / 60000} min"; else -> "${ms / 3600000} h" }
        /** What happened, as one text for the screen and for the log that the user shares. */
        fun words(s: Start) = buildList {
            add("Started ${s.why.words}")
            if (s.afterRestart >= 0) add("${span(s.afterRestart)} after the phone restarted")
            if (s.afterUpdate >= 0) add("${span(s.afterUpdate)} after the update")
            if (s.ready >= 0) add("ready in ${span(s.ready)}")
            if (s.connected >= 0) add("first website connected after ${span(s.connected)}")
            if (s.error.isNotEmpty()) add("failed: ${if (s.error == "port") "another app was in the way" else s.error}")
        }.joinToString(", ")
    }
}

/** What Android can say about running in the background. This is not the maker's Autostart. */
object Background {
    fun free(c: Context) = c.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(c.packageName)
    /** The user, or Android with the user's consent, turned it off for CORVAX. */
    fun forbidden(c: Context) = Build.VERSION.SDK_INT >= 28 && c.getSystemService(ActivityManager::class.java).isBackgroundRestricted
}

/**
 * Where the makers of phones keep their own setting. Android has no common way to it, and the names change between
 * versions, so each may fail. That a screen opens says nothing about what is chosen there.
 */
object Autostart {
    private class Maker(val names: List<String>, val hint: String, vararg val screens: String)
    private val makers = listOf(
        Maker(listOf("xiaomi", "redmi", "poco"), "Look for “Autostart” and allow CORVAX.", "com.miui.securitycenter/com.miui.permcenter.autostart.AutoStartManagementActivity"),
        Maker(listOf("oppo", "realme"), "Look for “Auto launch” and allow CORVAX.", "com.coloros.safecenter/com.coloros.safecenter.permission.startup.StartupAppListActivity",
            "com.coloros.safecenter/com.coloros.safecenter.startupapp.StartupAppListActivity", "com.oppo.safe/com.oppo.safe.permission.startup.StartupAppListActivity"),
        Maker(listOf("oneplus"), "Look for “Auto launch” and allow CORVAX.", "com.oneplus.security/com.oneplus.security.chainlaunch.view.ChainLaunchAppListActivity"),
        Maker(listOf("vivo", "iqoo"), "Look for “Autostart” or “Background start” and allow CORVAX.", "com.vivo.permissionmanager/com.vivo.permissionmanager.activity.BgStartUpManagerActivity",
            "com.iqoo.secure/com.iqoo.secure.ui.phoneoptimize.BgStartUpManager"),
        Maker(listOf("huawei", "honor"), "Look for “App launch” and manage CORVAX by hand, with everything allowed.", "com.huawei.systemmanager/com.huawei.systemmanager.startupmgr.ui.StartupNormalAppListActivity",
            "com.huawei.systemmanager/com.huawei.systemmanager.optimize.process.ProtectActivity"),
        Maker(listOf("samsung"), "Look for “Background usage limits” and add CORVAX to “Never sleeping apps”.", "com.samsung.android.lool/com.samsung.android.sm.battery.ui.BatteryActivity",
            "com.samsung.android.lool/com.samsung.android.sm.ui.battery.BatteryActivity"),
        Maker(listOf("asus"), "Look for “Auto-start manager” and allow CORVAX.", "com.asus.mobilemanager/com.asus.mobilemanager.autostart.AutoStartActivity"),
        Maker(listOf("tecno", "infinix", "itel"), "Look for “Auto-start” and allow CORVAX.", "com.transsion.phonemaster/com.cyin.himgr.autostart.AutoStartActivity"),
        // no screen is known that an app may open
        Maker(listOf("zte", "nubia", "redmagic"), "Look for “Autostart” in CORVAX's app settings. On some models it is in the phone's settings at Battery, Apps AI-control."),
    )
    private val maker = listOf(Build.MANUFACTURER, Build.BRAND).map { it.lowercase() }.let { me -> makers.find { m -> m.names.any { it in me } } }
    val hint get() = maker?.hint ?: "Some phones have a setting of their own, often called “Autostart”. If yours has one, allow it for CORVAX."
    /** The maker's screen, or else CORVAX's page in Android's settings. */
    fun open(c: Context) {
        for (s in maker?.screens ?: emptyArray()) {
            // it may be gone, or closed to other apps
            try { return c.startActivity(Intent().setComponent(ComponentName.unflattenFromString(s)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: ActivityNotFoundException) {} catch (_: SecurityException) {}
        }
        c.startActivity(Intent(ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${c.packageName}")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}
