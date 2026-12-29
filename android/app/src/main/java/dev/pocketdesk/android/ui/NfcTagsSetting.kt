package dev.pocketdesk.android.ui

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.nfc.NfcAdapter
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.nfc.NfcTag
import dev.pocketdesk.android.nfc.NfcTags
import dev.pocketdesk.android.nfc.TagDoes
import dev.pocketdesk.android.nfc.TagStore
import dev.pocketdesk.android.nfc.TagWriter
import dev.pocketdesk.android.shortcuts.WidgetAsk
import dev.pocketdesk.android.wake.Waker
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Settings "NFC tags": the tags this phone wrote, each taken away here, and the way to set up
 * another. Nothing on a phone that has no NFC.
 */
@Composable
fun NfcTagsSetting() {
    val context = LocalContext.current
    val adapter = remember { NfcAdapter.getDefaultAdapter(context) } ?: return
    var version by remember { mutableIntStateOf(0) }
    var adding by rememberSaveable { mutableStateOf(false) }
    val resumes = rememberResumes()
    val tags = (version + resumes).let { TagStore.tags(context) }
    val on = rememberNfcOn(adapter)

    val title = stringResource(R.string.nfc_title)
    val summary = stringResource(R.string.nfc_summary)
    SettingRow(title, summary)
    tags.forEach { tag ->
        val does = tagDoes(tag.does, tag.button)
        val computer = TagStore.host(context, tag)?.let { HostStore.shownName(context, it.address) } ?: tag.address
        SettingsBlock(title, summary, does, computer) {
            ListItem(
                headlineContent = { Text(does) },
                supportingContent = { Text(computer) },
                modifier = Modifier.padding(start = 24.dp),
                trailingContent = {
                    val label = stringResource(R.string.nfc_remove_named, does, computer)
                    TextButton(
                        onClick = {
                            TagStore.remove(context, tag.id)
                            version++
                        },
                        modifier = Modifier.semantics { contentDescription = label },
                    ) { Text(stringResource(R.string.kept_remove)) }
                },
            )
        }
    }
    if (on) {
        if (tags.isNotEmpty() && resumes.let { notAllowed(adapter) }) {
            SettingLink(stringResource(R.string.nfc_not_allowed), stringResource(R.string.nfc_not_allowed_summary), true) {
                runCatching { context.startActivity(Intent(NfcAdapter.ACTION_CHANGE_TAG_INTENT_PREFERENCE)) }
            }
        }
        SettingLink(stringResource(R.string.nfc_add), null) { adding = true }
    } else {
        SettingLink(stringResource(R.string.nfc_off), stringResource(R.string.nfc_off_summary)) {
            runCatching { context.startActivity(Intent(Settings.ACTION_NFC_SETTINGS)) }
        }
    }
    if (adding) {
        NewTagDialog(adapter, on) {
            adding = false
            version++
        }
    }
}

/** Whether Android's NFC settings keep tags from Pocketdesk (Android 15). */
@Suppress("NewApi") // asked for first
private fun notAllowed(adapter: NfcAdapter): Boolean =
    Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM &&
        runCatching { adapter.isTagIntentAppPreferenceSupported && !adapter.isTagIntentAllowed }.getOrDefault(false)

/** Whether NFC is on, also as it is switched in the shade over the app. */
@Composable
private fun rememberNfcOn(adapter: NfcAdapter): Boolean {
    val context = LocalContext.current
    val resumes = rememberResumes()
    var on by remember(resumes) { mutableStateOf(adapter.isEnabled) }
    DisposableEffect(adapter, resumes) {
        val changed = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                on = adapter.isEnabled
            }
        }
        val what = IntentFilter(NfcAdapter.ACTION_ADAPTER_STATE_CHANGED)
        ContextCompat.registerReceiver(context, changed, what, ContextCompat.RECEIVER_NOT_EXPORTED)
        onDispose { context.unregisterReceiver(changed) }
    }
    return on
}

@Composable
private fun tagDoes(does: TagDoes, button: String?): String = when (does) {
    TagDoes.SCREEN -> stringResource(R.string.nfc_does_screen)
    TagDoes.WAKE -> stringResource(R.string.nfc_does_wake)
    TagDoes.SLEEP -> stringResource(R.string.nfc_does_sleep)
    TagDoes.BUTTON -> if (button == null) stringResource(R.string.nfc_does_button) else stringResource(R.string.nfc_does_button_named, button)
}

