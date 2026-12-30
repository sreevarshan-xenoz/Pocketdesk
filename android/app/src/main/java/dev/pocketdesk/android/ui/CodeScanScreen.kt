package dev.pocketdesk.android.ui

import android.content.Context
import android.os.SystemClock
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.Prefs
import dev.pocketdesk.android.R
import dev.pocketdesk.android.pair.firstPairingCode
import dev.pocketdesk.android.scan.CodeReply
import dev.pocketdesk.android.scan.CodeWatch
import dev.pocketdesk.android.scan.SeenCode
import dev.pocketdesk.android.scan.ThenKey
import kotlinx.coroutines.launch
import zxingcpp.BarcodeReader

/** The codes on goods, papers and screens. */
private val CODES = setOf(
    BarcodeReader.Format.EAN_UPC,
    BarcodeReader.Format.CODE_39,
    BarcodeReader.Format.CODE_93,
    BarcodeReader.Format.CODE_128,
    BarcodeReader.Format.CODABAR,
    BarcodeReader.Format.ITF,
    BarcodeReader.Format.DATA_BAR,
    BarcodeReader.Format.QR_CODE,
    BarcodeReader.Format.MICRO_QR_CODE,
    BarcodeReader.Format.RMQR_CODE,
    BarcodeReader.Format.DATA_MATRIX,
    BarcodeReader.Format.AZTEC,
    BarcodeReader.Format.PDF_417,
)

/** How long a code is shown before a tap types it. */
private const val SETTLE_MS = 500L

/** The last code, and what came of it: null while it is typed or before it was asked for. */
internal data class LastCode(val text: String, val typing: Boolean = false, val reply: CodeReply? = null)

/**
 * The camera, and each code it is pointed at typed on [computer] by [type]:
 * at once, or after a tap when its owner wants to see it first.
 */
@Composable
fun CodeScanScreen(
    computer: String,
    type: suspend (text: String, then: ThenKey) -> CodeReply,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val haptics = rememberLlHaptics()
    val watch = remember { CodeWatch() }
    var last by remember { mutableStateOf<LastCode?>(null) }
    var shownAt by remember { mutableLongStateOf(0L) }
    var atOnce by remember { mutableStateOf(Prefs.typeCodesAtOnce(context)) }
    var then by remember { mutableStateOf(ThenKey.of(Prefs.codeThenKey(context))) }
    var hasLight by remember { mutableStateOf(false) }
    var light by remember { mutableStateOf(false) }
    // Android puts the light out when the app is left.
    val resumes = rememberResumes()
    LaunchedEffect(resumes) { light = false }

    fun send(text: String) {
        if (last?.typing == true) return
        last = LastCode(text, typing = true)
        scope.launch {
            val reply = type(text, then)
            last = LastCode(text, reply = reply)
            if (reply == CodeReply.Typed) haptics.tap() else haptics.longPress()
        }
    }

    fun look(codes: List<SeenCode>) {
        // A pairing code opens a computer to whoever reads it: never typed.
        val typed = codes.filter { firstPairingCode(listOf(it.text)) == null }
        val text = watch.look(typed, System.currentTimeMillis(), free = last?.typing != true) ?: return
        if (atOnce) {
            send(text)
        } else {
            haptics.tap()
            last = LastCode(text)
            shownAt = SystemClock.elapsedRealtime()
        }
    }

    WithCamera(stringResource(R.string.code_scan_need_camera), onBack) {
        CodeScanPage(
            camera = { CodeCamera(CODES, onCodes = ::look, light = light, onLight = { hasLight = it }) },
            panel = {
                CodeScanPanel(
                    computer = computer,
                    last = last,
                    atOnce = atOnce,
                    then = then,
                    light = light.takeIf { hasLight },
                    // A tap meant for the code shown just before types neither.
                    onType = { if (SystemClock.elapsedRealtime() - shownAt >= SETTLE_MS) send(it) },
                    onAtOnce = {
                        atOnce = it
                        Prefs.setTypeCodesAtOnce(context, it)
                    },
                    onThen = {
                        then = it
                        Prefs.setCodeThenKey(context, it.wire)
                    },
                    onLight = { light = it },
                    onBack = onBack,
                )
            },
        )
    }
}

/**
 * The camera's picture with a frame to aim with, and the [panel] below it, or
 * beside it on a phone held on its side: never over it, so that the frame is
 * in the picture's middle.
 */
