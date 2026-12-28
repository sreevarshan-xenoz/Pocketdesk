package dev.pocketdesk.android.ui

import android.content.ClipboardManager
import android.graphics.Paint
import android.graphics.Typeface
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.stream.keyboard.KeyAction
import dev.pocketdesk.android.stream.keyboard.KeyboardBar
import dev.pocketdesk.android.stream.keyboard.KeyboardSession
import dev.pocketdesk.android.stream.keyboard.KeyboardSinkView
import dev.pocketdesk.android.stream.keyboard.TextSend
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext

private val Ground = Color(0xFF101417)
private val Fore = Color(0xFFE6E9EB)

/** How often the screen is looked at, and the link. */
private const val LOOK_MS = 33L
private const val LINK_MS = 1_000L

/**
 * A shell on the computer (its owner's), over the whole phone. The computer
 * opens one only for a phone with "Run commands" on and with its own
 * "Terminal on the phone" switch on. It ends when this closes, and with the
 * link; nothing of it is kept.
 */
@Composable
fun TerminalScreen(address: String, controlPort: Int, computer: String, onDismiss: () -> Unit) {
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = false,
            dismissOnClickOutside = false,
        ),
    ) {
        CompositionLocalProvider(LocalContentColor provides Fore) {
            Terminal(address, controlPort, computer, onDismiss)
        }
    }
}

@Composable
private fun Terminal(address: String, controlPort: Int, computer: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val haptics = rememberLlHaptics()
    val fontPx = with(LocalDensity.current) { 12.sp.toPx() }
    val cells = remember(fontPx) { Cells(fontPx) }
    // Which one this is: "Open again" starts the next.
    var attempt by remember { mutableIntStateOf(0) }
    var size by remember { mutableStateOf<IntSize?>(null) }
    var id by remember { mutableStateOf<String?>(null) }
    var view by remember { mutableStateOf<TerminalView?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var showSendText by remember { mutableStateOf(false) }
    var latchVersion by remember { mutableIntStateOf(0) }
    val linkLost = stringResource(R.string.terminal_link_lost)
    val state = view?.state
    val live = failure == null && (state == null || state == TerminalView.State.WAITING || state == TerminalView.State.OPEN)

    val scope = rememberCoroutineScope()
    val keyboard = remember {
        KeyboardSession(context, scope) { action ->
            val to = id
            when {
                to == null -> Result.success(Unit)
                action is KeyAction.Text -> RustCore.terminalText(to, action.text, paste = false)
                else -> TerminalKeys.press(action)
                    ?.let { RustCore.terminalKey(to, it.name, it.modifiers) }
                    ?: Result.success(Unit)
            }
        }
    }
    DisposableEffect(keyboard) {
        keyboard.latch.onChange = { latchVersion++ }
        onDispose {
            keyboard.latch.onChange = null
            keyboard.close()
        }
    }

    val voice = rememberVoiceTyping(keyboard)
    LaunchedEffect(live) { if (!live) voice?.close() }

    // Opened once the room for it is known, and ended when this goes.
    val measured = size != null
    LaunchedEffect(attempt, measured) {
        val room = size ?: return@LaunchedEffect
        view = null
        failure = null
        val opened = withContext(Dispatchers.IO) {
            if (RustCore.controlPeer() != address to controlPort) linkFromAway(context, address, controlPort)
            RustCore.terminalOpen(address, controlPort, cells.cols(room), cells.rows(room))
        }
        opened.onSuccess { id = it }.onFailure { failure = context.plainErrorText(it.message) }
        keyboard.open()
    }
    DisposableEffect(Unit) {
        onDispose { id?.let { Thread { RustCore.terminalClose(it) }.start() } }
    }
    LaunchedEffect(id) {
        val shown = id ?: return@LaunchedEffect
        withContext(Dispatchers.Default) {
            var version = 0L
            var linkAt = 0L
            while (isActive) {
                TerminalView.read(RustCore.terminalScreen(shown, version))?.let {
                    version = it.version
                    view = it
                }
                // The computer cannot say that the link went.
                linkAt += LOOK_MS
                if (linkAt >= LINK_MS) {
                    linkAt = 0
                    val over = view?.state == TerminalView.State.ENDED || view?.state == TerminalView.State.REFUSED
                    if (over) break
                    if (RustCore.controlPeer() != address to controlPort) {
                        failure = linkLost
                        break
                    }
                }
                delay(LOOK_MS)
            }
        }
    }
    // The room changes with the keyboard and a turn of the phone; its last size is what counts.
    LaunchedEffect(size, id) {
        val room = size ?: return@LaunchedEffect
        val shown = id ?: return@LaunchedEffect
        delay(120)
        withContext(Dispatchers.IO) { RustCore.terminalResize(shown, cells.cols(room), cells.rows(room)) }
    }

    Box(Modifier.fillMaxSize().background(Ground).systemBarsPadding().imePadding()) {
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.fillMaxWidth().padding(start = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    stringResource(R.string.terminal_title, computer),
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                IconButton(onClick = {
                    val clip = context.getSystemService(ClipboardManager::class.java)
                        ?.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)
                    val to = id
                    if (!clip.isNullOrEmpty() && to != null) {
                        haptics.tap()
                        Thread { RustCore.terminalText(to, clip.toString(), paste = true) }.start()
                    }
                }) { LlIcon(LlIcons.Clipboard, stringResource(R.string.terminal_paste)) }
                IconButton(onClick = {
                    haptics.tap()
                    keyboard.open()
                }) { LlIcon(LlIcons.Keyboard, stringResource(R.string.terminal_keyboard)) }
                IconButton(onClick = onDismiss) { LlIcon(LlIcons.Close, stringResource(R.string.terminal_close)) }
            }
            if (!live) {
                val why = failure ?: view?.why.orEmpty()
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        if (why.isEmpty()) stringResource(R.string.terminal_ended) else why,
                        style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
                    )
                    TextButton(onClick = {
                        id = null
                        attempt++
                    }) { Text(stringResource(R.string.terminal_again)) }
                }
            }
            val words = view?.text.orEmpty()
            val openKeyboard = stringResource(R.string.terminal_keyboard)
            Canvas(
                Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .padding(horizontal = 4.dp)
                    .onSizeChanged { size = it }
                    .pointerInput(Unit) { detectTapGestures { keyboard.open() } }
                    .pointerInput(cells) {
                        var left = 0f
                        detectVerticalDragGestures { change, dy ->
                            change.consume()
                            left += dy
                            val lines = (left / cells.height).toInt()
                            if (lines != 0) {
                                left -= lines * cells.height
                                id?.let { RustCore.terminalScroll(it, lines) }
                            }
                        }
                    }
                    .semantics {
                        contentDescription = words
                        onClick(openKeyboard) { keyboard.open(); true }
                    },
            ) {
                val shown = view ?: return@Canvas
                drawIntoCanvas { cells.draw(it.nativeCanvas, shown) }
            }
            if (live) {
                KeyboardBar(
                    keyboard = keyboard,
                    latchVersion = latchVersion,
                    haptics = haptics,
                    compact = (size?.let { it.height < it.width / 2 }) == true,
                    onHide = { keyboard.close() },
                    onCompose = { showSendText = true },
                    voice = voice,
                )
            }
        }
        AndroidView(
            factory = { KeyboardSinkView(it).apply { asWritten = true } },
            update = { keyboard.attach(it) },
            modifier = Modifier.size(1.dp).align(Alignment.TopStart),
        )
    }
    if (showSendText) {
        val tooLong = pluralStringResource(R.plurals.send_text_too_long, TextSend.MAX_CHARS, TextSend.MAX_CHARS)
        SendTextSheet(
            history = keyboard.sentTexts(),
            onSend = { text, enter -> if (keyboard.typeText(text, enter).isFailure) tooLong else null },
            onDismiss = { showSendText = false },
        )
    }
}