/** Which computer and what the tag does, then the tag held to the phone. */
@Composable
private fun NewTagDialog(adapter: NfcAdapter, on: Boolean, onDone: () -> Unit) {
    val context = LocalContext.current
    val hosts = remember { HostStore.hosts(context) }
    var address by rememberSaveable { mutableStateOf((HostStore.lastHost(context) ?: hosts.firstOrNull())?.address) }
    val host = remember(address) { hosts.firstOrNull { it.address == address } ?: hosts.firstOrNull() }
    // What the phone does not know how to wake is not offered it.
    val wakes = remember(host) { host?.let { Waker.canWake(Waker.planFor(context, it.address)) } == true }
    var does by rememberSaveable { mutableStateOf(TagDoes.SCREEN) }
    if (does == TagDoes.WAKE && !wakes) does = TagDoes.SCREEN
    var button by rememberSaveable { mutableStateOf<String?>(null) }
    var place by rememberSaveable { mutableStateOf<Int?>(null) }
    var holding by remember { mutableStateOf<NfcTag?>(null) }
    var said by remember { mutableStateOf<TagWriter.Outcome?>(null) }
    val written = said == TagWriter.Outcome.WRITTEN

    // Not once it is written: it is tried then, with this still open.
    if (!written) {
        WriteTag(adapter, holding?.id) { outcome, was ->
            if (outcome == TagWriter.Outcome.WRITTEN) {
                // One used again does its new work only.
                was?.let { TagStore.remove(context, it) }
                holding?.let { TagStore.add(context, it) }
            }
            said = outcome
        }
    }

    AlertDialog(
        onDismissRequest = onDone,
        title = { Text(stringResource(R.string.nfc_add)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                val to = host
                when {
                    to == null -> Text(stringResource(R.string.nfc_no_computer))
                    !on -> Text(
                        stringResource(R.string.nfc_off),
                        color = MaterialTheme.colorScheme.error,
                        modifier = Modifier.announced(),
                    )
                    holding == null -> {
                        Heading(stringResource(R.string.nfc_which))
                        if (hosts.size == 1) {
                            Text(HostStore.shownName(context, to.address))
                        } else {
                            Choices(hosts, to, { HostStore.shownName(context, it.address) }) {
                                address = it.address
                                button = null
                            }
                        }
                        Heading(stringResource(R.string.nfc_what))
                        Choices(TagDoes.entries.filter { it != TagDoes.WAKE || wakes }, does, { tagDoes(it, null) }) { does = it }
                        if (does == TagDoes.BUTTON) Buttons(to, button, place) {
                            button = it.label
                            place = it.index
                        }
                    }
                    written -> Text(stringResource(R.string.nfc_written), modifier = Modifier.announced())
                    else -> {
                        Text(stringResource(R.string.nfc_hold), modifier = Modifier.announced())
                        said?.let {
                            Text(
                                stringResource(whyNot(it)),
                                color = MaterialTheme.colorScheme.error,
                                modifier = Modifier.announced(),
                            )
                        }
                    }
                }
            }
        },
        confirmButton = {
            val to = host
            if (to != null && holding == null) {
                TextButton(
                    enabled = does != TagDoes.BUTTON || button != null,
                    onClick = {
                        holding = NfcTag(
                            id = NfcTags.newId(),
                            address = to.address,
                            pairedId = HostStore.pairedDesktopId(context, to.address),
                            does = does,
                            button = button.takeIf { does == TagDoes.BUTTON },
                            place = place.takeIf { does == TagDoes.BUTTON },
                        )
                    },
                ) { Text(stringResource(R.string.nfc_next)) }
            } else if (to == null || written) {
                TextButton(onClick = onDone) { Text(stringResource(R.string.settings_info_close)) }
            }
        },
        dismissButton = if (written || host == null) {
            null
        } else {
            { TextButton(onClick = onDone) { Text(stringResource(R.string.cancel)) } }
        },
    )
}

