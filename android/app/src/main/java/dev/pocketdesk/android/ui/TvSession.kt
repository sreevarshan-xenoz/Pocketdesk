package dev.pocketdesk.android.ui

import android.app.UiModeManager
import android.content.Context
import android.content.res.Configuration
import android.os.SystemClock
import android.view.KeyEvent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.stream.TvArrow
import dev.pocketdesk.android.stream.TvMode
import dev.pocketdesk.android.stream.TvPointer
import dev.pocketdesk.android.stream.TvRemote
import dev.pocketdesk.android.stream.launchPadSend
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Whether this is a TV (or a TV box): a remote drives it, not a finger. */
internal fun Context.isTelevision(): Boolean =
    getSystemService(UiModeManager::class.java)?.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION

/**
 * A session on a TV. While [driving], the remote's arrows and OK go to the
 * computer as [mode] says; Back (the screen's) shows the [controls], where
 * the arrows move between the buttons as anywhere on a TV.
 */
@Composable
internal fun TvSession(
    address: String,
    port: Int,
    driving: Boolean,
    controls: Boolean,
    mode: TvMode,
    onMode: (TvMode) -> Unit,
    onKey: (Int) -> Unit,
    onKeyboard: () -> Unit,
    onMenu: () -> Unit,
    onExit: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    val sendKey by rememberUpdatedState(onKey)
    DisposableEffect(driving, mode, address, port) {
        val pointer = TvPointer()
        var moving: Job? = null
        var holding: Job? = null
        val wheel = mode == TvMode.Scroll
        fun send(step: TvPointer.Step): Job? {
            if (step.none) return null
            return launchPadSend {
                if (wheel) {
                    // The wheel's up is positive, the arrows' is not.
                    RustCore.sendScroll(
                        step.dx / TvPointer.NOTCH,
                        -step.dy / TvPointer.NOTCH,
                        step.dx,
                        -step.dy,
                    )
                } else {
                    RustCore.sendMouseEvent(address, port, step.dx.toFloat(), step.dy.toFloat(), 0, false)
                }
            }
        }
        fun click(button: Int) = launchPadSend {
            RustCore.sendMouseClick(button, true)
            RustCore.sendMouseClick(button, false)
        }
        if (driving) {
            TvRemote.sink = object : TvRemote.Sink {
                override fun arrow(arrow: TvArrow, down: Boolean, again: Boolean) {
                    if (mode == TvMode.Keys) {
                        if (down) sendKey(arrow.keyCode)
                        return
                    }
                    if (!down) {
                        pointer.release(arrow)
                        return
                    }
                    // A press seen from its middle (it began over a button) is none.
                    if (again) return
                    var sending = send(pointer.press(arrow, SystemClock.uptimeMillis(), wheel))
                    if (moving?.isActive == true) return
                    moving = scope.launch {
                        var last = SystemClock.uptimeMillis()
                        while (pointer.moving) {
                            delay(TvPointer.STEP_MS)
                            // One on its way at a time: a slow network must not
                            // play the steps after the arrow was let go.
                            sending?.join()
                            val now = SystemClock.uptimeMillis()
                            if (!pointer.moving) break
                            sending = send(pointer.step(now, now - last, wheel))
                            last = now
                        }
                    }
                }

                override fun ok(down: Boolean, again: Boolean, cancelled: Boolean) {
                    if (mode == TvMode.Keys) {
                        if (down && !again) sendKey(KeyEvent.KEYCODE_ENTER)
                        return
                    }
                    if (cancelled) {
                        holding?.cancel()
                        holding = null
                        return
                    }
                    if (down) {
                        if (again || holding != null) return
                        holding = scope.launch {
                            delay(TvPointer.HOLD_MS)
                            click(RIGHT)
                        }
                    } else {
                        // Still waiting is a click; done was the right click.
                        val hold = holding ?: return
                        holding = null
                        if (hold.isActive) {
                            hold.cancel()
                            click(LEFT)
                        }
                    }
                }
            }
        }
        onDispose {
            if (driving) TvRemote.sink = null
            pointer.stop()
            moving?.cancel()
            holding?.cancel()
        }
    }

    // How to drive, once a session: there is nothing on screen to try.
    var hint by remember { mutableStateOf(true) }
    LaunchedEffect(Unit) {
        delay(HINT_MS)
        hint = false
    }
    val plate = Modifier
        .padding(24.dp)
        .background(Color.Black.copy(alpha = 0.72f), RoundedCornerShape(20.dp))
        .padding(horizontal = 20.dp, vertical = 12.dp)
    AnimatedVisibility(visible = hint && !controls, enter = fadeIn(), exit = fadeOut(), modifier = modifier) {
        val words = when (mode) {
            TvMode.Pointer -> R.string.tv_hint
            TvMode.Scroll -> R.string.tv_hint_scroll
            TvMode.Keys -> R.string.tv_hint_keys
        }
        Text(stringResource(words), color = Color.White, modifier = plate)
    }
    AnimatedVisibility(visible = controls, enter = fadeIn(), exit = fadeOut(), modifier = modifier) {
        val first = remember { FocusRequester() }
        LaunchedEffect(Unit) { first.requestFocus() }
        Column(plate, horizontalAlignment = Alignment.CenterHorizontally) {
            Text(stringResource(R.string.tv_arrows_do), color = Color.White)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally)) {
                for (choice in TvMode.entries) {
                    val label = stringResource(
                        when (choice) {
                            TvMode.Pointer -> R.string.tv_mode_pointer
                            TvMode.Scroll -> R.string.tv_mode_scroll
                            TvMode.Keys -> R.string.tv_mode_keys
                        },
                    )
                    if (choice == mode) {
                        Button(onClick = { onMode(choice) }, modifier = Modifier.focusRequester(first)) { Text(label) }
                    } else {
                        FilledTonalButton(onClick = { onMode(choice) }) { Text(label) }
                    }
                }
                FilledTonalButton(onClick = onKeyboard) { Text(stringResource(R.string.keyboard_open)) }
                FilledTonalButton(onClick = onMenu) { Text(stringResource(R.string.session_menu)) }
                FilledTonalButton(onClick = onExit) { Text(stringResource(R.string.exit)) }
            }
        }
    }
}

private const val LEFT = 0
private const val RIGHT = 2
private const val HINT_MS = 8_000L
