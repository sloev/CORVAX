package dev.corvax.test

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONObject
import java.text.DateFormat
import java.util.Date

/** One screen: is it running, two buttons, and the log. */
class MainActivity : Activity() {
    private val main = Handler(Looper.getMainLooper())
    private lateinit var state: TextView
    private lateinit var log: TextView
    private lateinit var asleep: Button

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        if (Build.VERSION.SDK_INT >= 33) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
        startForegroundService(Intent(this, NodeService::class.java))
        val pad = (16 * resources.displayMetrics.density).toInt()
        state = TextView(this).apply { textSize = 20f }
        asleep = Button(this).apply { text = "Allow it to run while the phone sleeps"; setOnClickListener { askForBattery() } }
        val share = Button(this).apply { text = "Share the log"; setOnClickListener { share() } }
        log = TextView(this).apply { textSize = 13f; setTextIsSelectable(true) }
        val page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            for (v in listOf(state, asleep, share, log)) addView(v, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = pad })
        }
        val scroll = ScrollView(this).apply { setPadding(pad, pad, pad, pad); addView(page) }
        // Android 15 and later draw apps behind the status bar
        scroll.setOnApplyWindowInsetsListener { v, i ->
            @Suppress("DEPRECATION") v.setPadding(pad, pad + i.systemWindowInsetTop, pad, pad + i.systemWindowInsetBottom); i
        }
        setContentView(scroll)
    }
    override fun onResume() { super.onResume(); show() }
    override fun onPause() { super.onPause(); main.removeCallbacksAndMessages(null) }

    private fun show() {
        val s = Core.status()
        state.text = when {
            NodeService.error.isNotEmpty() -> "It couldn't start: ${NodeService.error}"
            s.isEmpty() -> "Starting…"
            else -> "Running. Now open the test link in your browser."
        }
        asleep.visibility = if (getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)) Button.GONE else Button.VISIBLE
        if (s.isNotEmpty()) log.text = lines(s)
        main.postDelayed(::show, 2000)
    }
    private fun lines(s: String): String {
        val at = DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.MEDIUM)
        val l = JSONObject(s).getJSONArray("log")
        return (0 until l.length()).joinToString("\n") { i ->
            val (t, what) = l.getString(i).split(' ', limit = 2)
            at.format(Date(t.toLong() * 1000)) + "  " + what
        }
    }

    @SuppressLint("BatteryLife")
    private fun askForBattery() = startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")))
    private fun share() = startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_TEXT, "${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE}\n${log.text}")
    }, "Share the log"))
}
