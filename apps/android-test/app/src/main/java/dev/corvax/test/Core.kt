package dev.corvax.test

import android.content.Context

/** The Rust half (rust/src/android.rs). */
object Core {
    init { System.loadLibrary("corvax_test") }
    /** `context` must be the application's, since Rust keeps it. Returns "" or what went wrong. */
    @JvmStatic external fun start(context: Context, dir: String): String
    /** JSON, or "" before the start. */
    @JvmStatic external fun status(): String
    @JvmStatic external fun note(what: String)
    @JvmStatic external fun networkChanged(what: String)
}
