package dev.pocketdesk.android.ui

import android.content.Context
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.Prefs
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.service.FileDates
import dev.pocketdesk.android.service.SourceId
import dev.pocketdesk.android.service.TransferService
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** The computer's browse reply (F7b) as a [RemoteFolder]. */
fun parseRemoteFolder(json: String): RemoteFolder {
    val o = JSONObject(json)
    return RemoteFolder(
        path = o.optString("path"),
        parent = if (o.isNull("parent")) null else o.optString("parent").ifEmpty { null },
        entries = RemoteFiles.sorted(remoteEntries(o, "files")),
        error = if (o.isNull("error")) null else o.optString("error").ifEmpty { null },
        truncated = o.optBoolean("truncated"),
        recent = remoteEntries(o, "recent"),
    )
}

/** The files and folders [answer] names under [name]. */
internal fun remoteEntries(answer: JSONObject, name: String): List<RemoteEntry> {
    val files = answer.optJSONArray(name) ?: JSONArray()
    return (0 until files.length()).mapNotNull { i ->
        val f = files.optJSONObject(i) ?: return@mapNotNull null
        val path = f.optString("path")
        if (path.isEmpty()) return@mapNotNull null
        RemoteEntry(
            name = f.optString("name"),
            path = path,
            isDirectory = f.optBoolean("isDirectory"),
            size = f.optLong("size"),
            modified = f.optLong("modified"),
        )
    }
}

