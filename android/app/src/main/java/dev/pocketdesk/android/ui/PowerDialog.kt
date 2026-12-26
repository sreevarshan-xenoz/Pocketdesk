package dev.pocketdesk.android.ui

import android.content.Context
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore

/**
 * The computer's power: sleep and hibernate go at a tap; restart and shut
 * down are asked about first, since they end what is open there. [onPick]
 * runs [askPower] in the caller's scope (this dialog's own ends as it
 * closes) and says what came of it.
 */
@Composable
fun PowerDialog(name: String, onDismiss: () -> Unit, onPick: (PowerAction) -> Unit) {
    var sure by remember { mutableStateOf<PowerAction?>(null) }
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
                TextButton(onClick = {
                    onDismiss()
                    onPick(asked)
                }) { Text(stringResource(powerLabel(asked)), color = MaterialTheme.colorScheme.error) }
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
                PowerAction.entries.forEach { action ->
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(16.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable(role = Role.Button) {
                                if (action.endsPrograms) {
                                    sure = action
                                } else {
                                    onDismiss()
                                    onPick(action)
                                }
                            }
                            .heightIn(min = 56.dp)
                            .padding(vertical = 8.dp),
                    ) {
                        LlIcon(powerIcon(action), null)
                        Text(stringResource(powerLabel(action)), style = MaterialTheme.typography.bodyLarge)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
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

/** Bring up the link to a computer this phone can reach by the internet road, when none is up. Blocks. */
internal fun linkFromAway(context: Context, address: String, controlPort: Int) {
    if (RustCore.controlPeer() == address to controlPort) return
    val wan = HostStore.wanIdentity(context, address) ?: return
    RustCore.connectToPeer(address, controlPort, wan)
}
