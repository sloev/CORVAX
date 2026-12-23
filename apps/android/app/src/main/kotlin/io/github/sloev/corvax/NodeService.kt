package io.github.sloev.corvax

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.IBinder
import org.json.JSONObject
import kotlin.concurrent.thread

/** Keeps the bridge running in the background, tells it about the network, and shows a notification when a website asks. */
class NodeService : Service() {
    private var network = ""
    @Volatile private var alive = true

    private val networks = object : ConnectivityManager.NetworkCallback() {
        override fun onCapabilitiesChanged(n: Network, c: NetworkCapabilities) = changed(n.toString() + " " + when {
            c.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "Wi-Fi"
            c.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "mobile data"
            else -> "other"
        } + if (c.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) " through a VPN" else "")
        override fun onLost(n: Network) = changed("none")
    }
    private fun changed(now: String) { if (now != network) { network = now; Core.networkChanged(now) } }

    override fun onCreate() {
        super.onCreate()
        channels(this)
        Settings(this).run { updated(); ran() }
        val n = running(Health.IDLE, "Starting…")
        if (Build.VERSION.SDK_INT >= 34) startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE) else startForeground(1, n)
        thread(name = "corvax") {
            synchronized(NodeService) { if (alive) error = runCatching { Core.start(applicationContext, filesDir.path, Keys.secret(this)) }.getOrElse { it.message ?: it.toString() } }
            if (!alive) return@thread
            if (error.isNotEmpty()) { stopSelf(); return@thread }
            getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(networks)
            var seen = 0L
            while (alive) { ask(); show(); seen = Core.changed(seen) }
        }
    }
    private fun running(h: Health, what: String) = Notification.Builder(this, "running2").setSmallIcon(R.drawable.small).setColor(getColor(h.color)).setContentTitle("CORVAX is running")
        .setContentText(what).setContentIntent(open(this)).setOngoing(true).setShowWhen(false).setOnlyAlertOnce(true).build()
    private var shown: Pair<Health, String>? = null
    /** The status, in the notification and on the home screen. */
    private fun show() {
        val h = Health.of(Core.status())
        if (h == shown || !alive) return
        shown = h
        getSystemService(NotificationManager::class.java).notify(1, running(h.first, h.second))
        StatusWidget.update(this)
    }
    /** Show the question that is waiting, or take the notification away. */
    private fun ask() {
        val nm = getSystemService(NotificationManager::class.java)
        val q = Core.status().takeIf { it.isNotEmpty() }?.let { JSONObject(it).optJSONObject("question") }
        if (q == null || MainActivity.visible) return nm.cancel(2)
        nm.notify(2, Notification.Builder(this, "asks2").setSmallIcon(R.drawable.small).setContentTitle("${q.getString("origin").removePrefix("https://")} wants to connect")
            .setContentText("Tap to allow or refuse").setContentIntent(open(this)).setAutoCancel(true).setOnlyAlertOnce(true).build())
    }
    override fun onStartCommand(i: Intent?, flags: Int, id: Int) = START_STICKY
    override fun onBind(i: Intent?): IBinder? = null
    override fun onDestroy() {
        alive = false
        runCatching { getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(networks) }
        getSystemService(NotificationManager::class.java).cancel(2)
        // not on the main thread: it may take a second
        thread { synchronized(NodeService) { if (!wanted) Core.stop() }; StatusWidget.update(applicationContext) }
        super.onDestroy()
    }

    companion object {
        /** Why it couldn't start: "port", or a text. */
        @Volatile var error = ""
        @Volatile private var wanted = false
        fun start(c: Context) { wanted = true; error = ""; c.startForegroundService(Intent(c, NodeService::class.java)) }
        fun stop(c: Context) { wanted = false; c.stopService(Intent(c, NodeService::class.java)) }
        fun open(c: Context): PendingIntent = PendingIntent.getActivity(c, 0, Intent(c, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE)
        /** Without the phone's dot on the icon: it is often red, and looks like CORVAX's status. A channel can't change that later, so those from before 0.4.1 go. */
        fun channels(c: Context) {
            val m = c.getSystemService(NotificationManager::class.java)
            m.createNotificationChannels(listOf(
                NotificationChannel("running2", "Running", NotificationManager.IMPORTANCE_MIN),
                NotificationChannel("asks2", "A website asks for a connection", NotificationManager.IMPORTANCE_HIGH),
                NotificationChannel("updates2", "Updates", NotificationManager.IMPORTANCE_DEFAULT)).onEach { it.setShowBadge(false) })
            // Android refuses it while a service shows a notification in it
            for (old in listOf("running", "asks", "updates")) runCatching { m.deleteNotificationChannel(old) }
        }
    }
}

/** After the phone has started, and after an update. */
class StartReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        val s = Settings(c)
        val update = i.action == Intent.ACTION_MY_PACKAGE_REPLACED
        if (!update && i.action != Intent.ACTION_BOOT_COMPLETED) return
        s.updated(); s.blocked = false
        UpdateJob.plan(c); KeepJob.plan(c)
        if (!s.paused && (update || s.atBoot)) NodeService.start(c)
    }
}
