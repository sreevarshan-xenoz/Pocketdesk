package dev.pocketdesk.android.stream

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TvPointerTest {
    /** How far an arrow held for [ms] takes the pointer, its first step included. */
    private fun held(arrow: TvArrow, ms: Long, wheel: Boolean = false): Pair<Int, Int> {
        val pointer = TvPointer()
        var (x, y) = pointer.press(arrow, 0, wheel).let { it.dx to it.dy }
        var now = 0L
        while (now < ms) {
            now += TvPointer.STEP_MS
            val step = pointer.step(now, TvPointer.STEP_MS, wheel)
            x += step.dx
            y += step.dy
        }
        return x to y
    }

    @Test
    fun a_tap_is_one_small_step() {
        assertEquals(TvPointer.TAP_PX to 0, held(TvArrow.Right, 100))
        assertEquals(0 to -TvPointer.TAP_PX, held(TvArrow.Up, 100))
    }

    @Test
    fun a_held_arrow_gathers_speed_and_crosses_a_screen_in_about_two_seconds() {
        val first = held(TvArrow.Right, 500).first
        val second = held(TvArrow.Right, 1_000).first - first
        assertTrue("$first then $second", first < 100 && second > 2 * first)
        assertTrue(held(TvArrow.Right, 2_400).first in 1_500..2_400)
    }

    @Test
    fun two_arrows_go_across_and_a_key_that_repeats_is_not_another_tap() {
        val pointer = TvPointer()
        assertEquals(TvPointer.Step(TvPointer.TAP_PX, 0), pointer.press(TvArrow.Right, 0, false))
        assertTrue(pointer.press(TvArrow.Right, 50, false).none)
        assertEquals(TvPointer.Step(0, TvPointer.TAP_PX), pointer.press(TvArrow.Down, 60, false))
        val step = pointer.step(2_000, 100, false)
        assertTrue(step.dx > 0 && step.dy > 0)
    }

    @Test
    fun a_step_that_waited_for_the_network_is_no_leap() {
        fun after(elapsed: Long) = TvPointer().run {
            press(TvArrow.Right, 0, false)
            step(5_000, elapsed, false).dx
        }
        assertEquals(after(TvPointer.LONGEST_STEP_MS), after(4_000))
        assertTrue(after(16) in 1 until after(TvPointer.LONGEST_STEP_MS))
    }

    @Test
    fun let_go_nothing_moves_and_no_rest_is_kept() {
        val pointer = TvPointer()
        pointer.press(TvArrow.Left, 0, false)
        pointer.step(300, 1, false)
        pointer.release(TvArrow.Left)
        assertFalse(pointer.moving)
        assertTrue(pointer.step(400, 100, false).none)
        pointer.press(TvArrow.Left, 0, false)
        pointer.press(TvArrow.Up, 0, false)
        pointer.stop()
        assertTrue(pointer.step(5_000, 1_000, false).none)
    }

    @Test
    fun the_wheel_turns_a_notch_a_tap_and_steadily_when_held() {
        assertEquals(0 to TvPointer.NOTCH, held(TvArrow.Down, 100, wheel = true))
        val notches = held(TvArrow.Down, 1_180, wheel = true).second / TvPointer.NOTCH
        assertTrue("$notches", notches in 4..13)
    }
}
