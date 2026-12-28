package dev.pocketdesk.android.scan

import kotlin.math.min

/**
 * A photographed page as a scanner would show it: white paper, no shadow of
 * a hand or lamp, dark ink. Each colour is measured against the paper
 * around it, so a colour print keeps its colours.
 */
object PageClean {
    /** The squares the paper's own colour is measured in, along the short side. */
    private const val SQUARES = 24

    /** Darker than this part of the paper is ink's full black; lighter than the other, paper. */
    private const val BLACK = 0.18f
    private const val WHITE = 0.90f

    /** Clean [pixels] (0xAARRGGBB, row by row, [w] by [h]) in place. */
    fun clean(pixels: IntArray, w: Int, h: Int) {
        require(pixels.size == w * h)
        if (w < 2 || h < 2) return
        val square = (min(w, h) / SQUARES).coerceAtLeast(4)
        val across = (w + square - 1) / square
        val down = (h + square - 1) / square
        val paper = Array(3) { FloatArray(across * down) }
        val counts = IntArray(256)
        for (channel in 0..2) {
            val shift = 16 - 8 * channel
            for (sy in 0 until down) for (sx in 0 until across) {
                counts.fill(0)
                var seen = 0
                for (y in sy * square until min((sy + 1) * square, h) step 2) {
                    for (x in sx * square until min((sx + 1) * square, w) step 2) {
                        counts[pixels[y * w + x] shr shift and 0xFF]++
                        seen++
                    }
                }
                // The light end of the square, but not its one lightest speck.
                var left = seen / 8
                var level = 255
                while (level > 0) {
                    left -= counts[level]
                    if (left < 0) break
                    level--
                }
                paper[channel][sy * across + sx] = level.toFloat()
            }
        }
        // A square full of ink or colour has no paper to measure: what lies
        // around it then, however wide it is.
        filled(paper, across, down)
        for (channel in paper) {
            repeat(2) { lifted(channel, across, down) }
            repeat(2) { smoothed(channel, across, down) }
        }
        val toLevel = IntArray(LEVELS + 1) { i ->
            val t = ((i / LEVELS.toFloat() - BLACK) / (WHITE - BLACK)).coerceIn(0f, 1f)
            (t * 255 + 0.5f).toInt()
        }
        for (y in 0 until h) {
            val fy = ((y + 0.5f) / square - 0.5f).coerceIn(0f, down - 1f)
            val y0 = fy.toInt()
            val y1 = min(y0 + 1, down - 1)
            val ty = fy - y0
            for (x in 0 until w) {
                val fx = ((x + 0.5f) / square - 0.5f).coerceIn(0f, across - 1f)
                val x0 = fx.toInt()
                val x1 = min(x0 + 1, across - 1)
                val tx = fx - x0
                val was = pixels[y * w + x]
                var out = 0xFF
                for (channel in 0..2) {
                    val p = paper[channel]
                    val top = p[y0 * across + x0] * (1 - tx) + p[y0 * across + x1] * tx
                    val low = p[y1 * across + x0] * (1 - tx) + p[y1 * across + x1] * tx
                    val white = (top * (1 - ty) + low * ty).coerceAtLeast(16f)
                    val now = was shr (16 - 8 * channel) and 0xFF
                    out = out shl 8 or toLevel[min((now / white * LEVELS).toInt(), LEVELS)]
                }
                pixels[y * w + x] = out
            }
        }
    }

    private const val LEVELS = 1024

    /** Paper in the shade keeps this much of the light, and nearly its tint. */
    private const val SHADE = 0.45f
    private const val TINT = 1.15f

    /** From one square to the next, the light falls off no faster than this. */
    private const val FALL = 0.8f

    /**
     * Give each square of [paper] that shows none (a picture, a block of
     * colour) the colour of the paper around it. Paper is what looks like the
     * lightest part of the page or like that in the shade, and what goes on
     * from there little by little.
     */
    private fun filled(paper: Array<FloatArray>, w: Int, h: Int) {
        val n = w * h
        // White is light in every colour, which no strong colour is.
        val lightest = (0 until n).sortedBy { i -> paper.minOf { it[i] } }[(n - 1) * 19 / 20]
        val top = paper.maxOf { it[lightest] }
        // A page that is one strong colour is not white paper in odd light.
        val white = FloatArray(3) { paper[it][lightest].coerceAtLeast(top * 0.4f).coerceAtLeast(1f) }
        fun like(i: Int, of: (Int) -> Float, least: Float): Boolean {
            val parts = FloatArray(3) { paper[it][i] / of(it).coerceAtLeast(1f) }
            return parts.min() >= least && parts.max() <= parts.min() * TINT
        }
        val known = BooleanArray(n) { i -> like(i, { white[it] }, SHADE) }
        fun around(i: Int) = sequence {
            if (i % w > 0) yield(i - 1)
            if (i % w < w - 1) yield(i + 1)
            if (i >= w) yield(i - w)
            if (i < n - w) yield(i + w)
        }
        val open = ArrayDeque((0 until n).filter { known[it] })
        while (open.isNotEmpty()) {
            val from = open.removeFirst()
            for (i in around(from)) {
                if (!known[i] && like(i, { paper[it][from] }, FALL)) {
                    known[i] = true
                    open += i
                }
            }
        }
        if (known.none { it }) {
            for (c in 0..2) paper[c].fill(white[c])
            return
        }
        // Inwards from its edge, a ring at a time.
        var ring = (0 until n).filter { !known[it] }
        while (ring.isNotEmpty()) {
            val next = ring.filter { i -> around(i).any { known[it] } }
            val colours = next.map { i ->
                val by = around(i).filter { known[it] }.toList()
                FloatArray(3) { c -> by.map { paper[c][it] }.average().toFloat() }
            }
            next.forEachIndexed { k, i ->
                for (c in 0..2) paper[c][i] = colours[k][c]
                known[i] = true
            }
            ring = ring.filter { !known[it] }
        }
    }

    /** Each much darker than what is around it, as that. */
    private fun lifted(p: FloatArray, w: Int, h: Int) = overNeighbours(p, w, h) { own, around ->
        around.sort()
        val usual = around[around.size * 3 / 4]
        if (own < usual * 0.8f) usual else own
    }

    private fun smoothed(p: FloatArray, w: Int, h: Int) = overNeighbours(p, w, h) { _, around -> around.average().toFloat() }

    private fun overNeighbours(p: FloatArray, w: Int, h: Int, next: (Float, FloatArray) -> Float) {
        val was = p.copyOf()
        for (y in 0 until h) for (x in 0 until w) {
            val around = ArrayList<Float>(9)
            for (dy in -1..1) for (dx in -1..1) {
                val nx = x + dx
                val ny = y + dy
                if (nx in 0 until w && ny in 0 until h) around += was[ny * w + nx]
            }
            p[y * w + x] = next(was[y * w + x], around.toFloatArray())
        }
    }
}
