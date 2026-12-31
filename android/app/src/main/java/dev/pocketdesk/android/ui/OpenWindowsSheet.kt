package dev.pocketdesk.android.ui

import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The windows open on the computer: a tap brings one to the front there, and
 * its buttons put it away or ask it to close. In a session the sheet closes
 * once a window came up, as it is on the screen behind it.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun OpenWindowsSheet(
    address: String,
    controlPort: Int,
    computer: String,
    inSession: Boolean,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var reply by remember(address, controlPort) { mutableStateOf<WindowsReply?>(null) }
    // Asked again after each deed, and when the button says so.
    var round by remember { mutableIntStateOf(0) }
    // One at a time.
    var busy by remember { mutableStateOf(false) }
    // What came of the last one, and whether it is bad news.
    var said by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
    // The window to close, once that is sure.
    var sure by remember { mutableStateOf<ComputerWindow?>(null) }
    LaunchedEffect(address, controlPort, round) {
        reply = withContext(Dispatchers.IO) { ask(context, address, controlPort) }
    }

    fun act(act: WindowAct, window: ComputerWindow) {
        if (busy) return
        busy = true
        said = null
        scope.launch {
            val answer = withContext(Dispatchers.IO) { ask(context, address, controlPort, act, window.id) }
            busy = false
            if (act == WindowAct.SHOW && inSession && answer == WindowsReply.Asked(done = true)) {
                onDismiss()
            } else {
                said = context.whatCame(act, window.title, answer)
                round++
            }
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    stringResource(R.string.open_windows_title, computer),
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f).titled().padding(horizontal = 8.dp),
                )
                if (reply is WindowsReply.Listed) {
                    IconButton(enabled = !busy, onClick = { said = null; round++ }) {
                        LlIcon(LlIcons.Restart, stringResource(R.string.open_windows_again))
                    }
                }
            }
            said?.let { (text, bad) -> FilesMessage(text, error = bad) }
            when (val now = reply) {
                null -> Row(
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 24.dp),
                ) {
                    CircularProgressIndicator(Modifier.size(24.dp))
                    Text(stringResource(R.string.brightness_asking), modifier = Modifier.announced())
                }
                is WindowsReply.Listed -> WindowList(now, enabled = !busy) { act, window ->
                    if (act == WindowAct.CLOSE) sure = window else act(act, window)
                }
                is WindowsReply.Refused, is WindowsReply.Asked -> FilesMessage(
                    stringResource(
                        R.string.open_windows_not_listed,
                        context.plainErrorText((now as? WindowsReply.Refused)?.why),
                    ),
                    error = true,
                )
                WindowsReply.Unsupported ->
                    FilesMessage(stringResource(R.string.open_windows_unsupported), error = false)
                WindowsReply.Off -> FilesMessage(stringResource(R.string.open_windows_off), error = false)
                WindowsReply.Silent -> FilesMessage(stringResource(R.string.brightness_silent), error = false)
            }
        }
    }
    sure?.let { window ->
        AskToClose(
            window.title,
            onDismiss = { sure = null },
            onClose = {
                sure = null
                act(WindowAct.CLOSE, window)
            },
        )
    }
}

@Composable
private fun WindowList(
    listed: WindowsReply.Listed,
    enabled: Boolean,
    onAct: (WindowAct, ComputerWindow) -> Unit,
) {
    if (listed.windows.isEmpty()) {
        FilesMessage(stringResource(R.string.open_windows_none), error = false)
        return
    }
    LazyColumn(modifier = Modifier.padding(bottom = 24.dp)) {
        items(listed.windows, key = { it.id }) { window ->
            ListItem(
                colors = onSheet(),
                headlineContent = { Text(window.title, maxLines = 2, overflow = TextOverflow.Ellipsis) },
                supportingContent = { Text(whereItIs(window), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                trailingContent = {
                    Row {
                        if (WindowAct.MINIMIZE in listed.can && !window.minimized) {
                            IconButton(enabled = enabled, onClick = { onAct(WindowAct.MINIMIZE, window) }) {
                                LlIcon(
                                    LlIcons.Minimize,
                                    stringResource(R.string.open_windows_minimize_this, window.title),
                                )
                            }
                        }
                        if (WindowAct.CLOSE in listed.can) {
                            IconButton(enabled = enabled, onClick = { onAct(WindowAct.CLOSE, window) }) {
                                LlIcon(LlIcons.Close, stringResource(R.string.open_windows_close_this, window.title))
                            }
                        }
                    }
                },
                modifier = Modifier.clickable(
                    enabled = enabled && WindowAct.SHOW in listed.can,
                    onClickLabel = stringResource(R.string.open_windows_show),
                    role = Role.Button,
                ) { onAct(WindowAct.SHOW, window) },
            )
        }
    }
}

/** The program [window] is of, and whether it is in front or put away. */
@Composable
private fun whereItIs(window: ComputerWindow): String {
    val state = when {
        window.minimized -> stringResource(R.string.open_windows_minimized)
        window.front -> stringResource(R.string.open_windows_front)
        else -> null
    }
    return listOfNotNull(window.program.ifBlank { null }, state).joinToString(" · ")
}

@Composable
private fun AskToClose(title: String, onDismiss: () -> Unit, onClose: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(
                stringResource(R.string.open_windows_ask, title),
                maxLines = 4,
                overflow = TextOverflow.Ellipsis,
            )
        },
        text = { Text(stringResource(R.string.open_windows_ask_about)) },
        confirmButton = {
            TextButton(onClick = onClose) {
                Text(stringResource(R.string.open_windows_close), color = MaterialTheme.colorScheme.error)
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

/** What to say once the window [title] was to be [act]ed on, and whether it is bad news. */
private fun Context.whatCame(act: WindowAct, title: String, answer: WindowsReply): Pair<String, Boolean> =
    when (answer) {
        WindowsReply.Asked(done = true) -> getString(
            when (act) {
                WindowAct.SHOW -> R.string.open_windows_shown
                WindowAct.MINIMIZE -> R.string.open_windows_put_away
                WindowAct.CLOSE -> R.string.open_windows_closed
            },
            title,
        ) to false
        is WindowsReply.Asked -> getString(
            if (act == WindowAct.CLOSE) R.string.open_windows_still_open else R.string.open_windows_not_done,
            title,
        ) to true
        WindowsReply.Off -> getString(R.string.open_windows_off) to true
        WindowsReply.Unsupported -> getString(R.string.open_windows_unsupported) to true
        // It was asked, and may have done it.
        WindowsReply.Silent -> getString(R.string.open_windows_silent) to true
        is WindowsReply.Refused ->
            getString(R.string.open_windows_failed, title, plainErrorText(answer.why)) to true
        is WindowsReply.Listed -> getString(R.string.open_windows_failed, title, plainErrorText(null)) to true
    }

/** Ask for the open windows, or to [act] on the one called [id]. Blocks. */
private fun ask(
    context: Context,
    address: String,
    controlPort: Int,
    act: WindowAct? = null,
    id: String = "",
): WindowsReply {
    linkFromAway(context, address, controlPort)
    return RustCore.openWindows(address, controlPort, act?.word.orEmpty(), id)
        .fold(WindowsReply::read) { WindowsReply.Refused(it.message) }
}
