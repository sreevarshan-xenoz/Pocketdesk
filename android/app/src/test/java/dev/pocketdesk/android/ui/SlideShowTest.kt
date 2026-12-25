package dev.pocketdesk.android.ui

import dev.pocketdesk.android.R
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SlideShowTest {
    @Test
    fun aReasonIsSaidInItsWords() {
        assertEquals(R.string.slides_off, SlideShow.why("off"))
        assertEquals(R.string.slides_not_allowed, SlideShow.why("not_allowed"))
        assertEquals(R.string.slides_paused, SlideShow.why("paused"))
        assertEquals(R.string.slides_no_python, SlideShow.why("no_python"))
        assertEquals(R.string.slides_not_reached, SlideShow.why("not_reached"))
        assertEquals(R.string.slides_nothing, SlideShow.why("nothing"))
        assertEquals("a newer computer's", R.string.slides_nothing, SlideShow.why("asleep"))
    }

    @Test
    fun anAnswerIsAShowOrAReason() {
        val none = SlideShow.parse("""{"showing":false,"why":"off"}""")
        assertNull(none.show)
        assertEquals(R.string.slides_off, none.why)
        assertEquals(
            SlideShow.Show("Talk.odp", 2, 9, true, "Say two\nதமிழ்", "Three"),
            SlideShow.parse(
                """{"showing":true,"title":"Talk.odp","slide":2,"slides":9,"black":true,"notes":"Say two\nதமிழ்","next":"Three"}""",
            ).show,
        )
    }

    @Test
    fun anAskNamesTheSlideOnlyWhenItHasOne() {
        assertEquals("""{"do":""}""", SlideShow.ask())
        assertEquals("""{"do":"next"}""", SlideShow.ask("next"))
        // Two fields, in whichever order.
        val third = JSONObject(SlideShow.ask("goto", 3))
        assertEquals(2, third.length())
        assertEquals("goto", third.getString("do"))
        assertEquals(3, third.getInt("slide"))
    }
}
