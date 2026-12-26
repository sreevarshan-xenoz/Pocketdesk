package dev.pocketdesk.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.ui.theme.PocketdeskTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.util.Date

/** The desk panel's rules, kept apart from the screen so they are tested. */
object Dock {
    /** The panel stays on for hours, so it asks less often than a sheet does. */
    const val STATE_MS = 10_000L
    const val MEDIA_MS = 3_000L

    /** How far the picture moves, in dp, and by how much each time. */
    private const val STEPS = 5
    private const val STEP_DP = 4

    /**
     * Where the picture sits in this minute: it moves a little each one and
     * comes round again, so a clock left on for a day does not stay in the
     * screen.
     */
    fun shift(minute: Long): Pair<Int, Int> {
        fun swing(n: Long): Int {
            val at = Math.floorMod(n, 2L * (STEPS - 1)).toInt()
            return (if (at < STEPS) at else 2 * (STEPS - 1) - at) * STEP_DP
        }
        return swing(minute) to swing(Math.floorDiv(minute, 8L))
    }

    /** How long until the minute changes. */
    fun toNextMinute(now: Long): Long = 60_000L - Math.floorMod(now, 60_000L)

    /** "CPU 12 % · Memory 48 % · Battery 80 %", of what the computer said. */
    fun line(state: ComputerState.State, cpu: String, memory: String, battery: String): String =
        listOfNotNull(
            state.cpu?.let { "$cpu ${Math.round(it)} %" },
            state.memory?.let { "$memory ${Math.round(it.fraction * 100)} %" },
            state.batteryCharge?.let { "$battery $it %" + if (state.batteryCharging) " ⚡" else "" },
        ).joinToString(" · ")
}

/**
 * The phone as a panel beside the computer, on a stand: the time, how the
 * computer is doing, what it plays, and its deck, in the dark over the whole
 * screen, which stays on. Asks over the control connection as the sheets do,
 * with no session, and only while it is in front.
 */
@Composable
fun DockScreen(address: String, controlPort: Int, computer: String, onDismiss: () -> Unit) {
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val view = LocalView.current
        DisposableEffect(view) {
            view.keepScreenOn = true
            (view.parent as? DialogWindowProvider)?.window?.let { window ->
                WindowCompat.getInsetsController(window, view).apply {
                    systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                    hide(WindowInsetsCompat.Type.systemBars())
                }
            }
            onDispose { view.keepScreenOn = false }
        }
        var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
        LaunchedEffect(Unit) {
            while (isActive) {
                delay(Dock.toNextMinute(now))
                now = System.currentTimeMillis()
            }
        }
        val (x, y) = Dock.shift(now / 60_000L)
        PocketdeskTheme(alwaysDark = true) {
            CompositionLocalProvider(LocalContentColor provides Color(0xFFD5D9DF)) {
                Box(Modifier.fillMaxSize().background(Color.Black).windowInsetsPadding(WindowInsets.safeDrawing)) {
                    BoxWithConstraints(Modifier.fillMaxSize().offset(x.dp, y.dp).padding(16.dp)) {
                        val wide = maxWidth > maxHeight
                        val glance: @Composable (Modifier) -> Unit = {
                            Column(it, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                Clock(now, computer)
                                DockState(address, controlPort)
                                DockMedia(address, controlPort)
                            }
                        }
                        if (wide) {
                            Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                                glance(Modifier.weight(1f).verticalScroll(rememberScrollState()))
                                Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(top = 48.dp, bottom = 20.dp)) {
                                    DeckPane(address, controlPort)
                                }
                            }
                        } else {
                            Column(
                                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 20.dp),
                                verticalArrangement = Arrangement.spacedBy(24.dp),
                            ) {
                                glance(Modifier.fillMaxWidth())
                                DeckPane(address, controlPort)
                            }
                        }
                    }
                    IconButton(onClick = onDismiss, modifier = Modifier.align(Alignment.TopEnd)) {
                        LlIcon(LlIcons.Close, stringResource(R.string.dock_close))
                    }
                }
            }
        }
    }
}

