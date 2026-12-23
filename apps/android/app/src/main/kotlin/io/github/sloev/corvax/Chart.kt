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

/** The last hour of one website: received and sent as two lines on one scale, with gaps where it wasn't connected. */
@SuppressLint("ViewConstructor")
class Chart(context: Context, private val grant: String, private val tell: (Chart) -> Unit) : View(context) {
    private class Point(val slot: Long, val received: Long, val sent: Long)
    private var points = emptyList<Point>()
    private var now = 0L
    private var slots = 120
    private var seconds = 30
    /** The slot under the finger. */
    private var touched: Long? = null
    private val d = resources.displayMetrics.density
    private val s = d * resources.configuration.fontScale
    private val line = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeWidth = 2 * d; strokeJoin = Paint.Join.ROUND; strokeCap = Paint.Cap.ROUND }
    private val dot = Paint(Paint.ANTI_ALIAS_FLAG)
    private val hair = Paint().apply { color = context.getColor(R.color.line); strokeWidth = d }
    private val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = context.getColor(R.color.soft); textSize = 12 * s }

    fun set(traffic: JSONObject) {
        now = traffic.getLong("now"); slots = traffic.getInt("slots"); seconds = traffic.getInt("seconds")
        val p = traffic.getJSONObject("grants").optJSONArray(grant)
        points = if (p == null) emptyList() else (0 until p.length()).map { i -> p.getJSONArray(i).let { Point(it.getLong(0), it.getLong(1), it.getLong(2)) } }
        contentDescription = "Traffic in the last hour. $received received, $sent sent"
        invalidate(); tell(this)
    }
    private fun size(n: Long): String = Formatter.formatShortFileSize(context, n)
    private val at get() = touched?.let { t -> points.find { it.slot == t } ?: Point(t, 0, 0) }
    val received get() = size(at?.received ?: points.sumOf { it.received })
    val sent get() = size(at?.sent ?: points.sumOf { it.sent })
    val time get() = touched?.let { DateFormat.getTimeFormat(context).format(Date(it * seconds * 1000)) } ?: "Last hour"

    override fun onMeasure(w: Int, h: Int) = setMeasuredDimension(MeasureSpec.getSize(w), (72 * d + 20 * s).toInt())
    private fun x(slot: Long) = 5 * d + (width - 10 * d) * (slot - now + slots - 1) / (slots - 1)
    override fun onDraw(c: Canvas) {
        val top = 16 * s; val bottom = height - 20 * s
        val most = max(1, points.maxOfOrNull { max(it.received, it.sent) } ?: 0)
        c.drawLine(0f, bottom, width.toFloat(), bottom, hair); c.drawLine(0f, top, width.toFloat(), top, hair)
        c.drawText("${size(most / seconds)}/s", 0f, top - 4 * s, ink)
        c.drawText("1 hour ago", 0f, height - 4 * s, ink)
        c.drawText("now", width - ink.measureText("now"), height - 4 * s, ink)
        // sent is wider and below, so that both show where they are equal
        for ((color, of, wide) in listOf(Triple(R.color.sent, Point::sent, 5f), Triple(R.color.received, Point::received, 2f))) {
            line.color = context.getColor(color); line.strokeWidth = wide * d
            dot.color = line.color
            val path = Path(); var last = -9L
            for ((i, p) in points.withIndex()) {
                val y = bottom - (bottom - top) * of(p) / most
                if (p.slot == last + 1) path.lineTo(x(p.slot), y) else path.moveTo(x(p.slot), y)
                // alone between two gaps: a line of one point is too small to see
                if (p.slot != last + 1 && points.getOrNull(i + 1)?.slot != p.slot + 1) c.drawCircle(x(p.slot), y, (2 + wide / 2) * d, dot)
                last = p.slot
            }
            c.drawPath(path, line)
        }
        touched?.let { c.drawLine(x(it), top, x(it), bottom, ink) }
    }
    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        touched = if (e.action == MotionEvent.ACTION_UP || e.action == MotionEvent.ACTION_CANCEL) null
            else (now - slots + 1 + ((e.x - 5 * d) / (width - 10 * d) * (slots - 1)).toLong()).coerceIn(now - slots + 1, now)
        invalidate(); tell(this)
        return true
    }
}