@Composable
internal fun CodeScanPage(camera: @Composable () -> Unit, panel: @Composable () -> Unit) {
    BoxWithConstraints(
        Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).safeDrawingPadding(),
    ) {
        val sideways = maxWidth > maxHeight
        val most = maxHeight * 0.6f
        val words = @Composable {
            CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground, content = panel)
        }
        val picture = @Composable { modifier: Modifier ->
            Box(modifier.clipToBounds(), contentAlignment = Alignment.Center) {
                camera()
                Box(
                    Modifier
                        .fillMaxSize(0.7f)
                        .border(2.dp, Color.White.copy(alpha = 0.8f), RoundedCornerShape(16.dp)),
                )
            }
        }
        if (sideways) {
            Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
                picture(Modifier.weight(1f).fillMaxHeight())
                Box(Modifier.weight(1f).verticalScroll(rememberScrollState())) { words() }
            }
        } else {
            Column(Modifier.fillMaxSize()) {
                picture(Modifier.weight(1f).fillMaxWidth())
                Box(Modifier.fillMaxWidth().heightIn(max = most).verticalScroll(rememberScrollState())) { words() }
            }
        }
    }
}

/** The last code, and how codes are typed. [light] is null on a phone with none. */
@Composable
internal fun CodeScanPanel(
    computer: String,
    last: LastCode?,
    atOnce: Boolean,
    then: ThenKey,
    light: Boolean?,
    onType: (String) -> Unit,
    onAtOnce: (Boolean) -> Unit,
    onThen: (ThenKey) -> Unit,
    onLight: (Boolean) -> Unit,
    onBack: () -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
        LastCodeWords(computer, last, atOnce, onType)
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .toggleable(atOnce, role = Role.Switch, onValueChange = onAtOnce)
                .padding(vertical = 8.dp),
        ) {
            Text(stringResource(R.string.code_scan_at_once), modifier = Modifier.weight(1f).padding(end = 8.dp))
            Switch(checked = atOnce, onCheckedChange = null)
        }
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            Text(stringResource(R.string.code_scan_then))
            for ((key, name) in THEN_KEYS) {
                FilterChip(
                    selected = then == key,
                    onClick = { onThen(key) },
                    label = { Text(stringResource(name)) },
                )
            }
        }
        FlowRow(Modifier.align(Alignment.End), horizontalArrangement = Arrangement.End) {
            if (light != null) {
                TextButton(onClick = { onLight(!light) }) {
                    Text(stringResource(if (light) R.string.code_scan_light_off else R.string.code_scan_light_on))
                }
            }
            TextButton(onClick = onBack) { Text(stringResource(R.string.deck_done)) }
        }
    }
}

private val THEN_KEYS = listOf(
    ThenKey.NONE to R.string.code_scan_then_nothing,
    ThenKey.ENTER to R.string.key_enter,
    ThenKey.TAB to R.string.key_tab,
)

/** The last code with what came of it, or what to do before there is one. */
@Composable
private fun LastCodeWords(computer: String, last: LastCode?, atOnce: Boolean, onType: (String) -> Unit) {
    if (last == null) {
        val hint = if (atOnce) R.string.code_scan_hint else R.string.code_scan_hint_ask
        Text(stringResource(hint, computer))
        return
    }
    val context = LocalContext.current
    val bad = last.reply != null && last.reply != CodeReply.Typed
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).padding(end = 8.dp)) {
            Text(
                last.text,
                style = MaterialTheme.typography.titleMedium,
                // Before it is typed as much of it as there is room for.
                maxLines = if (last.reply == null && !last.typing) 8 else 2,
                overflow = TextOverflow.Ellipsis,
            )
            val words = context.whatCame(last)
            if (words != null) {
                Text(
                    words,
                    color = if (bad) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                    modifier = Modifier.announced(),
                )
            }
        }
        val button = if (last.reply == CodeReply.Typed) R.string.code_scan_again else R.string.code_scan_type
        Button(onClick = { onType(last.text) }, enabled = !last.typing) { Text(stringResource(button)) }
    }
}

private fun Context.whatCame(last: LastCode): String? = when (val reply = last.reply) {
    null -> if (last.typing) getString(R.string.code_scan_typing) else null
    CodeReply.Typed -> getString(R.string.code_scan_typed)
    is CodeReply.Refused -> getString(R.string.code_scan_failed, plainErrorText(reply.why))
    CodeReply.Off -> getString(R.string.code_scan_off)
    CodeReply.Silent -> getString(R.string.code_scan_silent)
}
