package dev.pocketdesk.android.files

import android.content.ContentResolver
import android.net.Uri
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.os.StatFs
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.util.Log
import dev.pocketdesk.android.service.FolderWalk
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.security.SecureRandom
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter

/**
 * The phone's side of a folder kept the same on both sides: the tree the
 * owner picked, through Android's own storage provider ([usable]). A file
 * comes in under a hidden name, whole, and is renamed into place; what it
 * replaces, and what is deleted, is moved to [REMOVED], a hidden folder in
 * the tree, and let go of after [KEEP_DAYS] days.
 */
class BothPhone(
    private val resolver: ContentResolver,
    private val tree: Uri,
    private val rootId: String,
    private val limits: FolderWalk.Limits,
    /** What a folder holds, as the kept folders list it; null when it cannot be read. */
    private val children: (String) -> List<FolderWalk.Entry>?,
    /** A file opened as it would be sent. */
    private val open: (Uri) -> ParcelFileDescriptor?,
    private val today: LocalDate = LocalDate.now(),
    startedAt: LocalTime = LocalTime.now(),
) : BothRun.Phone {
    /** Each folder's document, by its path, as far as it is known. */
    private val folders = hashMapOf<List<String>, String>(emptyList<String>() to rootId)

    /** A folder of this run's own for what it puts aside: no two files there share a name. */
    private val aside = listOf(REMOVED, today.toString(), startedAt.format(DateTimeFormatter.ofPattern("HH.mm.ss.SSS")))

    private fun uri(id: String): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)

    override fun walk(): FolderWalk.Plan {
        val seen = HashMap<String, List<FolderWalk.Entry>>()
        val plan = FolderWalk.plan(rootId, limits) { id -> children(id)?.also { seen[id] = it } }
        folders.clear()
        folders[emptyList()] = rootId
        val pending = ArrayDeque(listOf(emptyList<String>() to rootId))
        while (pending.isNotEmpty()) {
            val (path, id) = pending.removeFirst()
            for (entry in seen[id].orEmpty()) {
                if (entry.isDir && !entry.name.startsWith(".")) {
                    folders[path + entry.name] = entry.id
                    if (entry.id in seen) pending += (path + entry.name) to entry.id
                } else if (!entry.isDir && isArriving(entry.name)) {
                    // Left by a run that was cut short: its file is still on the computer.
                    delete(entry.id)
                }
            }
        }
        return plan
    }

    override fun isFolder(path: List<String>): Boolean = path in folders

    /** What document [id] is now: its name, and the file as a walk would list it at [within]. */
    private fun look(id: String, within: List<String>): FolderWalk.File? = runCatching {
        val columns = arrayOf(
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE,
            Document.COLUMN_LAST_MODIFIED,
        )
        resolver.query(uri(id), columns, null, null, null)?.use { row ->
            if (!row.moveToFirst() || row.isNull(0) || row.isNull(2)) return@use null
            if (row.getString(1) == Document.MIME_TYPE_DIR) return@use null
            FolderWalk.File(id, within + row.getString(0), row.getLong(2), if (row.isNull(3)) 0 else row.getLong(3))
        }
    }.getOrNull()

    override fun unchanged(file: FolderWalk.File): Boolean = look(file.id, file.path.dropLast(1)) == file

    override fun sha(file: FolderWalk.File): String? = runCatching {
        if (!unchanged(file)) return null
        val sha = open(uri(file.id))?.use { FileInputStream(it.fileDescriptor).use(Sha::of) }
        sha?.takeIf { unchanged(file) }
    }.onFailure { Log.w(TAG, "a file could not be read: ${it.message}") }.getOrNull()

    /** The document of the folder at [path], made if it is not there; null when it cannot be. */
    private fun folder(path: List<String>): String? {
        folders[path]?.let { return it }
        val parent = folder(path.dropLast(1)) ?: return null
        val name = path.last()
        val there = children(parent) ?: return null
        val same = there.firstOrNull { BothRule.fold(it.name) == BothRule.fold(name) }
        val id = when {
            same != null -> same.id.takeIf { same.isDir && same.name == name }
            else -> create(parent, Document.MIME_TYPE_DIR, name)
        } ?: return null
        folders[path] = id
        return id
    }

    /** A new document of just the [name] asked for in the folder [parent], or null. */
    private fun create(parent: String, type: String, name: String): String? {
        val made = runCatching { DocumentsContract.createDocument(resolver, uri(parent), type, name) }
            .onFailure { Log.w(TAG, "could not make a file: ${it.message}") }
            .getOrNull() ?: return null
        val id = DocumentsContract.getDocumentId(made)
        if (nameOf(id) == name) return id
        // Android gave it another name: one was there. It is new and empty.
        delete(id)
        return null
    }

    private fun nameOf(id: String): String? = runCatching {
        resolver.query(uri(id), arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
    }.getOrNull()

    /** Delete a document this run or an earlier one made; never a file of the owner's. */
    private fun delete(id: String) {
        runCatching { DocumentsContract.deleteDocument(resolver, uri(id)) }
            .onFailure { Log.w(TAG, "could not delete: ${it.message}") }
    }

    /** Whether nothing in the folder [parent] has [name], in any case. */
    private fun free(parent: String, name: String): Boolean =
        children(parent)?.none { BothRule.fold(it.name) == BothRule.fold(name) } == true

    override fun put(path: List<String>, from: File, over: FolderWalk.File?): FolderWalk.File? {
        val within = path.dropLast(1)
        val parent = folder(within) ?: return null
        if (over == null && !free(parent, path.last())) return null
        val name = ARRIVING + ByteArray(8).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }
        val made = create(parent, TYPE, name) ?: return null
        var placed = false
        try {
            val written = runCatching {
                resolver.openFileDescriptor(uri(made), "wt")?.use { to ->
                    FileOutputStream(to.fileDescriptor).use { out ->
                        from.inputStream().use { it.copyTo(out, 128 * 1024) }
                        out.flush()
                        // On the disk before anything makes way for it.
                        out.fd.sync()
                    }
                } != null
            }.onFailure { Log.w(TAG, "could not write a file: ${it.message}") }.getOrDefault(false)
            if (!written || look(made, within)?.size != from.length()) return null
            val old = if (over == null) null else (if (unchanged(over)) moveAside(over) else null) ?: return null
            val id = rename(made, path.last())
            if (id == null) {
                // Back to its place, where it is not taken.
                old?.let { move(it, folder(aside + within) ?: return null, parent) }
                return null
            }
            // Named otherwise: someone made that file in this moment. Theirs stays.
            if (nameOf(id) != path.last()) {
                delete(id)
                placed = true
                return null
            }
            placed = true
            return look(id, within)
        } finally {
            if (!placed) delete(made)
        }
    }

    private fun rename(id: String, name: String): String? = runCatching {
        DocumentsContract.renameDocument(resolver, uri(id), name)?.let(DocumentsContract::getDocumentId)
    }.onFailure { Log.w(TAG, "could not rename: ${it.message}") }.getOrNull()

    override fun rename(file: FolderWalk.File, name: String): FolderWalk.File? {
        val within = file.path.dropLast(1)
        val parent = folder(within) ?: return null
        if (!free(parent, name)) return null
        val id = rename(file.id, name) ?: return null
        return look(id, within)?.takeIf { it.path.last() == name }
    }

    override fun aside(file: FolderWalk.File): Boolean = moveAside(file) != null

    /** [file] moved to where this run puts things aside: its document there, or null when it stays. */
    private fun moveAside(file: FolderWalk.File): String? {
        val within = file.path.dropLast(1)
        val from = folder(within) ?: return null
        val to = folder(aside + within) ?: return null
        val moved = move(file.id, from, to) ?: return null
        val now = look(moved, within)
        if (now?.size == file.size && now.modified == file.modified) return moved
        // Changed in the moment before: back it goes, unless its name was
        // taken, and then it stays where it is, whole.
        move(moved, to, from)
        return null
    }

    private fun move(id: String, from: String, to: String): String? = runCatching {
        DocumentsContract.moveDocument(resolver, uri(id), uri(from), uri(to))?.let(DocumentsContract::getDocumentId)
    }.onFailure { Log.w(TAG, "could not move a file: ${it.message}") }.getOrNull()

    override fun clearOld() {
        val removed = children(rootId)?.firstOrNull { it.isDir && it.name == REMOVED } ?: return
        val days = children(removed.id).orEmpty().filter { it.isDir }.associate { it.name to it.id }
        val old = clearable(days.keys, today) { bytes(days.getValue(it), 0) }
        old.forEach { delete(days.getValue(it)) }
    }

    private fun bytes(id: String, depth: Int): Long =
        if (depth > FolderWalk.MAX_DEPTH + 4) 0 else children(id).orEmpty().sumOf { if (it.isDir) bytes(it.id, depth + 1) else it.size }

    companion object {
        private const val TAG = "BothPhone"

        /** Android's own storage: the one whose files can be renamed and moved as this needs. */
        private const val STORAGE = "com.android.externalstorage.documents"

        /** Where what was replaced or deleted is kept a while; hidden, so it is no file of the folder. */
        const val REMOVED = ".pocketdesk-removed"
        private const val ARRIVING = ".pocketdesk-new-"
        private val ARRIVED = Regex(Regex.escape(ARRIVING) + "[0-9a-f]{16}")

        /** A type that tells the provider to leave the name as it is. */
        private const val TYPE = "application/octet-stream"
        const val KEEP_DAYS = 30L

        /** How long it stays whatever its size. */
        private const val KEEP_AT_LEAST = 7L

        /** The most of it kept: past this the oldest days go first, but none of the last [KEEP_AT_LEAST]. */
        const val KEEP_BYTES = 1024L * 1024 * 1024

        fun usable(tree: Uri): Boolean = tree.authority == STORAGE

        /** Whether [tree] is in the phone's own storage, which the app's own files share. */
        private fun isPhones(volume: String) = volume == "primary" || volume == "home"

        /**
         * Whether a file of [size] bytes can come to [tree]: it is whole in
         * the app's own storage first, with [own] bytes free, and [left] of
         * them stay free, there and where the folder is.
         */
        fun hasRoom(tree: Uri, size: Long, own: Long, left: Long): Boolean {
            val volume = runCatching { DocumentsContract.getTreeDocumentId(tree).substringBefore(':') }.getOrDefault("primary")
            return roomFor(size, own, free(tree), isPhones(volume), left)
        }

        /** [hasRoom], of the bytes free: [there] is null when it cannot be told, and [same] is one storage for both. */
        fun roomFor(size: Long, own: Long, there: Long?, same: Boolean, left: Long): Boolean {
            val copies = if (same) 2 else 1
            return own - left >= size * copies && (there == null || there - left >= size * copies)
        }

        /** The bytes free where [tree] is: the phone's own storage or its card; null when that cannot be told. */
        fun free(tree: Uri): Long? = runCatching {
            val volume = DocumentsContract.getTreeDocumentId(tree).substringBefore(':')
            val at = if (isPhones(volume)) Environment.getExternalStorageDirectory() else File("/storage", volume)
            StatFs(at.path).availableBytes
        }.getOrNull()

        /** Whether [name] is a file on its way in. */
        fun isArriving(name: String): Boolean = ARRIVED.matches(name)

        /** Of the [days] something was put aside on, those to let go of at [today]; [bytes] is what one holds. */
        fun clearable(days: Collection<String>, today: LocalDate, bytes: (String) -> Long): List<String> {
            val dated = days.mapNotNull { name ->
                // Only a name this writes: whatever else is there stays.
                runCatching { LocalDate.parse(name) }.getOrNull()?.takeIf { it.toString() == name }?.let { it to name }
            }.sortedBy { it.first }
            val (old, kept) = dated.partition { it.first < today.minusDays(KEEP_DAYS) }
            val out = old.mapTo(mutableListOf()) { it.second }
            val sizes = kept.map { (date, name) -> Triple(date, name, bytes(name)) }
            var total = sizes.sumOf { it.third }
            for ((date, name, size) in sizes) {
                if (total <= KEEP_BYTES || date >= today.minusDays(KEEP_AT_LEAST)) break
                out += name
                total -= size
            }
            return out
        }
    }
}

