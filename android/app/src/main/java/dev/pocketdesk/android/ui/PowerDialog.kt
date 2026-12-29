package dev.pocketdesk.android.ui

import android.content.Context
import android.text.format.DateFormat
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimeInput
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import java.time.ZonedDateTime
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The computer's power: sleep and hibernate go at a tap; restart and shut
 * down are asked about first, since they end what is open there. "Later…"
 * plans one for a time, and a plan there is is shown first. How bright its
 * screens are is here too. [onAsk] runs
 * what it is given off the main thread in the caller's scope (this
 * dialog's own ends as it closes) and says what came of it.
 */
@Composable
fun PowerDialog(name: String, address: String, controlPort: Int, onDismiss: () -> Unit, onAsk: (() -> String) -> Unit) {
    val context = LocalContext.current
    var sure by remember { mutableStateOf<PowerAction?>(null) }
    var later by remember { mutableStateOf(false) }
    var brightness by remember { mutableStateOf(false) }
    val plan by produceState<PowerPlan?>(null, address) {
        value = withContext(Dispatchers.IO) { (powerLater(context, address, controlPort) as? PowerLaterReply.Now)?.plan }
    }
    fun pick(action: PowerAction) {
        onDismiss()
        onAsk { askPower(context, address, controlPort, action) }
    }
    if (later) {
        PowerLaterDialog(name, onDismiss) { action, secs ->
            onDismiss()
            onAsk { planPower(context, address, controlPort, action, secs()) }
        }
        return
    }
    if (brightness) {
        BrightnessDialog(name, address, controlPort, onDismiss)
        return
    }
    val asked = sure
    if (asked != null) {
        AlertDialog(
            onDismissRequest = onDismiss,
            title = {
                Text(
                    stringResource(
                        if (asked == PowerAction.RESTART) R.string.power_sure_restart else R.string.power_sure_shut_down,
                        name,
                    ),
                )
            },
            text = { Text(stringResource(R.string.power_sure_message)) },
            confirmButton = {
                TextButton(onClick = { pick(asked) }) { Text(stringResource(powerLabel(asked)), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
            },
        )
        return
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.power_title, name)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                plan?.let {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        // Its time as it was said: the seconds left count from then.
                        Text(remember(it) { context.planned(it) }, modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                        TextButton(onClick = {
                            onDismiss()
                            onAsk { cancelPowerPlan(context, address, controlPort) }
                        }) { Text(stringResource(R.string.power_later_cancel)) }
                    }
                    HorizontalDivider()
                }
                PowerAction.entries.forEach { action ->
                    PowerRow(powerIcon(action), stringResource(powerLabel(action))) {
                        if (action.endsPrograms) sure = action else pick(action)
                    }
                }
                PowerRow(LlIcons.Clock, stringResource(R.string.power_later)) { later = true }
                HorizontalDivider()
                PowerRow(LlIcons.Sun, stringResource(R.string.brightness)) { brightness = true }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}

@Composable
private fun PowerRow(icon: LlGlyph, label: String, onClick: () -> Unit) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(16.dp),
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 56.dp)
            .padding(vertical = 8.dp),
    ) {
        LlIcon(icon, null)
        Text(label, style = MaterialTheme.typography.bodyLarge)
    }
}

