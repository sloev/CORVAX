package dev.corvax.test

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.BatteryManager
import android.os.Build
import android.os.IBinder
import kotlin.concurrent.thread

/** Keeps the Rust code running while the screen is off, and tells it what only an app gets to know: network and battery. */
class NodeService : Service() {
    private var network = ""
    private var battery = -1

    private val networks = object : ConnectivityManager.NetworkCallback() {
        override fun onCapabilitiesChanged(n: Network, c: NetworkCapabilities) = changed(n.toString() + " " + when {
            c.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "Wi-Fi"
            c.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "mobile data"
            else -> "other"
        } + if (c.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) " through a VPN" else "")
        override fun onLost(n: Network) = changed("none")
    }
    private fun changed(now: String) { if (now != network) { network = now; Core.networkChanged(now) } }

    private val power = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) {
            val now = i.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) * 100 / i.getIntExtra(BatteryManager.EXTRA_SCALE, 100).coerceAtLeast(1)
            if (now != battery) { battery = now; Core.note("battery $now%" + if (i.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0) ", charging" else "") }
        }
    }

    override fun onCreate() {
        super.onCreate()
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("node", "Test running", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(this, "node").setSmallIcon(R.drawable.dot).setContentTitle("CORVAX test is running").setContentIntent(open).setOngoing(true).build()
        if (Build.VERSION.SDK_INT >= 34) startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE) else startForeground(1, n)
        thread {
            error = Core.start(applicationContext, filesDir.path)
            if (error.isEmpty()) {
                getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(networks)
                registerReceiver(power, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
            }
        }
    }
    override fun onStartCommand(i: Intent?, flags: Int, id: Int) = START_STICKY
    override fun onBind(i: Intent?): IBinder? = null
    override fun onDestroy() {
        runCatching { getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(networks) }
        runCatching { unregisterReceiver(power) }
        super.onDestroy()
    }

    companion object { @Volatile var error = "" }
}
