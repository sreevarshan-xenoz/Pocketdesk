package dev.pocketdesk.android.ui

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.text.format.DateFormat
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.links.LinkRule
import java.io.File
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import zxingcpp.BarcodeReader

/**
 * One still of the computer's screen (BF2), with no session: taken when the
 * sheet opens and again at each tap, never on its own. The still is read
 * from a file of its own in the app's cache and the file deleted at once,
 * so no picture of the computer's screen stays on the phone; one left by an
 * app stopped mid-peek goes the next time the sheet opens.
 *
 * The codes in the still (QR and the like) are read on the phone. "Get its
 * text" asks the computer for the words on its screen, which it reads
 * itself, from the full-size picture as the screen is then.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun PeekSheet(address: String, controlPort: Int, computer: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    var still by remember { mutableStateOf<ImageBitmap?>(null) }
    var seenAt by remember { mutableStateOf<Date?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var looking by remember { mutableStateOf(true) }
    var asks by remember { mutableIntStateOf(0) }
    var codes by remember { mutableStateOf(emptyList<String>()) }
    var words by remember { mutableStateOf<String?>(null) }
    var unread by remember { mutableStateOf<String?>(null) }
    var reading by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(address, controlPort, asks) {
        looking = true
        val got = withContext(Dispatchers.IO) {
            if (asks == 0) Peek.leftovers(context.cacheDir.listFiles().orEmpty().toList()).forEach { it.delete() }
            throughFile(context, Peek.STILL_SUFFIX) { file ->
                RustCore.fetchPeek(address, controlPort, file.path).mapCatching {
                    val picture = decode(file)
                    picture to codesIn(picture)
                }
            }
        }
        got.onSuccess { (picture, found) ->
            still = picture.asImageBitmap()
            codes = found
            seenAt = Date()
            failure = null
            // The last still's words are not this one's.
            words = null
            unread = null
        }.onFailure {
            failure = context.peekFailure(it.message)
        }
        looking = false
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                stringResource(R.string.peek_title, computer),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.titled(),
            )
            if (looking) {
                Text(
                    stringResource(R.string.peek_looking),
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.announced(),
                )
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            }
            failure?.let {
                Text(
                    it,
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.announced(),
                )
            }
            val again = stringResource(R.string.peek_again)
            still?.let { shown ->
                Image(
                    bitmap = shown,
                    contentDescription = stringResource(R.string.peek_image, computer),
                    contentScale = ContentScale.FillWidth,
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(enabled = !looking && !reading, onClickLabel = again) { asks++ },
                )
                seenAt?.let { at ->
                    Text(
                        stringResource(R.string.peek_seen_at, DateFormat.getTimeFormat(context).format(at)),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.announced(),
                    )
                }
            }
            codes.forEach { Code(it) }
            words?.let { Words(it) }
            unread?.let {
                Text(
                    it,
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.announced(),
                )
            }
            if (reading) {
                Text(
                    stringResource(R.string.peek_reading),
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.announced(),
                )
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { asks++ }, enabled = !looking && !reading) { Text(again) }
                if (still != null) {
                    OutlinedButton(
                        enabled = !looking && !reading,
                        onClick = {
                            reading = true
                            unread = null
                            scope.launch {
                                wordsOf(context, address, controlPort)
                                    .onSuccess { words = it }
                                    .onFailure {
                                        words = null
                                        unread = context.peekFailure(it.message)
                                    }
                                reading = false
                            }
                        },
                    ) { Text(stringResource(R.string.peek_get_text)) }
                }
            }
        }
    }
}

/** One code read from the still: what it says, to copy, or to open when it is a web link. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Code(says: String) {
    val context = LocalContext.current
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(start = 16.dp, top = 12.dp, end = 16.dp)) {
            Text(
                stringResource(R.string.peek_code),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.announced(),
            )
            // Whole, or as much as fits: a link is read before it is opened.
            Text(says, style = MaterialTheme.typography.bodyMedium, maxLines = 6, overflow = TextOverflow.Ellipsis)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(onClick = { writeLocalClipboard(context, says) }) {
                    Text(stringResource(R.string.clipboard_copy))
                }
                if (LinkRule.openable(says)) {
                    TextButton(onClick = { context.openLink(says) }) {
                        Text(stringResource(R.string.peek_open_link))
                    }
                }
            }
        }
    }
}

/** The words on the computer's screen, to pick from or to copy whole. */
@Composable
private fun Words(text: String) {
    val context = LocalContext.current
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(start = 16.dp, top = 12.dp, end = 16.dp)) {
            Text(
                stringResource(R.string.peek_words),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.announced(),
            )
            SelectionContainer {
                Text(text, style = MaterialTheme.typography.bodyMedium)
            }
            TextButton(onClick = { writeLocalClipboard(context, text) }) {
                Text(stringResource(R.string.peek_copy_all))
            }
        }
    }
}

private fun Context.openLink(url: String) {
    val open = Intent(Intent.ACTION_VIEW, url.toUri()).addCategory(Intent.CATEGORY_BROWSABLE)
    runCatching { startActivity(open) }
}

/** What the codes in [picture] say; a reader that fails finds none. */
private fun codesIn(picture: Bitmap): List<String> = runCatching {
    val reader = BarcodeReader(BarcodeReader.Options(tryHarder = true, tryInvert = true, tryDownscale = true))
    Peek.codes(reader.read(picture).map { it.text })
}.getOrDefault(emptyList())

/** The words on the computer's screen. */
private suspend fun wordsOf(context: Context, address: String, controlPort: Int): Result<String> =
    withContext(Dispatchers.IO) {
        throughFile(context, Peek.WORDS_SUFFIX) { file ->
            RustCore.fetchPeekText(address, controlPort, file.path).mapCatching { file.readText() }
        }
    }

/**
 * What [fetch] makes of a file of its own (BF2 review: a peek still running
 * from a sheet closed and opened again must not delete this one's), deleted
 * at once; a phone with no room for it is a failure as any other.
 */
private fun <T> throughFile(context: Context, suffix: String, fetch: (File) -> Result<T>): Result<T> = runCatching {
    val file = File.createTempFile(Peek.FILE_PREFIX, suffix, context.cacheDir)
    try {
        fetch(file).getOrThrow()
    } finally {
        file.delete()
    }
}

/** The still in [file], refused when it is larger than a computer sends. */
private fun decode(file: File): Bitmap {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.path, bounds)
    check(Peek.fits(bounds.outWidth, bounds.outHeight)) { "not a picture of a screen" }
    return BitmapFactory.decodeFile(file.path) ?: error("not a picture")
}

/** Why a peek brought no still, in words. */
private fun Context.peekFailure(message: String?): String = when (Peek.refusal(message)) {
    Peek.Refusal.Off -> getString(R.string.peek_off)
    Peek.Refusal.Paused -> getString(R.string.peek_paused)
    Peek.Refusal.Busy -> getString(R.string.peek_busy)
    Peek.Refusal.TooSoon -> getString(R.string.peek_too_soon)
    Peek.Refusal.NoScreen -> getString(R.string.peek_no_screen)
    Peek.Refusal.NotAllowed -> getString(R.string.peek_not_allowed)
    Peek.Refusal.NoReader -> getString(R.string.peek_no_reader)
    Peek.Refusal.NoText -> getString(R.string.peek_no_text)
    Peek.Refusal.NotRead -> getString(R.string.peek_not_read)
    Peek.Refusal.Old -> getString(R.string.peek_old)
    Peek.Refusal.Other -> getString(R.string.peek_failed, plainErrorText(message))
}
