package dev.pocketdesk.android.stream

import android.os.Build
import android.util.Log
import android.view.SurfaceView
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.viewinterop.AndroidView
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.Prefs
import androidx.compose.ui.unit.dp
import androidx.compose.ui.platform.LocalContext
import dev.pocketdesk.android.bluetooth.BluetoothRoad
import dev.pocketdesk.android.bridge.RustCore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlin.math.hypot
import kotlin.math.roundToInt

/** Normalized absolute-input axis range shared with the wire protocol. */
private const val NORM_RANGE = 65535

/**
 * How touch on the video surface is translated into remote input.
 * [DirectTouch] maps the screen 1:1 to the desktop (tap where you see);
 * [Trackpad] is indirect control: drag moves the cursor, tap clicks;
 * [Pen] is direct touch as a pen, with pressure and a stylus's tilt (E3),
 * offered only when the computer takes one.
 */
enum class InputMode {
    DirectTouch,
    Trackpad,
    Pen,
}

/**
 * Where the video frame sits in desktop space, for crop-accurate direct
 * touch. The server normalizes absolute input across the whole monitor
 * layout (`screen*`), but a window-cropped video covers only part of it:
 * `desktop*` is the desktop rect the video shows (the selected window's
 * global geometry), and the video's own encoded size supplies the scale.
 * Built from the windows payload in [dev.pocketdesk.android.ui.WindowPickerSheet].
 */
data class DesktopMapping(
    val desktopX: Int,
    val desktopY: Int,
    val desktopW: Int,
    val desktopH: Int,
    val screenX: Int,
    val screenY: Int,
    val screenW: Int,
    val screenH: Int,
)

/** Letterboxed placement of the video inside the composable container (px). */
private data class VideoLayout(
    val offsetX: Float,
    val offsetY: Float,
    val displayW: Float,
    val displayH: Float,
    val videoW: Int,
    val videoH: Int,
)

/**
 * Pinch-zoom transform over the video surface (Tier 1 #6). The whole desktop
 * fits the viewport at scale 1; zooming in magnifies HiDPI text and
 * [ViewportZoom.toContent] maps viewport touch points back to desktop space so
 * direct-touch still hits what the user sees.
 *
 * Rendering is a graphicsLayer on the SurfaceView, which composes correctly
 * on Android 10+ (API 29); on older devices the surface may not follow the
 * transform cleanly.
 */
private class ViewportZoom {
    var scale by mutableFloatStateOf(1f)
        private set
    var offsetX by mutableFloatStateOf(0f)
        private set
    var offsetY by mutableFloatStateOf(0f)
        private set

    val isZoomed: Boolean get() = scale > 1.01f

    fun applyGesture(zoomDelta: Float, pan: Offset, containerW: Float, containerH: Float) {
        val newScale = (scale * zoomDelta).coerceIn(1f, 8f)
        offsetX = (offsetX + pan.x).coerceIn(containerW * (1f - newScale), 0f)
        offsetY = (offsetY + pan.y).coerceIn(containerH * (1f - newScale), 0f)
        scale = newScale
    }

    fun reset() {
        scale = 1f
        offsetX = 0f
        offsetY = 0f
    }

    /** Viewport point -> desktop point in scale-1 content space. */
    fun toContent(pos: Offset): Offset =
        Offset((pos.x - offsetX) / scale, (pos.y - offsetY) / scale)
}

/**
 * Remote desktop video surface: connects a streaming session on attach,
 * decodes with [H264Decoder] straight into the [SurfaceView], and tears the
 * session down on dispose. A transparent overlay turns touches into input
 * packets according to [inputMode].
 *
 * Renders via the SurfaceView overlay path (never ImageReader) so decoded
 * frames go to the display without a GPU copy. On API 31+ the surface
 * declares the panel's native refresh rate so frame presentation aligns with
 * vsync instead of the default 60 Hz voting.
 */