/**
 * The computer's home folder, browsed from the session (F7b) or Home. Folders open
 * in place, Up goes back, and a file is downloaded to Downloads/Pocketdesk
 * after a confirm that shows its size.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RemoteFilesSheet(
    address: String,
    controlPort: Int,
    /**
     * A whole folder is offered by the computer file by file, and only a
     * session takes the offers: from Home there is no such row.
     */
    inSession: Boolean = true,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    // "" is the home folder.
    var path by remember { mutableStateOf("") }
    var folder by remember { mutableStateOf<RemoteFolder?>(null) }
    // The last folder that loaded, so a failed load still has a way back.
    var lastGood by remember { mutableStateOf<RemoteFolder?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var confirm by remember { mutableStateOf<RemoteEntry?>(null) }
    // What is typed in the search box, and the name being looked for: the
    // folders are away while there is one.
    var typed by remember { mutableStateOf("") }
    var lookedFor by remember { mutableStateOf<String?>(null) }
    // Counts the presses of Search: the same name is looked for again.
    var looks by remember { mutableIntStateOf(0) }
    // T6b: a whole folder from the computer, asked for after a confirm; one
    // request at a time.
    var confirmFolder by remember { mutableStateOf<RemoteFolder?>(null) }
    var asking by remember { mutableStateOf(false) }
    // T6b: a folder from the phone, picked with the system's folder picker.
    val pickFolder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        if (tree != null) TransferService.sendFolder(context, address, controlPort, tree)
    }

    LaunchedEffect(address, controlPort, path) {
        folder = null
        failure = null
        val result = withContext(Dispatchers.IO) {
            // From Home none may be up, and a computer away has no other road.
            linkFromAway(context, address, controlPort)
            RustCore.listRemoteFiles(address, controlPort, path, Prefs.recentFiles(context)).mapCatching(::parseRemoteFolder)
        }
        result.onSuccess {
            folder = it
            if (it.error == null) lastGood = it
        }.onFailure { failure = context.plainErrorText(it.message) }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        Column(modifier = Modifier.padding(horizontal = 8.dp)) {
            Text(
                stringResource(R.string.row_files).trimEnd('…'),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.padding(start = 8.dp).titled(),
            )
            FindFileBox(
                typed = typed,
                onType = {
                    typed = it
                    if (it.isBlank()) lookedFor = null
                },
                onSearch = {
                    lookedFor = typed.trim().ifEmpty { null }
                    looks++
                },
            )
            val name = lookedFor
            if (name != null) {
                FoundFiles(
                    address = address,
                    controlPort = controlPort,
                    name = name,
                    look = looks,
                    onBack = {
                        typed = ""
                        lookedFor = null
                    },
                    onPick = { entry ->
                        if (entry.isDirectory) {
                            typed = ""
                            lookedFor = null
                            path = entry.path
                        } else {
                            confirm = entry
                        }
                    },
                )
            } else {
                val here = folder?.path?.let(RemoteFiles::title).orEmpty()
                if (here.isNotEmpty()) {
                    Text(
                        here,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(start = 8.dp, bottom = 4.dp),
                    )
                }
                ListItem(
                    colors = onSheet(),
                    headlineContent = { Text(stringResource(R.string.files_send_folder)) },
                    supportingContent = { Text(stringResource(R.string.files_send_folder_summary)) },
                    leadingContent = { LlIcon(LlIcons.Folder, null) },
                    modifier = Modifier.clickable { pickFolder.launch(null) },
                )
                val parent = folder?.parent ?: if (failure != null) RemoteFiles.wayBack(path, lastGood) else null
                if (parent != null) {
                    ListItem(
                        colors = onSheet(),
                        headlineContent = { Text(stringResource(R.string.files_up)) },
                        leadingContent = { LlIcon(LlIcons.ArrowBack, null) },
                        modifier = Modifier.clickable { path = parent },
                    )
                }
                folder?.takeIf { inSession && RemoteFiles.canDownloadWhole(it) }?.let { here ->
                    ListItem(
                        colors = onSheet(),
                        headlineContent = { Text(stringResource(R.string.files_download_folder)) },
                        supportingContent = { Text(stringResource(R.string.files_download_folder_summary)) },
                        leadingContent = { LlIcon(LlIcons.Folder, null) },
                        modifier = Modifier.clickable(enabled = !asking) { confirmFolder = here },
                    )
                }
                HorizontalDivider()
                val shown = folder
                when {
                    failure != null -> FilesMessage(stringResource(R.string.files_failed, failure.orEmpty()), error = true)
                    shown == null -> Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(vertical = 24.dp),
                        horizontalArrangement = Arrangement.Center,
                    ) { CircularProgressIndicator() }
                    shown.error != null -> FilesMessage(stringResource(R.string.files_failed, shown.error), error = true)
                    shown.entries.isEmpty() && shown.recent.isEmpty() -> FilesMessage(stringResource(R.string.files_empty), error = false)
                    else -> LazyColumn(modifier = Modifier.padding(bottom = 24.dp)) {
                        // First, where it is seen: the rest of a huge folder is not listed.
                        if (shown.truncated) {
                            item { FilesMessage(stringResource(R.string.files_truncated), error = false) }
                        }
                        // Continue where the computer was left: its recent files first.
                        if (shown.recent.isNotEmpty()) {
                            item { FilesHeading(stringResource(R.string.files_recent)) }
                            items(shown.recent, key = { "recent:" + it.path }) { entry ->
                                val within = RemoteFiles.folderOf(entry, shown.path)
                                val size = RemoteFiles.humanSize(entry.size)
                                ListItem(
                                    colors = onSheet(),
                                    headlineContent = {
                                        Text(entry.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    },
                                    supportingContent = {
                                        Text(
                                            if (within.isEmpty()) size else "$size · $within",
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    },
                                    leadingContent = { LlIcon(LlIcons.File, null) },
                                    modifier = Modifier.clickable { confirm = entry },
                                )
                            }
                            item { FilesHeading(stringResource(R.string.files_all)) }
                        }
                        items(shown.entries, key = { it.path }) { entry ->
                            ListItem(
                                colors = onSheet(),
                                headlineContent = {
                                    Text(entry.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                },
                                supportingContent = if (entry.isDirectory) {
                                    null
                                } else {
                                    { Text(RemoteFiles.humanSize(entry.size)) }
                                },
                                leadingContent = {
                                    LlIcon(if (entry.isDirectory) LlIcons.Folder else LlIcons.File, null)
                                },
                                modifier = Modifier.clickable {
                                    if (entry.isDirectory) path = entry.path else confirm = entry
                                },
                            )
                        }
                    }
                }
            }
        }
    }

    confirm?.let { entry ->
        AlertDialog(
            onDismissRequest = { confirm = null },
            title = { Text(stringResource(R.string.files_download_title, entry.name)) },
            text = { Text(stringResource(R.string.files_download_text, RemoteFiles.humanSize(entry.size))) },
            confirmButton = {
                TextButton(onClick = {
                    confirm = null
                    download(context, address, controlPort, entry)
                }) { Text(stringResource(R.string.files_download)) }
            },
            dismissButton = {
                TextButton(onClick = { confirm = null }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }

    confirmFolder?.let { asked ->
        val name = RemoteFiles.title(asked.path)
        val askedText = stringResource(R.string.files_download_folder_asked, name)
        AlertDialog(
            onDismissRequest = { confirmFolder = null },
            title = { Text(stringResource(R.string.files_download_title, name)) },
            text = { Text(stringResource(R.string.files_download_folder_text)) },
            confirmButton = {
                TextButton(onClick = {
                    confirmFolder = null
                    asking = true
                    val appContext = context.applicationContext
                    folderRequests.launch {
                        val answer = withContext(Dispatchers.IO) {
                            RustCore.fetchFolder(address, controlPort, asked.path)
                        }
                        asking = false
                        val message = answer.fold(
                            { askedText },
                            { appContext.plainErrorText(it.message) },
                        )
                        Toast.makeText(appContext, message, Toast.LENGTH_LONG).show()
                    }
                }) { Text(stringResource(R.string.files_download)) }
            },
            dismissButton = {
                TextButton(onClick = { confirmFolder = null }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }
}

/**
 * Folder requests outlive the sheet: the computer's answer (up to 30 s
 * away) is still shown when the sheet was closed before it came.
 */
private val folderRequests = CoroutineScope(SupervisorJob() + Dispatchers.Main)

/** The title over a part of the list. */
@Composable
private fun FilesHeading(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier
            .padding(start = 16.dp, top = 12.dp, bottom = 4.dp)
            .semantics { heading() },
    )
}

@Composable
internal fun FilesMessage(text: String, error: Boolean) {
    Text(
        text,
        color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
        modifier = Modifier.padding(horizontal = 8.dp, vertical = 16.dp).announced(),
    )
}

private fun download(context: Context, address: String, controlPort: Int, entry: RemoteEntry) {
    val source = SourceId.of(entry.path, entry.size, entry.modified)
    // Its date from the listing goes with it, as an offer's does (K1 review).
    TransferService.receive(
        context, address, controlPort, false, entry.path, entry.name, entry.size, source,
        lastModified = FileDates.fromListing(entry.modified),
    )
    Toast.makeText(context, context.getString(R.string.files_download_started, entry.name), Toast.LENGTH_SHORT).show()
}

/** The place in a folder send an offer names (T6b), if it names one. */
fun folderPartOf(offer: org.json.JSONObject): RustCore.FolderPart? {
    val id = offer.optString("folderId").ifEmpty { return null }
    val folder = offer.optString("folder").ifEmpty { return null }
    val path = offer.optJSONArray("path") ?: return null
    val names = (0 until path.length()).map { path.optString(it) }
    return if (names.isEmpty() || names.any { it.isEmpty() }) null else RustCore.FolderPart(id, folder, names)
}

/**
 * Files the computer's owner sent this phone (F7b): while the session is
 * up, each offer the bridge latched is downloaded to Downloads, with the
 * transfer notification as its progress and record.
 */
@Composable
fun FileOffersEffect(address: String, controlPort: Int) {
    val context = LocalContext.current
    LaunchedEffect(address, controlPort) {
        while (isActive) {
            val offers = withContext(Dispatchers.IO) { RustCore.takeFileOffers() }
            runCatching { JSONArray(offers) }.getOrNull()?.let { list ->
                for (i in 0 until list.length()) {
                    val offer = list.optJSONObject(i) ?: continue
                    val id = offer.optString("id").ifEmpty { continue }
                    // Offered again while in hand (S2): already taken.
                    if (!dev.pocketdesk.android.service.OfferHand.shared.claim(id, android.os.SystemClock.elapsedRealtime())) continue
                    // A file of a folder whose place the phone may not make
                    // is declined with the reason, never saved elsewhere.
                    val refused = offer.optString("folderRefused")
                    if (refused.isNotEmpty()) {
                        withContext(Dispatchers.IO) { RustCore.declineOffer(address, controlPort, id, refused) }
                        continue
                    }
                    TransferService.receive(
                        context,
                        address,
                        controlPort,
                        true,
                        id,
                        offer.optString("name").ifEmpty { "download" },
                        offer.optLong("size"),
                        offer.optString("source"),
                        folderPartOf(offer),
                        offer.optLong("lastModified"),
                    )
                }
            }
            delay(1_000)
        }
    }
}
