package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SavedTextsTest {
    private val address = SavedText("a", "", "\n 12 Hill Road\nOld Town\t5", enter = false)
    private val reply = SavedText("b", "thanks", "Thank you, வணக்கம் \"👍\"", enter = true)

    @Test
    fun `texts come back as they were kept`() {
        assertEquals(listOf(address, reply), SavedTexts.read(SavedTexts.write(listOf(reply, address))))
    }

    @Test
    fun `what cannot be read is left out`() {
        assertEquals(emptyList<SavedText>(), SavedTexts.read(null))
        assertEquals(emptyList<SavedText>(), SavedTexts.read("nonsense"))
        val json = """[1,{"id":"","text":"x"},{"id":"c","text":" "},{"id":"d","text":"x"},{"id":"d","text":"y"}]"""
        assertEquals(listOf(SavedText("d", "", "x", enter = false)), SavedTexts.read(json))
    }

    @Test
    fun `one without a name is called by its first line`() {
        assertEquals("12 Hill Road", address.shown)
        assertEquals("thanks", reply.shown)
    }

    @Test
    fun `a changed text takes the place of what it was`() {
        val changed = reply.copy(name = "1st")
        assertEquals(listOf(address, changed), SavedTexts.with(listOf(address, reply), changed))
        assertEquals(listOf(address, reply), SavedTexts.with(listOf(reply), address))
    }

    @Test
    fun `only what the computer takes is saved`() {
        assertFalse(SavedTexts.fits(" \n"))
        assertTrue(SavedTexts.fits("ü".repeat(SavedTexts.MAX_BYTES / 2)))
        assertFalse(SavedTexts.fits("ü".repeat(SavedTexts.MAX_BYTES / 2) + "x"))
    }
}