/** What to do, and when: [onSet] gets the action, and the seconds until then as they are when it is asked. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PowerLaterDialog(name: String, onDismiss: () -> Unit, onSet: (PowerAction, () -> Int) -> Unit) {
    val context = LocalContext.current
    var action by rememberSaveable { mutableStateOf(PowerAction.SHUT_DOWN) }
    // Null: at a time of the clock.
    var minutes by rememberSaveable { mutableStateOf<Int?>(30) }
    val now = remember { ZonedDateTime.now() }
    val clock = rememberTimePickerState(now.plusHours(1).hour, 0, DateFormat.is24HourFormat(context))
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.power_later_title, name)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    PowerAction.entries.forEach {
                        Choice(stringResource(powerLabel(it)), action == it) { action = it }
                    }
                }
                HorizontalDivider()
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    PowerLaterTime.MINUTES.forEach {
                        val label = if (it < 60) {
                            pluralStringResource(R.plurals.power_later_minutes, it, it)
                        } else {
                            pluralStringResource(R.plurals.power_later_hours, it / 60, it / 60)
                        }
                        Choice(label, minutes == it) { minutes = it }
                    }
                    Choice(stringResource(R.string.power_later_at), minutes == null) { minutes = null }
                }
                if (minutes == null) TimeInput(clock)
                Text(
                    stringResource(if (action.endsPrograms) R.string.power_later_warned_ends else R.string.power_later_warned),
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val picked = minutes
                val (hour, minute) = clock.hour to clock.minute
                onSet(action) { picked?.times(60) ?: PowerLaterTime.until(ZonedDateTime.now(), hour, minute) }
            }) { Text(stringResource(R.string.power_later_set)) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}

@Composable
private fun Choice(label: String, chosen: Boolean, onClick: () -> Unit) {
    FilterChip(
        selected = chosen,
        onClick = onClick,
        label = { Text(label) },
        leadingIcon = if (chosen) ({ LlIcon(LlIcons.Check, null, size = 18.dp) }) else null,
    )
}

@StringRes
private fun powerLabel(action: PowerAction): Int = when (action) {
    PowerAction.SLEEP -> R.string.power_sleep
    PowerAction.HIBERNATE -> R.string.power_hibernate
    PowerAction.RESTART -> R.string.power_restart
    PowerAction.SHUT_DOWN -> R.string.power_shut_down
}

private fun powerIcon(action: PowerAction): LlGlyph = when (action) {
    PowerAction.SLEEP -> LlIcons.Moon
    PowerAction.HIBERNATE -> LlIcons.Snowflake
    PowerAction.RESTART -> LlIcons.Restart
    PowerAction.SHUT_DOWN -> LlIcons.Power
}

/** Ask the computer for [action]; what to say about it. Blocks: call off the main thread. */
fun askPower(context: Context, address: String, controlPort: Int, action: PowerAction): String {
    linkFromAway(context, address, controlPort)
    val outcome = RustCore.sendPowerCommand(address, controlPort, action.wire).fold(
        { PowerReply.read(it) },
        { PowerOutcome.Refused(it.message) },
    )
    return when (outcome) {
        PowerOutcome.Done -> context.getString(
            when (action) {
                PowerAction.SLEEP -> R.string.power_done_sleep
                PowerAction.HIBERNATE -> R.string.power_done_hibernate
                PowerAction.RESTART -> R.string.power_done_restart
                PowerAction.SHUT_DOWN -> R.string.power_done_shut_down
            },
        )
        is PowerOutcome.Refused -> context.getString(R.string.power_failed, context.plainErrorText(outcome.why))
        PowerOutcome.Silent -> context.getString(R.string.power_silent)
    }
}

/** Ask about the computer's plan, or to change it: [action] as the bridge takes it. Blocks. */
private fun powerLater(context: Context, address: String, controlPort: Int, action: String = "", secs: Int = 0): PowerLaterReply {
    linkFromAway(context, address, controlPort)
    return RustCore.powerLater(address, controlPort, action, secs).fold(
        { PowerLaterReply.read(it) },
        { PowerLaterReply.Refused(it.message) },
    )
}

/** [powerLater], and the plan as it then stands when the computer said nothing. Blocks. */
private fun change(context: Context, address: String, controlPort: Int, action: String, secs: Int = 0): PowerLaterReply =
    powerLater(context, address, controlPort, action, secs).orLook { powerLater(context, address, controlPort) }

/** Plan [action] in [secs]; what to say about it. Blocks. */
private fun planPower(context: Context, address: String, controlPort: Int, action: PowerAction, secs: Int): String =
    when (val reply = change(context, address, controlPort, action.wire, secs)) {
        is PowerLaterReply.Now -> reply.plan?.let { context.planned(it) }
            ?: context.getString(R.string.power_failed, context.plainErrorText(null))
        is PowerLaterReply.Refused -> context.getString(R.string.power_failed, context.plainErrorText(reply.why))
        PowerLaterReply.Silent -> context.getString(R.string.power_later_silent)
    }

private fun cancelPowerPlan(context: Context, address: String, controlPort: Int): String =
    when (val reply = change(context, address, controlPort, "cancel")) {
        // One still there: the word was lost before it was done, or another phone's is.
        is PowerLaterReply.Now -> reply.plan?.let { context.planned(it) }
            ?: context.getString(R.string.power_later_cancelled)
        is PowerLaterReply.Refused -> context.getString(R.string.power_failed, context.plainErrorText(reply.why))
        PowerLaterReply.Silent -> context.getString(R.string.power_later_silent)
    }

/** "Shuts down at 23:30", as this phone writes a time. */
private fun Context.planned(plan: PowerPlan): String {
    // The computer says whole seconds, rounded down: 23:30 is not 23:29.
    val at = DateFormat.getTimeFormat(this).format(Date(System.currentTimeMillis() + (plan.inSecs + 1) * 1_000))
    return getString(
        when (plan.action) {
            PowerAction.SLEEP -> R.string.power_plan_sleep
            PowerAction.HIBERNATE -> R.string.power_plan_hibernate
            PowerAction.RESTART -> R.string.power_plan_restart
            PowerAction.SHUT_DOWN -> R.string.power_plan_shut_down
        },
        at,
    )
}

/** Bring up the link to a computer this phone can reach by the internet road, when none is up. Blocks. */
internal fun linkFromAway(context: Context, address: String, controlPort: Int) {
    if (RustCore.controlPeer() == address to controlPort) return
    val wan = HostStore.wanIdentity(context, address) ?: return
    RustCore.connectToPeer(address, controlPort, wan)
}
