package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class PeekTest {
    @Test
    fun theComputersReasonsAreKnown() {
        assertEquals(Peek.Refusal.Off, Peek.refusal("off"))
        assertEquals(Peek.Refusal.Paused, Peek.refusal("paused"))
        assertEquals(Peek.Refusal.Busy, Peek.refusal("busy"))
        assertEquals(Peek.Refusal.TooSoon, Peek.refusal("too_soon"))
        assertEquals(Peek.Refusal.NoScreen, Peek.refusal("no_screen"))
        assertEquals(Peek.Refusal.NotAllowed, Peek.refusal("not_allowed"))
        assertEquals(Peek.Refusal.NoReader, Peek.refusal("no_reader"))
        assertEquals(Peek.Refusal.NoText, Peek.refusal("no_text"))
        assertEquals(Peek.Refusal.NotRead, Peek.refusal("not_read"))
        assertEquals(Peek.Refusal.Old, Peek.refusal("old"))
    }

    @Test
    fun eachCodeIsShownOnceAndAFewAtMost() {
        assertEquals(
            listOf("https://example.com", "b"),
            Peek.codes(listOf(" https://example.com ", null, "", "b", "https://example.com")),
        )
        assertEquals(5, Peek.codes((1..20).map { "code $it" }).size)
    }

    @Test
    fun onlyAStillOfAScreensSizeIsDecoded() {
        assertEquals(true, Peek.fits(1600, 900))
        assertEquals(true, Peek.fits(720, 1600))
        assertEquals(false, Peek.fits(0, 900))
        assertEquals(false, Peek.fits(30000, 30000))
        assertEquals(false, Peek.fits(1600, -1))
    }

    @Test
    fun onlyStillsAreLeftoversInTheCache() {
        val dir = kotlin.io.path.createTempDirectory("peek-test").toFile()
        try {
            val still = java.io.File(dir, "peek123.jpg").apply { writeText("x") }
            val words = java.io.File(dir, "peek7.words").apply { writeText("x") }
            java.io.File(dir, "photo.jpg").writeText("x")
            java.io.File(dir, "peek.txt").writeText("x")
            java.io.File(dir, "peek-folder.jpg").mkdir()
            assertEquals(setOf(still, words), Peek.leftovers(dir.listFiles()!!.toList()).toSet())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun anythingElseIsShownAsItCame() {
        assertEquals(Peek.Refusal.Other, Peek.refusal(null))
        assertEquals(Peek.Refusal.Other, Peek.refusal("Connection refused"))
        assertEquals(
            Peek.Refusal.Other,
            Peek.refusal("The computer refused the download: no free transfer slot"),
        )
    }
}
