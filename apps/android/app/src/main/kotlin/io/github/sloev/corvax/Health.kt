package io.github.sloev.corvax

import org.json.JSONObject

/** How the websites are doing, in one color: on the home screen, in the notification and at the top of the app. */
enum class Health(val color: Int, val icon: Int) {
    ALL(R.color.good, R.drawable.dot_all), SOME(R.color.some, R.drawable.dot_some), NONE(R.color.bad, R.drawable.dot_none),
    /** Paused, or no website is open. That is nothing to worry about, so it isn't red. */
    IDLE(R.color.soft, R.drawable.dot_idle);

    companion object {
        /** Counts the websites that are open now: one that isn't open has nothing to be connected to. And what to call it. */
        fun of(status: String): Pair<Health, String> {
            if (status.isEmpty()) return IDLE to "Not running"
            val g = JSONObject(status).getJSONArray("grants")
            val open = (0 until g.length()).map { g.getJSONObject(it) }.filter { it.getBoolean("open") }
            val good = open.count { !it.isNull("path") }
            return when {
                g.length() == 0 -> IDLE to "No websites yet"
                open.isEmpty() -> IDLE to "No website is open"
                good == open.size -> ALL to if (good == 1) "Connected" else "All $good are connected"
                good == 0 -> NONE to "Not connected"
                else -> SOME to "$good of ${open.size} are connected"
            }
        }
    }
}