@Composable
fun RemoteDesktopView(
    address: String,
    port: Int,
    width: Int,
    height: Int,
    inputMode: InputMode = InputMode.DirectTouch,
    mapping: DesktopMapping? = null,
    monitorIndex: Int = -1,
    onStatus: (StreamStatus) -> Unit = {},
    /** True while the link is quiet (the stream is reconnecting, the last picture kept), false when it is heard from again (BG6). */
    onLinkQuiet: (Boolean) -> Unit = {},
    onVideoSizeChanged: (Int, Int) -> Unit = { _, _ -> },
    /** R4 C2: fires when the server's encoder-fallback ladder changes the
     * wire codec mid-session ("H.264" / "H.265"). */
    onCodecChanged: (String) -> Unit = {},
    /** Mark the video surface secure (Tier-3 #15 blackout mode) so decoded
     * frames never appear in screenshots, recordings, or Recents. */
    secure: Boolean = false,
    /** Set, a finger draws over the computer's screen with it instead of [inputMode]. */
    draw: DrawTool? = null,
    modifier: Modifier = Modifier,
) {
    val decoderHost = remember { DecoderHost() }
    // T9c: undoes the mouse capture attached to the video view.
    val captureRelease = remember { arrayOfNulls<() -> Unit>(1) }
    val zoom = remember { ViewportZoom() }
    // Real encoded frame size, reported by the decoder (the initial width/
    // height are only a guess until the first SPS).
    var videoSize by remember { mutableStateOf<IntSize?>(null) }
    // This detector serves DirectTouch and Pen (whose second finger lifts the
    // pen, E3 review): in Trackpad the engine tells a pinch (zoom, T9a) from
    // a two-finger scroll itself.
    val zoomGesturesEnabled = inputMode != InputMode.Trackpad || draw != null

    BoxWithConstraints(modifier) {
        val containerW = constraints.maxWidth.toFloat()
        val containerH = constraints.maxHeight.toFloat()
        val videoLayout =
            remember(containerW, containerH, videoSize) {
                val vw = videoSize?.width ?: containerW.toInt()
                val vh = videoSize?.height ?: containerH.toInt()
                if (vw <= 0 || vh <= 0 || containerW <= 0f || containerH <= 0f) {
                    VideoLayout(0f, 0f, containerW, containerH, containerW.toInt().coerceAtLeast(1), containerH.toInt().coerceAtLeast(1))
                } else {
                    val fit = minOf(containerW / vw, containerH / vh)
                    val dw = vw * fit
                    val dh = vh * fit
                    VideoLayout((containerW - dw) / 2f, (containerH - dh) / 2f, dw, dh, vw, vh)
                }
            }
        Box(
            modifier =
                Modifier
                    .layout { measurable, constraints ->
                        val w = videoLayout.displayW.roundToInt().coerceAtLeast(1)
                        val h = videoLayout.displayH.roundToInt().coerceAtLeast(1)
                        val placeable = measurable.measure(Constraints.fixed(w, h))
                        layout(constraints.maxWidth, constraints.maxHeight) {
                            placeable.place(
                                videoLayout.offsetX.roundToInt(),
                                videoLayout.offsetY.roundToInt(),
                            )
                        }
                    }
                    .graphicsLayer {
                        scaleX = zoom.scale
                        scaleY = zoom.scale
                        translationX = zoom.offsetX
                        translationY = zoom.offsetY
                    },
        ) {
            AndroidView(
                factory = { context ->
                    SurfaceView(context).apply {
                        holder.addCallback(
                            object : android.view.SurfaceHolder.Callback {
                                override fun surfaceCreated(holder: android.view.SurfaceHolder) {
                                    declareFrameRate(holder, display)
                                    decoderHost.start(
                                        context,
                                        holder.surface,
                                        address,
                                        port,
                                        width,
                                        height,
                                        HostStore.wanIdentity(context, address),
                                        monitorIndex,
                                        onStatus,
                                        onCodecChanged,
                                        onLinkQuiet,
                                    ) { w, h ->
                                        videoSize = IntSize(w, h)
                                        onVideoSizeChanged(w, h)
                                    }
                                }

                                override fun surfaceChanged(
                                    holder: android.view.SurfaceHolder,
                                    format: Int,
                                    width: Int,
                                    height: Int,
                                ) {
                                }

                                override fun surfaceDestroyed(holder: android.view.SurfaceHolder) {
                                    decoderHost.stop()
                                }
                            },
                        )
                        captureRelease[0] = attachMouseCapture(this, address, port) {
                            Prefs.captureMouse(context)
                        }
                    }
                },
                update = { view -> (view as SurfaceView).setSecure(secure) },
                modifier = Modifier.matchParentSize(),
            )
        }

        Prefs.observedVersion()
        val context = LocalContext.current
        InputOverlay(
            address = address,
            port = port,
            mode = inputMode,
            draw = draw,
            zoom = zoom,
            layout = videoLayout,
            mapping = mapping,
            sensitivity = Prefs.trackpadSensitivity(context),
            penCurve = Prefs.penCurve(context),
            smoothScroll = Prefs.smoothScrolling(context),
            modifier = Modifier
                .matchParentSize()
                .pointerInput(zoomGesturesEnabled) {
                    if (zoomGesturesEnabled) zoomGestureDetector(zoom)
                },
        )
    }

    DisposableEffect(Unit) {
        onDispose {
            captureRelease[0]?.invoke()
            decoderHost.stop()
        }
    }
}