private fun whyNot(outcome: TagWriter.Outcome): Int = when (outcome) {
    TagWriter.Outcome.READ_ONLY -> R.string.nfc_read_only
    TagWriter.Outcome.TOO_SMALL -> R.string.nfc_too_small
    TagWriter.Outcome.WRONG_KIND -> R.string.nfc_wrong_kind
    TagWriter.Outcome.LOST, TagWriter.Outcome.WRITTEN -> R.string.nfc_lost
}

@Composable
private fun Heading(text: String) = Text(
    text,
    style = MaterialTheme.typography.labelLarge,
    color = MaterialTheme.colorScheme.primary,
    modifier = Modifier.padding(top = 8.dp).semantics { heading() },
)

@Composable
private fun <T> Choices(all: List<T>, picked: T?, name: @Composable (T) -> String, onPick: (T) -> Unit) {
    Column(Modifier.selectableGroup()) {
        all.forEach { one ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .selectable(selected = one == picked, role = Role.RadioButton) { onPick(one) }
                    .heightIn(min = 48.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(selected = one == picked, onClick = null)
                Text(name(one))
            }
        }
    }
}

/** The deck's buttons, asked of the computer; the one picked is [picked], in its [place]. */
@Composable
private fun Buttons(host: HostStore.Host, picked: String?, place: Int?, onPick: (Deck.Button) -> Unit) {
    val context = LocalContext.current
    var answer by remember(host) { mutableStateOf<Result<List<Deck.Button>>?>(null) }
    LaunchedEffect(host) {
        answer = withContext(Dispatchers.IO) {
            WidgetAsk.ask(context.applicationContext) {
                // Away from home, over the internet; a link to another computer stays.
                if (RustCore.controlPeer() == null) linkFromAway(context, host.address, host.controlPort)
                RustCore.listDeck(host.address, host.controlPort)
            }.mapCatching(Deck::parse)
        }
    }
    val deck = answer?.getOrNull()
    Heading(stringResource(R.string.nfc_which_button))
    when {
        answer == null -> Text(stringResource(R.string.deck_loading))
        deck == null -> Text(
            stringResource(R.string.deck_failed, context.plainErrorText(answer?.exceptionOrNull()?.message)),
            color = MaterialTheme.colorScheme.error,
            modifier = Modifier.announced(),
        )
        deck.isEmpty() -> Text(stringResource(R.string.deck_none), modifier = Modifier.announced())
        else -> Choices(
            deck,
            deck.firstOrNull { it.label == picked && it.index == place },
            { NfcTags.called(deck, it) },
            onPick,
        )
    }
}

/**
 * While shown, a tag held to the phone is given to no app: neither what was on it nor what it now
 * does starts. With an [id], it gets that; [onOutcome] hears null as it begins, then how it went
 * and the number of Pocketdesk's that was on it before.
 */
@Composable
private fun WriteTag(adapter: NfcAdapter, id: String?, onOutcome: (TagWriter.Outcome?, String?) -> Unit) {
    val activity = LocalActivity.current ?: return
    val hear by rememberUpdatedState(onOutcome)
    // Reading is Android's only while the app is in front: again each time it comes back.
    val resumes = rememberResumes()
    DisposableEffect(adapter, id, resumes) {
        val kinds = NfcAdapter.FLAG_READER_NFC_A or NfcAdapter.FLAG_READER_NFC_B or
            NfcAdapter.FLAG_READER_NFC_F or NfcAdapter.FLAG_READER_NFC_V
        // Only the first gets the number, should another come at once.
        val done = AtomicBoolean()
        runCatching {
            adapter.enableReaderMode(activity, { tag ->
                if (id != null && !done.get()) {
                    // The same words again are said again.
                    activity.runOnUiThread { hear(null, null) }
                    val was = TagWriter.idOn(tag)
                    val outcome = TagWriter.write(tag, id)
                    if (outcome == TagWriter.Outcome.WRITTEN) done.set(true)
                    activity.runOnUiThread { hear(outcome, was) }
                }
                // Left on the phone's back, it would do its work as this closes.
                runCatching { adapter.ignore(tag, IGNORED_MS, null, null) }
            }, kinds, null)
        }
        onDispose { runCatching { adapter.disableReaderMode(activity) } }
    }
}

/** How long a tag must be away from the phone before it counts as touched. */
private const val IGNORED_MS = 1_000
