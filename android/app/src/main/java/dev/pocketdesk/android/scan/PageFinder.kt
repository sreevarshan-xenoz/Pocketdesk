package dev.pocketdesk.android.scan

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Finds a sheet of paper in a photo: the four long straight edges that go
 * from dark to light, or light to dark, all the way round. Lines of text are
 * straight too, but light on one side only here and there.
 *
 * Its own code, no library: the photo made small, its edges voted into lines
 * (Hough), every four of the best lines weighed as a page, and the sides of
 * the best one fitted to the edges they lie on.
 */
object PageFinder {
    /** The long side of the photo it looks at. */
    const val LOOK = 320

    /** One a degree, for the way the light grows. */
    private const val ANGLES = 360

    /** The best lines kept for each side of a page: one of text has many of its own. */
    private const val LINES = 14
    /** How far a side may lean from straight across or down, in degrees. */
    private const val SLANT = 48
    private const val MIN_AREA = 0.12f
    private const val MIN_SIDE = 0.45f
    private const val SAMPLES = 48

    /** x cos + y sin = rho, and more than rho on its lighter side. */
    private class Line(val angle: Int, val rho: Double) {
        val c = cos(angle * 2 * PI / ANGLES)
        val s = sin(angle * 2 * PI / ANGLES)
    }

    /**
     * The page in a photo of [w] by [h] whose brightness is [luma] (0 to
     * 255, row by row), or null when none stands out.
     */
    fun find(luma: IntArray, w: Int, h: Int): Quad? {
        require(luma.size == w * h)
        if (w < 32 || h < 32) return null
        val grey = blurred(luma, w, h)
        val gx = FloatArray(w * h)
        val gy = FloatArray(w * h)
        gradients(grey, w, h, gx, gy)
        val (right, down, left, up) = lines(gx, gy, w, h)
        val apart = min(w, h) / 6
        var best: Quad? = null
        var bestScore = 0f
        for (a in down) for (b in up) {
            // How far the light sides reach over each other: the paper is
            // between the two, or, darker than the desk, beyond both.
            val high = -(a.rho + b.rho)
            if (abs(high) < apart) continue
            for (c in right) for (d in left) {
                val wide = -(c.rho + d.rho)
                if (abs(wide) < apart || (wide > 0) != (high > 0)) continue
                val quad = quad(a, b, c, d, w, h) ?: continue
                val area = quad.area()
                if (area < MIN_AREA || !quad.convex()) continue
                val score = score(quad, gx, gy, w, h) * (0.6f + 0.4f * sqrt(min(area, 1f)))
                if (score > bestScore) {
                    bestScore = score
                    best = quad
                }
            }
        }
        return best?.let { fitted(it, gx, gy, w, h) }
    }

    private fun blurred(luma: IntArray, w: Int, h: Int): FloatArray {
        val kernel = floatArrayOf(1f, 4f, 6f, 4f, 1f)
        val mid = FloatArray(w * h)
        for (y in 0 until h) for (x in 0 until w) {
            var sum = 0f
            for (k in -2..2) sum += kernel[k + 2] * luma[y * w + (x + k).coerceIn(0, w - 1)]
            mid[y * w + x] = sum / 16
        }
        val out = FloatArray(w * h)
        for (y in 0 until h) for (x in 0 until w) {
            var sum = 0f
            for (k in -2..2) sum += kernel[k + 2] * mid[(y + k).coerceIn(0, h - 1) * w + x]
            out[y * w + x] = sum / 16
        }
        return out
    }

    private fun gradients(grey: FloatArray, w: Int, h: Int, gx: FloatArray, gy: FloatArray) {
        for (y in 1 until h - 1) for (x in 1 until w - 1) {
            val i = y * w + x
            gx[i] = (grey[i - w + 1] + 2 * grey[i + 1] + grey[i + w + 1] - grey[i - w - 1] - 2 * grey[i - 1] - grey[i + w - 1]) / 8
            gy[i] = (grey[i + w - 1] + 2 * grey[i + w] + grey[i + w + 1] - grey[i - w - 1] - 2 * grey[i - w] - grey[i - w + 1]) / 8
        }
    }

