package io.github.sloev.corvax

import android.Manifest
import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.ImageDecoder
import android.graphics.Typeface
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS
import android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES
import android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS
import android.text.format.DateUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast
import org.json.JSONObject
import java.text.DateFormat
import java.util.Date
import kotlin.concurrent.thread

/** The one screen: the logo, whether it runs, a website's question, the allowed websites, this phone's address, and settings. */
class MainActivity : Activity() {
    private val main = Handler(Looper.getMainLooper())
    private val settings by lazy { Settings(this) }
    private lateinit var body: LinearLayout
    private lateinit var logo: ImageView
    private var shown = ""
    private var fromPage = false
    private var looking = false

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        fromPage = saved == null && intent.action == Intent.ACTION_VIEW
        UpdateJob.plan(this)
        body = column()
        val page = column().apply { setPadding(dp(20), dp(20), dp(20), dp(32)); addView(header()); addView(body) }
        setContentView(ScrollView(this).apply {
            addView(page)
            // Android 15 and later draw apps behind the system bars
            setOnApplyWindowInsetsListener { v, i -> @Suppress("DEPRECATION") v.setPadding(i.systemWindowInsetLeft, i.systemWindowInsetTop, i.systemWindowInsetRight, i.systemWindowInsetBottom); i }
        })
        if (!settings.paused) NodeService.start(this)
        // once: without it, nothing shows that a website asks while CORVAX is closed
        if (Build.VERSION.SDK_INT >= 33 && !settings.asked && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) { settings.asked = true; requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1) }
    }
    override fun onNewIntent(i: Intent) { super.onNewIntent(i); fromPage = i.action == Intent.ACTION_VIEW }
    override fun onResume() {
        super.onResume()
        visible = true
        (logo.drawable as? AnimatedImageDrawable)?.start()
        getSystemService(android.app.NotificationManager::class.java).cancel(2)
        // it may have been stopped, or failed because the port was taken
        if (!settings.paused && Core.status().isEmpty() && NodeService.error.isNotEmpty()) NodeService.start(this)
        shown = ""; tick()
    }
    override fun onPause() {
        super.onPause()
        visible = false
        (logo.drawable as? AnimatedImageDrawable)?.stop()
        main.removeCallbacksAndMessages(null)
    }

    // ---- the logo ----
    /** The animated logo and the logo text, side by side. */
    private fun header() = row().apply {
        gravity = Gravity.CENTER_VERTICAL
        logo = ImageView(context).apply { importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO; setImageDrawable(picture()) }
        addView(logo, LinearLayout.LayoutParams(dp(116), dp(116)))
        addView(ImageView(context).apply {
            setImageResource(R.drawable.wordmark); imageTintList = ColorStateList.valueOf(getColor(R.color.ink)); contentDescription = "CORVAX"; adjustViewBounds = true
            isAccessibilityHeading(this)
        }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { marginStart = dp(16); marginEnd = dp(8) })
    }
    private fun isAccessibilityHeading(v: View) { if (Build.VERSION.SDK_INT >= 28) v.isAccessibilityHeading = true }
    /** Android 9 and later can play it. A still one before that, and for people who turned animations off. */
    private fun picture() = if (Build.VERSION.SDK_INT >= 28 && ValueAnimator.areAnimatorsEnabled()) ImageDecoder.decodeDrawable(ImageDecoder.createSource(resources, R.raw.logo)) else getDrawable(R.drawable.logo_still)

    // ---- what is on the screen ----
    private fun tick() {
        val now = listOf(Core.status(), NodeService.error, settings.paused, settings.atBoot, settings.updates, settings.updateNote, looking, sleeps(), StatusWidget.missing(this), System.currentTimeMillis() / 60000).joinToString("|")
        if (now != shown) { shown = now; draw() } else if (SystemClock.elapsedRealtime() - drawn > 2000) traffic()
        main.postDelayed(::tick, 500)
    }
    private fun draw() {
        val s = Core.status().takeIf { it.isNotEmpty() }?.let(::JSONObject)
        body.removeAllViews()
        s?.optJSONObject("question")?.let { body.add(question(it)) }
        body.add(state(s))
        if (s != null) { body.add(websites(s)); body.add(address(s.getString("address"))) }
        body.add(choices())
    }

    private fun state(s: JSONObject?) = card().apply {
        val error = NodeService.error
        val (color, title, more) = when {
            settings.paused -> Triple(R.color.soft, "Paused", "Websites can't connect until you resume.")
            error == "port" -> Triple(R.color.bad, "Another app is in the way", if (old()) "The old CORVAX preview app is still installed and uses the same connection. Uninstall it, then come back here." else "Another app uses the connection that CORVAX needs (port 4799). Close it, then come back here.")
            error.isNotEmpty() -> Triple(R.color.bad, "It couldn't start", error)
            s == null -> Triple(R.color.soft, "Starting…", "")
            else -> Health.of(s.toString()).let { (h, what) -> if (h == Health.IDLE) Triple(R.color.good, "Ready", "$what. It connects when you open one.") else Triple(h.color, what, "") }
        }
        addView(row().apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(dot(color, 12))
            addView(text(title, 22f, bold = true).apply { isAccessibilityHeading(this) }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
            if (error.isEmpty() || settings.paused) addView(button(if (settings.paused) "Resume" else "Pause", settings.paused) { pause(!settings.paused) })
        })
        if (more.isNotEmpty()) add(text(more, 15f, R.color.soft), 4)
        if (error == "port" && old() && !settings.paused) add(button("Open its settings", true) { startActivity(Intent(ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$OLD"))) }, 12)
        if (sleeps() && !settings.paused) {
            add(text("Android may stop CORVAX while the phone sleeps.", 15f, R.color.soft), 12)
            add(button("Let it run in the background") { @SuppressLint("BatteryLife") val i = Intent(ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")); startActivity(i) }, 8)
        }
    }
    private fun pause(on: Boolean) { settings.paused = on; if (on) NodeService.stop(this) else NodeService.start(this) }
    private fun old() = try { packageManager.getPackageInfo(OLD, 0); true } catch (_: PackageManager.NameNotFoundException) { false }
    private fun sleeps() = !getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)

    private fun question(q: JSONObject) = card(R.color.accent).apply {
        add(text("${site(q.getString("origin"))} wants to connect", 22f, bold = true).apply { isAccessibilityHeading(this); accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE })
        add(text("If you allow it, this website can send messages to one computer through CORVAX, and to nothing else. Allow it only if you just asked for this.", 15f, R.color.soft), 6)
        add(text("Computer", 13f, R.color.soft), 12); add(text(short(q.getString("address")), 16f, mono = true))
        add(text("For", 13f, R.color.soft), 8); add(text(q.getString("ap"), 16f, mono = true))
        add(row().apply {
            addView(button("Refuse") { answer(q, false) }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { marginEnd = dp(10) })
            addView(button("Allow", true) { answer(q, true) }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        }, 16)
    }
    private fun answer(q: JSONObject, allow: Boolean) {
        Core.answer(q.getString("id"), allow)
        // the page's link brought us here: back to the page
        if (fromPage) { fromPage = false; moveTaskToBack(true) }
        shown = ""
    }

    private fun websites(s: JSONObject) = card().apply {
        title("Websites")
        charts.clear()
        val g = s.getJSONArray("grants")
        if (g.length() == 0) add(text("None yet. When a website wants to use CORVAX, the question shows up here.", 15f, R.color.soft), 4)
        for (i in 0 until g.length()) { if (i > 0) add(line(), 16); add(website(g.getJSONObject(i)), 14) }
        traffic()
    }
    private fun website(o: JSONObject) = column().apply {
        val origin = o.getString("origin")
        val (color, now) = when {
            !o.getBoolean("open") -> R.color.soft to "Not open. Used " + ago(o.getLong("used"))
            o.isNull("path") -> R.color.bad to "Trying to connect…"
            else -> R.color.good to if (o.getString("path") == "relayed") "Connected through a relay" else "Connected directly"
        }
        // a line of its own: the whole name is what the user decides by
        add(row().apply { gravity = Gravity.CENTER_VERTICAL; addView(dot(color, 10)); addView(text(site(origin), 17f, bold = true), LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f)) })
        add(text(now, 14f, R.color.soft), 2)
        add(text("Computer ${short(o.getString("address"))}", 14f, R.color.soft))
        val (time, received, sent) = listOf(text("", 13f, R.color.soft), text("", 13f), text("", 13f))
        add(row().apply {
            addView(time, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
            for ((t, c) in listOf(received to R.color.received, sent to R.color.sent)) { addView(View(context).apply { setBackgroundColor(getColor(c)) }, LinearLayout.LayoutParams(dp(12), dp(3)).apply { marginStart = dp(12); marginEnd = dp(6); gravity = Gravity.CENTER_VERTICAL }); addView(t) }
        }, 12)
        add(Chart(context, o.getString("id")) { c -> time.text = c.time; received.text = "Received ${c.received}"; sent.text = "Sent ${c.sent}" }.also { charts.add(it) }, 6)
        add(row().apply {
            // where it said that it lives, or else its front page
            val page = if (o.isNull("page")) "$origin/" else o.getString("page")
            addView(button("Open") { visit(page) }.apply { contentDescription = "Open ${site(origin)}" }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { marginEnd = dp(10) })
            addView(button("Remove") { remove(o) }.apply { contentDescription = "Remove ${site(origin)}" })
        }, 10)
    }
    private fun visit(page: String) { try { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(page)).addCategory(Intent.CATEGORY_BROWSABLE).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: ActivityNotFoundException) { Toast.makeText(this, "No browser can open it", Toast.LENGTH_LONG).show() } }
    private val charts = mutableListOf<Chart>()
    private var drawn = 0L
    private fun traffic() {
        drawn = SystemClock.elapsedRealtime()
        if (charts.isNotEmpty()) Core.traffic().takeIf { it.isNotEmpty() }?.let(::JSONObject)?.let { t -> charts.forEach { it.set(t) } }
    }
    private fun ago(t: Long): CharSequence = if (System.currentTimeMillis() / 1000 - t < 60) "just now" else DateUtils.getRelativeTimeSpanString(t * 1000)
    private fun remove(o: JSONObject) { AlertDialog.Builder(this).setTitle("Remove ${site(o.getString("origin"))}?").setMessage("It is disconnected, and has to ask you again next time.").setNegativeButton("Keep", null).setPositiveButton("Remove") { _, _ -> Core.remove(o.getString("id")) }.open() }

    private fun address(a: String) = card().apply {
        title("This phone")
        add(text("The computers you connect to know this phone by its address.", 15f, R.color.soft), 4)
        add(text(a.chunked(13).joinToString("\n"), 16f, mono = true).apply { contentDescription = "Address: $a"; setTextIsSelectable(true) }, 10)
        add(row().apply {
            addView(button("Copy") { getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("CORVAX address", a)) }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { marginEnd = dp(10) })
            addView(button("QR code") { qr(a) })
        }, 12)
    }
    private fun qr(a: String) {
        val rows = Core.qr(a).split("\n")
        if (rows.size < 10) return
        val n = rows.size + 8
        val b = Bitmap.createBitmap(n, n, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.WHITE); rows.forEachIndexed { y, r -> r.forEachIndexed { x, c -> if (c == '1') setPixel(x + 4, y + 4, Color.BLACK) } } }
        AlertDialog.Builder(this).setTitle("This phone's address").setView(ImageView(this).apply {
            setImageDrawable(BitmapDrawable(resources, b).apply { isFilterBitmap = false; setAntiAlias(false) }); adjustViewBounds = true; scaleType = ImageView.ScaleType.FIT_CENTER
            minimumHeight = dp(260); setPadding(dp(20), dp(12), dp(20), 0); contentDescription = "QR code with this phone's address"
        }).setPositiveButton("Close", null).open()
    }

    private fun choices() = card().apply {
        title("Settings")
        add(Switch(context).apply {
            text = "Start with the phone"; textSize = 17f; setTextColor(getColor(R.color.ink)); minHeight = dp(48); isChecked = settings.atBoot
            setOnCheckedChangeListener { _, on -> settings.atBoot = on }
        }, 4)
        val names = arrayOf("Install by itself, on Wi-Fi", "Only tell me", "Off")
        add(setting("Updates", names[settings.updates]) {
            AlertDialog.Builder(this@MainActivity).setTitle("Updates").setSingleChoiceItems(names, settings.updates) { d, i -> settings.updates = i; UpdateJob.plan(this@MainActivity); d.dismiss() }.setNegativeButton("Cancel", null).open()
        })
        if (settings.updates == Settings.AUTO && !packageManager.canRequestPackageInstalls()) {
            add(text("Android has to let CORVAX install its own updates, once.", 15f, R.color.soft))
            add(button("Allow updates") { startActivity(Intent(ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName"))) }, 8)
        }
        if (StatusWidget.missing(context)) add(setting("Put the status on the home screen", "The icon with a dot: green, yellow or red") { StatusWidget.add(this@MainActivity) })
        add(setting("Look for an update now", if (looking) "Looking…" else settings.updateNote.ifEmpty { "You have version ${BuildConfig.VERSION_NAME}" }) { look() })
        add(setting("Share the log", "It has no messages in it, but names the websites you use") { share() })
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)
            add(setting("Allow notifications", "To see it when a website asks while CORVAX is closed") { requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1) })
        add(text("CORVAX ${BuildConfig.VERSION_NAME}, an early version", 13f, R.color.soft), 12)
    }
    private fun look() {
        if (looking) return
        looking = true
        val app = applicationContext
        thread {
            settings.updateNote = try {
                val n = Updater.look()
                if (n == null) "You have the newest version, ${BuildConfig.VERSION_NAME}" else {
                    settings.updateNote = "Downloading ${n.name}"
                    Updater.install(app, Updater.fetch(app, n))
                    "Installing ${n.name}"
                }
            } catch (e: Exception) { "That didn't work: ${Updater.why(e)}" }
            looking = false
        }
    }
    private fun share() {
        val at = DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.MEDIUM)
        val lines = Core.log().lines().filter { ' ' in it }.joinToString("\n") { val (t, what) = it.split(' ', limit = 2); at.format(Date(t.toLong() * 1000)) + "  " + what }
        startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).apply { type = "text/plain"; putExtra(Intent.EXTRA_TEXT, "CORVAX ${BuildConfig.VERSION_NAME}, ${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE}\n$lines") }, "Share the log"))
    }

    // ---- the parts ----
    private fun AlertDialog.Builder.open() = show().let { d -> for (b in listOf(AlertDialog.BUTTON_POSITIVE, AlertDialog.BUTTON_NEGATIVE)) d.getButton(b)?.setTextColor(getColor(R.color.accent)) }
    private fun site(origin: String) = origin.removePrefix("https://")
    private fun short(a: String) = a.take(6) + "…" + a.takeLast(6)
    private fun column() = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
    private fun row() = LinearLayout(this)
    private fun LinearLayout.add(v: View, top: Int = 0) = addView(v, LinearLayout.LayoutParams(if (v is Button && v !is Switch) WRAP_CONTENT else MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(if (this@add === body) 16 else top) })
    private fun LinearLayout.title(t: String) = add(text(t, 19f, bold = true).apply { isAccessibilityHeading(this) })
    private fun card(edge: Int = 0) = column().apply {
        setPadding(dp(18), dp(16), dp(18), dp(18))
        background = GradientDrawable().apply { cornerRadius = dp(18).toFloat(); setColor(getColor(R.color.card)); setStroke(dp(if (edge == 0) 1 else 2), getColor(if (edge == 0) R.color.line else edge)) }
    }
    private fun dot(color: Int, size: Int) = View(this).apply { background = GradientDrawable().apply { shape = GradientDrawable.OVAL; setColor(getColor(color)) }; layoutParams = LinearLayout.LayoutParams(dp(size), dp(size)).apply { marginEnd = dp(12) } }
    private fun line() = View(this).apply { setBackgroundColor(getColor(R.color.line)); minimumHeight = dp(1) }
    private fun text(t: String, size: Float, color: Int = R.color.ink, bold: Boolean = false, mono: Boolean = false) = TextView(this).apply {
        text = t; textSize = size; setTextColor(getColor(color)); if (mono) typeface = Typeface.MONOSPACE else if (bold) typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }
    private fun button(t: String, strong: Boolean = false, act: () -> Unit) = Button(this).apply {
        text = t; isAllCaps = false; textSize = 16f; stateListAnimator = null; minHeight = dp(48); minimumHeight = dp(48); minWidth = 0; minimumWidth = 0; setPadding(dp(18), 0, dp(18), 0)
        setTextColor(getColor(if (strong) R.color.on_accent else R.color.accent))
        val shape = GradientDrawable().apply { cornerRadius = dp(24).toFloat(); if (strong) setColor(getColor(R.color.accent)) else { setColor(Color.TRANSPARENT); setStroke(dp(1), getColor(R.color.accent)) } }
        background = RippleDrawable(ColorStateList.valueOf(getColor(R.color.line)), shape, GradientDrawable().apply { cornerRadius = dp(24).toFloat(); setColor(Color.WHITE) })
        setOnClickListener { act() }
    }
    private fun setting(name: String, now: String, act: () -> Unit) = column().apply {
        minimumHeight = dp(56); gravity = Gravity.CENTER_VERTICAL; setPadding(0, dp(8), 0, dp(8)); isClickable = true; isFocusable = true
        background = RippleDrawable(ColorStateList.valueOf(getColor(R.color.line)), null, GradientDrawable().apply { setColor(Color.WHITE) })
        add(text(name, 17f)); add(text(now, 14f, R.color.soft)); setOnClickListener { act() }
    }

    companion object { @Volatile var visible = false; private const val OLD = "dev.corvax.node" }
}