/**
 * Two-finger pinch + pan. Ignores single-pointer events (those stay input
 * passthrough) and consumes everything while two or more fingers are down.
 */
private suspend fun androidx.compose.ui.input.pointer.PointerInputScope.zoomGestureDetector(
    zoom: ViewportZoom,
) {
    awaitEachGesture {
        var prevCentroid: Offset? = null
        var prevSpan = 0f
        while (true) {
            val event = awaitPointerEvent()
            val pressed = event.changes.filter { it.pressed }
            if (pressed.size >= 2) {
                val centroid = pressed.map { it.position }
                    .reduce { a, b -> Offset((a.x + b.x) / 2f, (a.y + b.y) / 2f) }
                val dx = pressed[0].position.x - pressed[1].position.x
                val dy = pressed[0].position.y - pressed[1].position.y
                val span = hypot(dx, dy)
                val pc = prevCentroid
                if (pc != null && prevSpan > 0f && span > 0f) {
                    zoom.applyGesture(
                        zoomDelta = span / prevSpan,
                        pan = centroid - pc,
                        containerW = size.width.toFloat(),
                        containerH = size.height.toFloat(),
                    )
                }
                prevCentroid = centroid
                prevSpan = span
                pressed.forEach { it.consume() }
            } else if (pressed.isEmpty()) {
                break
            } else {
                // One finger left on the surface: back to passthrough.
                prevCentroid = null
                prevSpan = 0f
            }
        }
    }
}

/**
 * Full-surface gesture catcher. All sends go through a single-perm
 * dispatcher so packets leave in gesture order (down -> move -> up).
 *
 * One-finger gestures drive remote input; a second finger cancels the
 * direct-touch action (it belongs to a pinch-zoom gesture) before anything
 * is sent. Touch positions are mapped through the current [ViewportZoom] so
 * a tap hits the desktop point the user actually sees.
 */
