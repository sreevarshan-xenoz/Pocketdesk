package dev.pocketdesk.android.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** The slideshow on the computer as its packet says it, kept apart from the screen so it is tested. */
object SlideShow {
    /** A slideshow; [slide] counts from 1. */
    data class Show(
        val title: String,
        val slide: Int,
        val slides: Int,
        val black: Boolean,
        val notes: String,
        val next: String,
    )

    /** The computer's answer: a [show], or in words why there is none. */
    data class Answer(val show: Show? = null, @StringRes val why: Int = 0)

    fun parse(json: String): Answer {
        val body = JSONObject(json)
        if (!body.optBoolean("showing", false)) return Answer(why = why(body.optString("why")))
        return Answer(
            Show(
                title = body.optString("title"),
                slide = body.optInt("slide"),
                slides = body.optInt("slides"),
                black = body.optBoolean("black"),
                notes = body.optString("notes"),
                next = body.optString("next"),
            ),
        )
    }

    /** Why nothing shows; a reason of a newer computer reads as nothing showing. */
    @StringRes
    fun why(reason: String): Int =
        when (reason) {
            "off" -> R.string.slides_off
            "not_allowed" -> R.string.slides_not_allowed
            "paused" -> R.string.slides_paused
            "no_python" -> R.string.slides_no_python
            "not_reached" -> R.string.slides_not_reached
            else -> R.string.slides_nothing
        }

    /** The ask for [wish], and for a slide by its number. */
    fun ask(wish: String = "", slide: Int = 0): String =
        JSONObject().put("do", wish).apply { if (slide > 0) put("slide", slide) }.toString()
}

/** How often the pane looks while a slideshow runs, and while none does. */
private const val LOOK_MS = 1_000L
private const val LOOK_FOR_ONE_MS = 3_000L

/**
 * The presenter view in Remote: the slide's number and notes, what comes
 * next, and big buttons to move, for the slideshow that runs on the
 * computer. Looked at again every second, so a slide passed at the computer
 * or with the keys shows here too.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SlidesPane(address: String, controlPort: Int, modifier: Modifier = Modifier, onStep: () -> Unit = {}) {
    val context = LocalContext.current
    var answer by remember(address) { mutableStateOf<SlideShow.Answer?>(null) }
    var failure by remember(address) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    // One at a time, waiting here and not in the bridge: a press still
    // waiting when this closes is never sent.
    val alone = remember(address) { Mutex() }

    suspend fun ask(wish: String) = alone.withLock {
        withContext(Dispatchers.IO) { RustCore.slides(address, controlPort, wish) }
            .mapCatching { SlideShow.parse(it) }
            .onSuccess {
                answer = it
                failure = null
            }
            .onFailure { failure = context.plainErrorText(it.message) }
    }

    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(address, controlPort, lifecycleOwner) {
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (isActive) {
                ask(SlideShow.ask())
                delay(if (answer?.show != null) LOOK_MS else LOOK_FOR_ONE_MS)
            }
        }
    }
    fun step(wish: String) {
        onStep()
        scope.launch { ask(wish) }
    }

    val shown = answer
    val show = shown?.show
    Column(modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (show == null) {
            Text(
                when {
                    failure != null -> stringResource(R.string.slides_failed, failure.orEmpty().trimEnd('.'))
                    shown == null -> stringResource(R.string.slides_asking)
                    else -> stringResource(shown.why)
                },
                modifier = Modifier.announced().verticalScroll(rememberScrollState()),
            )
            return@Column
        }
        Text(
            stringResource(R.string.slides_at, show.slide, show.slides),
            style = MaterialTheme.typography.titleLarge,
            // Read out as the slide changes; the notes are not, over a talk.
            modifier = Modifier.titled().announced(),
        )
        if (failure != null) {
            Text(
                stringResource(R.string.slides_stale),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
                modifier = Modifier.announced(),
            )
        }
        if (show.next.isNotEmpty()) {
            Text(
                stringResource(R.string.slides_next_is, show.next),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
            )
        }
        // Each slide's notes start at their top.
        val scroll = remember(show.slide) { androidx.compose.foundation.ScrollState(0) }
        SelectionContainer(Modifier.weight(1f).fillMaxWidth().verticalScroll(scroll)) {
            if (show.notes.isEmpty()) {
                Text(stringResource(R.string.slides_no_notes), color = MaterialTheme.colorScheme.onSurfaceVariant)
            } else {
                Text(show.notes, style = MaterialTheme.typography.titleLarge)
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { step(SlideShow.ask("black")) }) {
                Text(stringResource(if (show.black) R.string.slides_black_off else R.string.slides_black))
            }
            TextButton(onClick = { step(SlideShow.ask("goto", 1)) }) { Text(stringResource(R.string.slides_first)) }
            TextButton(onClick = { step(SlideShow.ask("end")) }) { Text(stringResource(R.string.slides_end)) }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            FilledTonalButton(
                onClick = { step(SlideShow.ask("previous")) },
                modifier = Modifier.weight(1f).heightIn(min = 72.dp),
            ) { Text(stringResource(R.string.slides_previous)) }
            Button(
                onClick = { step(SlideShow.ask("next")) },
                modifier = Modifier.weight(2f).heightIn(min = 72.dp),
            ) { Text(stringResource(R.string.slides_next), style = MaterialTheme.typography.titleMedium) }
        }
    }
}
