package dev.pocketdesk.android.files

import dev.pocketdesk.android.service.FolderWalk
import java.text.Normalizer

/**
 * The decisions of a folder kept the same on both sides ("Both ways"), with
 * no Android in them. Both sides are compared with what was the same last
 * time ([Base]), by what the files hold (SHA-256), never by their dates.
 *
 * The rules, in order of what matters:
 * - a file changed on both sides is kept twice, the phone's under a name of
 *   its own;
 * - a change wins over a deletion;
 * - a deletion is passed on only when the owner mirrors deletions, and never
 *   from a side that could not be read whole, was found empty, or lost most
 *   of what it had;
 * - what is not known is left alone until the next run.
 */
object BothRule {
    /**
     * A file as it was when both sides last held the same: the phone's size
     * and date then, and what it held. [asked]: it was deleted here since,
     * and the computer was told to delete it too, so that it is not there
     * says nothing if it is here again.
     */
    data class Base(val mark: KeptRule.Mark, val sha: String, val asked: Boolean = false)

    /** A file as it is on the computer; [sha] null when the computer has not read it. */
    data class There(val size: Long, val modified: Long, val sha: String?)

    /** What the computer said is in the folder there. */
    data class Listing(
        /** The folder is there at all. */
        val there: Boolean,
        /** Every folder in it was read. */
        val whole: Boolean,
        /** The computer lets this phone's deletions be made there. */
        val deletes: Boolean,
        val files: Map<String, There>,
        /** What is there and is nothing to send or compare: left alone, with all below it. */
        val left: List<String>,
    )

    /** What to do with one file. */
    sealed interface Act {
        /** Both hold the same now: remember it so. */
        data class Settle(val sha: String) : Act

        /** Send the phone's; the computer replaces only what holds [was] (empty: nothing). */
        data class Send(val was: String) : Act

        /** Bring the computer's. */
        data object Fetch : Act

        /** Changed on both: the phone's takes another name, and each side gets both. */
        data object KeepBoth : Act

        /** Deleted on the computer: the phone's is put aside. */
        data object RemoveHere : Act

        /** Deleted on the phone: the computer's, if it still holds [was], is put aside. */
        data class RemoveThere(val was: String) : Act

        /** Gone on both. */
        data object Forget : Act

        /** Nothing to do. */
        data object None : Act

        /** Not known well enough: the next run looks again. */
        data object Wait : Act
    }

    /** The largest file that crosses, as every transfer. */
    const val MAX_FILE = 8L * 1024 * 1024 * 1024

    private val SHA = Regex("[0-9a-f]{64}")

    /** Whether [sha] is a SHA-256 as both sides write it. */
    fun validSha(sha: String): Boolean = SHA.matches(sha)

    /** The SHA-256 of no bytes. */
    const val EMPTY_SHA = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"

    /**
     * What to do with a file that was [base] when both held the same, is
     * [here] on the phone (null: not there), holding [hereSha] when it had
     * to be read, and [there] on the computer. [hereWhole] and [thereWhole]
     * say whether a file that is not named is known to be gone.
     */
    fun decide(
        base: Base?,
        here: FolderWalk.File?,
        hereSha: String?,
        there: There?,
        hereWhole: Boolean,
        thereWhole: Boolean,
        mirror: Boolean,
        deletesThere: Boolean,
    ): Act {
        if (here == null && there == null) return if (base != null && hereWhole && thereWhole) Act.Forget else Act.None
        if (here == null) {
            if (!hereWhole) return Act.Wait
            if (base == null) return Act.Fetch
            return when (there!!.sha) {
                null -> Act.Wait
                base.sha -> if (mirror && deletesThere) Act.RemoveThere(base.sha) else Act.None
                else -> Act.Fetch
            }
        }
        val unchanged = base != null && isAsMarked(base.mark, here)
        val sha = if (unchanged) base!!.sha else hereSha
        if (there == null) {
            if (!thereWhole) return Act.Wait
            // Told to go there, and brought back here since: it is wanted.
            if (base == null || base.asked) return Act.Send("")
            return when (sha) {
                null -> Act.Wait
                base.sha -> if (mirror) Act.RemoveHere else Act.None
                else -> Act.Send("")
            }
        }
        if (sha == null || there.sha == null) return Act.Wait
        return when {
            sha == there.sha -> if (unchanged && !base!!.asked) Act.None else Act.Settle(sha)
            base == null -> Act.KeepBoth
            there.sha == base.sha -> Act.Send(base.sha)
            sha == base.sha -> Act.Fetch
            else -> Act.KeepBoth
        }
    }

    /** Whether [file] is what [mark] remembers; a date of 0 (not told, or too new to trust) never says so. */
    fun isAsMarked(mark: KeptRule.Mark, file: FolderWalk.File): Boolean =
        mark.modified != 0L && mark.size == file.size && mark.modified == file.modified

    /** How new a file is while a second change could still have the same date. */
    private const val SETTLED_MS = 3_000L

    /** Whether [file] was changed just before [now]. */
    fun isFresh(file: FolderWalk.File, now: Long): Boolean = now - file.modified in 0..SETTLED_MS

    /** What to remember of [file] at [now]: its date only when the next change is sure to have another. */
    fun mark(file: FolderWalk.File, now: Long): KeptRule.Mark {
        // A date ahead of the clock was not made by a change just now.
        return KeptRule.Mark(file.size, if (isFresh(file, now)) 0 else file.modified)
    }

    /**
     * Whether [removals] in one run are too many to believe, of the [kept]
     * files both sides held: more than half at once, as an emptied folder or
     * a storage that went away looks. One is always believed.
     */
    fun tooMany(removals: Int, kept: Int): Boolean =
        removals > KeptRule.FREE_GONE && removals * 2 > kept

