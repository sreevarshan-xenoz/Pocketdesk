package dev.pocketdesk.android.scan

import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.R
import dev.pocketdesk.android.ui.LlIcon
import dev.pocketdesk.android.ui.LlIcons
import dev.pocketdesk.android.ui.titled
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** One photo with the page's corners on it, to be dragged where they belong. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ScanCorners(
    page: ScanPage,
    onChange: (ScanPage) -> Unit,
    onAgain: () -> Unit,
    onKeep: () -> Unit,
    onBack: () -> Unit,
) {
    BackHandler(onBack = onBack)
    val photo by pictureOf(page.photo) { ScanRender.preview(page.photo, ScanActivity.PREVIEW) }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.scan_corners), modifier = Modifier.titled()) },
                navigationIcon = {
                    IconButton(onClick = onBack) { LlIcon(LlIcons.ArrowBack, stringResource(R.string.settings_back)) }
                },
            )
        },
    ) { inner ->
        Column(Modifier.fillMaxSize().padding(inner), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(
                stringResource(R.string.scan_corners_hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(horizontal = 16.dp),
            )
            Box(Modifier.weight(1f).fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) {
                photo?.getOrNull()?.let { Corners(it, page.quad) { quad -> onChange(page.copy(quad = quad)) } }
                    ?: NoPicture(failed = photo != null)
            }
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
            ) {
                FilterChip(
                    selected = page.clean,
                    onClick = { onChange(page.copy(clean = !page.clean)) },
                    label = { Text(stringResource(R.string.scan_white)) },
                    leadingIcon = if (page.clean) ({ LlIcon(LlIcons.Check, null, size = 18.dp) }) else null,
                )
                TextButton(onClick = { onChange(page.copy(quad = Quad.ALL)) }) { Text(stringResource(R.string.scan_whole)) }
            }
            Row(
                Modifier.fillMaxWidth().padding(16.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                OutlinedButton(onClick = onAgain, modifier = Modifier.weight(1f)) { Text(stringResource(R.string.scan_again)) }
                Button(onClick = onKeep, enabled = photo?.isSuccess == true, modifier = Modifier.weight(1f)) {
                    Text(stringResource(R.string.scan_keep))
                }
            }
        }
    }
}

@Composable
private fun Corners(photo: ImageBitmap, quad: Quad, onQuad: (Quad) -> Unit) {
    val latest by rememberUpdatedState(quad)
    val change by rememberUpdatedState(onQuad)
    var held by remember { mutableStateOf<Int?>(null) }
    val line = MaterialTheme.colorScheme.primary
    val what = stringResource(R.string.scan_photo)
    BoxWithConstraints(Modifier.aspectRatio(photo.width / photo.height.toFloat()).fillMaxSize()) {
        Canvas(
            Modifier
                .fillMaxSize()
                .semantics { contentDescription = what }
                .pointerInput(photo) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        val places = latest.corners.map { Offset(it.x * size.width, it.y * size.height) }
                        val near = places.indices.minBy { (places[it] - down.position).getDistance() }
                        if ((places[near] - down.position).getDistance() > 56.dp.toPx()) return@awaitEachGesture
                        down.consume()
                        held = near
                        // By how far the finger moves, so that it need not cover the corner.
                        var at = places[near]
                        drag(down.id) { move ->
                            at += move.position - move.previousPosition
                            move.consume()
                            change(latest.moved(near, Spot(at.x / size.width, at.y / size.height)))
                        }
                        held = null
                    }
                },
        ) {
            drawImage(photo, dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()))
            val places = quad.corners.map { Offset(it.x * size.width, it.y * size.height) }
            val outline = Path().apply {
                places.forEachIndexed { i, p -> if (i == 0) moveTo(p.x, p.y) else lineTo(p.x, p.y) }
                close()
            }
            clipPath(outline, ClipOp.Difference) { drawRect(Color.Black.copy(alpha = 0.5f)) }
            drawPath(outline, line, style = Stroke(3.dp.toPx()))
            places.forEachIndexed { i, p ->
                drawCircle(Color.White, 11.dp.toPx(), p)
                drawCircle(line, (if (held == i) 9.dp else 7.dp).toPx(), p)
            }
            // The corner under the finger, larger, on the other side of the photo.
            held?.let { i ->
                val at = places[i]
                val radius = min(56.dp.toPx(), size.minDimension / 4)
                val glass = Offset(if (at.x < size.width / 2) size.width - radius else radius, radius)
                val circle = Path().apply { addOval(Rect(glass, radius)) }
                clipPath(circle) {
                    drawRect(Color.Black)
                    withTransform({
                        translate(glass.x - at.x, glass.y - at.y)
                        scale(LOUPE, LOUPE, at)
                    }) {
                        drawImage(photo, IntOffset.Zero, dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()))
                        drawPath(outline, line, style = Stroke(1.dp.toPx()))
                    }
                }
                drawPath(circle, Color.White, style = Stroke(2.dp.toPx()))
            }
        }
        // For a screen reader or a switch, which cannot drag: each corner by itself.
        quad.corners.forEachIndexed { i, at ->
            val name = stringResource(CORNER_NAMES[i])
            val moves = CORNER_MOVES.map { (label, across, down) ->
                CustomAccessibilityAction(stringResource(label)) {
                    val now = latest.corners[i]
                    change(latest.moved(i, Spot(now.x + across, now.y + down)))
                    true
                }
            }
            Box(
                Modifier
                    .absoluteOffset(maxWidth * at.x - CORNER / 2, maxHeight * at.y - CORNER / 2)
                    .size(CORNER)
                    .semantics {
                        contentDescription = name
                        customActions = moves
                    },
            )
        }
    }
}

