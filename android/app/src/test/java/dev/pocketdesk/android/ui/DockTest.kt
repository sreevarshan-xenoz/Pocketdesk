package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DockTest {
    @Test
    fun theLineHoldsWhatTheComputerSaid() {
        fun line(state: ComputerState.State) = Dock.line(state, "CPU", "Memory", "Battery")
        val memory = ComputerState.Space("", 6, 12)
        assertEquals(
            "CPU 13 % · Memory 50 % · Battery 80 % ⚡",
            line(ComputerState.State(cpu = 12.6f, memory = memory, batteryCharge = 80, batteryCharging = true)),
        )
        assertEquals("Memory 50 %", line(ComputerState.State(memory = memory)))
        assertEquals("", line(ComputerState.State(off = true)))
    }

    @Test
    fun thePictureMovesEveryMinuteAndStaysOnTheScreen() {
        val places = (0L until 200L).map { Dock.shift(it) }
        places.zipWithNext { a, b -> assertNotEquals(a, b) }
        assertTrue(places.all { (x, y) -> x in 0..16 && y in 0..16 })
        assertTrue("it uses the room", places.toSet().size > 20)
        // A clock set before 1970 still has a place.
        assertTrue(Dock.shift(-3).first in 0..16)
    }

    @Test
    fun theClockTurnsWithTheMinute() {
        assertEquals(60_000L, Dock.toNextMinute(120_000L))
        assertEquals(1L, Dock.toNextMinute(179_999L))
    }
}
