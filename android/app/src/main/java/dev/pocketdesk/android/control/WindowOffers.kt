package dev.pocketdesk.android.control

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.os.SystemClock
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.R
import dev.pocketdesk.android.shortcuts.ShortcutPlan
import dev.pocketdesk.android.shortcuts.Shortcuts

/**
 * The computer's window in front, offered to this phone: a notification
 * that opens a session with that window alone. Tapped, the window waits here
 * for the session's picture ([wanted]), and the session's screen takes it.
 */
object WindowOffers {
    /** The window a tapped offer asks for: [window] of the computer at [host], since [at]. */
    data class Wanted(val host: String, val window: String, val at: Long)

    /** The offer tapped last, until the session shows it. */
    var wanted by mutableStateOf<Wanted?>(null)

    /** How long a tapped offer waits for its session's picture: one that
     *  comes later was opened for something else. */
    private const val WAITS_MS = 2 * 60_000L

    /** The window the session with [host] should show now, or null. */
    fun of(wanted: Wanted?, host: String, now: Long): String? =
        wanted?.takeIf { it.host == host && now - it.at in 0..WAITS_MS }?.window

    /** Note that the owner tapped the offer of [window] of [host]. */
    fun tapped(host: String, window: String) {
        wanted = Wanted(host, window, SystemClock.elapsedRealtime())
    }

    /** The session that would have shown [seen] has ended: a later one is opened for something else. A newer tap stays. */
    fun leave(seen: Wanted?) {
        if (seen != null && wanted === seen) wanted = null
    }

    /** Offer [window], called [title], of the computer [own]. A newer offer takes the last one's place. */
    fun offer(context: Context, own: HostStore.Host, window: String, title: String) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (window.isEmpty() || !manager.areNotificationsEnabled()) {
            Log.i(TAG, "a window the computer offered was not shown")
            return
        }
        PhoneActions.makeOpenChannel(context, manager)
        val open = Shortcuts.intent(context, ShortcutPlan.Kind.CONNECT, own.address)
            .putExtra(Shortcuts.EXTRA_WINDOW, window)
        val tap = PendingIntent.getActivity(
            context,
            REQUEST,
            open,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val computer = HostStore.shownName(context, own.address)
        val notification = Notification.Builder(context, PhoneActions.OPEN_CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_pocketdesk)
            .setContentTitle(title.ifBlank { context.getString(R.string.window_offer_untitled) })
            .setContentText(context.getString(R.string.window_offer_text, computer))
            .setContentIntent(tap)
            // A window's title can say what it holds: not on the lock screen.
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setAutoCancel(true)
            .setTimeoutAfter(PhoneActions.OPEN_OFFER_MS)
            .build()
        runCatching { manager.notify(TAG_WINDOW, REQUEST, notification) }
            .onFailure { Log.w(TAG, "could not offer the computer's window", it) }
    }

    private const val TAG = "WindowOffers"
    private const val TAG_WINDOW = "window-offer"
    private const val REQUEST = 0x5746
}
