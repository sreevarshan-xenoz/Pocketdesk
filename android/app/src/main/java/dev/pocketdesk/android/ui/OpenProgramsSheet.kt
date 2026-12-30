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
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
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
 * The programs of the computer's menu, with a search box; a tap opens one
 * there. In a session the sheet then closes, as the program is on the screen
 * behind it.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun OpenProgramsSheet(
    address: String,
    controlPort: Int,
    computer: String,
    inSession: Boolean,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var reply by remember(address, controlPort) { mutableStateOf<OpenReply?>(null) }
    var typed by remember { mutableStateOf("") }
    // The program being opened: one at a time.
    var opening by remember { mutableStateOf<String?>(null) }
    // What came of the last one, and whether it is bad news.
    var said by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
    LaunchedEffect(address, controlPort) {
        reply = withContext(Dispatchers.IO) { ask(context, address, controlPort) }
    }

    fun open(program: MenuProgram) {
        if (opening != null) return
        opening = program.name
        said = null
        scope.launch {
            val answer = withContext(Dispatchers.IO) { ask(context, address, controlPort, program.id) }
            opening = null
            if (answer is OpenReply.Opened && inSession) {
                onDismiss()
            } else {
                said = context.whatCame(program.name, answer) to (answer !is OpenReply.Opened)
            }
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp)) {
            Text(
                stringResource(R.string.open_program_title, computer),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.titled().padding(horizontal = 8.dp),
            )
            when (val now = reply) {
                null -> Row(
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 24.dp),
                ) {
                    CircularProgressIndicator(Modifier.size(24.dp))
                    Text(stringResource(R.string.brightness_asking), modifier = Modifier.announced())
                }
                is OpenReply.Listed -> {
                    ProgramBox(typed) { typed = it }
                    val words = opening?.let { stringResource(R.string.open_program_opening, it) to false } ?: said
                    words?.let { (text, bad) -> FilesMessage(text, error = bad) }
                    ProgramList(now.programs, typed, onOpen = ::open)
                }
                is OpenReply.Refused, is OpenReply.Opened -> FilesMessage(
                    stringResource(
                        R.string.open_program_not_listed,
                        context.plainErrorText((now as? OpenReply.Refused)?.why),
                    ),
                    error = true,
                )
                OpenReply.Off -> FilesMessage(stringResource(R.string.open_program_off), error = false)
                OpenReply.Silent -> FilesMessage(stringResource(R.string.brightness_silent), error = false)
            }
        }
    }
}

@Composable
private fun ProgramBox(typed: String, onType: (String) -> Unit) {
    OutlinedTextField(
        value = typed,
        onValueChange = onType,
        label = { Text(stringResource(R.string.open_program_find)) },
        leadingIcon = { LlIcon(LlIcons.Search, null) },
        trailingIcon = if (typed.isNotEmpty()) {
            {
                IconButton(onClick = { onType("") }) {
                    LlIcon(LlIcons.Close, stringResource(R.string.settings_find_clear))
                }
            }
        } else {
            null
        },
        singleLine = true,
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp, vertical = 4.dp),
    )
}

@Composable
private fun ProgramList(programs: List<MenuProgram>, typed: String, onOpen: (MenuProgram) -> Unit) {
    val shown = remember(programs, typed) { OpenReply.fitting(programs, typed) }
    if (shown.isEmpty()) {
        val none = if (programs.isEmpty()) {
            stringResource(R.string.open_program_none)
        } else {
            stringResource(R.string.open_program_no_fit, typed.trim())
        }
        FilesMessage(none, error = false)
        return
    }
    LazyColumn(modifier = Modifier.padding(bottom = 24.dp)) {
        items(shown, key = { it.id }) { program ->
            ListItem(
                colors = onSheet(),
                headlineContent = { Text(program.name, maxLines = 2, overflow = TextOverflow.Ellipsis) },
                supportingContent = if (program.about.isEmpty() || program.about == program.name) {
                    null
                } else {
                    { Text(program.about, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                },
                modifier = Modifier.clickable(
                    onClickLabel = stringResource(R.string.open_program_open),
                    role = Role.Button,
                ) { onOpen(program) },
            )
        }
    }
}

/** What to say once [name] was to be opened. */
private fun Context.whatCame(name: String, answer: OpenReply): String = when (answer) {
    is OpenReply.Opened -> getString(R.string.open_program_opened, answer.name)
    is OpenReply.Refused -> getString(R.string.open_program_failed, name, plainErrorText(answer.why))
    OpenReply.Off -> getString(R.string.open_program_off)
    // It was asked, and may have done it.
    OpenReply.Silent -> getString(R.string.open_program_silent, name)
    is OpenReply.Listed -> getString(R.string.open_program_failed, name, plainErrorText(null))
}

/** Ask for the programs, or to open the one called [open]. Blocks. */
private fun ask(context: Context, address: String, controlPort: Int, open: String = ""): OpenReply {
    linkFromAway(context, address, controlPort)
    return RustCore.openProgram(address, controlPort, open)
        .fold(OpenReply::read) { OpenReply.Refused(it.message) }
}
