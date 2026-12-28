package dev.pocketdesk.android.scan

import android.content.Context
import android.net.Uri
import dev.pocketdesk.android.ui.ClipboardImages
import java.io.File

/**
 * The scans' folder: photos while pages are made of them, and each PDF, with
 * a note of its pages, until it has reached the computer. A scan that did not
 * is so there to be sent again, however long it takes. Among the app's own
 * files, not its cache, which Android empties when the phone runs full.
 */
object ScanFiles {
    private const val FOLDER = "scans"
    private const val PDF = ".pdf"
    private const val NOTE = ".pages"
    private const val HOUR = 60 * 60_000L

    fun folder(context: Context) = File(context.filesDir, FOLDER).apply { mkdirs() }

    /**
     * A new, empty PDF in [folder] called [name], or "name (2)" and on: no
     * two scans ever share one, not even two of the same second, of which
     * the one given up would delete the other's.
     */
    fun fresh(folder: File, name: String): File =
        generateSequence(1) { it + 1 }
            .map { File(folder, if (it == 1) "$name$PDF" else "$name ($it)$PDF") }
            .first { !note(it).exists() && it.createNewFile() }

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

    /** A scan that never arrived: its [pages], and the [note] that keeps them. */
    class Unsent(val note: File, val pages: List<ScanPage>)

    /**
     * The newest scan in [folder] that never arrived, if any; its PDF goes,
     * for another is made of its pages. Its note stays until that one is sent
     * or the scan is given up. Only while nothing is being sent.
     */
    fun takeBack(folder: File): Unsent? {
        val notes = folder.listFiles { file -> file.name.endsWith(NOTE) }.orEmpty().sortedByDescending { it.lastModified() }
        for (note in notes) {
            val pages = pagesOf(note)
            pdf(note).delete()
            if (whole(pages)) return Unsent(note, pages)
            note.delete()
        }
        return null
    }

    /** The scan [note] keeps has these [pages] now; without any it is given up. */
    fun keep(note: File, pages: List<ScanPage>) {
        if (pages.isEmpty()) {
            note.delete()
            return
        }
        // Whole or not at all: a note cut short would lose the scan.
        val next = File(note.path + ".new")
        next.writeText(ScanPage.write(pages))
        next.renameTo(note)
    }

    /** Delete what was left in [folder], but not [mine] nor anything of a scan still to be sent. */
    fun sweep(folder: File, mine: Set<File> = emptySet(), nowMs: Long = System.currentTimeMillis()) {
        val files = folder.listFiles().orEmpty().map { it.name to it.lastModified() }
        val old = stale(files, nowMs).toSet()
        val waiting = files.map { File(folder, it.first) }.filter { it.name.endsWith(NOTE) }
            .map { it to pagesOf(it) }.filter { (_, pages) -> whole(pages) }
            .flatMap { (note, pages) -> pages.map { it.photo } + note + pdf(note) }
        val kept = (mine + waiting).map { it.name }.toSet()
        (old - kept).forEach { File(folder, it).delete() }
    }

    /** Of [files], by name and time, those too old to be in use: photos after some hours, PDFs and notes after two days. */
    internal fun stale(files: List<Pair<String, Long>>, nowMs: Long): List<String> =
        files.filter { (name, at) -> nowMs - at > if (name.endsWith(PDF) || name.endsWith(NOTE)) 48 * HOUR else 6 * HOUR }
            .map { it.first }

    private fun note(pdf: File) = File(pdf.path.removeSuffix(PDF) + NOTE)

    private fun pdf(note: File) = File(note.path.removeSuffix(NOTE) + PDF)

    /** Whether a scan of [pages] can still be made. */
    private fun whole(pages: List<ScanPage>) = pages.isNotEmpty() && pages.all { it.photo.isFile }

    private fun pagesOf(note: File) = runCatching { ScanPage.read(note.readText()) }.getOrDefault(emptyList())
}