    /**
     * The straight edges with the most to them, no two nearly the same, by
     * where it is lighter: to the right, down, to the left, up. Slanted ones
     * are in two.
     */
    private fun lines(gx: FloatArray, gy: FloatArray, w: Int, h: Int): List<List<Line>> {
        val most = hypot(w.toDouble(), h.toDouble()).toInt() + 1
        val wide = 2 * most + 1
        val votes = FloatArray(ANGLES * wide)
        val c = DoubleArray(ANGLES) { cos(it * 2 * PI / ANGLES) }
        val s = DoubleArray(ANGLES) { sin(it * 2 * PI / ANGLES) }
        for (y in 1 until h - 1) for (x in 1 until w - 1) {
            val i = y * w + x
            val strength = hypot(gx[i], gy[i])
            if (strength < 2f) continue
            // The ridge of each edge alone, or a blurred one counts for more.
            val beside = if (abs(gx[i]) > abs(gy[i])) 1 else w
            if (strength < hypot(gx[i - beside], gy[i - beside]) || strength <= hypot(gx[i + beside], gy[i + beside])) continue
            // A sharp edge counts for more, but not a hundred times.
            val vote = min(strength, 12f)
            val way = (kotlin.math.atan2(gy[i], gx[i]) * ANGLES / (2 * PI)).roundToInt()
            for (d in -4..4) {
                val a = (way + d + ANGLES) % ANGLES
                votes[a * wide + (x * c[a] + y * s[a]).roundToInt() + most] += vote
            }
        }
        // A slanted edge falls on two or three distances in turn: together.
        for (a in 0 until ANGLES) {
            var before = 0f
            for (r in 0 until wide) {
                val i = a * wide + r
                val own = votes[i]
                votes[i] = before + own + if (r + 1 < wide) votes[i + 1] else 0f
                before = own
            }
        }
        val found = List(4) { mutableListOf<Line>() }
        val near = min(w, h) / 40
        for ((way, lines) in found.withIndex()) {
            val angles = List(2 * SLANT + 1) { (way * 90 + it - SLANT + ANGLES) % ANGLES }
            val left = angles.associateWith { votes.copyOfRange(it * wide, (it + 1) * wide) }
            while (lines.size < LINES) {
                var angle = angles[0]
                var rho = 0
                var top = 0f
                for (a in angles) {
                    val row = left.getValue(a)
                    for (r in row.indices) if (row[r] > top) { top = row[r]; angle = a; rho = r }
                }
                if (top <= 0f) break
                lines += Line(angle, (rho - most).toDouble())
                // What is left of the same edge is not another.
                for (da in -4..4) {
                    val row = left[(angle + da + ANGLES) % ANGLES] ?: continue
                    row.fill(0f, (rho - near).coerceAtLeast(0), (rho + near + 1).coerceAtMost(wide))
                }
            }
        }
        return found
    }

    private fun quad(a1: Line, a2: Line, d1: Line, d2: Line, w: Int, h: Int): Quad? {
        fun cross(p: Line, q: Line): Spot? {
            val det = p.c * q.s - q.c * p.s
            if (abs(det) < 0.35) return null
            val x = (p.rho * q.s - q.rho * p.s) / det / (w - 1)
            val y = (p.c * q.rho - q.c * p.rho) / det / (h - 1)
            if (x !in -0.03..1.03 || y !in -0.03..1.03) return null
            return Spot(x.toFloat().coerceIn(0f, 1f), y.toFloat().coerceIn(0f, 1f))
        }
        val spots = listOf(
            cross(a1, d1) ?: return null,
            cross(a1, d2) ?: return null,
            cross(a2, d1) ?: return null,
            cross(a2, d2) ?: return null,
        )
        return clockwise(spots)
    }

    /** The four in order round their middle, from the one nearest the photo's top left. */
    internal fun clockwise(spots: List<Spot>): Quad {
        val mx = spots.map { it.x }.average()
        val my = spots.map { it.y }.average()
        val round = spots.sortedBy { kotlin.math.atan2(it.y - my, it.x - mx) }
        val first = round.indices.minBy { round[it].x + round[it].y }
        return Quad(List(4) { round[(first + it) % 4] })
    }

