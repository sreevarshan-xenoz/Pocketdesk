package dev.pocketdesk.android.ui

import java.util.Locale

/** One entry of a folder on the computer (F7b). [path] is the computer's own, used as is. */
data class RemoteEntry(
    val name: String,
    val path: String,
    val isDirectory: Boolean,
    val size: Long,
    val modified: Long,
)

/**
 * A folder on the computer as its browse reply describes it: where it is,
 * the way up (`null` at the home folder), its entries, or why it could not
 * be listed.
 */
data class RemoteFolder(
    val path: String,
    val parent: String?,
    val entries: List<RemoteEntry>,
    val error: String?,
    /** The computer listed only the first entries: the folder is too big for one reply. */
    val truncated: Boolean = false,
    /** With the home folder: the files last worked with on the computer, the newest first. */
    val recent: List<RemoteEntry> = emptyList(),
)

/** What the Files sheet shows, kept apart from Android so it is tested. */
object RemoteFiles {
    /** The name of the folder [entry] is in, or "" for one at the top of [home]. */
    fun folderOf(entry: RemoteEntry, home: String): String {
        val folder = entry.path.dropLast(entry.name.length).trimEnd('/', '\\')
        return if (folder == home.trimEnd('/', '\\')) "" else title(folder)
    }

    /** Where below [home] the folder of [entry] is, as the computer writes it, or "" for one at its top. */
    fun placeOf(entry: RemoteEntry, home: String): String {
        val top = home.trimEnd('/', '\\')
        val folder = entry.path.dropLast(entry.name.length).trimEnd('/', '\\')
        val below = folder.removePrefix(top)
        val inside = folder.startsWith(top) && (below.isEmpty() || below[0] in "/\\")
        return if (inside) below.trimStart('/', '\\') else folder
    }

    /** Folders first, then by name ignoring case. */
    fun sorted(entries: List<RemoteEntry>): List<RemoteEntry> =
        entries.sortedWith(compareBy<RemoteEntry>({ !it.isDirectory }, { it.name.lowercase(Locale.ROOT) }))

    /**
     * Where Up goes when [failedPath] could not be listed at all: back to the
     * last folder that loaded, or that folder's parent when it is the one
     * that failed again. `null` when nothing has loaded.
     */
    fun wayBack(failedPath: String, lastGood: RemoteFolder?): String? = when {
        lastGood == null -> null
        lastGood.path != failedPath -> lastGood.path
        else -> lastGood.parent
    }

    /**
     * Whether "Download this folder" is offered for [folder] (T6b): any
     * folder that loaded, except home itself, which holds too much to mean
     * (the computer refuses it too).
     */
    fun canDownloadWhole(folder: RemoteFolder): Boolean = folder.parent != null && folder.error == null

    /** The folder's own name, whichever separator the computer uses. */
    fun title(path: String): String = path.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\')

    /** `2_100_000` -> "2.0 MB". */
    fun humanSize(bytes: Long): String {
        if (bytes < 1024) return "$bytes B"
        val units = listOf("KB", "MB", "GB", "TB")
        var value = bytes / 1024.0
        var unit = 0
        while (value >= 1024 && unit < units.size - 1) {
            value /= 1024
            unit++
        }
        return String.format(Locale.ROOT, "%.1f %s", value, units[unit])
    }
}
