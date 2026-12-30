package dev.pocketdesk.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The search box over the computer's files. It looks when Search is pressed: each look reads the computer's disk. */
@Composable
internal fun FindFileBox(typed: String, onType: (String) -> Unit, onSearch: () -> Unit) {
    val keyboard = LocalSoftwareKeyboardController.current
    OutlinedTextField(
        value = typed,
        onValueChange = { onType(it.take(FindReply.MOST_CHARS)) },
        label = { Text(stringResource(R.string.find_file)) },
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
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = {
            keyboard?.hide()
            onSearch()
        }),
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp, vertical = 4.dp),
    )
}

/** What the computer finds for [name], asked again with another [look]. A folder [onPick]ed is opened, a file downloaded; [onBack] is to the folders. */
@Composable
internal fun FoundFiles(
    address: String,
    controlPort: Int,
    name: String,
    look: Int,
    onBack: () -> Unit,
    onPick: (RemoteEntry) -> Unit,
) {
    val context = LocalContext.current
    var reply by remember { mutableStateOf<FindReply?>(null) }
    LaunchedEffect(address, controlPort, name, look) {
        reply = null
        reply = withContext(Dispatchers.IO) {
            linkFromAway(context, address, controlPort)
            RustCore.findFiles(address, controlPort, name)
        }.fold(FindReply::read) { FindReply.Refused(context.plainErrorText(it.message)) }
    }
    BackHandler(onBack = onBack)
    ListItem(
        colors = onSheet(),
        headlineContent = { Text(stringResource(R.string.find_file_back)) },
        leadingContent = { LlIcon(LlIcons.ArrowBack, null) },
        modifier = Modifier.clickable(onClick = onBack),
    )
    when (val said = reply) {
        null -> {
            FilesMessage(stringResource(R.string.find_file_looking), error = false)
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(bottom = 24.dp),
                horizontalArrangement = Arrangement.Center,
            ) { CircularProgressIndicator() }
        }
        is FindReply.Refused -> FilesMessage(
            stringResource(R.string.find_file_failed, said.why ?: stringResource(R.string.find_file_no_reason)),
            error = true,
        )
        FindReply.Off -> FilesMessage(stringResource(R.string.find_file_off), error = false)
        FindReply.Silent -> FilesMessage(stringResource(R.string.brightness_silent), error = false)
        is FindReply.Listed -> LazyColumn(modifier = Modifier.padding(bottom = 24.dp)) {
            if (said.found.isEmpty()) {
                val none = if (said.part) R.string.find_file_none_part else R.string.find_file_none
                item { FilesMessage(stringResource(none, name), error = false) }
            } else if (said.part) {
                item { FilesMessage(stringResource(R.string.find_file_part), error = false) }
            }
            if (said.more) {
                item { FilesMessage(stringResource(R.string.find_file_more, said.found.size), error = false) }
            }
            items(said.found, key = { it.path }) { entry -> FoundFile(entry, said.home) { onPick(entry) } }
        }
    }
}

@Composable
private fun FoundFile(entry: RemoteEntry, home: String, onPick: () -> Unit) {
    val about = listOf(
        if (entry.isDirectory) "" else RemoteFiles.humanSize(entry.size),
        RemoteFiles.placeOf(entry, home),
    ).filter { it.isNotEmpty() }.joinToString(" · ")
    ListItem(
        colors = onSheet(),
        // Two lines: what a long name ends in is often what tells it apart.
        headlineContent = { Text(entry.name, maxLines = 2, overflow = TextOverflow.Ellipsis) },
        supportingContent = if (about.isEmpty()) {
            null
        } else {
            { Text(about, maxLines = 2, overflow = TextOverflow.Ellipsis) }
        },
        leadingContent = { LlIcon(if (entry.isDirectory) LlIcons.Folder else LlIcons.File, null) },
        modifier = Modifier.clickable(onClick = onPick),
    )
}
