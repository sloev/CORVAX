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
import android.os.SystemClock
import android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS
import android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES
import android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS
import android.text.TextUtils
import android.text.format.DateUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageButton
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
    private val starts by lazy { Starts(this) }
    private lateinit var body: LinearLayout
    private lateinit var logo: ImageView
    private var shown = ""
    private var fromPage = false
    private var looking = false

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        fromPage = saved == null && intent.action == Intent.ACTION_VIEW
        settings.updated(); opened = true
        UpdateJob.plan(this); KeepJob.plan(this)
        body = column()
        val page = column().apply { setPadding(dp(20), dp(20), dp(20), dp(32)); addView(header()); addView(body) }
        setContentView(ScrollView(this).apply {
            addView(page)
            // Android 15 and later draw apps behind the system bars
            setOnApplyWindowInsetsListener { v, i -> @Suppress("DEPRECATION") v.setPadding(i.systemWindowInsetLeft, i.systemWindowInsetTop, i.systemWindowInsetRight, i.systemWindowInsetBottom); i }
        })
        if (!settings.paused) NodeService.start(this, Why.HAND)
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
        if (!settings.paused && Core.status().isEmpty() && NodeService.error.isNotEmpty()) NodeService.start(this, Why.HAND)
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
        val now = listOf(Core.status(), NodeService.error, settings.paused, settings.atBoot, settings.updates, settings.updateNote, looking, sleeps(), Background.forbidden(this), starts.warn(settings.atBoot), starts.afterRestart(), starts.afterUpdate(), Icons.seen, System.currentTimeMillis() / 60000).joinToString("|")
        if (now != shown) { shown = now; draw() } else if (SystemClock.elapsedRealtime() - drawn > 900) traffic(SystemClock.elapsedRealtime() - said > 3000)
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
        if (starts.warn(settings.atBoot) && !settings.paused) {
            add(text("Your phone kept CORVAX from starting by itself after ${if (starts.afterUpdate() == Works.NO) "an update" else "a restart"}. ${Autostart.hint}", 15f, R.color.soft), 12)
            add(row().apply {
                addView(button("Open the setting") { Autostart.open(this@MainActivity) }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { marginEnd = dp(10) })
                addView(button("Done") { starts.seen() })
            }, 8)
        }
    }
    private fun pause(on: Boolean) { settings.paused = on; if (on) NodeService.stop(this) else NodeService.start(this, Why.HAND) }
    private fun old() = try { packageManager.getPackageInfo(OLD, 0); true } catch (_: PackageManager.NameNotFoundException) { false }
    private fun sleeps() = !Background.free(this)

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
        for (i in 0 until g.length()) { if (i > 0) add(line(), 6); add(website(g.getJSONObject(i)), 10) }
        traffic()
    }
    /** Where it said that it lives, or else its front page. */
    private fun page(o: JSONObject) = if (o.isNull("page")) o.getString("origin") + "/" else o.getString("page")
    /** With the path: one website may have several apps. */
    private fun name(o: JSONObject) = site(page(o).substringBefore('#').substringBefore('?').take(o.getString("origin").length + 60).trimEnd('/'))
    /** Which websites show their details. */
    private val expanded = mutableSetOf<String>()
    private fun icon(what: Int, says: String, act: (ImageButton) -> Unit) = ImageButton(this).apply {
        setImageResource(what); imageTintList = ColorStateList.valueOf(getColor(R.color.soft)); contentDescription = says; layoutParams = LinearLayout.LayoutParams(dp(48), dp(48))
        background = RippleDrawable(ColorStateList.valueOf(getColor(R.color.line)), null, GradientDrawable().apply { shape = GradientDrawable.OVAL; setColor(Color.WHITE) })
        setOnClickListener { act(this) }
    }
    /** The website's own icon, or a globe, with the status in its corner. */
    private fun favicon(id: String, page: String, health: Health) = FrameLayout(this).apply {
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        addView(ImageView(context).apply {
            val b = Icons.of(applicationContext, id, page)
            background = GradientDrawable().apply { cornerRadius = dp(9).toFloat(); setColor(getColor(R.color.line)) }
            if (b != null) { setImageBitmap(b); setPadding(dp(4), dp(4), dp(4), dp(4)) } else { setImageResource(R.drawable.globe); imageTintList = ColorStateList.valueOf(getColor(R.color.ink)); setPadding(dp(7), dp(7), dp(7), dp(7)) }
        }, FrameLayout.LayoutParams(dp(36), dp(36)))
        addView(ImageView(context).apply { setImageResource(health.icon) }, FrameLayout.LayoutParams(dp(16), dp(16), Gravity.BOTTOM or Gravity.END))
    }
    /**
     * Two lines: the icon and the address, then the traffic and what one can do. Their height never changes, so that a
     * long list stays calm. Below them, when the user wants it, the details.
     */
    private fun website(o: JSONObject) = column().apply {
        val id = o.getString("id"); val name = name(o); val page = page(o)
        val (health, now) = when {
            !o.getBoolean("open") -> Health.IDLE to "Not open"
            o.isNull("path") -> Health.NONE to "Connecting…"
            else -> Health.ALL to if (o.getString("path") == "relayed") "Connected through a relay" else "Connected directly"
        }
        add(row().apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(favicon(id, page, health), LinearLayout.LayoutParams(dp(40), dp(40)).apply { marginEnd = dp(12) })
            addView(text(name, 17f, bold = true).apply { isSingleLine = true; ellipsize = TextUtils.TruncateAt.END; contentDescription = "$name. $now" }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        })
        fun amount(color: Int) = text("", 13f, R.color.soft).apply { maxLines = 1 } to View(context).apply { background = GradientDrawable().apply { shape = GradientDrawable.OVAL; setColor(getColor(color)) } }
        val received = amount(R.color.received); val sent = amount(R.color.sent); val live = Live(this@MainActivity)
        val details = column().apply { visibility = if (id in expanded) View.VISIBLE else View.GONE; setPadding(0, dp(6), 0, dp(6)) }
        add(row().apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(column().apply {
                add(row().apply { gravity = Gravity.CENTER_VERTICAL; for ((t, dot) in listOf(received, sent)) { addView(dot, LinearLayout.LayoutParams(dp(8), dp(8)).apply { marginEnd = dp(5) }); addView(t, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { marginEnd = dp(10) }) } })
                add(live, 2)
            }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { marginEnd = dp(6) })
            addView(icon(R.drawable.open, "Open $name") { visit(page) })
            addView(icon(R.drawable.remove, "Remove $name") { remove(o, name) })
            fun turn(b: ImageButton) { val open = id in expanded; b.rotation = if (open) 180f else 0f; b.contentDescription = if (open) "Hide the details of $name" else "Show the details of $name"; details.visibility = if (open) View.VISIBLE else View.GONE }
            addView(icon(R.drawable.expand, "") { b -> if (!expanded.add(id)) expanded.remove(id); turn(b); traffic() }.also { b -> turn(b); (b.layoutParams as LinearLayout.LayoutParams).marginEnd = -dp(10) })
        }, 2)
        val drawings = listOf(Triple("Received", R.color.received, Traffic.Point::received), Triple("Sent", R.color.sent, Traffic.Point::sent)).map { (what, color, of) ->
            val time = text("", 13f, R.color.soft); val size = text("", 15f, bold = true)
            details.add(row().apply { addView(text("$what  ", 15f, R.color.soft)); addView(size, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f)); addView(time) }, 8)
            Chart(this@MainActivity, what, color, of) { t, n -> time.text = t; size.text = n }.also { details.add(it, 2) }
        }
        val last = text("", 15f)
        for ((what, value) in listOf("Status" to text(now, 15f), "Last activity" to last, "Computer" to text(short(o.getString("address")), 15f, mono = true), "Address" to text(page.substringBefore('#').substringBefore('?'), 15f)))
            details.add(row().apply { addView(text(what, 15f, R.color.soft), LinearLayout.LayoutParams(dp(112), WRAP_CONTENT)); addView(value, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f)) }, 8)
        add(details)
        charts.add { t, words ->
            live.set(Traffic(t, "minute", id))
            if (!words) return@add
            val hour = Traffic(t, "hour", id)
            for ((a, what, n) in listOf(Triple(received, "received", hour.sum { it.received }), Triple(sent, "sent", hour.sum { it.sent }))) { a.first.text = size(n); a.first.contentDescription = "${size(n)} $what in the last hour" }
            if (id in expanded) { drawings.forEach { it.set(hour) }; last.text = ago(maxOf(o.getLong("used"), hour.last)) }
        }
    }
    private fun visit(page: String) { try { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(page)).addCategory(Intent.CATEGORY_BROWSABLE).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: ActivityNotFoundException) { Toast.makeText(this, "No browser can open it", Toast.LENGTH_LONG).show() } }
    private val charts = mutableListOf<(JSONObject, Boolean) -> Unit>()
    private var drawn = 0L
    private var said = 0L
    /** The live lines every second. The words less often: a screen reader hears of each change, and never gets to speak otherwise. */
    private fun traffic(words: Boolean = true) {
        drawn = SystemClock.elapsedRealtime(); if (words) said = drawn
        if (charts.isNotEmpty()) Core.traffic().takeIf { it.isNotEmpty() }?.let(::JSONObject)?.let { t -> charts.forEach { it(t, words) } }
    }
    private fun ago(t: Long): CharSequence = if (System.currentTimeMillis() / 1000 - t < 60) "just now" else DateUtils.getRelativeTimeSpanString(t * 1000)
    private fun remove(o: JSONObject, name: String) { AlertDialog.Builder(this).setTitle("Remove $name?").setMessage("It can't reach the computer ${short(o.getString("address"))} any more, and has to ask you again next time. It was last used ${ago(o.getLong("used"))}.").setNegativeButton("Keep", null).setPositiveButton("Remove") { _, _ -> val id = o.getString("id"); Core.remove(id); expanded.remove(id); Icons.forget(applicationContext, id) }.open() }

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
        add(setting("Startup check", when {
            Background.forbidden(this@MainActivity) || starts.afterUpdate() == Works.NO || settings.atBoot && starts.afterRestart() == Works.NO -> "Needs attention"
            starts.afterRestart() == Works.YES -> "CORVAX starts with the phone"
            else -> "Restart the phone once to find out"
        }) { startup() })
        val names = arrayOf("Install by itself, on Wi-Fi", "Only tell me", "Off")
        add(setting("Updates", names[settings.updates]) {
            AlertDialog.Builder(this@MainActivity).setTitle("Updates").setSingleChoiceItems(names, settings.updates) { d, i -> settings.updates = i; UpdateJob.plan(this@MainActivity); d.dismiss() }.setNegativeButton("Cancel", null).open()
        })
        if (settings.updates == Settings.AUTO && !packageManager.canRequestPackageInstalls()) {
            add(text("Android has to let CORVAX install its own updates, once.", 15f, R.color.soft))
            add(button("Allow updates") { startActivity(Intent(ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName"))) }, 8)
        }
        add(setting("Look for an update now", if (looking) "Looking…" else settings.updateNote.ifEmpty { "You have version ${BuildConfig.VERSION_NAME}" }) { look() })
        add(setting("Share the log", "It has no messages in it, but names the websites you use") { share() })
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)
            add(setting("Allow notifications", "To see it when a website asks while CORVAX is closed") { requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1) })
        add(text("CORVAX ${BuildConfig.VERSION_NAME}, an early version", 13f, R.color.soft), 12)
    }
    /** What is known about starting by itself, and what isn't. */
    private fun startup() {
        val page = column().apply { setPadding(dp(24), dp(12), dp(24), dp(8)) }
        fun check(what: String, color: Int, says: String) = page.add(row().apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(dot(color, 10)); addView(column().apply { add(text(what, 16f)); add(text(says, 14f, R.color.soft)) }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        }, 10)
        fun check(what: String, w: Works, yes: String, no: String, new: String) = when (w) { Works.YES -> check(what, R.color.good, yes); Works.NO -> check(what, R.color.bad, no); Works.NEW -> check(what, R.color.soft, new) }
        if (settings.atBoot) check("After the phone restarts", starts.afterRestart(), "Works: Android told CORVAX about the last restart", "Your phone didn't let CORVAX know about the last restart", "Not known yet. Restart the phone, wait 3 minutes and look here")
        else check("After the phone restarts", R.color.soft, "Off: you turned off “Start with the phone”")
        check("After an update", starts.afterUpdate(), "Works: Android told CORVAX about the last update", "Your phone didn't let CORVAX know about the last update", "Not known yet. It shows after the next update")
        when {
            Background.forbidden(this) -> check("In the background", R.color.bad, "Not allowed. Change it in CORVAX's app settings, at Battery")
            sleeps() -> check("In the background", R.color.some, "Android may stop CORVAX while the phone sleeps")
            else -> check("In the background", R.color.good, "Allowed")
        }
        check("The phone's own Autostart setting", R.color.soft, "Android can't tell what is chosen there. ${Autostart.hint}")
        page.add(text("Last starts", 16f, bold = true).apply { isAccessibilityHeading(this) }, 18)
        val at = DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.MEDIUM)
        val all = starts.all()
        if (all.isEmpty()) page.add(text("None yet", 14f, R.color.soft), 4)
        for (s in all.take(8)) { page.add(text(at.format(Date(s.at)), 13f, R.color.soft), 10); page.add(text(Starts.words(s), 15f)) }
        AlertDialog.Builder(this).setTitle("Startup check").setView(ScrollView(this).apply { addView(page) }).setPositiveButton("Close", null).setNeutralButton("Open Autostart") { _, _ -> Autostart.open(this) }.open()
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
    private fun AlertDialog.Builder.open() = show().let { d -> for (b in listOf(AlertDialog.BUTTON_POSITIVE, AlertDialog.BUTTON_NEGATIVE, AlertDialog.BUTTON_NEUTRAL)) d.getButton(b)?.setTextColor(getColor(R.color.accent)) }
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

    companion object { @Volatile var visible = false; /** Since this process began. */ @Volatile var opened = false; private const val OLD = "dev.corvax.node" }
}
