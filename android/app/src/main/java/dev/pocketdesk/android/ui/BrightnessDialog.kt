package dev.pocketdesk.android.ui

import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** How bright the computer's screens are, each with a slider that changes it as it is let go. */
@Composable
fun BrightnessDialog(name: String, address: String, controlPort: Int, onDismiss: () -> Unit) {
    val context = LocalContext.current
    var reply by remember(address, controlPort) { mutableStateOf<BrightnessReply?>(null) }
    // Why the last change was not made.
    var failed by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    // One change after another, and only the newest of those that wait: each screen's last, by its number.
    val changes = remember { Mutex() }
    val wanted = remember { mutableMapOf<String, Int>() }
    LaunchedEffect(address, controlPort) {
        reply = withContext(Dispatchers.IO) { askBrightness(context, address, controlPort) }
    }

    val unsure = stringResource(R.string.brightness_unsure)

    /** Set [screen] to [percent]; [done] hears that it was, or that it was not and no newer change waits. */
    fun set(screen: ComputerScreen, percent: Int, done: (Boolean) -> Unit) {
        val turn = (wanted[screen.id] ?: 0) + 1
        wanted[screen.id] = turn
        scope.launch {
            changes.withLock {
                if (wanted[screen.id] != turn) return@withLock
                val answer = withContext(Dispatchers.IO) {
                    askBrightness(context, address, controlPort, screen.id, percent)
                }
                failed = when (answer) {
                    is BrightnessReply.Set -> null
                    // It was asked, and may have done it.
                    BrightnessReply.Silent -> unsure
                    else -> context.whyNot(answer)
                }
                when {
                    answer is BrightnessReply.Set -> done(true)
                    answer != BrightnessReply.Silent && wanted[screen.id] == turn -> done(false)
                }
            }
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.brightness_title, name)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                when (val now = reply) {
                    null -> Row(
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        CircularProgressIndicator(Modifier.size(24.dp))
                        Text(stringResource(R.string.brightness_asking))
                    }
                    is BrightnessReply.Listed -> {
                        if (now.screens.isEmpty()) {
                            Text(stringResource(R.string.brightness_none), modifier = Modifier.announced())
                        }
                        now.screens.forEachIndexed { at, screen ->
                            ScreenRow(screen, at + 1) { percent, done -> set(screen, percent, done) }
                        }
                    }
                    else -> Text(context.whyNot(now), modifier = Modifier.announced())
                }
                failed?.let {
                    Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.announced())
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.settings_info_close)) } },
    )
}

/** [screen], the [number]th; [onSet] gets the percent, and what to do once it was set, or was not. */
@Composable
private fun ScreenRow(screen: ComputerScreen, number: Int, onSet: (Int, (Boolean) -> Unit) -> Unit) {
    // What the computer last said it is at, and where the slider is.
    var isAt by remember(screen) { mutableFloatStateOf(screen.percent.toFloat()) }
    var slider by remember(screen) { mutableFloatStateOf(screen.percent.toFloat()) }
    val label = when {
        screen.name.isNotBlank() -> screen.name
        screen.builtIn -> stringResource(R.string.brightness_built_in)
        else -> stringResource(R.string.brightness_screen, number)
    }
    Column {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            Text(stringResource(R.string.app_volume_percent, slider.roundToInt()))
        }
        Slider(
            value = slider,
            onValueChange = { slider = it },
            valueRange = BrightnessReply.LEAST.toFloat()..100f,
            onValueChangeFinished = {
                val percent = slider.roundToInt()
                onSet(percent) { wasSet ->
                    if (wasSet) {
                        isAt = percent.toFloat()
                    } else if (slider.roundToInt() == percent) {
                        slider = isAt
                    }
                }
            },
            modifier = Modifier.semantics { contentDescription = label },
        )
    }
}

/** What to say of an answer that shows no screen, or set none. */
private fun Context.whyNot(answer: BrightnessReply): String = when (answer) {
    BrightnessReply.Off -> getString(R.string.brightness_off)
    BrightnessReply.Silent -> getString(R.string.brightness_silent)
    is BrightnessReply.Refused -> getString(R.string.brightness_failed, plainErrorText(answer.why))
    is BrightnessReply.Listed, is BrightnessReply.Set -> getString(R.string.brightness_failed, plainErrorText(null))
}

/** Ask how bright the screens are, or to set the one called [screen] to [percent]. Blocks. */
private fun askBrightness(
    context: Context,
    address: String,
    controlPort: Int,
    screen: String = "",
    percent: Int = 0,
): BrightnessReply {
    linkFromAway(context, address, controlPort)
    return RustCore.brightness(address, controlPort, screen, percent).fold(
        { BrightnessReply.read(it) },
        { BrightnessReply.Refused(it.message) },
    )
}
