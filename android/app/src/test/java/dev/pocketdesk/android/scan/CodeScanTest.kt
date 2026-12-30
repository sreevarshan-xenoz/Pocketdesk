package dev.pocketdesk.android.scan

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CodeScanTest {
    private val watch = CodeWatch()
    private var now = 1_000L

    private fun at(text: String, across: Float = 0f, down: Float = 0f) = SeenCode(text, across, down)

    /** The next picture, a tenth of a second on. */
    private fun picture(vararg codes: SeenCode, free: Boolean = true): String? {
        now += 100
        return watch.look(codes.toList(), now, free)
    }

    @Test
    fun `a code is taken once it was read twice alike, and only once`() {
        assertNull(picture(at("12")))
        assertEquals("12", picture(at("12")))
        repeat(100) { assertNull(picture(at("12"))) }
    }

    @Test
    fun `a code misread once is not taken`() {
        assertNull(picture(at("12")))
        assertNull(picture(at("17")))
        assertNull(picture(at("12")))
        assertEquals("12", picture(at("12")))
    }

    @Test
    fun `a code that cannot tell it was misread is read more often`() {
        val stock = at("A 1").copy(checked = false)
        repeat(3) { assertNull(picture(stock)) }
        assertEquals("A 1", picture(stock))
        assertNull(picture(stock))
    }

    @Test
    fun `the same code is taken again after it was away, not after a picture it was missed in`() {
        picture(at("12"))
        picture(at("12"))
        repeat(20) { assertNull(picture()) }
        repeat(3) { assertNull(picture(at("12"))) }
        repeat(31) { assertNull(picture()) }
        assertNull(picture(at("12")))
        assertEquals("12", picture(at("12")))
    }

    @Test
    fun `a code still there when the app comes back is not taken again`() {
        picture(at("12"))
        picture(at("12"))
        now += 60_000
        repeat(5) { assertNull(picture(at("12"))) }
    }

    @Test
    fun `of two codes the nearest the middle is taken, and the other only when aimed at`() {
        val both = arrayOf(at("left", across = -0.3f), at("right", across = 0.2f))
        picture(*both)
        assertEquals("right", picture(*both))
        repeat(5) { assertNull(picture(*both)) }
        val moved = arrayOf(at("left", across = 0.1f), at("right", across = 0.45f))
        picture(*moved)
        assertEquals("left", picture(*moved))
        // A hand that shakes between them types neither again.
        repeat(5) {
            assertNull(picture(*both))
            assertNull(picture(*both))
            assertNull(picture(*moved))
            assertNull(picture(*moved))
        }
    }

    @Test
    fun `a code at the edge, which the screen does not show, is not taken`() {
        repeat(3) { assertNull(picture(at("12", across = 0.8f))) }
        repeat(3) { assertNull(picture(at("12", down = -1.4f))) }
    }

    @Test
    fun `where a code is counts from the part of the picture that is shown`() {
        fun seen(x: Float, y: Float, viewWide: Int, viewHigh: Int) =
            SeenCode.at("12", x, y, wide = 300, high = 400, viewWide, viewHigh)
        assertEquals(SeenCode("12", 0f, 0f), seen(150f, 200f, 1080, 500))
        // As wide as the view: of its 400 lines only the 150 in the middle.
        assertEquals(1f, seen(150f, 275f, 600, 300).down, 0.001f)
        assertEquals(1f, seen(300f, 200f, 600, 300).across, 0.001f)
        // A tall view cuts the sides.
        assertEquals(-1f, seen(100f, 200f, 100, 400).across, 0.001f)
        // Not laid out yet: the whole picture.
        assertEquals(1f, seen(300f, 200f, 0, 0).across, 0.001f)
    }

    @Test
    fun `none is taken while the last is being typed, and it is afterwards`() {
        repeat(3) { assertNull(picture(at("12"), free = false)) }
        assertEquals("12", picture(at("12")))
        // Longer typed than a code takes to be gone: it was there all along.
        repeat(40) { assertNull(picture(at("12"), free = false)) }
        assertNull(picture(at("12")))
    }

    @Test
    fun `what the computer said is read`() {
        assertEquals(CodeReply.Typed, CodeReply.read("""{"ok":true}"""))
        assertEquals(CodeReply.Off, CodeReply.read("""{"ok":false,"off":true}"""))
        assertEquals(CodeReply.Silent, CodeReply.read("""{"silent":true}"""))
        assertEquals(CodeReply.Refused("no"), CodeReply.read("""{"ok":false,"error":"no"}"""))
        assertEquals(CodeReply.Refused(null), CodeReply.read("{}"))
        assertEquals(CodeReply.Refused(null), CodeReply.read("not json"))
    }

    @Test
    fun `the key after a code is kept by its name`() {
        for (key in ThenKey.entries) assertEquals(key, ThenKey.of(key.wire))
        assertEquals(ThenKey.NONE, ThenKey.of("f4"))
        assertEquals(ThenKey.NONE, ThenKey.of(null))
    }
}