private val CORNER = 48.dp

/** In [Quad.corners]' order. */
private val CORNER_NAMES =
    listOf(R.string.scan_top_left, R.string.scan_top_right, R.string.scan_bottom_right, R.string.scan_bottom_left)

/** A hundredth of the photo at a time. */
private val CORNER_MOVES = listOf(
    Triple(R.string.scan_move_up, 0f, -0.01f),
    Triple(R.string.scan_move_down, 0f, 0.01f),
    Triple(R.string.scan_move_left, -0.01f, 0f),
    Triple(R.string.scan_move_right, 0.01f, 0f),
)

private const val LOUPE = 2.5f

/** The pages so far, as they will be, and what goes on from here. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ScanPages(
    pages: List<ScanPage>,
    computer: String,
    finding: Boolean,
    written: Int?,
    returned: Boolean,
    onEdit: (Int) -> Unit,
    onTurn: (Int) -> Unit,
    onRemove: (Int) -> Unit,
    onAdd: () -> Unit,
    onSend: () -> Unit,
    onBack: () -> Unit,
) {
    val busy = finding || written != null
    // Leaving deletes the photos: one is soon taken again, more are not.
    var sure by remember { mutableStateOf(false) }
    val leave = { if (pages.size > 1 || (returned && pages.isNotEmpty())) sure = true else onBack() }
    // Leaving half way would send it all the same.
    BackHandler { if (written == null) leave() }
    if (sure) {
        AlertDialog(
            onDismissRequest = { sure = false },
            title = { Text(pluralStringResource(R.plurals.scan_leave, pages.size, pages.size)) },
            text = { Text(stringResource(R.string.scan_leave_message)) },
            confirmButton = {
                TextButton(onClick = onBack) {
                    Text(stringResource(R.string.scan_leave_delete), color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { sure = false }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.scan_title), modifier = Modifier.titled()) },
                navigationIcon = {
                    IconButton(onClick = leave, enabled = written == null) { LlIcon(LlIcons.ArrowBack, stringResource(R.string.settings_back)) }
                },
            )
        },
        bottomBar = {
            Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surface).navigationBarsPadding().padding(16.dp)) {
                if (written != null) {
                    LinearProgressIndicator(
                        progress = { written / pages.size.coerceAtLeast(1).toFloat() },
                        modifier = Modifier.fillMaxWidth().padding(bottom = 12.dp),
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    OutlinedButton(onClick = onAdd, enabled = !busy, modifier = Modifier.weight(1f)) {
                        Text(stringResource(R.string.scan_add), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Button(onClick = onSend, enabled = !busy && pages.isNotEmpty(), modifier = Modifier.weight(1f)) {
                        Text(
                            pluralStringResource(R.plurals.scan_send, pages.size, pages.size),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        },
    ) { inner ->
        Column(Modifier.fillMaxSize().padding(inner)) {
            Text(
                if (returned) stringResource(R.string.scan_returned, computer) else stringResource(R.string.scan_goes_to, computer),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp),
            )
            if (finding) LinearProgressIndicator(Modifier.fillMaxWidth())
            LazyVerticalGrid(
                columns = GridCells.Adaptive(150.dp),
                modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                itemsIndexed(pages, key = { _, page -> page.photo.path }) { i, page ->
                    PageCard(page, i + 1, busy, { onEdit(i) }, { onTurn(i) }, { onRemove(i) })
                }
            }
        }
    }
}

@Composable
private fun PageCard(page: ScanPage, number: Int, busy: Boolean, onEdit: () -> Unit, onTurn: () -> Unit, onRemove: () -> Unit) {
    val picture by pictureOf(page) { ScanRender.render(page, THUMB) }
    val name = stringResource(R.string.scan_page, number)
    Card {
        Box(
            Modifier
                .fillMaxWidth()
                .aspectRatio(0.75f)
                .clickable(enabled = !busy, onClickLabel = stringResource(R.string.scan_corners), onClick = onEdit)
                .semantics { contentDescription = name },
            contentAlignment = Alignment.Center,
        ) {
            picture?.getOrNull()?.let { Image(it, null, Modifier.fillMaxSize().padding(8.dp), contentScale = ContentScale.Fit) }
                ?: NoPicture(failed = picture != null)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(name, Modifier.weight(1f).padding(start = 12.dp), style = MaterialTheme.typography.labelLarge, maxLines = 1)
            IconButton(onClick = onTurn, enabled = !busy) { LlIcon(LlIcons.Restart, stringResource(R.string.scan_turn, number)) }
            IconButton(onClick = onRemove, enabled = !busy) { LlIcon(LlIcons.Delete, stringResource(R.string.scan_remove, number)) }
        }
    }
}

private const val THUMB = 480

/** What [make] draws for [key], away from the main thread; null until then, a failure when it cannot. */
@Composable
private fun pictureOf(key: Any, make: () -> Bitmap) = produceState<Result<ImageBitmap>?>(null, key) {
    value = null
    value = withContext(Dispatchers.Default) { runCatching { make().asImageBitmap() } }
}

/** What stands for a picture not there: it is being drawn, or cannot be. */
@Composable
private fun NoPicture(failed: Boolean) {
    if (failed) {
        Text(
            stringResource(R.string.scan_bad_photo),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.error,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(12.dp),
        )
    } else {
        CircularProgressIndicator()
    }
}
