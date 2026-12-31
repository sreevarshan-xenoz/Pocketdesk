package dev.pocketdesk.android.ui

import dev.pocketdesk.android.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DeckTest {
    /** I2: the sheet and the widget draw a kind with one icon. */
    @Test
    fun eachKindHasItsIconAndAnUnknownOneIsKeys() {
        assertEquals(R.drawable.ic_ll_keyboard, Deck.iconRes("keys"))
        assertEquals(R.drawable.ic_ll_settings, Deck.iconRes("task"))
        assertEquals(R.drawable.ic_ll_play, Deck.iconRes("media"))
        assertEquals(R.drawable.ic_ll_language, Deck.iconRes("link"))
        assertEquals(R.drawable.ic_ll_clipboard, Deck.iconRes("text"))
        assertEquals(R.drawable.ic_ll_touch, Deck.iconRes("steps"))
        assertEquals(R.drawable.ic_ll_keyboard, Deck.iconRes("something new"))
    }

    @Test
    fun aListedEntryIsAButtonOnlyWithAnIndexAndALabel() {
        assertEquals(Deck.Button(0, "Mute mic", "keys"), Deck.button(0, "Mute mic", "keys"))
        assertEquals(Deck.Button(2, "Build", "task"), Deck.button(2, "Build", "task"))
        assertNull(Deck.button(-1, "Lost", "keys"))
        assertNull(Deck.button(4, " ", "text"))
        // A kind from a newer computer is shown as keys.
        assertEquals(Deck.Button(5, "Future", "keys"), Deck.button(5, "Future", "teleport"))
    }

    @Test
    fun aPressSaysWhetherItWentAndWhyNot() {
        assertEquals(Deck.Outcome(true, null), Deck.outcome(true, "ignored"))
        val refused = Deck.outcome(false, "Audio is turned off for this phone on the computer")
        assertEquals(false, refused.ok)
        assertEquals("Audio is turned off for this phone on the computer", refused.reason)
        assertNull(Deck.outcome(false, "").reason)
        assertNull(Deck.outcome(false, null).reason)
        // A task that asks first is done here but waits there.
        assertEquals(Deck.Outcome(true, null, waiting = true), Deck.outcome(true, null, waiting = true))
        assertEquals(false, Deck.outcome(false, "no", waiting = true).waiting)
        assertEquals(Deck.Steps.STARTED, Deck.outcome(true, null, steps = "started").steps)
        assertEquals(Deck.Steps.STOPPED, Deck.outcome(true, null, steps = "stopped").steps)
        assertNull(Deck.outcome(true, null, steps = "").steps)
        assertNull(Deck.outcome(false, "no", steps = "started").steps)
    }

    /** BF5: a page picked here stays until another program comes to the front there. */
    @Test
    fun theDeckTurnsOnlyWhenAnotherProgramComesToTheFront() {
        fun front(name: String?) = Deck.Listing(emptyList(), listOf("Editor", "Streaming"), name)
        assertEquals("Editor", Deck.turn(null, null, front("Editor"), follow = true))
        assertEquals("Streaming", Deck.turn("Streaming", "Editor", front("Editor"), follow = true))
        assertEquals("Editor", Deck.turn("Streaming", null, front("Editor"), follow = true))
        assertEquals("Streaming", Deck.turn("Streaming", "Streaming", front(null), follow = true))
        assertNull(Deck.turn(null, null, front("Editor"), follow = false))
        assertNull(Deck.turn("Gone", null, front(null), follow = true))
    }

    /** A computer that could not tell what is in front has not changed programs. */
    @Test
    fun anUnreadProgramKeepsThePagePickedHere() {
        fun heard(name: String?, known: Boolean = true) =
            Deck.Listing(emptyList(), listOf("Editor", "Streaming"), name, known)
        val before = heard("Editor")
        val unread = Deck.heard(before, heard(null, known = false))
        assertEquals("Editor", unread.front)
        assertEquals("Streaming", Deck.turn("Streaming", unread.front, heard("Editor"), follow = true))
        // Another program was in front in between: back to Editor turns.
        val other = Deck.heard(before, heard(null))
        assertEquals("Editor", Deck.turn("Streaming", other.front, heard("Editor"), follow = true))
        assertNull(Deck.heard(null, heard(null, known = false)).front)
    }

    @Test
    fun aPageShowsItsButtonsAndThoseOnEveryPage() {
        val copy = Deck.Button(0, "Copy", "keys")
        val scene = Deck.Button(1, "Scene 1", "keys", page = "Streaming")
        val run = Deck.Button(2, "Run", "task", page = "Editor")
        val all = listOf(copy, scene, run)
        assertEquals(all, Deck.onPage(all, null))
        assertEquals(listOf(copy, scene), Deck.onPage(all, "Streaming"))
        assertEquals(listOf(copy, run), Deck.onPage(all, "Editor"))
    }

    @Test
    fun theGridHoldsTwoToFourARow() {
        assertEquals(2, Deck.columns(1))
        assertEquals(3, Deck.columns(3))
        assertEquals(4, Deck.columns(9))
        val buttons = (0 until 7).map { Deck.Button(it, "B$it", "keys") }
        assertEquals(listOf(3, 3, 1), Deck.rows(buttons, 3).map { it.size })
        assertEquals(listOf(4, 3), Deck.rows(buttons, 4).map { it.size })
    }
}