    /**
     * How much all four sides are edges, the paper the lighter side of every
     * one or the darker of every one: 0 for not a page.
     */
    private fun score(quad: Quad, gx: FloatArray, gy: FloatArray, w: Int, h: Int): Float {
        var light = 0f
        var dark = 0f
        var leastLight = 1f
        var leastDark = 1f
        for (side in 0..3) {
            val a = quad.corners[side]
            val b = quad.corners[(side + 1) % 4]
            val ax = a.x * (w - 1)
            val ay = a.y * (h - 1)
            val dx = b.x * (w - 1) - ax
            val dy = b.y * (h - 1) - ay
            val long = hypot(dx, dy)
            if (long < 16) return 0f
            // Into the page: clockwise, that is to the right of the way along.
            val nx = -dy / long
            val ny = dx / long
            var lighter = 0
            var darker = 0
            for (n in 0 until SAMPLES) {
                val t = (n + 1f) / (SAMPLES + 1)
                // A sheet's edge is never quite straight: the best near by.
                var most = 0f
                for (off in -2..2) {
                    val x = (ax + dx * t + nx * off).roundToInt()
                    val y = (ay + dy * t + ny * off).roundToInt()
                    if (x !in 0 until w || y !in 0 until h) continue
                    val into = gx[y * w + x] * nx + gy[y * w + x] * ny
                    if (abs(into) > abs(most)) most = into
                }
                if (most > 1.5f) lighter++ else if (most < -1.5f) darker++
            }
            leastLight = min(leastLight, lighter / SAMPLES.toFloat())
            leastDark = min(leastDark, darker / SAMPLES.toFloat())
            light += lighter / SAMPLES.toFloat() / 4
            dark += darker / SAMPLES.toFloat() / 4
        }
        return maxOf(
            if (leastLight >= MIN_SIDE) light else 0f,
            if (leastDark >= MIN_SIDE) dark else 0f,
        )
    }

    /**
     * [quad] with each side fitted to the edge it lies on: lines are voted
     * for a degree at a time, which is some pixels off at a page's end.
     */
    private fun fitted(quad: Quad, gx: FloatArray, gy: FloatArray, w: Int, h: Int): Quad {
        val sides = List(4) { side ->
            val a = quad.corners[side]
            val b = quad.corners[(side + 1) % 4]
            val ax = a.x * (w - 1)
            val ay = a.y * (h - 1)
            val dx = b.x * (w - 1) - ax
            val dy = b.y * (h - 1) - ay
            val long = hypot(dx, dy)
            val nx = -dy / long
            val ny = dx / long
            // Where along the side, how far off it the edge is.
            var points = (1..FITS).mapNotNull { n ->
                val t = n / (FITS + 1f)
                var most = 1.5f
                var where: Float? = null
                for (off in -REACH..REACH) {
                    val x = (ax + dx * t + nx * off).roundToInt()
                    val y = (ay + dy * t + ny * off).roundToInt()
                    if (x !in 0 until w || y !in 0 until h) continue
                    val into = abs(gx[y * w + x] * nx + gy[y * w + x] * ny)
                    if (into > most) {
                        most = into
                        where = (x - ax) * nx + (y - ay) * ny
                    }
                }
                where?.let { t * long to it }
            }
            var lean = 0f
            var from = 0f
            // Again without what lies far off the first line.
            repeat(3) {
                if (points.size < FITS / 3) return quad
                val mt = points.map { it.first }.average().toFloat()
                val mo = points.map { it.second }.average().toFloat()
                val spread = points.sumOf { ((it.first - mt) * (it.first - mt)).toDouble() }.toFloat()
                lean = points.sumOf { ((it.first - mt) * (it.second - mo)).toDouble() }.toFloat() / spread
                from = mo - lean * mt
                val off = points.map { abs(it.second - from - lean * it.first) }
                val usual = off.sorted()[off.size / 2]
                points = points.filterIndexed { i, _ -> off[i] <= 2 * usual + 0.5f }
            }
            // The side's two ends, moved onto the edge.
            Pair(ax + nx * from, ay + ny * from) to
                Pair(ax + dx + nx * (from + lean * long), ay + dy + ny * (from + lean * long))
        }
        val corners = List(4) { i ->
            val (p, q) = sides[(i + 3) % 4]
            val (u, v) = sides[i]
            val det = (q.first - p.first) * (v.second - u.second) - (q.second - p.second) * (v.first - u.first)
            if (abs(det) < 1f) return quad
            val t = ((u.first - p.first) * (v.second - u.second) - (u.second - p.second) * (v.first - u.first)) / det
            Spot(
                ((p.first + (q.first - p.first) * t) / (w - 1)).coerceIn(0f, 1f),
                ((p.second + (q.second - p.second) * t) / (h - 1)).coerceIn(0f, 1f),
            )
        }
        return Quad(corners).takeIf { it.convex() } ?: quad
    }

    private const val FITS = 60

    /** How far off its line a side's edge is looked for, in pixels. */
    private const val REACH = 5
}
