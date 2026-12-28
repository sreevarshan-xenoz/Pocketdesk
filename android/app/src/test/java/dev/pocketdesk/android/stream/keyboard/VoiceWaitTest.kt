package dev.pocketdesk.android.stream.keyboard

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceWaitTest {
    private val done = mutableListOf<String>()
    private val wait = VoiceWait()

    @Test
    fun withNothingHeardItIsDoneAtOnce() {
        assertFalse(wait.after("") { done += "enter" })
        assertEquals(listOf("enter"), done)
        assertFalse(wait.any)
    }

    @Test
    fun wordsStillShownAreTypedFirst() {
        assertTrue(wait.after("world") { done += "enter" })
        // Pressed while the first waits, though the words may have gone.
        assertFalse(wait.after("") { done += "stop" })
        assertEquals(emptyList<String>(), done)
        done += "world"
        wait.settled()
        wait.settled()
        assertEquals(listOf("world", "enter", "stop"), done)
    }

    @Test
    fun whatWaitedIsDroppedWhenItCloses() {
        wait.after("world") { done += "enter" }
        wait.drop()
        wait.settled()
        assertEquals(emptyList<String>(), done)
    }
}
