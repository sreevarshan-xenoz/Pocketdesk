package dev.pocketdesk.android.scan

import android.content.Context
import android.net.Uri
import dev.pocketdesk.android.ui.ClipboardImages
import java.io.File

/**
 * The scans' folder in the app's cache: photos while pages are made of them,
 * and each PDF, with a note of its pages, until it has reached the computer.
 * A scan that did not is so there to be sent again.
 */
object ScanFiles {
    private const val FOLDER = "scans"
    private const val PDF = ".pdf"
    private const val NOTE = ".pages"
    private const val HOUR = 60 * 60_000L

    fun folder(context: Context) = File(context.cacheDir, FOLDER).apply { mkdirs() }

    /** [pdf] of [pages] is about to be sent. */
    fun handOver(pdf: File, pages: List<ScanPage>) = note(pdf).writeText(ScanPage.write(pages))

    /** The PDF was not handed over after all; its photos stay. */
    fun drop(pdf: File) {
        pdf.delete()
        note(pdf).delete()
    }

    /** The transfer service sent [uri]: if it is a scan, nothing of it stays on the phone. */
    fun arrived(context: Context, uri: Uri) {
        if (uri.authority != ClipboardImages.authority(context) || uri.pathSegments.firstOrNull() != FOLDER) return
        arrived(File(folder(context), uri.lastPathSegment ?: return))
    }

    internal fun arrived(pdf: File) {
        pagesOf(note(pdf)).forEach { it.photo.delete() }
        drop(pdf)
    }

    /**
     * The pages of the newest scan in [folder] that never arrived, or none;
     * its PDF goes, for another is made of them. Only while nothing is being
     * sent.
     */
    fun takeBack(folder: File): List<ScanPage> {
        val notes = folder.listFiles { file -> file.name.endsWith(NOTE) }.orEmpty().sortedByDescending { it.lastModified() }
        for (note in notes) {
            val pages = pagesOf(note)
            drop(File(folder, note.name.removeSuffix(NOTE) + PDF))
            if (pages.isNotEmpty() && pages.all { it.photo.isFile }) return pages
        }
        return emptyList()
    }

    /** Delete what was left in [folder], but not [mine] nor the photos of a scan still to be sent. */
    fun sweep(folder: File, mine: Set<File> = emptySet(), nowMs: Long = System.currentTimeMillis()) {
        val files = folder.listFiles().orEmpty().map { it.name to it.lastModified() }
        val old = stale(files, nowMs).toSet()
        val waiting = files.map { it.first }.filter { it.endsWith(NOTE) && it !in old }
            .flatMap { pagesOf(File(folder, it)) }.map { it.photo }
        val kept = (mine + waiting).map { it.name }.toSet()
        (old - kept).forEach { File(folder, it).delete() }
    }

    /** Of [files], by name and time, those too old: photos after some hours, scans that never arrived after two days. */
    internal fun stale(files: List<Pair<String, Long>>, nowMs: Long): List<String> =
        files.filter { (name, at) -> nowMs - at > if (name.endsWith(PDF) || name.endsWith(NOTE)) 48 * HOUR else 6 * HOUR }
            .map { it.first }

    private fun note(pdf: File) = File(pdf.path.removeSuffix(PDF) + NOTE)

    private fun pagesOf(note: File) = runCatching { ScanPage.read(note.readText()) }.getOrDefault(emptyList())
}
