package dev.corvax.node

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import android.util.Base64
import android.webkit.JavascriptInterface
import java.io.File
import java.io.FileOutputStream
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

/**
 * Where the FILES view saves (window.CorvaxFiles): an Android WebView can't download blob: URLs, so the page hands
 * each checked 1 MiB block to this bridge, which writes it in place. Android 10+: Downloads/CORVAX (MediaStore, kept
 * pending until complete). Older: the app's own Downloads folder. Only the UI WebView, locked to the node's homepage,
 * gets this object.
 */
class Files(private val ctx: Context) {
    private class Open(val uri: Uri?, val file: File?, val fd: ParcelFileDescriptor, val out: FileOutputStream)
    private val open = ConcurrentHashMap<String, Open>()
    private val next = AtomicLong(1)

    @JavascriptInterface
    fun open(path: String, mime: String, size: Double): String {
        return runCatching {
            val parts = path.split('/').map { it.replace(Regex("[\\u0000-\\u001f\\\\:*?\"<>|]"), "_").trim() }.filter { it.isNotEmpty() && it != "." && it != ".." }
            val name = parts.lastOrNull() ?: "file"
            val sub = parts.dropLast(1).joinToString("/")
            val id = next.getAndIncrement().toString()
            if (Build.VERSION.SDK_INT >= 29) {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, name)
                    put(MediaStore.Downloads.MIME_TYPE, mime.ifEmpty { "application/octet-stream" })
                    put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/CORVAX" + (if (sub.isEmpty()) "" else "/$sub"))
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val uri = ctx.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return ""
                val fd = ctx.contentResolver.openFileDescriptor(uri, "rw") ?: return ""
                open[id] = Open(uri, null, fd, FileOutputStream(fd.fileDescriptor))
            } else {
                val dir = File(ctx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), sub).apply { mkdirs() }
                var file = File(dir, name)
                var i = 2
                while (file.exists()) { file = File(dir, name.substringBeforeLast('.') + " ($i)" + (if (name.contains('.')) "." + name.substringAfterLast('.') else "")); i++ }
                val fd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_CREATE or ParcelFileDescriptor.MODE_READ_WRITE)
                open[id] = Open(null, file, fd, FileOutputStream(fd.fileDescriptor))
            }
            Trace.log("files: saving $name (${size.toLong()} B)")
            id
        }.getOrElse { Trace.log("files: can't create $path: ${it.message}"); "" }
    }

    @JavascriptInterface
    fun write(id: String, pos: Double, base64: String): Boolean {
        val o = open[id] ?: return false
        return runCatching {
            val bytes = ByteBuffer.wrap(Base64.decode(base64, Base64.DEFAULT))
            var at = pos.toLong()
            synchronized(o) { while (bytes.hasRemaining()) at += o.out.channel.write(bytes, at) }
            true
        }.getOrElse { Trace.log("files: write failed: ${it.message}"); false }
    }

    @JavascriptInterface
    fun close(id: String): String {
        val o = open.remove(id) ?: return ""
        runCatching { o.out.flush(); o.fd.fileDescriptor.sync() }
        runCatching { o.out.close(); o.fd.close() }
        if (o.uri != null) ctx.contentResolver.update(o.uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        return o.uri?.toString() ?: o.file?.absolutePath ?: ""
    }

    @JavascriptInterface
    fun abort(id: String) {
        val o = open.remove(id) ?: return
        runCatching { o.out.close(); o.fd.close() }
        runCatching { if (o.uri != null) ctx.contentResolver.delete(o.uri, null, null) else o.file?.delete() }
    }
}