/** The terminal's cells: one width for all, whatever width the font gives a character. */
private class Cells(private val fontPx: Float) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.MONOSPACE
        textSize = fontPx
    }
    private val width = paint.measureText("M")
    val height = kotlin.math.ceil(paint.fontMetrics.run { descent - ascent })
    private val rise = -paint.fontMetrics.ascent
    private val bold = Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)

    fun cols(room: IntSize): Int = (room.width / width).toInt().coerceIn(2, 500)

    fun rows(room: IntSize): Int = (room.height / height).toInt().coerceIn(2, 300)

    fun draw(canvas: android.graphics.Canvas, view: TerminalView) {
        view.rows.forEachIndexed { index, row ->
            val top = index * height
            for (run in row) {
                val left = run.col * width
                val cells = run.text.codePointCount(0, run.text.length)
                run.ground?.let {
                    paint.color = it
                    canvas.drawRect(left, top, left + cells * width, top + height, paint)
                }
                paint.color = run.fore ?: Fore.toArgb()
                paint.alpha = if (run.dim) 150 else 255
                paint.typeface = if (run.bold) bold else Typeface.MONOSPACE
                paint.textSkewX = if (run.italic) -0.2f else 0f
                paint.isUnderlineText = run.underlined
                canvas.drawText(run.text, left, top + rise, paint)
                paint.alpha = 255
                paint.isUnderlineText = false
            }
        }
        view.cursor?.let { (row, col) ->
            paint.color = Fore.toArgb()
            paint.alpha = 130
            canvas.drawRect(col * width, row * height, (col + 1) * width, (row + 1) * height, paint)
            paint.alpha = 255
        }
    }
}