@Composable
private fun InputOverlay(
    address: String,
    port: Int,
    mode: InputMode,
    draw: DrawTool?,
    zoom: ViewportZoom,
    layout: VideoLayout,
    mapping: DesktopMapping?,
    sensitivity: Float,
    penCurve: PenCurve,
    smoothScroll: Boolean,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    fun send(block: () -> Unit) = scope.launch(padOrdered) { block() }

    Box(
        modifier.pointerInput(address to port to mode to draw to layout to mapping to sensitivity to penCurve to smoothScroll) {
            fun mappedPoint(pos: Offset): Pair<Int, Int> {
                // Viewport -> scale-1 content space -> letterboxed video
                // pixel -> desktop coordinate -> normalized axis value.
                // Without the video-pixel step a touch outside the fitted
                // image (or with a crop active) hit the wrong desktop point.
                val content = zoom.toContent(pos)
                val vx = (content.x - layout.offsetX) / layout.displayW.coerceAtLeast(1f) * layout.videoW
                val vy = (content.y - layout.offsetY) / layout.displayH.coerceAtLeast(1f) * layout.videoH
                val xNorm: Int
                val yNorm: Int
                val m = mapping
                if (m != null && m.screenW > 0 && m.screenH > 0 && layout.videoW > 0 && layout.videoH > 0) {
                    val sx = m.desktopW.toFloat() / layout.videoW
                    val sy = m.desktopH.toFloat() / layout.videoH
                    val dx = m.desktopX + vx * sx - m.screenX
                    val dy = m.desktopY + vy * sy - m.screenY
                    xNorm = (dx / m.screenW * NORM_RANGE).roundToInt().coerceIn(0, NORM_RANGE)
                    yNorm = (dy / m.screenH * NORM_RANGE).roundToInt().coerceIn(0, NORM_RANGE)
                } else {
                    xNorm = RustCore.normalizedCoord(vx.coerceIn(0f, layout.videoW.toFloat()), layout.videoW)
                    yNorm = RustCore.normalizedCoord(vy.coerceIn(0f, layout.videoH.toFloat()), layout.videoH)
                }
                return xNorm to yNorm
            }

            if (draw != null) {
                drawStrokes(draw, ::mappedPoint) { step -> send { RustCore.sendDraw(step) } }
                return@pointerInput
            }

            fun sendAbs(pos: Offset) {
                val (xNorm, yNorm) = mappedPoint(pos)
                send { RustCore.sendMouseAbs(xNorm, yNorm) }
            }

            // F3: one engine for the whole input session, so a tap and the touch
            // after it can make a drag.
            val pad = TrackpadGesture(
                slop = viewConfiguration.touchSlop,
                sensitivity = sensitivity,
                pxPerNotch = SCROLL_DP_PER_NOTCH.dp.toPx(),
                fine = smoothScroll,
            )

            // Direct touch's press, visible to the finally below so a torn-down
            // drag is released too.
            var buttonDown = false

            fun sendPad(outputs: List<PadOutput>) = sendPadOutputs(address, port, outputs) { send(it) }

            // E3: every event, hover included, which a gesture's first
            // down never sees; the pen's own states live in PenStroke.
            if (mode == InputMode.Pen) {
                val pen = PenStroke(penCurve)
                fun sendPen(s: PenSample) = send {
                    RustCore.sendPen(s.xNorm, s.yNorm, s.pressure, s.tiltX, s.tiltY, s.flags)
                }
                try {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull() ?: continue
                            val stylus = change.type == PointerType.Stylus || change.type == PointerType.Eraser
                            val motion = event.motionEvent
                            val exiting = stylus && event.type == PointerEventType.Exit
                            val sample = pen.event(
                                at = mappedPoint(change.position),
                                contact = change.pressed,
                                hovering = stylus && !change.pressed && !exiting,
                                exiting = exiting,
                                fingers = event.changes.count { it.pressed },
                                pressure = change.pressure,
                                tilt = motion?.getAxisValue(android.view.MotionEvent.AXIS_TILT) ?: 0f,
                                orientation = motion?.getOrientation(0) ?: 0f,
                                barrel = motion != null &&
                                    motion.buttonState and android.view.MotionEvent.BUTTON_STYLUS_PRIMARY != 0,
                                eraser = change.type == PointerType.Eraser,
                            )
                            if (sample != null) sendPen(sample)
                            if (exiting) {
                                scope.launch {
                                    kotlinx.coroutines.delay(EXIT_GRACE_MS)
                                    pen.expireExit()?.let(::sendPen)
                                }
                            }
                        }
                    }
                } finally {
                    // Torn down mid-stroke: never leave the pen down.
                    pen.lift()?.let(::sendPenOutliving)
                }
                return@pointerInput
            }

            try {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                when (mode) {
                    // Handled above, before any gesture.
                    InputMode.Pen -> Unit
                    InputMode.DirectTouch -> {
                        // Defer the first packet until we know this is a
                        // one-finger gesture, not the start of a pinch.
                        var cancelled = false
                        buttonDown = false
                        var lastPos = down.position
                        var done = false
                        while (!done) {
                            val event = awaitPointerEvent()
                            val held = event.changes.filter { it.pressed }
                            when {
                                cancelled -> {
                                    if (held.isEmpty()) {
                                        // A pinch that started as a drag has already
                                        // put the button down; leaving it pressed is a
                                        // stuck drag on the desktop.
                                        if (buttonDown) send { RustCore.sendMouseClick(0, false) }
                                        buttonDown = false
                                        done = true
                                    }
                                }

                                held.size >= 2 -> {
                                    cancelled = true
                                }

                                held.isEmpty() -> {
                                    val (xNorm, yNorm) = mappedPoint(lastPos)
                                    if (buttonDown) {
                                        send {
                                            RustCore.sendMouseAbs(xNorm, yNorm)
                                            RustCore.sendMouseClick(0, false)
                                        }
                                        buttonDown = false
                                    } else {
                                        // Never moved far enough to be a drag: a tap is
                                        // warp, press, release at one point.
                                        send { RustCore.tapAbsolute(xNorm, yNorm) }
                                    }
                                    done = true
                                }

                                else -> {
                                    lastPos = held.first().position
                                    if (!buttonDown) {
                                        buttonDown = true
                                        // Warp before pressing: a drag belongs to the
                                        // touched point, not wherever the cursor was.
                                        sendAbs(lastPos)
                                        send { RustCore.sendMouseClick(0, true) }
                                    } else {
                                        sendAbs(lastPos)
                                    }
                                }
                            }
                        }
                    }

                    InputMode.Trackpad -> {
                        // F3: the gestures live in TrackpadGesture; this loop
                        // only feeds it the fingers and sends what it returns.
                        sendPad(pad.down(down.uptimeMillis))
                        var tracked = down.id
                        var last = down.position
                        // Cursor motion maps view px to video px (the
                        // letterbox fit may scale them apart); scrolling
                        // stays in view px.
                        val travel =
                            if (layout.displayW > 0f) layout.videoW / layout.displayW else 1f
                        // T9a: with exactly two fingers down, the engine is
                        // given their centre's motion and their span, kept
                        // to one pair: a pair that changes (a finger lifts or
                        // lands) moves nothing and starts its span afresh.
                        var pair: Set<PointerId>? = null
                        var lastCentre = Offset.Zero
                        while (true) {
                            val event = awaitPointerEvent()
                            val pressed = event.changes.filter { it.pressed }
                            val fingers = pressed.size
                            val change = pressed.firstOrNull()
                            if (change == null) {
                                sendPad(pad.up(event.changes.first().uptimeMillis))
                                scope.scheduleHeldClick(pad, ::sendPad)
                                break
                            }
                            var span = 0f
                            val delta: Offset
                            if (fingers == 2) {
                                val ids = setOf(pressed[0].id, pressed[1].id)
                                val centre = (pressed[0].position + pressed[1].position) / 2f
                                if (ids != pair) {
                                    pair = ids
                                    delta = Offset.Zero
                                } else {
                                    delta = centre - lastCentre
                                    span = (pressed[0].position - pressed[1].position).getDistance()
                                }
                                lastCentre = centre
                                tracked = change.id
                                last = change.position
                            } else {
                                pair = null
                                // A different finger leading is not motion.
                                if (change.id != tracked) {
                                    tracked = change.id
                                    last = change.position
                                }
                                delta = change.position - last
                                last = change.position
                            }
                            // Raw view px for the slop, scrolling and a pinch;
                            // only the cursor is divided by zoom, so its travel
                            // matches the on-screen distance the finger covered.
                            val outputs = pad.move(
                                delta.x,
                                delta.y,
                                fingers,
                                cursorScale = travel / zoom.scale,
                                span = span,
                                timeMs = android.os.SystemClock.uptimeMillis(),
                            )
                            // A pinch zooms this view, panning with the
                            // fingers' centre, as direct touch's pinch does.
                            for (out in outputs) {
                                if (out is PadOutput.Zoom) {
                                    zoom.applyGesture(out.factor, delta, size.width.toFloat(), size.height.toFloat())
                                }
                            }
                            sendPad(outputs)
                        }
                    }
                }
            }
            } finally {
                // The gesture can be torn down mid-drag (layout change, mode switch,
                // view disposed): never leave the left button pressed on the desktop.
                cancelPad(address, port, pad)
                if (buttonDown) releaseLeftButton()
            }
        },
    )
}

