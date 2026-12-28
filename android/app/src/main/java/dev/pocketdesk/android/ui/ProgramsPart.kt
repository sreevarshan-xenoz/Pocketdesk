package dev.pocketdesk.android.ui

import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** How long after one answer the programs are asked for again. */
private const val AGAIN_MS = 3_000L

/** A program to end: asked to close, or by [force] once it stayed open. */
private data class ToEnd(val program: Program, val force: Boolean)

/**
 * The programs that use the most of the computer, in its "How it is doing";
 * a tap ends one, after it is asked. Nothing for a computer that does not
 * know of this.
 */
@Composable
fun ProgramsPart(address: String, controlPort: Int) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var reply by remember { mutableStateOf<ProgramsReply?>(null) }
    var sure by remember { mutableStateOf<ToEnd?>(null) }
    // The program being ended: one at a time.
    var ending by remember { mutableStateOf<String?>(null) }
    var said by remember { mutableStateOf<String?>(null) }

    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(address, controlPort, lifecycleOwner) {
        var asking = Asking()
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (asking.goesOn) {
                val now = withContext(Dispatchers.IO) { askPrograms(context, address, controlPort) }
                asking = asking.after(now)
                reply = asking.reply
                delay(AGAIN_MS)
            }
        }
    }

    fun end(it: ToEnd) {
        sure = null
        said = null
        ending = it.program.name
        scope.launch {
            val answer = withContext(Dispatchers.IO) {
                askPrograms(context, address, controlPort, it.program.id, it.force)
            }
            ending = null
            if (answer is ProgramsReply.Ended && answer.open) {
                sure = ToEnd(it.program, force = true)
                return@launch
            }
            if (answer is ProgramsReply.Ended) {
                (reply as? ProgramsReply.Listed)?.let { listed ->
                    reply = ProgramsReply.Listed(listed.programs.filter { other -> other.id != it.program.id })
                }
            }
            said = context.whatCame(it.program.name, answer)
        }
    }

    when (val now = reply) {
        null, ProgramsReply.Silent, is ProgramsReply.Ended -> Unit
        ProgramsReply.Off -> Note(stringResource(R.string.programs_off))
        // The sheet says that the computer does not answer.
        is ProgramsReply.Unreached -> Unit
        is ProgramsReply.Refused -> Note(stringResource(R.string.programs_refused, context.plainErrorText(now.why)))
        is ProgramsReply.Listed -> if (now.programs.isNotEmpty() || said != null) {
            HorizontalDivider()
            Text(
                stringResource(R.string.programs_title),
                style = MaterialTheme.typography.titleSmall,
                modifier = Modifier.titled(),
            )
            (ending?.let { stringResource(R.string.programs_ending, it) } ?: said)?.let {
                Text(it, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.announced())
            }
            Column {
                now.programs.forEach { program ->
                    ProgramRow(program, enabled = ending == null) { sure = ToEnd(program, force = false) }
                }
            }
        }
    }
    sure?.let { AskToEnd(it, onDismiss = { sure = null }, onEnd = { end(it) }) }
}

@Composable
private fun Note(text: String) {
    HorizontalDivider()
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.announced(),
    )
}

@Composable
private fun ProgramRow(program: Program, enabled: Boolean, onClick: () -> Unit) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .clickable(
                enabled = enabled,
                onClickLabel = stringResource(R.string.programs_end),
                role = Role.Button,
                onClick = onClick,
            )
            .heightIn(min = 48.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                program.name,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (program.stuck) {
                Text(
                    stringResource(R.string.programs_stuck),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
        }
        Text(
            stringResource(R.string.programs_use, program.cpu, RemoteFiles.humanSize(program.memory)),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun AskToEnd(it: ToEnd, onDismiss: () -> Unit, onEnd: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            val title = if (it.force) R.string.programs_open_title else R.string.programs_ask_title
            Text(stringResource(title, it.program.name))
        },
        text = { Text(stringResource(if (it.force) R.string.programs_open else R.string.programs_ask)) },
        confirmButton = {
            TextButton(onClick = onEnd) {
                Text(
                    stringResource(if (it.force) R.string.programs_force else R.string.programs_end),
                    color = MaterialTheme.colorScheme.error,
                )
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

/** What to say once [name] was to be ended. */
private fun Context.whatCame(name: String, answer: ProgramsReply): String = when (answer) {
    is ProgramsReply.Ended -> getString(R.string.programs_ended, name)
    is ProgramsReply.Refused -> getString(R.string.programs_failed, name, plainErrorText(answer.why))
    is ProgramsReply.Unreached -> getString(R.string.programs_failed, name, plainErrorText(answer.why))
    ProgramsReply.Off -> getString(R.string.programs_off)
    // It was asked, and may have done it.
    ProgramsReply.Silent -> getString(R.string.programs_silent, name)
    is ProgramsReply.Listed -> getString(R.string.programs_failed, name, plainErrorText(null))
}

/** Ask which programs use the most, or to end the one called [end]. Blocks. */
private fun askPrograms(
    context: Context,
    address: String,
    controlPort: Int,
    end: String = "",
    force: Boolean = false,
): ProgramsReply {
    linkFromAway(context, address, controlPort)
    return RustCore.programs(address, controlPort, end, force).fold(
        { ProgramsReply.read(it) },
        { ProgramsReply.Unreached(it.message) },
    )
}
