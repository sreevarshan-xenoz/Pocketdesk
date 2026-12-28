package dev.pocketdesk.android.scan

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.sin
import kotlin.random.Random
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageFinderTest {
    private val w = 320
    private val h = 240

    /** A desk of brightness [desk] with grain, and what [paper] says is on it. */
    private fun photo(desk: Int, grain: Int = 6, paper: (Float, Float) -> Int?): IntArray {
        val noise = Random(7)
        return IntArray(w * h) { i ->
            val x = i % w
            val y = i / w
            val base = paper(x / (w - 1f), y / (h - 1f)) ?: (desk + (6 * sin(y / 3.0 + x / 40.0)).toInt())
            (base + noise.nextInt(-grain, grain + 1)).coerceIn(0, 255)
        }
    }

    private fun inside(q: Quad, x: Float, y: Float): Boolean = (0..3).all { i ->
        val a = q.corners[i]
        val b = q.corners[(i + 1) % 4]
        (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x) >= 0
    }

    private fun assertNear(want: Quad, got: Quad?) {
        assertNotNull("no page was found", got)
        for (i in 0..3) {
            val a = want.corners[i]
            val b = got!!.corners[i]
            assertTrue("corner $i: $b, not $a", abs(a.x - b.x) < 0.012f && abs(a.y - b.y) < 0.012f)
        }
    }

    private val slanted = Quad(listOf(Spot(0.25f, 0.12f), Spot(0.78f, 0.17f), Spot(0.86f, 0.90f), Spot(0.16f, 0.84f)))

    @Test
    fun aSheetOnADeskIsFound() {
        assertNear(slanted, PageFinder.find(photo(90) { x, y -> if (inside(slanted, x, y)) 225 else null }, w, h))
    }

    @Test
    fun itsLinesOfTextAreNotItsEdges() {
        val written = photo(110) { x, y ->
            when {
                !inside(slanted, x, y) -> null
                // Lines and a ruled box within the sheet.
                y in 0.22f..0.78f && (y * 28).toInt() % 2 == 0 && x in 0.30f..0.72f && (x * 60).toInt() % 5 != 0 -> 70
                else -> 215
            }
        }
        assertNear(slanted, PageFinder.find(written, w, h))
    }

    @Test
    fun aShadowAcrossItDoesNotHideIt() {
        val shaded = photo(60) { x, y -> if (inside(slanted, x, y)) (230 - 110 * x).toInt() else null }
        assertNear(slanted, PageFinder.find(shaded, w, h))
    }

    @Test
    fun aDarkCoverOnALightTableIsFoundToo() {
        assertNear(slanted, PageFinder.find(photo(215) { x, y -> if (inside(slanted, x, y)) 60 else null }, w, h))
    }

    @Test
    fun aSheetTurnedFarIsFound() {
        val turn = 38 * PI / 180
        val tilted = PageFinder.clockwise(
            listOf(-1 to -1, 1 to -1, 1 to 1, -1 to 1).map { (a, b) ->
                val x = a * 75.0
                val y = b * 60.0
                Spot(((160 + x * cos(turn) - y * sin(turn)) / (w - 1)).toFloat(), ((120 + x * sin(turn) + y * cos(turn)) / (h - 1)).toFloat())
            },
        )
        assertNear(tilted, PageFinder.find(photo(80) { x, y -> if (inside(tilted, x, y)) 220 else null }, w, h))
    }

    @Test
    fun aDeskAloneHasNoPage() {
        assertNull(PageFinder.find(photo(120, grain = 12) { _, _ -> null }, w, h))
        assertNull(PageFinder.find(IntArray(w * h) { 128 }, w, h))
    }

    @Test
    fun cornersGoRoundFromTheTopLeft() {
        val mixed = listOf(slanted.corners[2], slanted.corners[0], slanted.corners[3], slanted.corners[1])
        assertEquals(slanted, PageFinder.clockwise(mixed))
    }
}