/**
 * One finger draws with [tool]; a second one makes it a pinch, which takes a
 * stroke just begun away again.
 */
private suspend fun androidx.compose.ui.input.pointer.PointerInputScope.drawStrokes(
    tool: DrawTool,
    at: (Offset) -> Pair<Int, Int>,
    send: (DrawStep) -> Unit,
) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        val stroke = DrawStroke(tool, at(down.position))
        var begun = false
        var pinch = false
        while (true) {
            val event = awaitPointerEvent()
            val held = event.changes.count { it.pressed }
            if (held > 1 && !pinch) {
                pinch = true
                val young = event.changes.first().uptimeMillis - down.uptimeMillis < STRAY_MS
                if (begun && young) send(DrawStep.UNDO)
            }
            if (!pinch) {
                val finger = event.changes.first()
                val far = (finger.position - down.position).getDistance() >= viewConfiguration.touchSlop
                if (begun || far) {
                    begun = true
                    val passed = finger.historical.map { at(it.position) } + at(finger.position)
                    stroke.to(passed).forEach(send)
                } else if (held == 0) {
                    stroke.tap()?.let(send)
                }
            }
            if (held == 0) break
        }
    }
}

private fun declareFrameRate(holder: android.view.SurfaceHolder, display: android.view.Display?) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
    val surface = holder.surface ?: return
    runCatching {
        val refresh = display?.mode?.refreshRate ?: 0f
        if (refresh > 0f) {
            surface.setFrameRate(refresh, android.view.Surface.FRAME_RATE_COMPATIBILITY_DEFAULT)
        }
    }
}

