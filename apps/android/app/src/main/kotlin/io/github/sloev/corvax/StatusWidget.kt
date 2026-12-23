package io.github.sloev.corvax

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.widget.RemoteViews

/**
 * CORVAX's icon with a colored dot, for the home screen. A widget, because Android has no way to draw on the real icon:
 * apps that swap it can lose it from the home screen.
 */
class StatusWidget : AppWidgetProvider() {
    override fun onUpdate(c: Context, m: AppWidgetManager, ids: IntArray) = draw(c, m, ids)

    companion object {
        private fun me(c: Context) = ComponentName(c, StatusWidget::class.java)
        private fun draw(c: Context, m: AppWidgetManager, ids: IntArray) {
            val (health, what) = Health.of(Core.status())
            m.updateAppWidget(ids, RemoteViews(c.packageName, R.layout.widget).apply {
                setImageViewResource(R.id.dot, health.icon)
                setContentDescription(R.id.widget, "CORVAX: $what")
                setOnClickPendingIntent(R.id.widget, NodeService.open(c))
            })
        }
        fun update(c: Context) {
            val m = c.getSystemService(AppWidgetManager::class.java) ?: return
            val ids = m.getAppWidgetIds(me(c))
            if (ids.isNotEmpty()) draw(c, m, ids)
        }
        fun missing(c: Context): Boolean { val m = c.getSystemService(AppWidgetManager::class.java) ?: return false; return m.isRequestPinAppWidgetSupported && m.getAppWidgetIds(me(c)).isEmpty() }
        /** Android asks the user where to put it. */
        fun add(c: Context) { c.getSystemService(AppWidgetManager::class.java)?.requestPinAppWidget(me(c), null, null) }
    }
}