/**
 * What a folder kept the same on both sides remembers, in the app's own
 * storage, for each computer by itself: `<id>.<computer>.both`, and
 * `<id>.<computer>.open` with the names being changed now. Once the folder
 * goes one way again, `<id>.<computer>.unsure` has what files held whose
 * date was too new to be remembered.
 */
class BothMemory(private val dir: File, private val id: String, private val computer: String) : BothRun.Memory {
    private val name = "$id.${Sha.of(computer.byteInputStream()).take(16)}"
    private val file = File(dir, "$name.both")
    private val open = File(dir, "$name.open")
    private val unsure = File(dir, "$name.unsure")
    private val arriving = File(dir, "in")

    override fun load(): Map<String, BothRule.Base> =
        if (file.isFile) BothRule.read(file.readText(), computer) else emptyMap()

    override fun save(record: Map<String, BothRule.Base>) {
        dir.mkdirs()
        val temp = File(dir, "$name.both.tmp")
        FileOutputStream(temp).use {
            it.write(BothRule.write(computer, record).toByteArray())
            it.fd.sync()
        }
        // The names stay open unless the record is in its place.
        check(temp.renameTo(file)) { "could not keep the record" }
        open.delete()
    }

    override fun opened(): Set<String> =
        if (open.isFile) open.readLines().filterTo(HashSet()) { it.isNotEmpty() } else emptySet()