@Composable
private fun Clock(now: Long, computer: String) {
    val context = LocalContext.current
    val date = Date(now)
    Column {
        Text(android.text.format.DateFormat.getTimeFormat(context).format(date), fontSize = 64.sp, lineHeight = 68.sp)
        Text(
            android.text.format.DateFormat.getMediumDateFormat(context).format(date) + " · " + computer,
            style = MaterialTheme.typography.bodyLarge,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** Ask [ask] again every [every] ms while the panel is in front. */
@Composable
private fun WhileInFront(address: String, controlPort: Int, every: Long, ask: suspend () -> Unit) {
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(address, controlPort, lifecycleOwner) {
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (isActive) {
                ask()
                delay(every)
            }
        }
    }
}

@Composable
private fun DockState(address: String, controlPort: Int) {
    val context = LocalContext.current
    var state by remember { mutableStateOf<ComputerState.State?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    WhileInFront(address, controlPort, Dock.STATE_MS) {
        withContext(Dispatchers.IO) { RustCore.systemState(address, controlPort) }
            .mapCatching { ComputerState.parse(it) }
            .onSuccess {
                state = it
                failure = null
            }
            .onFailure { failure = context.plainErrorText(it.message) }
    }
    val line = state?.let {
        Dock.line(
            it,
            stringResource(R.string.state_cpu),
            stringResource(R.string.state_memory),
            stringResource(R.string.state_battery),
        )
    }
    // Old numbers would pass for now's: only the reason shows.
    Text(failure ?: line.orEmpty(), style = MaterialTheme.typography.bodyLarge)
}

/** What the computer plays, with its buttons; nothing when it plays nothing or keeps it to itself. */
@Composable
private fun DockMedia(address: String, controlPort: Int) {
    val haptics = rememberLlHaptics()
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    // The newest read writes, as in the Sound sheet: an older one must not
    // undo what a button just did.
    val reads = remember { java.util.concurrent.atomic.AtomicInteger() }
    var playing by remember { mutableStateOf<NowPlaying?>(null) }
    // Of the player chosen in the Sound sheet, if one is.
    suspend fun call(body: JSONObject): JSONObject? =
        withContext(Dispatchers.IO) {
            ComputerPlayers.named(HostStore.player(context, address))?.let { body.put("player", it) }
            RustCore.audioControl(address, controlPort, body.toString())
        }
            .mapCatching { JSONObject(it) }
            .getOrNull()
            ?.takeIf { it.optBoolean("ok", true) }

    suspend fun refresh() {
        val read = reads.incrementAndGet()
        val said = call(JSONObject().put("action", "media"))?.let { parsePlaying(it) }
        if (read == reads.get()) playing = said
    }
    WhileInFront(address, controlPort, Dock.MEDIA_MS) { refresh() }
    fun press(command: String) {
        haptics.tap()
        scope.launch {
            call(JSONObject().put("action", "mediaControl").put("command", command))
            refresh()
        }
    }
    val track = playing ?: return
    Column {
        Text(track.headline(), style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(track.subline(), style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Row {
            IconButton(onClick = { press("previous") }, enabled = track.canPrevious) {
                LlIcon(LlIcons.SkipPrevious, stringResource(R.string.media_previous))
            }
            IconButton(onClick = { press("playPause") }, enabled = track.canPlayPause) {
                if (track.isPlaying) {
                    LlIcon(LlIcons.Pause, stringResource(R.string.media_pause))
                } else {
                    LlIcon(LlIcons.Play, stringResource(R.string.media_play))
                }
            }
            IconButton(onClick = { press("next") }, enabled = track.canNext) {
                LlIcon(LlIcons.SkipNext, stringResource(R.string.media_next))
            }
        }
    }
}
