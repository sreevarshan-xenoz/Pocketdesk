package dev.pocketdesk.android.stream

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DrawStrokeTest {
    private fun DrawStep.ends() = points.toList()

    @Test
    fun a_line_begins_where_the_finger_came_down_and_goes_on_from_there() {
        val stroke = DrawStroke(DrawTool(colour = 2, width = 0), 10 to 20)
        val begin = stroke.to(listOf(11 to 21, 12 to 22)).single()
        assertEquals(listOf(10, 20, 11, 21, 12, 22), begin.ends())
        assertEquals(2, begin.colour)
        assertEquals(0, begin.width)
        val more = stroke.to(listOf(13 to 23)).single()
        assertEquals(listOf(13, 23), more.ends())
        assertEquals(begin.stroke, more.stroke)
        assertTrue("nothing new", stroke.to(listOf(13 to 23)).isEmpty())
        assertNotEquals(begin.stroke, DrawStroke(DrawTool(), 0 to 0).tap()?.stroke)
    }

    @Test
    fun an_arrow_is_its_start_and_where_the_finger_is() {
        val stroke = DrawStroke(DrawTool(arrow = true), 1 to 2)
        assertEquals(listOf(1, 2, 5, 6), stroke.to(listOf(3 to 4, 5 to 6)).single().ends())
        val moved = stroke.to(listOf(7 to 8)).single()
        assertEquals(listOf(1, 2, 7, 8), moved.ends())
        assertTrue(moved.arrow)
        assertNull("a tap is no arrow", stroke.tap())
    }

    @Test
    fun a_tap_is_a_dot_and_many_points_are_split() {
        assertEquals(listOf(1, 2), DrawStroke(DrawTool(), 1 to 2).tap()?.ends())
        val steps = DrawStroke(DrawTool(), 0 to 0).to(List(130) { it to it })
        assertEquals(listOf(64, 64, 3), steps.map { it.points.size / 2 })
    }

    @Test
    fun taking_away_has_no_points() {
        assertTrue(DrawStep.CLEAR.points.isEmpty() && DrawStep.CLEAR.arrow)
        assertTrue(DrawStep.UNDO.points.isEmpty())
        assertFalse(DrawStep.UNDO.arrow)
    }
}
