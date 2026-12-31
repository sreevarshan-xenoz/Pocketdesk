package dev.pocketdesk.android.nfc

import android.app.Activity
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.nfc.NdefMessage
import android.nfc.NfcAdapter
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.widget.Toast
import androidx.core.content.IntentCompat
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.R
import dev.pocketdesk.android.automation.AutomationRule
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.notify.PhoneLink
import dev.pocketdesk.android.shortcuts.DeckWidgetPlan
import dev.pocketdesk.android.shortcuts.ShortcutPlan
import dev.pocketdesk.android.shortcuts.Shortcuts
import dev.pocketdesk.android.shortcuts.WidgetAsk
import dev.pocketdesk.android.ui.Deck
import dev.pocketdesk.android.ui.PowerAction
import dev.pocketdesk.android.ui.PowerOutcome
import dev.pocketdesk.android.ui.PowerReply
import dev.pocketdesk.android.ui.linkFromAway
import dev.pocketdesk.android.ui.plainErrorText
import dev.pocketdesk.android.wake.Waker

/**
 * The phone touched one of Pocketdesk's tags: Android starts this, which shows nothing itself, and
 * it does what the phone keeps for that tag. Exported, for Android's sake: an app in front
 * that has read a tag's number can do what that tag does, as whoever holds the tag can.
 */
class TagActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Recents replays the intent: that is no touch.
        val replayed = savedInstanceState != null || intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (!replayed) runCatching { touched(intent) }.onFailure { Log.w(TAG, "A tag was not read", it) }
        finish()
    }

    private fun touched(intent: Intent) {
        // Android reads no tag on a locked phone; should one do, nothing is done.
        if (getSystemService(KeyguardManager::class.java).isKeyguardLocked) return
        val id = idIn(intent) ?: return
        val tag = TagStore.tags(this).firstOrNull { it.id == id }
        if (tag == null) {
            Toast.makeText(this, R.string.nfc_not_ours, Toast.LENGTH_LONG).show()
            return
        }
        val now = SystemClock.elapsedRealtime()
        if (NfcTags.sameTouch(last, id, now)) return
        last = id to now
        val host = TagStore.host(this, tag)
        host?.let { TagStore.follow(this, tag, it.address) }
        when {
            host == null -> Toast.makeText(this, R.string.shortcut_not_saved, Toast.LENGTH_LONG).show()
            tag.does == TagDoes.SCREEN ->
                startActivity(Shortcuts.intent(this, ShortcutPlan.Kind.CONNECT, host.address))
            else -> sendBroadcast(
                Intent(this, TagReceiver::class.java)
                    .putExtra(TagReceiver.EXTRA_ID, id)
                    .addFlags(Intent.FLAG_RECEIVER_FOREGROUND),
            )
        }
    }

    private fun idIn(intent: Intent): String? {
        if (intent.action != NfcAdapter.ACTION_NDEF_DISCOVERED) return null
        val messages =
            IntentCompat.getParcelableArrayExtra(intent, NfcAdapter.EXTRA_NDEF_MESSAGES, NdefMessage::class.java)
        return TagWriter.idIn(messages.orEmpty().filterIsInstance<NdefMessage>())
    }

    private companion object {
        const val TAG = "NfcTag"

        /** The last touch that did something: the tag's id, and when. */
        var last: Pair<String, Long>? = null
    }
}

/** What a tag asks of its computer with nothing on screen, under a broadcast's own time. Not exported. */
class TagReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        val tag = TagStore.tags(app).firstOrNull { it.id == intent.getStringExtra(EXTRA_ID) } ?: return
        val host = TagStore.host(app, tag) ?: return
        val name = HostStore.shownName(app, host.address)
        // Away from home the computer is there over the internet only. The link is brought up as other
        // apps' presses may (AutomationRule): it is taken from no computer, nor the background's.
        val link = {
            val own = PhoneLink.target(app)?.let { it.address to it.controlPort }
            val to = host.address to host.controlPort
            if (AutomationRule.link(RustCore.controlPeer(), to, own) == AutomationRule.Link.CONNECT) {
                linkFromAway(app, host.address, host.controlPort)
            }
            ""
        }
        val late = { say(app, name, app.getString(R.string.deck_widget_no_answer)) }
        WidgetAsk.bounded(this, "nfc-tag", onTimeout = late) {
            if (tag.does == TagDoes.WAKE) return@bounded toast(app, wake(app, host, name))
            WidgetAsk.ask(app) { runCatching(link) }
            val label = if (tag.does == TagDoes.BUTTON) tag.button.orEmpty() else name
            say(app, label, runCatching { carryOut(app, host, tag) }.getOrElse { app.plainErrorText(it.message) })
        }
    }

    private fun wake(app: Context, host: HostStore.Host, name: String): String {
        if (!Waker.canWake(Waker.planFor(app, host.address))) return app.getString(R.string.shortcut_no_wake, name)
        val sent = WidgetAsk.ask(app) { Waker.wake(app, host.address).map { "" } }
        val why = sent.exceptionOrNull() ?: return app.getString(R.string.wake_sent, name)
        return app.getString(R.string.deck_widget_said, name, app.plainErrorText(why.message))
    }

    /** Do it; how it went, in words. */
    private fun carryOut(app: Context, host: HostStore.Host, tag: NfcTag): String = when (tag.does) {
        TagDoes.SLEEP -> {
            val asked = WidgetAsk.ask(app) {
                RustCore.sendPowerCommand(host.address, host.controlPort, PowerAction.SLEEP.wire)
            }
            when (val said = PowerReply.read(asked.getOrThrow())) {
                PowerOutcome.Done -> app.getString(R.string.nfc_sleeping)
                PowerOutcome.Silent -> app.getString(R.string.power_silent)
                is PowerOutcome.Refused -> app.plainErrorText(said.why)
            }
        }
        TagDoes.BUTTON -> press(app, host, tag)
        TagDoes.SCREEN, TagDoes.WAKE -> ""
    }

    private fun press(app: Context, host: HostStore.Host, tag: NfcTag): String {
        val listed = WidgetAsk.ask(app) { RustCore.listDeck(host.address, host.controlPort) }.getOrThrow()
        // Its place in the deck may have changed since the tag was written.
        val button = NfcTags.button(Deck.parse(listed), tag) ?: return app.getString(R.string.nfc_no_button)
        val answer = WidgetAsk.ask(app) { RustCore.pressDeck(host.address, host.controlPort, button.index, button.label) }
        val outcome = Deck.outcome(answer.getOrThrow())
        return when (DeckWidgetPlan.said(outcome)) {
            DeckWidgetPlan.Said.Done -> app.getString(R.string.deck_done)
            DeckWidgetPlan.Said.Waiting -> app.getString(R.string.deck_waiting)
            DeckWidgetPlan.Said.Started -> app.getString(R.string.deck_steps_started)
            DeckWidgetPlan.Said.Stopped -> app.getString(R.string.deck_steps_stopped)
            else -> app.plainErrorText(outcome.reason)
        }
    }

    private fun say(app: Context, what: String, words: String) =
        toast(app, app.getString(R.string.deck_widget_said, what, words))

    private fun toast(app: Context, words: String) {
        Handler(Looper.getMainLooper()).post { Toast.makeText(app, words, Toast.LENGTH_LONG).show() }
    }

    companion object {
        const val EXTRA_ID = "id"
    }
}
