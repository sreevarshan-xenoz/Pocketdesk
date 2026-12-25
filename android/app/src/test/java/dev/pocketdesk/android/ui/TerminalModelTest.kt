package dev.pocketdesk.android.ui

import android.view.KeyEvent
import dev.pocketdesk.android.stream.keyboard.KeyAction
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TerminalModelTest {
    @Test
    fun aScreenReadsAsItsTextAndColours() {
        val view = TerminalView.read(
            """{"version":7,"state":"open","why":"","cols":12,"back":0,"cursor":[1,2],
                "rows":[[{"x":0,"t":"ls"},{"x":4,"t":"red","f":14900573,"s":9}],[{"x":0,"t":"$ "}],[]]}""",
        )!!
        assertEquals(TerminalView.State.OPEN, view.state)
        assertEquals("ls  red\n$", view.text)
        assertEquals(1 to 2, view.cursor)
        val run = view.rows[0][1]
        assertEquals(14900573 or (0xFF shl 24), run.fore)
        assertNull(run.ground)
        assertEquals(listOf(true, false, false, true), listOf(run.bold, run.dim, run.italic, run.underlined))
    }

    @Test
    fun nothingNewAndNonsenseAreNull() {
        assertNull(TerminalView.read(""))
        assertNull(TerminalView.read("{"))
        assertNull(TerminalView.read("{\"version\":1}"))
        val hidden = TerminalView.read("""{"version":1,"state":"ended","why":"x","cursor":null,"rows":[]}""")!!
        assertNull(hidden.cursor)
        assertEquals(TerminalView.State.ENDED, hidden.state)
    }

    @Test
    fun keysAreNamedForTheTerminal() {
        fun combo(key: Int, vararg held: Int) = TerminalKeys.press(KeyAction.Combo(held.toList(), key))
        assertEquals(TerminalKeys.Press("up", 0), TerminalKeys.press(KeyAction.Tap(KeyEvent.KEYCODE_DPAD_UP)))
        assertEquals(TerminalKeys.Press("f12", 0), TerminalKeys.press(KeyAction.Tap(KeyEvent.KEYCODE_F12)))
        assertEquals(TerminalKeys.Press("c", 1), combo(KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_CTRL_LEFT))
        assertEquals(
            TerminalKeys.Press("left", 6),
            combo(KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.KEYCODE_SHIFT_LEFT),
        )
        assertNull(combo(KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_META_LEFT))
        assertNull(TerminalKeys.press(KeyAction.Text("x")))
    }
}
