package dev.pocketdesk.android.shortcuts

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.util.SizeF
import android.view.View
import android.widget.RemoteViews
import androidx.core.content.edit
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.ui.Deck
import dev.pocketdesk.android.ui.plainErrorText
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

/**
 * Home-screen widget (G3): the last computer's first six deck buttons
 * (F1), each pressed from the home screen, with a line saying what the
 * last press did. ↻ asks for the buttons again; [DeckWidgetPlan] decides.
 */
class DeckWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        list(context, DeckWidgetPlan.Why.Period)
    }

    // Resized: its labels' lines by the new height, from what is kept, asking nothing.
    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) {
        redraw(context, manager, intArrayOf(id))
    }

    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_REFRESH -> list(context, DeckWidgetPlan.Why.Refresh)
            ACTION_FOLLOW -> list(context, DeckWidgetPlan.Why.Follow)
            ACTION_PRESS -> press(
                context,
                intent.getStringExtra(EXTRA_COMPUTER),
                intent.getIntExtra(EXTRA_INDEX, -1),
                intent.getStringExtra(EXTRA_LABEL).orEmpty(),
            )
            else -> super.onReceive(context, intent)
        }
    }

    private fun list(context: Context, why: DeckWidgetPlan.Why) {
        val app = context.applicationContext
        val host = HostStore.lastHost(app) ?: return redrawAll(app)
        val key = keyOf(app, host)
        val kept = Kept.read(app, key)
        if (!DeckWidgetPlan.askList(why, kept.json != null || kept.failed)) return redrawAll(app)
        val ask = generation.incrementAndGet()
        showAsking(app, app.getString(R.string.deck_loading))
        val noAnswer = {
            val newest = synchronized(generation) {
                (generation.get() == ask).also { newest ->
                    if (newest) {
                        Kept.failed(app, key, app.getString(R.string.deck_failed, app.getString(R.string.deck_widget_no_answer)))
                        asking = null
                    }
                }
            }
            if (newest) redrawAll(app)
        }
        WidgetAsk.bounded(this, "deck-widget-list", onTimeout = noAnswer) {
            val answer = WidgetAsk.ask(app) { RustCore.listDeck(host.address, host.controlPort) }
            val json = answer.getOrNull()?.takeIf { runCatching { Deck.parse(it) }.isSuccess }
            val why = app.plainErrorText(answer.exceptionOrNull()?.message)
            // Only the newest ask keeps what it heard, checked and written at once.
            val kept = synchronized(generation) {
                if (generation.get() != ask) return@bounded
                asking = null
                if (json != null) {
                    Kept.save(app, key, json)
                } else {
                    Kept.failed(app, key, app.getString(R.string.deck_failed, why))
                }
            }
            // The last computer changed meanwhile (AZ2 review: paired, its key
            // is its paired id now): its own list is asked, not left loading,
            // by a broadcast of its own, as this receiver's async is spent.
            if (!kept) return@bounded follow(app)
            redrawAll(app)
        }
    }

    private fun press(context: Context, drawnFor: String?, index: Int, label: String) {
        val app = context.applicationContext
        val host = HostStore.lastHost(app) ?: return redrawAll(app)
        val key = keyOf(app, host)
        // A button drawn for one computer never presses another's (G3 review),
        // one saved at its old address included (AZ2): the last computer
        // changed since, so its own list is asked and drawn instead.
        if (!DeckWidgetPlan.keeps(drawnFor, key)) return list(app, DeckWidgetPlan.Why.Follow)
        // A press still running is not sent again.
        if (index < 0 || label.isBlank() || !pressing.add(index)) return
        showAsking(app, app.getString(R.string.deck_widget_said, label, app.getString(R.string.deck_loading)))
        val noAnswer = {
            if (index in pressing) {
                asking = null
                line(app, key, app.getString(R.string.deck_widget_said, label, app.getString(R.string.deck_widget_no_answer)))
            }
        }
        WidgetAsk.bounded(this, "deck-widget-press", onEnd = { pressing.remove(index) }, onTimeout = noAnswer) {
            val answer = WidgetAsk.ask(app) { RustCore.pressDeck(host.address, host.controlPort, index, label) }
            val outcome = answer.mapCatching { Deck.outcome(it) }.getOrNull()
            val words = when (DeckWidgetPlan.said(outcome)) {
                DeckWidgetPlan.Said.Done -> app.getString(R.string.deck_done)
                DeckWidgetPlan.Said.Waiting -> app.getString(R.string.deck_waiting)
                DeckWidgetPlan.Said.Started -> app.getString(R.string.deck_steps_started)
                DeckWidgetPlan.Said.Stopped -> app.getString(R.string.deck_steps_stopped)
                DeckWidgetPlan.Said.Refused -> app.plainErrorText(outcome?.reason)
                DeckWidgetPlan.Said.Failed -> app.plainErrorText(answer.exceptionOrNull()?.message)
            }
            asking = null
            line(app, key, app.getString(R.string.deck_widget_said, label, words))
        }
    }

    /** The last computer's list and line, kept between draws. */
    private class Kept(val json: String?, val failed: Boolean, val line: String?) {
        companion object {
            private const val FILE = "deck_widget"
            private const val KEY_FOR = "for"
            private const val KEY_JSON = "json"
            private const val KEY_FAILED = "failed"
            private const val KEY_LINE = "line"

            private fun prefs(ctx: Context) = ctx.getSharedPreferences(FILE, Context.MODE_PRIVATE)

            @Synchronized
            fun read(ctx: Context, lastComputer: String?): Kept {
                val p = prefs(ctx)
                val listFor = p.getString(KEY_FOR, null)
                if (!DeckWidgetPlan.keeps(listFor, lastComputer)) {
                    // Another computer's list goes, so its buttons never press
                    // this one's; with none left, it goes too (AZ2).
                    if (DeckWidgetPlan.forgets(listFor, lastComputer)) p.edit { clear() }
                    return Kept(null, false, null)
                }
                // A list that no longer reads counts as a failure, so it is asked again.
                val json = p.getString(KEY_JSON, null)
                val readable = json?.takeIf { runCatching { Deck.parse(it) }.isSuccess }
                val failed = p.getBoolean(KEY_FAILED, false) || (json != null && readable == null)
                return Kept(readable, failed, p.getString(KEY_LINE, null))
            }

            /** Keep [json] for [computer] while it is the last one; whether it was. */
            @Synchronized
            fun save(ctx: Context, computer: String, json: String): Boolean {
                if (!last(ctx, computer)) return false
                store(ctx, computer, json)
                return true
            }

            private fun store(ctx: Context, computer: String, json: String) = prefs(ctx).edit {
                putString(KEY_FOR, computer)
                putString(KEY_JSON, Deck.toKeep(json))
                putBoolean(KEY_FAILED, false)
                remove(KEY_LINE)
            }

            /** Whether [computer] is still the last one: a late answer for another never writes. */
            private fun last(ctx: Context, computer: String) =
                HostStore.lastHost(ctx)?.let { keyOf(ctx, it) } == computer

            /** Mark [computer]'s ask failed while it is the last one; whether it was. */
            @Synchronized
            fun failed(ctx: Context, computer: String, line: String): Boolean {
                if (!last(ctx, computer)) return false
                val p = prefs(ctx)
                p.edit {
                    if (p.getString(KEY_FOR, null) != computer) {
                        clear()
                        putString(KEY_FOR, computer)
                    }
                    putBoolean(KEY_FAILED, true)
                    putString(KEY_LINE, line)
                }
                return true
            }

            /** Forget the list kept for [computer]. */
            @Synchronized
            fun forget(ctx: Context, computer: String) {
                val p = prefs(ctx)
                if (p.getString(KEY_FOR, null) == computer) p.edit { clear() }
            }

            @Synchronized
            fun line(ctx: Context, computer: String, line: String) {
                if (!last(ctx, computer)) return
                val p = prefs(ctx)
                p.edit {
                    if (p.getString(KEY_FOR, null) != computer) {
                        clear()
                        putString(KEY_FOR, computer)
                    }
                    putString(KEY_LINE, line)
                }
            }
        }
    }

    companion object {
        private const val ACTION_REFRESH = "dev.pocketdesk.android.action.DECK_WIDGET_REFRESH"
        private const val ACTION_FOLLOW = "dev.pocketdesk.android.action.DECK_WIDGET_FOLLOW"
        private const val ACTION_PRESS = "dev.pocketdesk.android.action.DECK_WIDGET_PRESS"
        private const val EXTRA_COMPUTER = "computer"
        private const val EXTRA_INDEX = "index"
        private const val EXTRA_LABEL = "label"

        /** The newest list ask in this process: only it keeps what it heard. */
        private val generation = AtomicLong()

        /**
         * What an ask under way says on the line ("Asking the computer…"),
         * in memory only: a process that dies mid-ask leaves nothing stuck
         * (G3 review).
         */
        @Volatile
        private var asking: String? = null

        /** The buttons whose press is running. */
        private val pressing: MutableSet<Int> = ConcurrentHashMap.newKeySet()

        private val SLOT_IDS = intArrayOf(
            R.id.widget_deck_b0, R.id.widget_deck_b1, R.id.widget_deck_b2,
            R.id.widget_deck_b3, R.id.widget_deck_b4, R.id.widget_deck_b5,
        )

        /** Each slot's label, inside its tile (I2). */
        private val LABEL_IDS = intArrayOf(
            R.id.widget_deck_b0_label, R.id.widget_deck_b1_label, R.id.widget_deck_b2_label,
            R.id.widget_deck_b3_label, R.id.widget_deck_b4_label, R.id.widget_deck_b5_label,
        )

        /**
         * The deck sheet's list (F1), kept for the widget too. An open deck
         * with pages hears it every 2 s (BF5): one the widget already shows
         * changes nothing.
         */
        fun keep(context: Context, computer: String, json: String) {
            val app = context.applicationContext
            val host = HostStore.lastHost(app)?.takeIf { it.address == computer } ?: return
            synchronized(generation) {
                val kept = Kept.read(app, keyOf(app, host))
                val shown = asking == null && !kept.failed && kept.line == null
                if (shown && kept.json == Deck.toKeep(json)) return
                generation.incrementAndGet()
                // An ask it overtakes would leave "Loading" over it (AZ2 review).
                asking = null
                Kept.save(app, keyOf(app, host), json)
            }
            redrawAll(app)
        }

        /**
         * A computer was removed: the list kept for it goes, unless another
         * of its cards is still saved (AZ2 review: a computer never paired,
         * saved later at its address, would show its list and its error).
         * [removed] is its [keyOf] from before it was removed.
         */
        fun forgetRemoved(context: Context, removed: String) {
            val app = context.applicationContext
            if (HostStore.hosts(app).any { keyOf(app, it) == removed }) return
            Kept.forget(app, removed)
            redrawAll(app)
        }

        /** Whose list the widget keeps for [host] (AZ2): its paired id once paired. */
        private fun keyOf(ctx: Context, host: HostStore.Host): String =
            DeckWidgetPlan.computerKey(host.address, HostStore.pairedDesktopId(ctx, host.address))

        /** The last computer may have changed: ask once when it was never asked. */
        fun follow(context: Context) {
            context.sendBroadcast(Intent(context, DeckWidget::class.java).setAction(ACTION_FOLLOW))
        }

        private fun showAsking(app: Context, text: String) {
            asking = text
            redrawAll(app)
        }

        private fun line(app: Context, computer: String, text: String) {
            Kept.line(app, computer, text)
            redrawAll(app)
        }

        private fun redrawAll(app: Context) {
            val manager = AppWidgetManager.getInstance(app) ?: return
            val ids = manager.getAppWidgetIds(ComponentName(app, DeckWidget::class.java))
            if (ids.isNotEmpty()) redraw(app, manager, ids)
        }

        private fun broadcast(context: Context, code: Int, intent: Intent): PendingIntent =
            PendingIntent.getBroadcast(
                context,
                code,
                intent.setClass(context, DeckWidget::class.java),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )

        /** Draw every deck widget from what is kept, asking nothing. */
        fun redraw(context: Context, manager: AppWidgetManager, ids: IntArray) {
            val host = HostStore.lastHost(context)
            val key = host?.let { keyOf(context, it) }
            val kept = Kept.read(context, key)
            val buttons = kept.json?.let { runCatching { Deck.parse(it) }.getOrNull() }
            fun views(lines: Int) = draw(context, lines, host, key, kept, buttons)
            val scale = context.resources.configuration.fontScale
            // Two lines to a label where they fit: by the widget's real size
            // on Android 12+, else by the height the launcher gives.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                val both = RemoteViews(
                    mapOf(
                        SizeF(1f, 1f) to views(1),
                        SizeF(1f, DeckWidgetPlan.twoLinesFromDp(scale).toFloat()) to views(2),
                    ),
                )
                manager.updateAppWidget(ids, both)
                return
            }
            val portrait = context.resources.configuration.orientation != Configuration.ORIENTATION_LANDSCAPE
            for (id in ids) {
                val options = manager.getAppWidgetOptions(id)
                val height = StateWidgetPlan.heightDp(
                    portrait,
                    minHeightDp = options?.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT) ?: 0,
                    maxHeightDp = options?.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT) ?: 0,
                )
                manager.updateAppWidget(id, views(DeckWidgetPlan.labelLines(height, scale)))
            }
        }

        private fun draw(
            context: Context,
            lines: Int,
            host: HostStore.Host?,
            key: String?,
            kept: Kept,
            buttons: List<Deck.Button>?,
        ): RemoteViews {
            val views = RemoteViews(context.packageName, R.layout.widget_deck)
            LABEL_IDS.forEach { views.setInt(it, "setMaxLines", lines) }
            views.setTextViewText(
                R.id.widget_deck_host,
                host?.let { HostStore.shownName(context, it.address) } ?: context.getString(R.string.tile_no_computer),
            )
            val line = asking?.takeIf { host != null } ?: kept.line ?: when {
                host == null -> context.getString(R.string.widget_open)
                buttons == null -> context.getString(R.string.deck_loading)
                buttons.isEmpty() -> context.getString(R.string.deck_none)
                else -> null
            }
            views.setTextViewText(R.id.widget_deck_line, line.orEmpty())
            views.setViewVisibility(R.id.widget_deck_line, if (line == null) View.GONE else View.VISIBLE)
            DeckWidgetPlan.slots(buttons.orEmpty()).forEachIndexed { slot, button ->
                val id = SLOT_IDS[slot]
                if (button == null || host == null) {
                    views.setViewVisibility(id, View.INVISIBLE)
                } else {
                    views.setViewVisibility(id, View.VISIBLE)
                    views.setTextViewText(LABEL_IDS[slot], button.label)
                    // What the button does, as on the deck sheet (I2).
                    views.setTextViewCompoundDrawables(LABEL_IDS[slot], 0, Deck.iconRes(button.kind), 0, 0)
                    views.setContentDescription(id, button.label)
                    views.setOnClickPendingIntent(
                        id,
                        broadcast(
                            context,
                            1 + slot,
                            Intent(ACTION_PRESS)
                                .putExtra(EXTRA_COMPUTER, key)
                                .putExtra(EXTRA_INDEX, button.index)
                                .putExtra(EXTRA_LABEL, button.label),
                        ),
                    )
                }
            }
            views.setViewVisibility(R.id.widget_deck_refresh, if (host == null) View.GONE else View.VISIBLE)
            views.setOnClickPendingIntent(R.id.widget_deck_refresh, broadcast(context, 0, Intent(ACTION_REFRESH)))
            // With no computer saved, a tap opens the app to add one.
            if (host == null) {
                views.setOnClickPendingIntent(
                    R.id.widget_deck_root,
                    PendingIntent.getActivity(
                        context,
                        0,
                        Shortcuts.connectLast(context),
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                    ),
                )
            }
            return views
        }
    }
}