/** Which link a live video session came up over (session UI status chip). */
enum class StreamTransportKind { Lan, Wan, Bluetooth }

/** Lifecycle of the video connect attempt, reported to the session UI. */
sealed interface StreamStatus {
    data object Connecting : StreamStatus

    data class Up(val kind: StreamTransportKind) : StreamStatus

    data class Down(val reason: String) : StreamStatus
}

/** Owns the decoder thread; start/stop are idempotent. */
private class DecoderHost {
    @Volatile
    private var decoder: H264Decoder? = null
    @Volatile
    private var thread: Thread? = null

    /** The generation this host's stream reports to [DesktopAudio]. */
    @Volatile
    private var generation = 0L

    fun start(
        context: android.content.Context,
        surface: android.view.Surface,
        address: String,
        port: Int,
        width: Int,
        height: Int,
        wanIdentity: String?,
        monitorIndex: Int = -1,
        onStatus: (StreamStatus) -> Unit = {},
        onCodec: (String) -> Unit = {},
        onLinkQuiet: (Boolean) -> Unit = {},
        /** Last so call sites keep the size-reporting lambda trailing. */
        onVideoSize: (Int, Int) -> Unit,
    ) {
        if (thread != null) return
        val active = H264Decoder(surface, width, height, onVideoSize, onCodec)
        decoder = active
        val gen = DesktopAudio.newGeneration(context)
        generation = gen
        // Stale reports from a stopped generation must not clobber a newer
        // attempt's status.
        val report: (StreamStatus) -> Unit = { if (decoder === active) onStatus(it) }
        // The decode thread noticed the link went silent; drop the UI onto the
        // error card (Retry / Exit) instead of leaving it on a frozen frame.
        active.onStalled = {
            report(StreamStatus.Down("video feed stalled — connection closed"))
        }
        active.onLinkQuiet = { quiet -> if (decoder === active) onLinkQuiet(quiet) }
        active.onClosed = { reason ->
            report(StreamStatus.Down("stream closed by the desktop: $reason"))
        }
        report(StreamStatus.Connecting)
        thread = Thread({
            // The Rust bridge blocks, so connect + drain share this thread.
            // While the control link runs over Bluetooth (the Wi-Fi is gone),
            // the screen goes that way first, at the computer's low setting,
            // rather than waiting on home and the internet (phase 2c).
            val bluetooth = BluetoothRoad.openStream(context, address)?.let { fd ->
                RustCore.connectStreamingBluetooth(address, fd, monitorIndex)
            }
            bluetooth?.exceptionOrNull()?.let {
                Log.i("RemoteDesktop", "the screen over Bluetooth did not start: ${it.message}")
            }
            var connected = bluetooth?.isSuccess == true
            // Otherwise a desktop with a cached iroh WAN identity (R1 stage 3)
            // is dialed at home and over the internet at once, the first road
            // to answer carrying the session (BG6); one without, at home only.
            val status = if (connected) {
                StreamStatus.Up(StreamTransportKind.Bluetooth)
            } else if (wanIdentity != null) {
                val raced = RustCore.connectStreamingRace(address, port, wanIdentity, monitorIndex)
                connected = raced.isSuccess
                when {
                    raced.getOrNull() == "wan" -> StreamStatus.Up(StreamTransportKind.Wan)
                    connected -> StreamStatus.Up(StreamTransportKind.Lan)
                    // The bridge's reason names both roads: "LAN: ... · WAN: ...".
                    else -> StreamStatus.Down(raced.exceptionOrNull()?.message ?: "LAN: ? · WAN: ?")
                }
            } else {
                val lan = RustCore.connectStreaming(address, port, monitorIndex)
                connected = lan.isSuccess
                if (connected) {
                    StreamStatus.Up(StreamTransportKind.Lan)
                } else {
                    StreamStatus.Down(
                        "LAN connect failed (${lan.exceptionOrNull()?.message ?: "no error"}); " +
                            "no cached WAN identity for $address — pair/connect on LAN first.",
                    )
                }
            }
            report(status)
            if (connected) {
                // Before start(), which is the decode loop and returns only when
                // the stream ends; a stop() that got here first wins by generation.
                DesktopAudio.streamUp(context, gen)
                try {
                    active.start()
                } finally {
                    DesktopAudio.streamDown(gen)
                }
                // The decode loop ended on its own (the feed stalled, or the
                // desktop closed it): close the session now, so the desktop
                // does not keep a session for a phone showing an error card.
                // A stop() that already ran took `decoder`, so this skips.
                if (decoder === active) runCatching { RustCore.stopStreaming() }
            }
        }, "h264-decode").apply {
            isDaemon = true
            priority = Thread.MAX_PRIORITY
            start()
        }
    }

    fun stop() {
        val active = decoder ?: return
        decoder = null
        DesktopAudio.streamDown(generation)
        active.stop()
        runCatching { RustCore.stopStreaming() }
        thread?.let { t ->
            thread = null
            runCatching { t.join(2000) }
        }
    }
}
