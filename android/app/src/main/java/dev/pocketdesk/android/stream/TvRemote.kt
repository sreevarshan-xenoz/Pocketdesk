package dev.pocketdesk.android.stream

import android.view.InputDevice
import android.view.KeyEvent

/** What a TV remote's arrows do in a session. */
enum class TvMode { Pointer, Scroll, Keys }

/**
 * A TV remote's keys, handed to the session in front while it takes them. The
 * activity offers it every key before any view sees it, as it does a game
 * controller's ([ConnectedGamepad]). A remote is only sure to have arrows, OK
 * and Back; Back stays the screen's own (it opens the session's TV controls).
 */
object TvRemote {
    interface Sink {
        /** An arrow went down or up. */
        fun arrow(arrow: TvArrow, down: Boolean, again: Boolean)

        /** OK went down or up; [cancelled] when the system took the press back. */
        fun ok(down: Boolean, again: Boolean, cancelled: Boolean)
    }

    @Volatile
    var sink: Sink? = null

    /** Whether the session took [event]. A typing keyboard's arrows stay a keyboard's. */
    fun key(event: KeyEvent): Boolean {
        val sink = sink ?: return false
        if (event.device?.keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC) return false
        val down = event.action == KeyEvent.ACTION_DOWN
        val again = event.repeatCount > 0
        val arrow = TvArrow.ofKey(event.keyCode)
        return when {
            arrow != null -> {
                sink.arrow(arrow, down, again)
                true
            }
            event.keyCode == KeyEvent.KEYCODE_DPAD_CENTER || event.keyCode == KeyEvent.KEYCODE_ENTER -> {
                sink.ok(down, again, event.isCanceled)
                true
            }
            else -> false
        }
    }
}

/** One arrow: where it points ([dx], [dy], y down) and the key it is. */
enum class TvArrow(val dx: Int, val dy: Int, val keyCode: Int) {
    Left(-1, 0, KeyEvent.KEYCODE_DPAD_LEFT),
    Right(1, 0, KeyEvent.KEYCODE_DPAD_RIGHT),
    Up(0, -1, KeyEvent.KEYCODE_DPAD_UP),
    Down(0, 1, KeyEvent.KEYCODE_DPAD_DOWN),
    ;

    companion object {
        fun ofKey(keyCode: Int): TvArrow? = entries.firstOrNull { it.keyCode == keyCode }
    }
}

/**
 * The pointer, or the wheel, moved by held arrows: a tap is a small step that
 * can land on a button, and a held arrow gathers speed to cross the screen in
 * about two seconds. Times are in milliseconds, distances in pointer pixels
 * and 120ths of a wheel notch.
 */
class TvPointer {
    /** What a step sends: whole units, the rest kept for the next. */
    data class Step(val dx: Int, val dy: Int) {
        val none get() = dx == 0 && dy == 0
    }

    private val held = linkedMapOf<TvArrow, Long>()
    private var restX = 0f
    private var restY = 0f

    val moving: Boolean get() = held.isNotEmpty()

    /** [arrow] went down at [now]: the tap's own step, none for a key that repeats. */
    fun press(arrow: TvArrow, now: Long, wheel: Boolean): Step {
        if (arrow in held) return Step(0, 0)
        held[arrow] = now
        val tap = if (wheel) NOTCH else TAP_PX
        return Step(arrow.dx * tap, arrow.dy * tap)
    }

    fun release(arrow: TvArrow) {
        held.remove(arrow)
        if (held.isEmpty()) stop()
    }

    /** Nothing held any more: the screen changed, or the remote was let go. */
    fun stop() {
        held.clear()
        restX = 0f
        restY = 0f
    }

    /** What the [elapsed] ms up to [now] move by. */
    fun step(now: Long, elapsed: Long, wheel: Boolean): Step {
        // A step that waited for a slow network is not made up for in a leap.
        val time = elapsed.coerceAtMost(LONGEST_STEP_MS)
        for ((arrow, since) in held) {
            val by = speed(now - since, wheel) * time / 1000f
            restX += arrow.dx * by
            restY += arrow.dy * by
        }
        // The wheel turns by whole notches, which every computer takes.
        val unit = if (wheel) NOTCH else 1
        val step = Step((restX / unit).toInt() * unit, (restY / unit).toInt() * unit)
        restX -= step.dx
        restY -= step.dy
        return step
    }

    companion object {
        const val STEP_MS = 16L
        const val LONGEST_STEP_MS = 100L

        /** OK held this long is a right click. */
        const val HOLD_MS = 600L
        const val TAP_PX = 8
        const val NOTCH = 120

        /** Held less than this is a tap: nothing beyond its own step. */
        const val TAP_MS = 180L
        private const val SLOW_PX = 160f
        private const val FAST_PX = 1_500f
        private const val GATHER_MS = 1_400f

        /** Units a second of an arrow held for [heldMs]. */
        fun speed(heldMs: Long, wheel: Boolean): Float {
            if (heldMs < TAP_MS) return 0f
            val gathered = ((heldMs - TAP_MS) / GATHER_MS).coerceIn(0f, 1f)
            return if (wheel) {
                NOTCH * (4f + 8f * gathered)
            } else {
                SLOW_PX + (FAST_PX - SLOW_PX) * gathered * gathered
            }
        }
    }
}