    /** A name as a disk may take it for another: in any case, and however its accents are written. */
    fun fold(name: String): String = Normalizer.normalize(name, Normalizer.Form.NFC).lowercase()

    /** Every name the files [keys] take, folded: their own, and the folders' they are in. */
    fun names(keys: Collection<String>): MutableSet<String> {
        val names = HashSet<String>()
        for (key in keys) {
            var name = fold(key)
            while (names.add(name) && '/' in name) name = name.substringBeforeLast('/')
        }
        return names
    }

    /** Names no person made, which the computer never lists: Windows leaves them in folders. */
    fun isLitter(name: String): Boolean = name.equals("desktop.ini", ignoreCase = true) || name.equals("thumbs.db", ignoreCase = true)

    /**
     * The names, folded, that nothing is done with nor with anything below
     * them: what the computer left alone, names that differ only by case (one
     * file on a phone or on Windows, two on Linux), and a name that is a
     * file on one side and a folder on the other.
     */
    fun blocked(keys: Collection<String>, left: List<String>): Set<String> {
        val spelled = HashMap<String, String>()
        val files = HashSet<String>()
        val folders = HashSet<String>()
        val out = left.mapTo(HashSet()) { fold(it) }
        for (key in keys) {
            var end = key.indexOf('/')
            while (true) {
                val part = if (end < 0) key else key.substring(0, end)
                val folded = fold(part)
                val before = spelled.putIfAbsent(folded, part)
                if (before != null && before != part) out += folded
                if (end < 0) {
                    files += folded
                    break
                }
                folders += folded
                end = key.indexOf('/', end + 1)
            }
        }
        out += files.intersect(folders)
        return out
    }

    /** Whether [key], or a folder it is in, is [blocked]. */
    fun isBlocked(key: String, blocked: Set<String>): Boolean {
        if (blocked.isEmpty()) return false
        val folded = fold(key)
        var end = folded.indexOf('/')
        while (end >= 0) {
            if (folded.substring(0, end) in blocked) return true
            end = folded.indexOf('/', end + 1)
        }
        return folded in blocked
    }

    /**
     * The name the phone's copy of a file changed on both sides takes:
     * `report (phone 2026-12-31).txt`, numbered when that one is [taken];
     * null when no name fits.
     */
    fun otherName(name: String, tag: String, taken: (String) -> Boolean): String? {
        val dot = name.lastIndexOf('.').takeIf { it > 0 && name.length - it <= 16 } ?: name.length
        val extension = name.substring(dot)
        return (1..999).asSequence()
            .map { n -> if (n == 1) " ($tag)" else " ($tag $n)" }
            .map { suffix ->
                var stem = name.substring(0, dot)
                while (stem.isNotEmpty() && (stem + suffix + extension).toByteArray().size > 250) {
                    // Never half of a character that takes two.
                    stem = stem.dropLast(if (stem.last().isLowSurrogate()) 2 else 1)
                }
                stem.trimEnd() + suffix + extension
            }
            .firstOrNull { FolderWalk.sendable(it) && !it.startsWith(".") && !taken(it) }
    }

    /** The computer's text of what the folder holds there, read; null when it is not one. */
    fun listing(text: String): Listing? {
        val lines = text.lineSequence().iterator()
        val head = if (lines.hasNext()) lines.next().split('\t') else return null
        if (head.size < 5 || head[0] != "pocketdesk-kept" || head[1] != "1") return null
        val files = LinkedHashMap<String, There>()
        val left = mutableListOf<String>()
        for (line in lines) {
            if (line.isEmpty()) continue
            val parts = line.split('\t', limit = 4)
            if (parts.size != 4) return null
            val (sha, size, modified, key) = parts
            // A name this phone could not have is left alone, never taken for gone.
            if (sha == "!" || !FolderWalk.receivable("x", KeptRule.path(key)) || KeptRule.path(key).any { it.startsWith(".") }) {
                left += key
                continue
            }
            files[key] = There(
                size.toLongOrNull() ?: return null,
                modified.toLongOrNull() ?: return null,
                sha.takeIf { validSha(it) },
            )
        }
        return Listing(head[2] == "1", head[3] == "1", head[4] == "1", files, left)
    }

    private const val HEAD = "pocketdesk-both\t1\t"

    /** A record's text: whose computer it is with, then a line a file. */
    fun write(computer: String, record: Map<String, Base>): String =
        buildString {
            append(HEAD).append(computer).append('\n')
            record.entries.sortedBy { it.key }.forEach { (key, base) ->
                append(base.sha).append('\t').append(base.mark.size).append('\t')
                    .append(base.mark.modified).append('\t').append(if (base.asked) 1 else 0)
                    .append('\t').append(key).append('\n')
            }
        }

    /** [write]'s text, read; empty for another computer's, or when it is not one. */
    fun read(text: String, computer: String): Map<String, Base> {
        val lines = text.lineSequence().iterator()
        if (!lines.hasNext() || lines.next() != HEAD + computer) return emptyMap()
        val record = LinkedHashMap<String, Base>()
        for (line in lines) {
            val parts = line.split('\t', limit = 5)
            if (parts.size != 5 || !validSha(parts[0]) || parts[4].isEmpty()) continue
            val size = parts[1].toLongOrNull() ?: continue
            val modified = parts[2].toLongOrNull() ?: continue
            record[parts[4]] = Base(KeptRule.Mark(size, modified), parts[0], asked = parts[3] == "1")
        }
        return record
    }
}
