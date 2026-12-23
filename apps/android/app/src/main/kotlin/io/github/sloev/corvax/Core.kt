package io.github.sloev.corvax

import android.content.Context

/** The Rust half (rust/src/lib.rs). All of it may be called while nothing runs. */
object Core {
    init { System.loadLibrary("corvax_android") }
    /** `context` must be the application's, since Rust keeps it. Returns "", "port" (taken by another app) or what went wrong. */
    @JvmStatic external fun start(context: Context, dir: String, secret: ByteArray): String
    @JvmStatic external fun stop()
    /** JSON, or "" while it isn't running. */
    @JvmStatic external fun status(): String
    /** JSON: how much went each way in the last hour. "" while it isn't running. */
    @JvmStatic external fun traffic(): String
    @JvmStatic external fun log(): String
    /** Waits up to a minute for something new. */
    @JvmStatic external fun changed(seen: Long): Long
    @JvmStatic external fun answer(id: String, allow: Boolean): Boolean
    @JvmStatic external fun remove(id: String)
    @JvmStatic external fun note(what: String)
    @JvmStatic external fun networkChanged(what: String)
    @JvmStatic external fun qr(what: String): String
}