    override fun open(key: String): Boolean = runCatching {
        dir.mkdirs()
        FileOutputStream(open, true).use {
            it.write((key + "\n").toByteArray())
            it.fd.sync()
        }
    }.isSuccess

    /** What both sides held, for the copy that goes on alone: of a file a run was cut short in, only what it held, not its date. */
    fun left(): Map<String, BothRule.Base> {
        val open = opened()
        return load().mapValues { (key, base) -> if (key in open) base.copy(mark = base.mark.copy(modified = 0)) else base }
    }

    /** The files kept by [saveUnsure]. */
    fun unsure(): Map<String, BothRule.Base> =
        runCatching { if (unsure.isFile) BothRule.read(unsure.readText(), computer) else emptyMap() }.getOrDefault(emptyMap())

    /** Keep what the files of [record] held for the next copy, where the date does not tell. */
    fun saveUnsure(record: Map<String, BothRule.Base>) {
        val files = record.filterValues { it.mark.modified == 0L }
        if (files.isEmpty()) return forgetUnsure()
        runCatching {
            dir.mkdirs()
            unsure.writeText(BothRule.write(computer, files))
        }
    }

    fun forgetUnsure() {
        unsure.delete()
    }

    override fun arriving(key: String, there: BothRule.There): File {
        arriving.mkdirs()
        return File(arriving, source(key, there))
    }

    /** What a download of [key] as it is [there] continues by. */
    fun source(key: String, there: BothRule.There): String =
        Sha.of("$computer\n$id\n$key\n${there.size}\n${there.modified}".byteInputStream()).take(32)

    /** Forget all of this folder, with every computer. */
    fun clear() {
        dir.listFiles().orEmpty()
            .filter { it.name.startsWith("$id.") && !it.name.endsWith(".tsv") }
            .forEach { it.delete() }
    }

    /** Parts of files no run has come back for in two days. */
    fun sweep(now: Long) {
        arriving.listFiles().orEmpty().filter { now - it.lastModified() > 2 * 24 * 3600_000L }.forEach { it.delete() }
    }
}
