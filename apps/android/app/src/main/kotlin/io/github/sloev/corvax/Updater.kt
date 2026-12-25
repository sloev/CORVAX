package io.github.sloev.corvax

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlin.concurrent.thread

/** What the file `latest.json` of the release `android` says. */
class Newer(val code: Long, val name: String, val url: String, val sha256: String, val size: Long)

/**
 * Updates from GitHub. A downloaded APK is installed only when its SHA-256, package name and certificate are right and
 * it is newer. Android checks the certificate once more.
 */
object Updater {
    private const val MAX = 200L shl 20
    /** For the user: the texts of network errors are not. */
    fun why(e: Throwable) = if (e is java.io.IOException) "GitHub didn't answer" else e.message ?: e.toString()
    private fun open(url: String): HttpURLConnection {
        val c = URL(url).openConnection() as HttpURLConnection
        c.connectTimeout = 15000; c.readTimeout = 30000; c.useCaches = false
        if (c.responseCode != 200) { c.disconnect(); error("the server says ${c.responseCode}") }
        return c
    }
    /** The newest version, if it is newer than this one and runs on this phone. */
    fun look(): Newer? {
        val c = open(BuildConfig.UPDATES + "android/latest.json")
        val j = try { JSONObject(c.inputStream.use { it.head(65536) }) } finally { c.disconnect() }
        val n = Newer(j.getLong("versionCode"), j.getString("versionName"), j.getString("url"), j.getString("sha256").lowercase(), j.getLong("size"))
        if (n.code <= BuildConfig.VERSION_CODE || j.optInt("minSdk", 0) > Build.VERSION.SDK_INT) return null
        check(n.url.startsWith(BuildConfig.UPDATES) && n.size in 1..MAX && Regex("[0-9a-f]{64}").matches(n.sha256)) { "the update file is wrong" }
        return n
    }
    private fun InputStream.head(max: Int): String {
        val b = ByteArray(max); var n = 0
        while (n < max) { val r = read(b, n, max - n); if (r < 0) break; n += r }
        return String(b, 0, n)
    }
    /** Download and check it. */
    fun fetch(context: Context, n: Newer): File {
        val f = File(context.cacheDir, "update.apk")
        val sha = MessageDigest.getInstance("SHA-256")
        val c = open(n.url)
        var size = 0L
        try { c.inputStream.use { i -> f.outputStream().use { o ->
            val b = ByteArray(65536)
            while (true) { val r = i.read(b); if (r < 0) break; size += r; check(size <= n.size) { "the download is too long" }; sha.update(b, 0, r); o.write(b, 0, r) }
        } } } finally { c.disconnect() }
        try {
            check(size == n.size) { "the download was cut off" }
            check(sha.digest().joinToString("") { "%02x".format(it) } == n.sha256) { "the download is damaged" }
            val pm = context.packageManager
            @Suppress("DEPRECATION") val flags = if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES else PackageManager.GET_SIGNATURES
            val p = checkNotNull(pm.getPackageArchiveInfo(f.path, flags)) { "the download isn't an app" }
            check(p.packageName == context.packageName) { "the download is another app" }
            check(p.code() > BuildConfig.VERSION_CODE && p.code() == n.code) { "the download isn't the version it should be" }
            check(p.certificates() == pm.getPackageInfo(context.packageName, flags).certificates()) { "the download is signed by somebody else" }
        } catch (e: Throwable) { f.delete(); throw e }
        return f
    }
    @Suppress("DEPRECATION") private fun PackageInfo.code() = if (Build.VERSION.SDK_INT >= 28) longVersionCode else versionCode.toLong()
    @Suppress("DEPRECATION") private fun PackageInfo.certificates(): Set<String> =
        ((if (Build.VERSION.SDK_INT >= 28) signingInfo?.apkContentsSigners else signatures) ?: emptyArray()).map { it.toCharsString() }.toSet().also { check(it.isNotEmpty()) { "the download isn't signed" } }

