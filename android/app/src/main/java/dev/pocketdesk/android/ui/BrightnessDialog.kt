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
    // One change after another, and only the newest of those that wait.
    val changes = remember { Mutex() }
    val wanted = remember { mutableMapOf<String, Int>() }
    LaunchedEffect(address, controlPort) {
        reply = withContext(Dispatchers.IO) { askBrightness(context, address, controlPort) }
    }

    /** Set [screen] to [percent]; [back] when it was not. */
    fun set(screen: ComputerScreen, percent: Int, back: () -> Unit) {
        wanted[screen.id] = percent
        scope.launch {
            changes.withLock {
                if (wanted[screen.id] != percent) return@withLock
                val answer = withContext(Dispatchers.IO) {
                    askBrightness(context, address, controlPort, screen.id, percent)
                }
                failed = if (answer is BrightnessReply.Set) null else context.whyNot(answer)
                if (answer !is BrightnessReply.Set && wanted[screen.id] == percent) back()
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
                            ScreenRow(screen, at + 1) { percent, back -> set(screen, percent, back) }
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

/** [screen], the [number]th; [onSet] gets the percent, and what to do when it was not set. */
@Composable
private fun ScreenRow(screen: ComputerScreen, number: Int, onSet: (Int, () -> Unit) -> Unit) {
    // What it is at, and where the slider is.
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
                val before = isAt
                isAt = slider
                onSet(slider.roundToInt()) {
                    isAt = before
                    slider = before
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
