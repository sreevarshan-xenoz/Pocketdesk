package dev.pocketdesk.android.scan

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import androidx.exifinterface.media.ExifInterface
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException

/** The Android half: photos read, pages straightened and written. Slow, so never on the main thread. */
object ScanRender {
    /** A page's long side, at most: some 220 dots an inch on A4. */
    const val PAGE = 2600

    /** Photos of more pixels are read at a half or a quarter. */
    private const val MOST_PIXELS = 17_000_000L
    private const val QUALITY = 82

    /** [photo] upright, no side over [side] pixels. */
    fun preview(photo: File, side: Int): Bitmap = upright(photo).let { turned(read(photo, side), it.degrees, it.mirrored) }

    /** Where the page is in [picture], or null when none stands out. */
    fun find(picture: Bitmap): Quad? {
        val small = scaled(picture, PageFinder.LOOK)
        val pixels = IntArray(small.width * small.height)
        small.getPixels(pixels, 0, small.width, 0, 0, small.width, small.height)
        for (i in pixels.indices) {
            val p = pixels[i]
            pixels[i] = (299 * Color.red(p) + 587 * Color.green(p) + 114 * Color.blue(p)) / 1000
        }
        return PageFinder.find(pixels, small.width, small.height)?.trimmed()
    }

    /** [page] straightened, its long side [cap] at most. */
    fun render(page: ScanPage, cap: Int = PAGE): Bitmap {
        val photo = read(page.photo, if (cap >= PAGE) Int.MAX_VALUE else cap * 2)
        // The page is where it is in the upright photo; the pixels are as the camera wrote them.
        val (degrees, mirrored) = upright(page.photo)
        val across = if (degrees % 180 == 0) photo.width else photo.height
        val down = if (degrees % 180 == 0) photo.height else photo.width
        val (width, height) = page.quad.pageSize(across, down, cap, focal(page.photo))
        val from = page.quad.corners.map { asWritten(it, degrees, mirrored) }
            .flatMap { listOf(it.x * photo.width, it.y * photo.height) }.toFloatArray()
        val to = floatArrayOf(0f, 0f, width.toFloat(), 0f, width.toFloat(), height.toFloat(), 0f, height.toFloat())
        val matrix = Matrix()
        if (!matrix.setPolyToPoly(from, 0, to, 0, 4)) throw IOException("no page in these corners")
        val out = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        Canvas(out).apply {
            drawColor(Color.WHITE)
            drawBitmap(photo, matrix, Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG))
        }
        photo.recycle()
        if (page.clean) {
            val pixels = IntArray(width * height)
            out.getPixels(pixels, 0, width, 0, 0, width, height)
            PageClean.clean(pixels, width, height)
            out.setPixels(pixels, 0, width, 0, 0, width, height)
        }
        return turned(out, page.turns * 90)
    }

    /** All [pages] as one PDF in [to], saying after each how many are done. */
    fun pdf(pages: List<ScanPage>, to: File, done: (Int) -> Unit = {}) {
        PdfPages(to.outputStream()).use { pdf ->
            pages.forEachIndexed { i, page ->
                val picture = render(page)
                val jpeg = ByteArrayOutputStream()
                picture.compress(Bitmap.CompressFormat.JPEG, QUALITY, jpeg)
                pdf.page(jpeg.toByteArray(), picture.width, picture.height)
                picture.recycle()
                done(i + 1)
            }
        }
    }

    /** A place in the upright photo, in the photo as written, which is shown [mirrored] and then turned by [degrees]. */
    internal fun asWritten(spot: Spot, degrees: Int, mirrored: Boolean = false): Spot {
        val turned = when (degrees) {
            90 -> Spot(spot.y, 1f - spot.x)
            180 -> Spot(1f - spot.x, 1f - spot.y)
            270 -> Spot(1f - spot.y, spot.x)
            else -> spot
        }
        return if (mirrored) Spot(1f - turned.x, turned.y) else turned
    }

    /** How a photo as written is to be shown: [mirrored] first, as some front cameras write it, then turned. */
    private data class Upright(val degrees: Int, val mirrored: Boolean)

    private fun upright(photo: File): Upright =
        runCatching { ExifInterface(photo).let { Upright(it.rotationDegrees, it.isFlipped) } }.getOrDefault(Upright(0, false))

    /** The lens's focal length by the photo's long side, as the camera wrote it. */
    private fun focal(photo: File): Float {
        val film = runCatching {
            ExifInterface(photo).getAttributeInt(ExifInterface.TAG_FOCAL_LENGTH_IN_35MM_FILM, 0)
        }.getOrDefault(0)
        return if (film in 10..300) film / 36f else Quad.PHONE_FOCAL
    }

    private fun read(photo: File, side: Int): Bitmap {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(photo.path, size)
        var step = 1
        // Read a little larger than asked, then made that small smoothly.
        while (maxOf(size.outWidth, size.outHeight) / (step * 2) >= side ||
            size.outWidth.toLong() * size.outHeight / (step.toLong() * step) > MOST_PIXELS
        ) {
            step *= 2
        }
        val read = BitmapFactory.decodeFile(photo.path, BitmapFactory.Options().apply { inSampleSize = step })
            ?: throw IOException("not a photo")
        return scaled(read, side)
    }

    private fun scaled(picture: Bitmap, side: Int): Bitmap {
        val long = maxOf(picture.width, picture.height)
        if (long <= side) return picture
        return Bitmap.createScaledBitmap(
            picture,
            (picture.width.toLong() * side / long).toInt().coerceAtLeast(1),
            (picture.height.toLong() * side / long).toInt().coerceAtLeast(1),
            true,
        )
    }

    private fun turned(picture: Bitmap, degrees: Int, mirrored: Boolean = false): Bitmap {
        if (degrees % 360 == 0 && !mirrored) return picture
        val turn = Matrix().apply {
            if (mirrored) postScale(-1f, 1f)
            postRotate(degrees.toFloat())
        }
        return Bitmap.createBitmap(picture, 0, 0, picture.width, picture.height, turn, true)
    }
}
