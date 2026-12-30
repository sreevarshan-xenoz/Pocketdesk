package dev.pocketdesk.android.stream

import java.util.concurrent.atomic.AtomicInteger

/**
 * What a finger draws with: a [colour] and [width] by the computer's own
 * numbers (core's `drawing`), as a line or an [arrow].
 */
data class DrawTool(val colour: Int = 0, val width: Int = 1, val arrow: Boolean = false) {
    companion object {
        /** The colours as shown on the phone, in the computer's order. */
        val COLOURS = listOf(0xFFE61E28, 0xFFFFD400, 0xFF1DB954, 0xFF2F80FF, 0xFFFFFFFF, 0xFF000000)
        const val WIDTHS = 3
    }
}

/**
 * One step of a drawing: a line's new part or an arrow's two ends in
 * [points] (`x, y` in turn, 0..65535), or, with none, the newest stroke or
 * ([arrow]) all of them taken away.
 */
class DrawStep(
    val stroke: Int,
    val colour: Int,
    val width: Int,
    val arrow: Boolean,
    val points: IntArray,
) {
    companion object {
        val UNDO = DrawStep(0, 0, 0, false, IntArray(0))
        val CLEAR = DrawStep(0, 0, 0, true, IntArray(0))

        /** The most points the computer takes in one step. */
        const val MOST_POINTS = 64
    }
}

/** A stroke begun this short before a second finger came was a pinch's. */
const val STRAY_MS = 300L

/** One finger's stroke with [tool], begun at [start]. */
class DrawStroke(private val tool: DrawTool, private val start: Pair<Int, Int>) {
    private val id = next.getAndIncrement() and 0xFFFF
    private var last: Pair<Int, Int>? = null

    /** The finger passed [points]: the steps that show it. */
    fun to(points: List<Pair<Int, Int>>): List<DrawStep> {
        if (points.lastOrNull().let { it == null || it == last }) return emptyList()
        val first = last == null
        last = points.last()
        if (tool.arrow) return listOf(step(listOf(start, points.last())))
        val new = if (first) listOf(start) + points else points
        return new.chunked(DrawStep.MOST_POINTS).map(::step)
    }

    /** The finger never moved: a dot, which an arrow has not. */
    fun tap(): DrawStep? = if (tool.arrow) null else step(listOf(start))

    private fun step(points: List<Pair<Int, Int>>) =
        DrawStep(id, tool.colour, tool.width, tool.arrow, points.flatMap { listOf(it.first, it.second) }.toIntArray())

    private companion object {
        /** Each stroke's number, so that the computer knows one from the next. */
        val next = AtomicInteger()
    }
}
