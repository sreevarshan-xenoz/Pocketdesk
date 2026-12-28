package dev.pocketdesk.android.scan

import java.io.Closeable
import java.io.OutputStream
import java.util.Locale

/**
 * A PDF of pictures, one a page, written as they come: each JPEG goes in as
 * it is. A page is A4 long, its other side as the picture's.
 */
class PdfPages(out: OutputStream) : Closeable {
    private val out = out.buffered()
    private var at = 0L

    /** Where each object begins; the first two are written last. */
    private val offsets = mutableListOf(0L, 0L)
    private val pages = mutableListOf<Int>()

    init {
        write("%PDF-1.4\n%\u00e2\u00e3\u00cf\u00d3\n")
    }

    /** Add a page of the colour picture [jpeg], [width] by [height] pixels. */
    fun page(jpeg: ByteArray, width: Int, height: Int) {
        require(width > 0 && height > 0)
        val scale = LONG_SIDE / maxOf(width, height)
        val across = points(width * scale)
        val down = points(height * scale)
        val picture = begin()
        write(
            "<< /Type /XObject /Subtype /Image /Width $width /Height $height /ColorSpace /DeviceRGB " +
                "/BitsPerComponent 8 /Filter /DCTDecode /Length ${jpeg.size} >>\nstream\n",
        )
        out.write(jpeg)
        at += jpeg.size
        write("\nendstream\nendobj\n")
        val drawing = "q $across 0 0 $down 0 0 cm /P Do Q"
        val content = begin()
        write("<< /Length ${drawing.length} >>\nstream\n$drawing\nendstream\nendobj\n")
        pages += begin()
        write(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 $across $down] /Contents $content 0 R " +
                "/Resources << /XObject << /P $picture 0 R >> >> >>\nendobj\n",
        )
    }

    /** The end, without which it is no PDF. */
    override fun close() {
        out.use {
            offsets[0] = at
            write("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n")
            offsets[1] = at
            write("2 0 obj\n<< /Type /Pages /Count ${pages.size} /Kids [${pages.joinToString(" ") { "$it 0 R" }}] >>\nendobj\n")
            val table = at
            write("xref\n0 ${offsets.size + 1}\n0000000000 65535 f \n")
            for (offset in offsets) write(String.format(Locale.ROOT, "%010d 00000 n \n", offset))
            write("trailer\n<< /Size ${offsets.size + 1} /Root 1 0 R >>\nstartxref\n$table\n%%EOF\n")
        }
    }

    private fun begin(): Int {
        offsets += at
        write("${offsets.size} 0 obj\n")
        return offsets.size
    }

    private fun write(text: String) {
        val bytes = text.toByteArray(Charsets.ISO_8859_1)
        out.write(bytes)
        at += bytes.size
    }

    private fun points(size: Double) = String.format(Locale.ROOT, "%.2f", size)

    private companion object {
        /** A4's long side, in points. */
        const val LONG_SIDE = 841.89
    }
}
