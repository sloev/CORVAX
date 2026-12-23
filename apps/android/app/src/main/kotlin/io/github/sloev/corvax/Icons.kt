package io.github.sloev.corvax

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import kotlin.math.max

/**
 * The websites' own icons. They come from the websites themselves, which the user has allowed, and from nowhere else:
 * nobody else learns which websites the user has. Kept for a week.
 */
object Icons {
    private const val WEEK = 7L * 24 * 3600 * 1000
    private val known = ConcurrentHashMap<String, Bitmap>()
    private val asked = ConcurrentHashMap.newKeySet<String>()
    private val worker = Executors.newSingleThreadExecutor()
    /** Goes up when an icon has come. */
    @Volatile var seen = 0; private set
    private fun dir(c: Context) = File(c.cacheDir, "icons").apply { mkdirs() }

    /** The icon of a page, or null for now, or for good if it has none that Android can draw. */
    fun of(context: Context, id: String, page: String): Bitmap? {
        known[id]?.let { return it }
        // once each time the app runs
        if (asked.add(id)) worker.execute {
            val f = File(dir(context), id.filter { it.isLetterOrDigit() })
            val old = if (f.exists()) picture(f.readBytes()) else null
            val new = if (old != null && System.currentTimeMillis() - f.lastModified() < WEEK) null else runCatching { find(page) }.getOrNull()
            new?.let { b -> f.outputStream().use { b.compress(Bitmap.CompressFormat.PNG, 100, it) } }
            (new ?: old)?.let { known[id] = it; seen++ }
        }
        return null
    }
    fun forget(context: Context, id: String) { known.remove(id); worker.execute { File(dir(context), id.filter { it.isLetterOrDigit() }).delete() } }

    private fun origin(u: URL) = "${u.protocol}://${u.authority}"
    /** Read a file of this origin only, also after a redirect. */
    private fun get(start: URL, max: Int): Pair<URL, ByteArray>? {
        var u = start
        repeat(4) {
            val c = u.openConnection() as HttpURLConnection
            c.instanceFollowRedirects = false; c.connectTimeout = 10000; c.readTimeout = 10000
            try {
                if (c.responseCode in 300..399) { u = URL(u, c.getHeaderField("Location") ?: return null); if (origin(u) != origin(start)) return null }
                else if (c.responseCode != 200) return null
                else return u to c.inputStream.use { i -> val o = java.io.ByteArrayOutputStream(); val b = ByteArray(16384); while (o.size() < max) { val n = i.read(b); if (n < 0) break; o.write(b, 0, n) }; o.toByteArray() }
            } finally { c.disconnect() }
        }
        return null
    }
    private val LINK = Regex("<link\\b[^>]*>", RegexOption.IGNORE_CASE)
    private fun attribute(tag: String, name: String) = Regex("\\b$name\\s*=\\s*(?:\"([^\"]*)\"|'([^']*)'|([^\\s>]+))", RegexOption.IGNORE_CASE).find(tag)?.groupValues?.drop(1)?.firstOrNull { it.isNotEmpty() }?.replace("&amp;", "&") ?: ""
    /** The addresses of the icons that a page names, the best one first. */
    fun named(html: String): List<String> = LINK.findAll(html).map { it.value }.filter { t -> attribute(t, "rel").lowercase().split(' ').any { it == "icon" || it == "apple-touch-icon" } }
        .map { t ->
            val size = attribute(t, "sizes").substringBefore('x').substringBefore('X').toIntOrNull() ?: if ("apple" in attribute(t, "rel")) 180 else 32
            attribute(t, "href") to size
        }.filter { (h, _) -> h.isNotEmpty() && !h.substringBefore('?').endsWith(".svg", true) }
        // from 64 pixels on it is sharp; then the smallest is the best
        .sortedBy { (_, s) -> if (s >= 64) s else 10000 - s }.map { it.first }.toList()
    private fun find(page: String): Bitmap? {
        val start = URL(page.substringBefore('#'))
        if (start.protocol != "https") return null
        val (at, html) = get(start, 262144) ?: return null
        for (h in named(String(html)).take(3) + "/favicon.ico") {
            val u = runCatching { URL(at, h) }.getOrNull() ?: continue
            if (origin(u) != origin(start)) continue
            runCatching { get(u, 524288) }.getOrNull()?.let { picture(it.second) }?.let { return it }
        }
        return null
    }
    private fun picture(b: ByteArray): Bitmap? {
        val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(b, 0, b.size, o)
        if (o.outWidth !in 1..4096 || o.outHeight !in 1..4096) return null
        o.inJustDecodeBounds = false; o.inSampleSize = max(1, max(o.outWidth, o.outHeight) / 192)
        return BitmapFactory.decodeByteArray(b, 0, b.size, o)
    }
}
