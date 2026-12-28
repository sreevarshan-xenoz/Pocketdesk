package dev.pocketdesk.android.scan

import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sqrt

/** A place in a photo, 0 to 1 across and down it as it is held upright. */
data class Spot(val x: Float, val y: Float)

/** A page's four corners in its photo, clockwise from its top left. */
data class Quad(val corners: List<Spot>) {
    init {
        require(corners.size == 4) { "a page has four corners" }
    }

    /** With corner [i] at [to], held inside the photo; itself when that would fold the page. */
    fun moved(i: Int, to: Spot): Quad {
        val inside = Spot(to.x.coerceIn(0f, 1f), to.y.coerceIn(0f, 1f))
        val next = Quad(corners.toMutableList().also { it[i] = inside })
        return if (next.convex()) next else this
    }

    /** A hair smaller, so that no line of the desk shows round the page. */
    fun trimmed(): Quad {
        val mx = corners.map { it.x }.average().toFloat()
        val my = corners.map { it.y }.average().toFloat()
        return Quad(corners.map { Spot(it.x + (mx - it.x) * TRIM, it.y + (my - it.y) * TRIM) })
    }

    /** Whether every corner turns the same way, by more than a hair. */
    fun convex(): Boolean = (0..3).all { i ->
        val a = corners[i]
        val b = corners[(i + 1) % 4]
        val c = corners[(i + 2) % 4]
        (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x) > MIN_TURN
    }

    /** The part of the photo it covers, 0 to 1. */
    fun area(): Float = abs(
        (0..3).sumOf { i ->
            val a = corners[i]
            val b = corners[(i + 1) % 4]
            (a.x * b.y - b.x * a.y).toDouble()
        },
    ).toFloat() / 2

    /**
     * The straightened page's size in pixels, from a photo of [width] by
     * [height]: no side over [cap], and of a sheet's own shape when it is
     * nearly that. [focal] is the lens's, by the photo's long side: a page
     * seen at an angle looks shorter than it is, and that says by how much.
     */
    fun pageSize(width: Int, height: Int, cap: Int, focal: Float = PHONE_FOCAL): Pair<Int, Int> {
        fun side(a: Int, b: Int) =
            hypot((corners[a].x - corners[b].x) * width, (corners[a].y - corners[b].y) * height)
        val wide = shape(width, height, focal)
        // As many pixels as its longest side has in the photo.
        val long = max(max(side(0, 1), side(3, 2)), max(side(0, 3), side(1, 2)))
        val shape = max(wide, 1 / wide)
        val sheet = SHEETS.minBy { abs(it - shape) }.takeIf { abs(it - shape) < it * SHEET_SLACK } ?: shape
        val longPx = min(long, cap.toFloat()).coerceAtLeast(1f)
        val shortPx = (longPx / sheet).coerceAtLeast(1f)
        return if (wide > 1) {
            longPx.roundToInt() to shortPx.roundToInt()
        } else {
            shortPx.roundToInt() to longPx.roundToInt()
        }
    }

    /**
     * The page's width by its height, as it lies in the world: its two pairs
     * of sides are the same length there, which with the lens's [focal]
     * says how it is tilted (Zhang and He, "Whiteboard scanning", 2003).
     */
    private fun shape(width: Int, height: Int, focal: Float): Float {
        val f = focal * max(width, height)
        // Each corner as a ray from the lens.
        val rays = corners.map { floatArrayOf((it.x - 0.5f) * width / f, (it.y - 0.5f) * height / f, 1f) }
        val (tl, tr, br, bl) = rays
        fun triple(a: FloatArray, b: FloatArray, c: FloatArray) =
            (a[1] * b[2] - a[2] * b[1]) * c[0] + (a[2] * b[0] - a[0] * b[2]) * c[1] + (a[0] * b[1] - a[1] * b[0]) * c[2]
        fun length(k: Float, a: FloatArray) =
            sqrt((0..2).sumOf { ((k * a[it] - tl[it]) * (k * a[it] - tl[it])).toDouble() }.toFloat())
        val across = length(triple(tl, br, bl) / triple(tr, br, bl), tr)
        val down = length(triple(tl, br, tr) / triple(bl, br, tr), bl)
        return (across / down).takeIf { it.isFinite() && it > 0 }?.coerceIn(1 / MOST_SHAPE, MOST_SHAPE) ?: 1f
    }

    companion object {
        private const val TRIM = 0.008f
        private const val MIN_TURN = 0.002f

        /** A4's shape and Letter's. */
        private val SHEETS = listOf(1.4142f, 1.2941f)
        private const val SHEET_SLACK = 0.04f

        /** Of a phone's main camera, 26 mm on film 36 mm wide. */
        const val PHONE_FOCAL = 26f / 36f

        /** Nothing is longer by its width than this; a till receipt comes near. */
        private const val MOST_SHAPE = 12f

        /** All of the photo. */
        val ALL = Quad(listOf(Spot(0f, 0f), Spot(1f, 0f), Spot(1f, 1f), Spot(0f, 1f)))

        /** The whole photo, a little inside: for a page that was not found. */
        val WHOLE = Quad(listOf(Spot(0.05f, 0.05f), Spot(0.95f, 0.05f), Spot(0.95f, 0.95f), Spot(0.05f, 0.95f)))
    }
}
