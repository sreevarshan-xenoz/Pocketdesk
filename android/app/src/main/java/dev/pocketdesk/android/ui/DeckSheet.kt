package dev.pocketdesk.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import dev.pocketdesk.android.Prefs
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.shortcuts.DeckWidget
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** How often an open deck asks which program is in front, for its pages (BF5). */
private const val FOLLOW_MS = 2_000L

/** How long after no answer the deck is asked for again. */
private const val RETRY_MS = 5_000L

/**
 * The computer's deck (F1): the buttons its owner set up in Pocketdesk's
 * Settings there, in a grid; a tap does the button's action on the
 * computer and says how it went on the button for a moment. With pages
 * (BF5) it turns to the one of the program in front there.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DeckSheet(
    address: String,
    controlPort: Int,
    computer: String,
    /** Opens the desk panel; none during a session, which has the screen. */
    onDock: (() -> Unit)? = null,
    onDismiss: () -> Unit,
) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp)
                .padding(bottom = 24.dp),
        ) {
            Text(
                stringResource(R.string.deck_title, computer),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.titled(),
            )
            Text(
                stringResource(R.string.deck_hint),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 12.dp),
            )
            DeckPane(address, controlPort)
            onDock?.let { open ->
                TextButton(onClick = open, modifier = Modifier.align(Alignment.End).padding(top = 8.dp)) {
                    Text(stringResource(R.string.deck_dock))
                }
            }
        }
    }
}

/** The deck's pages and buttons, in the sheet and on the desk panel ([DockScreen]). */
@Composable
fun DeckPane(address: String, controlPort: Int) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val haptics = rememberLlHaptics()
    val scope = rememberCoroutineScope()
    var listing by remember { mutableStateOf<Deck.Listing?>(null) }
    // The page shown; null for all the buttons.
    var page by remember { mutableStateOf<String?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    // What a press said, shown on its button for a moment. By the button,
    // not its index, which another one may have by the time it is answered.
    val said = remember { mutableStateMapOf<Deck.Button, String>() }
    val busy = remember { mutableStateMapOf<Deck.Button, Boolean>() }

    Prefs.observedVersion()
    val follow = Prefs.deckFollows(context)
    // Only while the app is in front, and again only for a deck with pages.
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(address, controlPort, follow, lifecycleOwner) {
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (isActive) {
                withContext(Dispatchers.IO) {
                    // From Home none may be up, and a computer away has no other
                    // road. Not at each look after: another computer may have it.
                    if (listing == null) linkFromAway(context, address, controlPort)
                    RustCore.listDeck(address, controlPort)
                }
                    .mapCatching { it to Deck.listing(it) }
                    .onSuccess { (json, answer) ->
                        val now = Deck.heard(listing, answer)
                        // G3: the home screen's deck shows what the sheet heard.
                        DeckWidget.keep(context, address, json)
                        page = Deck.turn(page, listing?.front, now, follow)
                        listing = now
                        failure = null
                    }
                    // One missed answer does not take the buttons away.
                    .onFailure { if (listing == null) failure = context.plainErrorText(it.message) }
                // Not answered yet (it sleeps, or its Wi-Fi is off): again, less often.
                if (listing != null && (!follow || listing?.pages.isNullOrEmpty())) break
                delay(if (listing == null) RETRY_MS else FOLLOW_MS)
            }
        }
    }

    val columns = Deck.columns(Prefs.deckColumns(context))

    Column {
        val pages = listing?.pages.orEmpty()
        if (pages.isNotEmpty()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(bottom = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                (listOf(null) + pages).forEach { name ->
                    FilterChip(
                        selected = page == name,
                        onClick = { page = name },
                        label = { Text(name ?: stringResource(R.string.deck_page_all)) },
                    )
                }
            }
        }
        val shown = listing?.let { Deck.onPage(it.buttons, page) }
        when {
            failure != null -> Text(
                stringResource(R.string.deck_failed, failure.orEmpty()),
                color = MaterialTheme.colorScheme.error,
            )
            shown == null -> Row(
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                CircularProgressIndicator(Modifier.size(24.dp))
                Text(stringResource(R.string.deck_loading))
            }
            shown.isEmpty() -> Text(
                stringResource(if (page == null) R.string.deck_none else R.string.deck_page_empty),
            )
            else -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Deck.rows(shown, columns).forEach { row ->
                    // As tall as the row's tallest: a long name takes three lines.
                    Row(
                        modifier = Modifier.height(IntrinsicSize.Max),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        row.forEach { button ->
                            val note = said[button]
                            FilledTonalButton(
                                onClick = {
                                    if (busy[button] == true) return@FilledTonalButton
                                    haptics.tap()
                                    busy[button] = true
                                    scope.launch {
                                        val answer = withContext(Dispatchers.IO) {
                                            linkFromAway(context, address, controlPort)
                                            RustCore.pressDeck(address, controlPort, button.index, button.label)
                                        }
                                        val outcome = answer.mapCatching { Deck.outcome(it) }
                                        val ok = outcome.getOrNull()?.ok == true
                                        val text = outcome.fold(
                                            onSuccess = {
                                                if (it.waiting) {
                                                    resources.getString(R.string.deck_waiting)
                                                } else if (it.steps == Deck.Steps.STARTED) {
                                                    resources.getString(R.string.deck_steps_started)
                                                } else if (it.steps == Deck.Steps.STOPPED) {
                                                    resources.getString(R.string.deck_steps_stopped)
                                                } else if (it.ok) {
                                                    resources.getString(R.string.deck_done)
                                                } else {
                                                    context.plainErrorText(it.reason)
                                                }
                                            },
                                            onFailure = { context.plainErrorText(it.message) },
                                        )
                                        said[button] = text
                                        busy[button] = false
                                        // A refusal, or that a tap stops it, stays long enough to read.
                                        val brief = ok && outcome.getOrNull()?.steps != Deck.Steps.STARTED
                                        delay(if (brief) 1_500 else 4_000)
                                        if (said[button] == text) said.remove(button)
                                    }
                                },
                                modifier = Modifier
                                    .weight(1f)
                                    .fillMaxHeight()
                                    .heightIn(min = 72.dp)
                                    // "Done", or why not, is said too.
                                    .semantics {
                                        contentDescription = note?.let { "${button.label}: $it" } ?: button.label
                                        liveRegion = LiveRegionMode.Polite
                                    },
                                shape = MaterialTheme.shapes.large,
                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 10.dp),
                            ) {
                                Column(
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    verticalArrangement = Arrangement.spacedBy(4.dp),
                                ) {
                                    LlIcon(kindIcon(button.kind), null, size = 20.dp)
                                    Text(
                                        note ?: button.label,
                                        textAlign = TextAlign.Center,
                                        maxLines = 3,
                                        overflow = TextOverflow.Ellipsis,
                                        style = MaterialTheme.typography.labelLarge,
                                    )
                                }
                            }
                        }
                        // The last row's gaps keep its buttons the size of the others.
                        repeat(columns - row.size) { Spacer(Modifier.weight(1f).size(0.dp)) }
                    }
                }
            }
        }
    }
}

/** Each kind's icon, as the widget draws it ([Deck.iconRes]). */
private fun kindIcon(kind: String): LlGlyph = LlGlyph(Deck.iconRes(kind))
