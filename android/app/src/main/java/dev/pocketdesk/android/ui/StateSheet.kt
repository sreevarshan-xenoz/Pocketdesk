package dev.pocketdesk.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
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
import kotlinx.coroutines.withContext

/** How often the sheet asks again while it is open. */
private const val REFRESH_MS = 3_000L

/**
 * How the computer is doing (F2): its CPU, memory and disks as bars, its
 * battery and how long it has been up, asked again every few seconds while
 * the sheet is open, and under them the programs that use the most.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StateSheet(address: String, controlPort: Int, computer: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    var state by remember { mutableStateOf<ComputerState.State?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    // The last answer is kept on screen when the computer stops answering,
    // marked as old (F2 review).
    var stale by remember { mutableStateOf(false) }

    val lifecycleOwner = LocalLifecycleOwner.current
    // Only while the app is in front: asking every few seconds in the
    // background would wake the radio and the computer for nothing (F2 review).
    LaunchedEffect(address, controlPort, lifecycleOwner) {
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
        while (isActive) {
            withContext(Dispatchers.IO) { RustCore.systemState(address, controlPort) }
                .mapCatching { ComputerState.parse(it) }
                .onSuccess {
                    state = it
                    failure = null
                    stale = false
                }
                .onFailure {
                    if (state == null) failure = context.plainErrorText(it.message) else stale = true
                }
            delay(REFRESH_MS)
        }
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                stringResource(R.string.state_title, computer),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.titled(),
            )
            val shown = state
            val of = stringResource(R.string.state_of)
            when {
                failure != null -> Text(
                    stringResource(R.string.state_failed, failure.orEmpty()),
                    modifier = Modifier.announced(),
                )
                shown == null -> Text(stringResource(R.string.state_loading))
                shown.off -> Text(stringResource(R.string.state_not_shared))
                else -> {
                    if (stale) {
                        Text(
                            stringResource(R.string.state_stale),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                            modifier = Modifier.announced(),
                        )
                    }
                    shown.cpu?.let { cpu ->
                        Bar(stringResource(R.string.state_cpu), "%.0f %%".format(cpu), cpu / 100f)
                    }
                    shown.memory?.let { Bar(stringResource(R.string.state_memory), it.words(of), it.fraction) }
                    shown.disks.forEach { disk ->
                        Bar(stringResource(R.string.state_disk, disk.name), disk.words(of), disk.fraction)
                    }
                    shown.batteryCharge?.let { charge ->
                        Bar(
                            stringResource(R.string.state_battery),
                            if (shown.batteryCharging) {
                                stringResource(R.string.state_battery_charging, charge)
                            } else {
                                "$charge %"
                            },
                            charge / 100f,
                        )
                    }
                    shown.uptimeSecs?.let { secs ->
                        Row(horizontalArrangement = Arrangement.SpaceBetween, modifier = Modifier.fillMaxWidth()) {
                            Text(stringResource(R.string.state_uptime), style = MaterialTheme.typography.bodyMedium)
                            Text(
                                ComputerState.uptime(
                                    secs,
                                    stringResource(R.string.state_unit_day),
                                    stringResource(R.string.state_unit_hour),
                                    stringResource(R.string.state_unit_minute),
                                ),
                                style = MaterialTheme.typography.bodyMedium,
                            )
                        }
                    }
                }
            }
            // Its own setting on the computer: with its state not shared too.
            if (shown != null) ProgramsPart(address, controlPort)
        }
    }
}

/** A labelled bar with its words on the right. */
@Composable
private fun Bar(label: String, words: String, fraction: Float) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(horizontalArrangement = Arrangement.SpaceBetween, modifier = Modifier.fillMaxWidth()) {
            Text(label, style = MaterialTheme.typography.bodyMedium)
            Text(words, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        LinearProgressIndicator(progress = { fraction.coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth())
    }
}
