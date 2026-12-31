package dev.pocketdesk.android.ui

import android.content.Context
import android.text.format.DateUtils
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
import androidx.compose.material3.rememberModalBottomSheetState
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
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** How long after the last letter the computer is asked for the words. */
private const val TYPING_PAUSE_MS = 300L

/**
 * The last texts copied on the computer: a tap puts one on this phone's
 * clipboard, its button on the computer's again. The computer looks for the
 * words, as it has each text whole.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ComputerCopiesSheet(address: String, controlPort: Int, computer: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var reply by remember(address, controlPort) { mutableStateOf<CopiesReply?>(null) }
    var typed by remember { mutableStateOf("") }
    // Asked again once one is on the computer's clipboard: it is the newest then.
    var round by remember { mutableIntStateOf(0) }
    var busy by remember { mutableStateOf(false) }
    // What came of the last tap, and whether it is bad news.
    var said by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
    LaunchedEffect(address, controlPort, typed, round) {
        if (reply != null) delay(TYPING_PAUSE_MS)
        reply = withContext(Dispatchers.IO) { ask(context, address, controlPort, find = typed) }
    }

    fun take(copy: ComputerCopy) {
        if (busy) return
        busy = true
        scope.launch {
            val whole = if (copy.more) {
                withContext(Dispatchers.IO) { ask(context, address, controlPort, get = copy.id) }
            } else {
                CopiesReply.Whole(copy.text, cut = false)
            }
            busy = false
            if (whole is CopiesReply.Whole) writeLocalClipboard(context, whole.text)
            said = context.whatCame(whole)
        }
    }

    fun put(copy: ComputerCopy) {
        if (busy) return
        busy = true
        scope.launch {
            val answer = withContext(Dispatchers.IO) { ask(context, address, controlPort, put = copy.id) }
            busy = false
            said = context.whatCame(answer)
            if (answer == CopiesReply.Put) round++
        }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp)) {
            Text(
                stringResource(R.string.computer_copies_title, computer),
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
                is CopiesReply.Listed -> {
                    if (now.any) FindBox(typed) { typed = it }
                    said?.let { (text, bad) -> FilesMessage(text, error = bad) }
                    CopyList(now, enabled = !busy, onTake = ::take, onPut = ::put)
                }
                CopiesReply.Off -> FilesMessage(stringResource(R.string.computer_copies_off), error = false)
                CopiesReply.Silent -> FilesMessage(stringResource(R.string.brightness_silent), error = false)
                is CopiesReply.Refused, is CopiesReply.Whole, CopiesReply.Put -> FilesMessage(
                    stringResource(
                        R.string.computer_copies_not_listed,
                        context.plainErrorText((now as? CopiesReply.Refused)?.why),
                    ),
                    error = true,
                )
            }
        }
    }
}

@Composable
private fun FindBox(typed: String, onType: (String) -> Unit) {
    OutlinedTextField(
        value = typed,
        onValueChange = onType,
        label = { Text(stringResource(R.string.computer_copies_find)) },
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
        modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
    )
}

@Composable
private fun CopyList(
    listed: CopiesReply.Listed,
    enabled: Boolean,
    onTake: (ComputerCopy) -> Unit,
    onPut: (ComputerCopy) -> Unit,
) {
    if (listed.copies.isEmpty()) {
        val none = if (listed.any) R.string.computer_copies_not_found else R.string.computer_copies_none
        FilesMessage(stringResource(none), error = false)
        return
    }
    LazyColumn(modifier = Modifier.padding(bottom = 24.dp)) {
        items(listed.copies, key = { it.id }) { copy ->
            ListItem(
                colors = onSheet(),
                headlineContent = {
                    Text(
                        copy.text.trim(),
                        style = MaterialTheme.typography.bodyMedium,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                supportingContent = { Text(whenAndWhere(copy), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                trailingContent = {
                    IconButton(enabled = enabled, onClick = { onPut(copy) }) {
                        LlIcon(LlIcons.Desktop, stringResource(R.string.computer_copies_put))
                    }
                },
                modifier = Modifier.clickable(
                    enabled = enabled,
                    onClickLabel = stringResource(R.string.computer_copies_take),
                    role = Role.Button,
                ) { onTake(copy) },
            )
        }
    }
}

/** When it was copied, and where unless that was the computer. */
@Composable
private fun whenAndWhere(copy: ComputerCopy): String {
    val now = System.currentTimeMillis()
    val at = copy.at * 1000
    val ago = when {
        at <= 0 -> null
        now - at < DateUtils.MINUTE_IN_MILLIS -> stringResource(R.string.computer_copies_now)
        else -> DateUtils.getRelativeTimeSpanString(at, now, DateUtils.MINUTE_IN_MILLIS).toString()
    }
    val from = when (copy.from) {
        ComputerCopy.From.COMPUTER -> null
        ComputerCopy.From.THIS_PHONE -> stringResource(R.string.computer_copies_from_here)
        ComputerCopy.From.ANOTHER -> stringResource(R.string.computer_copies_from_another)
    }
    return listOfNotNull(ago, from).joinToString(" · ")
}

private fun Context.whatCame(reply: CopiesReply): Pair<String, Boolean> = when (reply) {
    is CopiesReply.Whole ->
        getString(if (reply.cut) R.string.computer_copies_taken_cut else R.string.computer_copies_taken) to false
    CopiesReply.Put -> getString(R.string.computer_copies_is_put) to false
    CopiesReply.Off -> getString(R.string.computer_copies_off) to true
    CopiesReply.Silent -> getString(R.string.brightness_silent) to true
    is CopiesReply.Refused -> getString(R.string.computer_copies_failed, plainErrorText(reply.why)) to true
    is CopiesReply.Listed -> getString(R.string.computer_copies_failed, plainErrorText(null)) to true
}

/** Ask for the copies with [find] in them, for one whole, or for one to be [put] there again. Blocks. */
private fun ask(
    context: Context,
    address: String,
    controlPort: Int,
    find: String = "",
    get: String = "",
    put: String = "",
): CopiesReply {
    linkFromAway(context, address, controlPort)
    return RustCore.computerCopies(address, controlPort, find, get, put)
        .fold(CopiesReply::read) { CopiesReply.Refused(it.message) }
}
