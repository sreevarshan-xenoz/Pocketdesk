package dev.pocketdesk.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.Prefs
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * One command line on the computer, and what it said. The computer allows it
 * only to a phone with "Run commands" on, which it is not until chosen. What
 * is typed is kept nowhere: it may hold a password.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CommandSheet(address: String, controlPort: Int, computer: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var command by remember { mutableStateOf("") }
    var running by remember { mutableStateOf(false) }
    var outcome by remember { mutableStateOf<CommandOutcome?>(null) }
    var terminal by remember { mutableStateOf(false) }
    if (terminal) {
        TerminalScreen(address, controlPort, computer) { onDismiss() }
        return
    }

    fun run() {
        val line = command.trim()
        if (running || line.isEmpty()) return
        running = true
        outcome = null
        scope.launch {
            outcome = withContext(Dispatchers.IO) {
                linkFromAway(context, address, controlPort)
                RustCore.executeRemoteCommand(address, controlPort, line)
                    .fold({ CommandReply.read(it) }, { CommandOutcome.Refused(it.message) })
            }
            running = false
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp)
                .padding(bottom = 24.dp),
        ) {
            Text(
                stringResource(R.string.command_title, computer),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.titled(),
            )
            Text(
                stringResource(R.string.command_hint),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 8.dp),
            )
            OutlinedTextField(
                value = command,
                onValueChange = { command = it },
                label = { Text(stringResource(R.string.command_label)) },
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace),
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                    keyboardType = KeyboardType.Ascii,
                    imeAction = ImeAction.Go,
                ),
                keyboardActions = KeyboardActions(onGo = { run() }),
                modifier = Modifier.fillMaxWidth(),
            )
            Button(
                onClick = ::run,
                enabled = !running && command.isNotBlank(),
                modifier = Modifier.align(Alignment.End).padding(top = 8.dp),
            ) { Text(stringResource(R.string.tasks_run)) }
            if (Prefs.terminal(context)) {
                ListItem(
                    colors = onSheet(),
                    headlineContent = { Text(stringResource(R.string.terminal_open)) },
                    supportingContent = { Text(stringResource(R.string.terminal_open_summary)) },
                    leadingContent = { LlIcon(LlIcons.Terminal, null) },
                    modifier = Modifier.clickable { terminal = true },
                )
            }
            val said = when (val o = outcome) {
                null -> if (running) stringResource(R.string.command_running) else null
                is CommandOutcome.Refused -> stringResource(R.string.command_not_run, context.plainErrorText(o.why))
                is CommandOutcome.Ran -> when {
                    o.stopped -> stringResource(R.string.command_stopped)
                    else -> stringResource(R.string.command_done, o.code)
                }
            }
            said?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.titleSmall,
                    color = if (outcome is CommandOutcome.Refused) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier
                        .padding(top = 12.dp, bottom = 4.dp)
                        .semantics { liveRegion = LiveRegionMode.Polite },
                )
            }
            (outcome as? CommandOutcome.Ran)?.let { ran ->
                if (ran.cut) {
                    Text(
                        stringResource(R.string.tasks_output_cut),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Output(ran.output, error = false)
                Output(ran.errors, error = true)
            }
        }
    }
}

/** What a command wrote, as it wrote it; its errors in the error colour. */
@Composable
private fun Output(text: String, error: Boolean) {
    if (text.isEmpty()) return
    SelectionContainer {
        Text(
            text,
            fontFamily = FontFamily.Monospace,
            style = MaterialTheme.typography.bodySmall,
            color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 4.dp)
                .heightIn(max = 320.dp)
                .verticalScroll(rememberScrollState())
                .horizontalScroll(rememberScrollState()),
        )
    }
}
