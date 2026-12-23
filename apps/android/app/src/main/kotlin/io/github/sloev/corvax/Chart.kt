package io.github.sloev.corvax

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.text.format.DateFormat
import android.text.format.Formatter
import android.view.MotionEvent
import android.view.View
import org.json.JSONObject
import java.util.Date
import kotlin.math.max

/** How much one website received and sent in one of the parts of [Core.traffic]. */
class Traffic(traffic: JSONObject, part: String, grant: String) {
    class Point(val slot: Long, val received: Long, val sent: Long)
    private val j = traffic.getJSONObject(part)
    val now = j.getLong("now")
    val slots = j.getInt("slots")
    val seconds = j.getInt("seconds")
    val points = j.getJSONObject("grants").optJSONArray(grant)?.let { p -> (0 until p.length()).map { i -> p.getJSONArray(i).let { Point(it.getLong(0), it.getLong(1), it.getLong(2)) } } } ?: emptyList()
    fun sum(of: (Point) -> Long) = points.sumOf(of)
    /** In seconds since 1970, or 0. */
    val last get() = (points.lastOrNull { it.received + it.sent > 0 }?.slot ?: 0) * seconds
}
fun Context.size(n: Long): String = Formatter.formatShortFileSize(this, n)

/** The lines of both charts. */
abstract class Lines(context: Context, private val high: Int) : View(context) {
    protected val d = resources.displayMetrics.density
    protected val line = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeWidth = 2 * d; strokeJoin = Paint.Join.ROUND; strokeCap = Paint.Cap.ROUND }
    protected var traffic: Traffic? = null
    open fun set(t: Traffic) { traffic = t; invalidate() }
    override fun onMeasure(w: Int, h: Int) = setMeasuredDimension(MeasureSpec.getSize(w), (high * d).toInt())
    protected fun x(t: Traffic, slot: Long) = 2 * d + (width - 4 * d) * (slot - t.now + t.slots - 1) / (t.slots - 1)
}

/** The last minute, for the row of a website: always as high, and always there. */
@SuppressLint("ViewConstructor")
class Live(context: Context) : Lines(context, 22) {
    init { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }
    override fun onDraw(c: Canvas) {
        val t = traffic
        val by = t?.points?.associateBy { it.slot } ?: emptyMap()
        val most = max(1, t?.points?.maxOfOrNull { max(it.received, it.sent) } ?: 0)
        // sent is a little lower, so that both show where they are equal
        for ((color, of, low) in listOf(Triple(R.color.sent, Traffic.Point::sent, 0), Triple(R.color.received, Traffic.Point::received, 3))) {
            line.color = context.getColor(color)
            val bottom = height - (1.5f + low) * d
            if (t == null) { c.drawLine(2 * d, bottom, width - 2 * d, bottom, line); continue }
            val path = Path()
            for (i in 0 until t.slots) {
                val slot = t.now - t.slots + 1 + i
                val y = bottom - (height - 6 * d) * (by[slot]?.let(of) ?: 0) / most
                if (i == 0) path.moveTo(x(t, slot), y) else path.lineTo(x(t, slot), y)
            }
            c.drawPath(path, line)
        }
    }
}

/** The last hour of what a website received, or of what it sent, on a scale of its own, with gaps where it wasn't connected. A finger on it reads one moment. */
@SuppressLint("ViewConstructor")
class Chart(context: Context, private val what: String, private val color: Int, private val of: (Traffic.Point) -> Long, private val tell: (time: String, size: String) -> Unit) : Lines(context, 72) {
    private var touched: Long? = null
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val hair = Paint().apply { color = context.getColor(R.color.line); strokeWidth = d }
    private val ink = Paint().apply { color = context.getColor(R.color.soft); strokeWidth = d }

    override fun set(t: Traffic) { super.set(t); contentDescription = "$what in the last hour: ${context.size(t.sum(of))}"; say() }
    private fun say() {
        val t = traffic ?: return
        val at = touched
        if (at == null) tell("Last hour", context.size(t.sum(of)))
        else tell(DateFormat.getTimeFormat(context).format(Date(at * t.seconds * 1000)), context.size(t.points.find { it.slot == at }?.let(of) ?: 0))
    }
    override fun onDraw(c: Canvas) {
        val t = traffic ?: return
        val top = 4 * d; val bottom = height - 4 * d
        val most = max(1, t.points.maxOfOrNull(of) ?: 0)
        c.drawLine(0f, bottom, width.toFloat(), bottom, hair)
        line.color = context.getColor(color); fill.color = line.color
        val path = Path(); var last = -9L
        for ((i, p) in t.points.withIndex()) {
            val y = bottom - (bottom - top) * of(p) / most
            if (p.slot == last + 1) path.lineTo(x(t, p.slot), y) else path.moveTo(x(t, p.slot), y)
            // alone between two gaps: a line of one point is too small to see
            if (p.slot != last + 1 && t.points.getOrNull(i + 1)?.slot != p.slot + 1) c.drawCircle(x(t, p.slot), y, 2 * d, fill)
            last = p.slot
        }
        c.drawPath(path, line)
        touched?.let { c.drawLine(x(t, it), top, x(t, it), bottom, ink) }
    }
    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        val t = traffic ?: return false
        touched = if (e.action == MotionEvent.ACTION_UP || e.action == MotionEvent.ACTION_CANCEL) null
            else (t.now - t.slots + 1 + ((e.x - 2 * d) / (width - 4 * d) * (t.slots - 1)).toLong()).coerceIn(t.now - t.slots + 1, t.now)
        invalidate(); say()
        return true
    }
}