    /** Hand it to Android. From version 12 on, Android asks nothing when the user has allowed CORVAX to install apps. */
    fun install(context: Context, apk: File) {
        val i = context.packageManager.packageInstaller
        val p = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(context.packageName); setSize(apk.length())
            if (Build.VERSION.SDK_INT >= 31) setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        i.openSession(i.createSession(p)).use { s ->
            s.openWrite("corvax", 0, apk.length()).use { o -> apk.inputStream().use { it.copyTo(o) }; s.fsync(o) }
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
            s.commit(PendingIntent.getBroadcast(context, 3, Intent(context, InstallReceiver::class.java), flags).intentSender)
        }
        apk.delete()
    }
    fun tell(c: Context, title: String, text: String, tap: PendingIntent) {
        NodeService.channels(c)
        c.getSystemService(NotificationManager::class.java).notify(3, Notification.Builder(c, "updates2").setSmallIcon(R.drawable.small).setContentTitle(title).setContentText(text).setContentIntent(tap).setAutoCancel(true).build())
    }
}

/** What became of an installation. When it works, Android ends this app before it hears of it. */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        when (i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_SUCCESS -> {}
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION") val ask = i.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK) ?: return
                Settings(c).updateNote = "An update is ready to install"
                if (MainActivity.visible) c.startActivity(ask)
                else Updater.tell(c, "CORVAX has an update", "Tap to install it", PendingIntent.getActivity(c, 4, ask, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
            }
            else -> Settings(c).updateNote = "The update couldn't be installed: ${i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: "Android gives no reason"}"
        }
    }
}

/** Looks once a day, on Wi-Fi. */
class UpdateJob : JobService() {
    override fun onStartJob(p: JobParameters): Boolean {
        thread {
            val s = Settings(this)
            var again = false
            runCatching {
                val n = if (s.updates == Settings.OFF) null else Updater.look()
                when {
                    n == null -> {}
                    s.updates == Settings.TELL -> { s.updateNote = "Version ${n.name} is there"; Updater.tell(this, "CORVAX ${n.name} is there", "Tap to open CORVAX and update", NodeService.open(this)) }
                    // not while somebody uses it. A website may stay open for days: with the screen off it only connects again
                    getSystemService(PowerManager::class.java).isInteractive && (MainActivity.visible || inUse()) -> again = true
                    else -> Updater.install(this, Updater.fetch(this, n))
                }
            }.onFailure { s.updateNote = "Looking for updates failed: ${Updater.why(it)}" }
            jobFinished(p, again)
        }
        return true
    }
    private fun inUse(): Boolean {
        val g = JSONObject(Core.status().ifEmpty { return false }).getJSONArray("grants")
        return (0 until g.length()).any { g.getJSONObject(it).getBoolean("open") }
    }
    override fun onStopJob(p: JobParameters) = true
    companion object {
        fun plan(c: Context) {
            val js = c.getSystemService(JobScheduler::class.java)
            if (Settings(c).updates == Settings.OFF) return js.cancel(1)
            if (js.getPendingJob(1) == null) js.schedule(JobInfo.Builder(1, ComponentName(c, UpdateJob::class.java)).setPeriodic(24L * 3600 * 1000).setRequiredNetworkType(JobInfo.NETWORK_TYPE_UNMETERED).setPersisted(true).build())
        }
    }
}

/** Starts the service again when it isn't running: some phones drop the messages that [StartReceiver] waits for. */
class KeepJob : JobService() {
    override fun onStartJob(p: JobParameters): Boolean {
        // Android may refuse it from the background; then the user has to open the app
        if (Settings(this).wanted && Core.status().isEmpty()) runCatching { NodeService.start(this, Why.CHECK) }
        return false
    }
    override fun onStopJob(p: JobParameters) = false
    companion object {
        fun plan(c: Context) {
            val js = c.getSystemService(JobScheduler::class.java)
            if (js.getPendingJob(2) == null) js.schedule(JobInfo.Builder(2, ComponentName(c, KeepJob::class.java)).setPeriodic(15L * 60 * 1000).setPersisted(true).build())
        }
    }
}
