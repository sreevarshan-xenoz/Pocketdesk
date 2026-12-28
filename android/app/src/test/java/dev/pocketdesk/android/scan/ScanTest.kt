package dev.pocketdesk.android.scan

import java.io.ByteArrayOutputStream
import java.io.File
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ScanTest {
    @Test
    fun aCornerStaysInThePhotoAndNeverFoldsThePage() {
        val whole = Quad.WHOLE
        assertEquals(Spot(0f, 1f), whole.moved(3, Spot(-2f, 9f)).corners[3])
        assertEquals("over the far corner", whole, whole.moved(0, Spot(0.99f, 0.99f)))
        assertTrue(whole.convex())
    }

    @Test
    fun pagesComeBackAfterTheCameraAppWasInFront() {
        val pages = listOf(
            ScanPage(File("/cache/scans/photo-1.jpg"), Quad.WHOLE, turns = 3, clean = false),
            ScanPage(File("/cache/scans/a photo|2.jpg"), Quad.WHOLE.moved(0, Spot(0.2f, 0.123f))),
        )
        assertEquals(pages, ScanPage.read(ScanPage.write(pages)))
        assertEquals(emptyList<ScanPage>(), ScanPage.read(ScanPage.write(emptyList())))
        assertEquals("one that is no page", listOf(pages[0]), ScanPage.read(ScanPage.write(pages.take(1)) + "\nnonsense"))
    }

    @Test
    fun whatIsOldGoes() {
        val hour = 3_600_000L
        val files = listOf("photo-1.jpg" to 0L, "photo-2.jpg" to 9 * hour, "Scan 1.pdf" to 0L)
        assertEquals(listOf("photo-1.jpg"), ScanFiles.stale(files, 10 * hour))
        assertEquals(listOf("photo-1.jpg", "photo-2.jpg", "Scan 1.pdf"), ScanFiles.stale(files, 72 * hour))
    }

    @Test
    fun aScanThatNeverArrivedComesBackAndOneThatDidLeavesNothing() {
        val dir = java.nio.file.Files.createTempDirectory("scans").toFile()
        try {
            val now = 1_000_000_000_000L
            val hour = 3_600_000L
            fun file(name: String, hoursAgo: Long) = File(dir, name).apply {
                writeText("x")
                setLastModified(now - hoursAgo * hour)
            }
            val page = ScanPage(file("photo-1.jpg", 20), Quad.WHOLE, turns = 1)
            file("photo-2.jpg", 20)
            val mine = file("photo-3.jpg", 20)
            val pdf = file("Scan 1.pdf", 20)
            ScanFiles.handOver(pdf, listOf(page))
            File(dir, "Scan 1.pages").setLastModified(now - 20 * hour)

            ScanFiles.sweep(dir, setOf(mine), now)
            assertEquals(setOf("photo-1.jpg", "photo-3.jpg", "Scan 1.pages", "Scan 1.pdf"), dir.list()!!.toSet())

            // Still there after a weekend away, and after months.
            ScanFiles.sweep(dir, setOf(mine), now + 2_000 * hour)
            assertEquals(setOf("photo-1.jpg", "photo-3.jpg", "Scan 1.pages", "Scan 1.pdf"), dir.list()!!.toSet())

            val back = ScanFiles.takeBack(dir)!!
            assertEquals(listOf(page), back.pages)
            assertEquals("made again when sent", setOf("photo-1.jpg", "photo-3.jpg", "Scan 1.pages"), dir.list()!!.toSet())
            // Closed without a word, whatever was changed: back again.
            val turned = page.copy(turns = 1)
            ScanFiles.keep(back.note, listOf(turned))
            assertEquals(listOf(turned), ScanFiles.takeBack(dir)!!.pages)
            ScanFiles.keep(back.note, emptyList())
            assertNull("given up", ScanFiles.takeBack(dir))

            ScanFiles.handOver(pdf, listOf(page))
            ScanFiles.arrived(pdf)
            assertEquals(setOf("photo-3.jpg"), dir.list()!!.toSet())

            ScanFiles.handOver(pdf, listOf(page))
            assertNull("its photo is gone", ScanFiles.takeBack(dir))
            ScanFiles.handOver(pdf, listOf(page))
            File(dir, "Scan 1.pages").setLastModified(now)
            ScanFiles.sweep(dir, nowMs = now + 72 * hour)
            assertEquals(emptySet<String>(), dir.list()!!.toSet())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun twoScansOfOneSecondAreTwoFiles() {
        val dir = java.nio.file.Files.createTempDirectory("scans").toFile()
        try {
            val first = ScanFiles.fresh(dir, "Scan 1")
            val second = ScanFiles.fresh(dir, "Scan 1")
            assertEquals(listOf("Scan 1.pdf", "Scan 1 (2).pdf"), listOf(first.name, second.name))
            ScanFiles.drop(first)
            assertTrue(second.isFile)
            // One whose PDF is to be made again keeps its name for itself.
            ScanFiles.handOver(first, emptyList())
            assertEquals("Scan 1 (3).pdf", ScanFiles.fresh(dir, "Scan 1").name)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun aPlaceIsFoundInAPhotoWrittenOnItsSide() {
        // The top left as seen is the bottom left of a photo to be turned right.
        assertEquals(Spot(0f, 1f), ScanRender.asWritten(Spot(0f, 0f), 90))
        assertEquals(Spot(1f, 1f), ScanRender.asWritten(Spot(0f, 0f), 180))
        assertEquals(Spot(1f, 0f), ScanRender.asWritten(Spot(0f, 0f), 270))
        assertEquals(Spot(0.2f, 0.3f), ScanRender.asWritten(Spot(0.2f, 0.3f), 0))
        // Mirrored too: the top left as seen is the top right, or is where it was.
        assertEquals(Spot(1f, 0f), ScanRender.asWritten(Spot(0f, 0f), 0, mirrored = true))
        assertEquals(Spot(0f, 0f), ScanRender.asWritten(Spot(0f, 0f), 270, mirrored = true))
    }

    @Test
    fun aPageNearlyASheetIsOne() {
        fun page(across: Float, down: Float) =
            Quad(listOf(Spot(0f, 0f), Spot(across, 0f), Spot(across, down), Spot(0f, down)))
        assertEquals(1838 to 2600, page(0.70f, 1f).pageSize(4000, 4000, 2600))
        assertEquals("on its side", 2600 to 1838, page(1f, 0.70f).pageSize(4000, 4000, 2600))
        assertEquals("a receipt keeps its own", 300 to 1000, page(0.3f, 1f).pageSize(1000, 1000, 2600))
    }

    @Test
    fun aSheetSeenFromAnAngleHasItsOwnShape() {
        val turn = 0.4
        val tilt = 40 * Math.PI / 180
        val seen = listOf(-105.0 to -148.5, 105.0 to -148.5, 105.0 to 148.5, -105.0 to 148.5).map { (x, y) ->
            val across = x * Math.cos(turn) - y * Math.sin(turn)
            val down = x * Math.sin(turn) + y * Math.cos(turn)
            val away = 520 - down * Math.sin(tilt)
            Spot(
                (0.5 + across / away * Quad.PHONE_FOCAL * 4000 / 3000).toFloat(),
                (0.5 + down * Math.cos(tilt) / away * Quad.PHONE_FOCAL).toFloat(),
            )
        }
        assertEquals(1838 to 2600, Quad(seen).pageSize(6000, 8000, 2600))
    }

    @Test
    fun paperBecomesWhiteAndInkStaysDark() {
        val w = 240
        val h = 320
        // Yellow light falling off to the right, ink a fifth as bright, a red stamp.
        fun light(x: Int) = 1f - 0.6f * x / w
        fun rgb(r: Float, g: Float, b: Float) =
            0xFF shl 24 or (r.toInt() shl 16) or (g.toInt() shl 8) or b.toInt()
        val pixels = IntArray(w * h) { i ->
            val x = i % w
            val y = i / w
            val l = light(x)
            when {
                y % 16 in 4..6 && x % 11 < 6 -> rgb(40 * l, 38 * l, 30 * l)
                x in 100..130 && y in 200..230 -> rgb(220 * l, 40 * l, 40 * l)
                else -> rgb(240 * l, 230 * l, 180 * l)
            }
        }
        PageClean.clean(pixels, w, h)
        fun at(x: Int, y: Int) = List(3) { pixels[y * w + x] shr (16 - 8 * it) and 0xFF }
        for (x in listOf(8, 120, 232)) {
            assertTrue("paper at $x: ${at(x, 96)}", at(x, 96).all { it > 245 })
            assertTrue("ink at $x: ${at(x / 11 * 11 + 2, 101)}", at(x / 11 * 11 + 2, 101).all { it < 40 })
        }
        val (r, g, b) = at(115, 215)
        assertTrue("the stamp: $r $g $b", r > 200 && g < 60 && b < 80)
        assertTrue(pixels.all { it ushr 24 == 0xFF })
    }

    /** Blocks of colour far wider than the squares the paper is measured in, on paper lit from one side. */
    @Test
    fun aWideBlockOfColourKeepsIt() {
        val w = 480
        val h = 640
        fun page(paint: (Int, Int) -> Triple<Int, Int, Int>): (Int, Int) -> List<Int> {
            val pixels = IntArray(w * h) { i ->
                val light = 1f - 0.5f * (i % w) / w
                val (r, g, b) = paint(i % w, i / w)
                fun lit(v: Int) = (v * light).toInt()
                0xFF shl 24 or (lit(r) shl 16) or (lit(g) shl 8) or lit(b)
            }
            PageClean.clean(pixels, w, h)
            return { x, y -> List(3) { pixels[y * w + x] shr (16 - 8 * it) and 0xFF } }
        }
        val white = Triple(240, 230, 200)
        val at = page { x, y ->
            when {
                x in 40..220 && y in 40..300 -> Triple(220, 40, 40)
                x in 260..440 && y in 40..300 -> Triple(30, 60, 160)
                x in 40..220 && y in 340..600 -> Triple(25, 25, 22)
                x in 260..440 && y in 340..600 -> Triple(240, 215, 90)
                else -> white
            }
        }
        for ((x, y) in listOf(60 to 60, 130 to 170, 200 to 280)) {
            val (r, g, b) = at(x, y)
            assertTrue("red at $x,$y: $r $g $b", r > 190 && g < 60 && b < 80)
            val blue = at(x + 220, y)
            assertTrue("blue at $x,$y: $blue", blue[0] < 40 && blue[1] < 80 && blue[2] > 170)
            assertTrue("black at $x,$y: ${at(x, y + 300)}", at(x, y + 300).all { it < 40 })
            val yellow = at(x + 220, y + 300)
            assertTrue("yellow at $x,$y: $yellow", yellow[0] > 230 && yellow[2] < 130)
        }
        for ((x, y) in listOf(20 to 20, 240 to 320, 460 to 620)) {
            assertTrue("paper at $x,$y: ${at(x, y)}", at(x, y).all { it > 245 })
        }
        val red = page { _, _ -> Triple(220, 40, 40) }(240, 320)
        assertTrue("a red page: $red", red[0] > 200 && red[1] < 130)
    }

    /** A hand's shadow with a hard edge, half as light as the paper, is no part of the page. */
    @Test
    fun aHardShadowGoes() {
        val w = 480
        val h = 640
        val pixels = IntArray(w * h) { i ->
            val v = if (i % w > 200 && i / w > 250) 120 else 235
            0xFF shl 24 or (v shl 16) or ((v * 0.97f).toInt() shl 8) or (v * 0.9f).toInt()
        }
        PageClean.clean(pixels, w, h)
        for ((x, y) in listOf(100 to 100, 340 to 450, 460 to 620)) {
            val at = List(3) { pixels[y * w + x] shr (16 - 8 * it) and 0xFF }
            assertTrue("paper at $x,$y: $at", at.all { it > 245 })
        }
    }

    @Test
    fun aPdfSaysWhereEachOfItsPartsIs() {
        val out = ByteArrayOutputStream()
        val pictures = listOf(byteArrayOf(1, 2, 3), ByteArray(2000) { it.toByte() })
        PdfPages(out).use { pdf ->
            pdf.page(pictures[0], 1838, 2600)
            pdf.page(pictures[1], 2600, 1300)
        }
        val bytes = out.toByteArray()
        val text = String(bytes, Charsets.ISO_8859_1)
        assertTrue(text.startsWith("%PDF-1.4\n") && text.endsWith("%%EOF\n"))
        assertTrue("/MediaBox [0 0 595.15 841.89]" in text)
        assertTrue("/MediaBox [0 0 841.89 420.95]" in text)
        assertTrue("/Count 2 /Kids [5 0 R 8 0 R]" in text)
        val table = text.substringAfterLast("startxref\n").substringBefore("\n").toInt()
        assertTrue(text.startsWith("xref\n0 9\n", table))
        val offsets = text.substring(table).lines().drop(3).take(8).map { it.take(10).toInt() }
        offsets.forEachIndexed { i, offset -> assertTrue("object ${i + 1}", text.startsWith("${i + 1} 0 obj\n", offset)) }
        val begins = text.indexOf("stream\n", offsets[5]) + 7
        assertArrayEquals(pictures[1], bytes.copyOfRange(begins, begins + 2000))
    }
}
