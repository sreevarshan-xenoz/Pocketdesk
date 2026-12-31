package dev.pocketdesk.android.ui

import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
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
import dev.pocketdesk.android.scan.CodeReply
import dev.pocketdesk.android.scan.ThenKey
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.UUID

/**
 * The texts kept on this phone: a tap types one where the computer's cursor
 * is, and the pen changes it. In a session the sheet closes once a text is
 * typed, as it is on the screen behind it.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SavedTextsSheet(
    address: String,
    controlPort: Int,
    computer: String,
    inSession: Boolean,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var texts by remember { mutableStateOf(SavedTexts.all(context)) }
    // The one being written: its id, a new one's too.
    var writing by rememberSaveable { mutableStateOf<String?>(null) }
    // The one on its way: one at a time.
    var typing by remember { mutableStateOf<String?>(null) }
    // What came of the last one, and whether it is bad news.
    var said by remember { mutableStateOf<Pair<String, Boolean>?>(null) }

    fun type(text: SavedText) {
        if (typing != null) return
        typing = text.shown
        said = null
        scope.launch {
            val reply = ask(context, address, controlPort, text)
            typing = null
            if (reply == CodeReply.Typed && inSession) {
                onDismiss()
            } else {
                said = context.whatCame(text.shown, reply) to (reply != CodeReply.Typed)
            }
        }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        val id = writing
        if (id != null) {
            WriteText(
                was = texts.firstOrNull { it.id == id },
                onSave = { name, text, enter ->
                    SavedTexts.save(context, SavedText(id, name, text, enter))
                    texts = SavedTexts.all(context)
                    writing = null
                },
                onDelete = {
                    SavedTexts.delete(context, id)
                    texts = SavedTexts.all(context)
                    writing = null
                },
                onCancel = { writing = null },
            )
        } else {
            Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        stringResource(R.string.saved_texts),
                        style = MaterialTheme.typography.titleMedium,
                        modifier = Modifier.weight(1f).titled().padding(horizontal = 8.dp),
                    )
                    IconButton(
                        // Not while one is typed: in a session the sheet closes after.
                        enabled = typing == null && texts.size < SavedTexts.MOST,
                        onClick = {
                            said = null
                            writing = UUID.randomUUID().toString()
                        },
                    ) { LlIcon(LlIcons.Add, stringResource(R.string.saved_texts_new)) }
                }
                Text(
                    stringResource(if (texts.isEmpty()) R.string.saved_texts_none else R.string.saved_texts_hint, computer),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                )
                val words = typing?.let { stringResource(R.string.saved_texts_typing, it) to false } ?: said
                words?.let { (what, bad) -> FilesMessage(what, error = bad) }
                TextList(
                    texts,
                    enabled = typing == null,
                    onType = ::type,
                    onWrite = {
                        said = null
                        writing = it.id
                    },
                )
            }
        }
    }
}

@Composable
private fun TextList(
    texts: List<SavedText>,
    enabled: Boolean,
    onType: (SavedText) -> Unit,
    onWrite: (SavedText) -> Unit,
) {
    LazyColumn(modifier = Modifier.padding(bottom = 24.dp)) {
        items(texts, key = { it.id }) { text ->
            ListItem(
                colors = onSheet(),
                headlineContent = { Text(text.shown, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                supportingContent = {
                    val more = text.name.isNotBlank() || '\n' in text.text.trim()
                    if (more) Text(text.text.trim(), maxLines = 2, overflow = TextOverflow.Ellipsis)
                },
                trailingContent = {
                    IconButton(enabled = enabled, onClick = { onWrite(text) }) {
                        LlIcon(LlIcons.Pen, stringResource(R.string.saved_texts_change, text.shown))
                    }
                },
                modifier = Modifier.clickable(
                    enabled = enabled,
                    onClickLabel = stringResource(R.string.saved_texts_type),
                    role = Role.Button,
                ) { onType(text) },
            )
        }
    }
}

/** A new text, or the one that [was]. */
@Composable
private fun WriteText(
    was: SavedText?,
    onSave: (name: String, text: String, enter: Boolean) -> Unit,
    onDelete: () -> Unit,
    onCancel: () -> Unit,
) {
    var name by rememberSaveable { mutableStateOf(was?.name.orEmpty()) }
    var text by rememberSaveable { mutableStateOf(was?.text.orEmpty()) }
    var enter by rememberSaveable { mutableStateOf(was?.enter ?: false) }
    var sure by remember { mutableStateOf(false) }
    val tooLong = text.isNotBlank() && !SavedTexts.fits(text)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp)
            .padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(
            stringResource(if (was == null) R.string.saved_texts_new else R.string.saved_texts_change_title),
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.titled(),
        )
        OutlinedTextField(
            value = text,
            onValueChange = { text = it },
            label = { Text(stringResource(R.string.saved_texts_text)) },
            isError = tooLong,
            supportingText = {
                Text(stringResource(if (tooLong) R.string.saved_texts_too_long else R.string.saved_texts_kept))
            },
            modifier = Modifier.fillMaxWidth().heightIn(min = 120.dp),
        )
        OutlinedTextField(
            value = name,
            onValueChange = { name = it.take(80) },
            label = { Text(stringResource(R.string.saved_texts_name)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .toggleable(value = enter, role = Role.Switch, onValueChange = { enter = it }),
        ) {
            Text(
                stringResource(R.string.send_text_enter),
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.weight(1f),
            )
            Switch(checked = enter, onCheckedChange = null)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (was != null) {
                TextButton(onClick = { sure = true }) {
                    Text(stringResource(R.string.saved_texts_delete), color = MaterialTheme.colorScheme.error)
                }
            }
            Spacer(Modifier.weight(1f))
            TextButton(onClick = onCancel) { Text(stringResource(R.string.cancel)) }
            Button(enabled = SavedTexts.fits(text), onClick = { onSave(name.trim(), text, enter) }) {
                Text(stringResource(R.string.save))
            }
        }
    }
    if (sure && was != null) {
        AlertDialog(
            onDismissRequest = { sure = false },
            title = {
                Text(
                    stringResource(R.string.saved_texts_ask, was.shown),
                    maxLines = 4,
                    overflow = TextOverflow.Ellipsis,
                )
            },
            text = { Text(stringResource(R.string.saved_texts_ask_about)) },
            confirmButton = {
                TextButton(onClick = onDelete) {
                    Text(stringResource(R.string.saved_texts_delete), color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { sure = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

private fun Context.whatCame(name: String, reply: CodeReply): String = when (reply) {
    CodeReply.Typed -> getString(R.string.saved_texts_typed, name)
    is CodeReply.Refused -> getString(R.string.code_scan_failed, plainErrorText(reply.why))
    CodeReply.Off -> getString(R.string.saved_texts_off)
    CodeReply.Silent -> getString(R.string.code_scan_silent)
}

/** Have [text] typed on the computer. */
private suspend fun ask(context: Context, address: String, controlPort: Int, text: SavedText): CodeReply =
    withContext(Dispatchers.IO) {
        linkFromAway(context, address, controlPort)
        // The sheet was closed meanwhile: nothing is typed any more.
        ensureActive()
        val then = if (text.enter) ThenKey.ENTER else ThenKey.NONE
        RustCore.typeText(address, controlPort, text.text, then.wire, saved = true)
            .fold(CodeReply::read) { CodeReply.Refused(it.message) }
    }
