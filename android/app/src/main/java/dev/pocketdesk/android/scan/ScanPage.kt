package dev.pocketdesk.android.scan

import java.io.File

/** A page to be: its photo, where it is in it, how it is turned, and whether it is cleaned. */
data class ScanPage(val photo: File, val quad: Quad, val turns: Int = 0, val clean: Boolean = true) {
    companion object {
        private const val HOUR = 60 * 60_000L

        /** [pages] as text, for while the camera app is in front and Android may end this one. */
        fun write(pages: List<ScanPage>): String = pages.joinToString("\n") { page ->
            (listOf(page.turns, if (page.clean) 1 else 0) + page.quad.corners.flatMap { listOf(it.x, it.y) } + page.photo.path)
                .joinToString("|")
        }

        fun read(text: String): List<ScanPage> = text.lines().mapNotNull { line ->
            val parts = line.split('|', limit = 11)
            if (parts.size < 11) return@mapNotNull null
            val at = parts.subList(2, 10).map { it.toFloatOrNull() ?: return@mapNotNull null }
            ScanPage(
                File(parts[10]),
                Quad(at.chunked(2) { (x, y) -> Spot(x, y) }),
                turns = parts[0].toIntOrNull() ?: 0,
                clean = parts[1] == "1",
            )
        }

        /** Of the scans' folder, by name and time, what to delete: photos after some hours, sent scans after two days. */
        fun stale(files: List<Pair<String, Long>>, nowMs: Long): List<String> =
            files.filter { (name, at) -> nowMs - at > if (name.endsWith(".pdf")) 48 * HOUR else 6 * HOUR }.map { it.first }
    }
}
