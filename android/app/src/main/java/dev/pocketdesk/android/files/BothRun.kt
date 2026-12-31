package dev.pocketdesk.android.files

import dev.pocketdesk.android.service.FolderWalk
import java.io.File

/**
 * One run of a folder kept the same on both sides: both are read, each file
 * is decided ([BothRule.decide]), and what is to be done is done, one file
 * at a time, so that a run cut short anywhere loses nothing:
 *
 * - before a file of the phone's is touched, its name is written down as
 *   open ([Memory.open]); a later run forgets what it knew of an open name
 *   and compares both sides by what they hold;
 * - a file is put in its place whole, under another name first;
 * - what is replaced or deleted is put aside, on either side.
 */
class BothRun(
    private val phone: Phone,
    private val computer: Computer,
    private val memory: Memory,
    private val mirror: Boolean,
    /** What the phone's copy of a file changed on both sides is called by. */
    private val tag: String,
    private val now: () -> Long,
    private val stopped: () -> Boolean,
    /** Told how many files are to go to the computer and how many to come, before the first. */
    private val planned: (Int, Int) -> Unit = { _, _ -> },
) {
    /** The folder on the phone. */
    interface Phone {
        /** What is in it. */
        fun walk(): FolderWalk.Plan

        /** What [file] holds, as it would be sent; null when it cannot be read or is no longer as it was listed. */
        fun sha(file: FolderWalk.File): String?

        /** Whether [file] is still as it was listed. */
        fun unchanged(file: FolderWalk.File): Boolean

        /**
         * Put [from] at [path], whole or not at all; [over], as it was
         * listed, is put aside for it, and with none nothing may be there.
         * The file as it then is, or null when it was not put there.
         */
        fun put(path: List<String>, from: File, over: FolderWalk.File?): FolderWalk.File?

        /** Give [file] the name [name], which nothing there has; the file as it then is. */
        fun rename(file: FolderWalk.File, name: String): FolderWalk.File?

        /** Whether a folder is at [path], as the last [walk] saw it. */
        fun isFolder(path: List<String>): Boolean

        /** Put [file] aside; whether it was. */
        fun aside(file: FolderWalk.File): Boolean

        /** Let go of what was put aside long ago. */
        fun clearOld()
    }

    /** The folder on the computer. */
    interface Computer {
        fun list(): BothRule.Listing?

        /** What the files [keys] hold, as far as it is known by now. */
        fun hash(keys: List<String>): BothRule.Listing?

        /** The bytes of [key] into [into]. */
        fun fetch(key: String, size: Long, into: File): Went

        /** Send [file], to replace only what holds [was]. */
        fun send(file: FolderWalk.File, was: String): Went

        /** Tell of files of no bytes, each with what it may replace. */
        fun empty(files: List<Pair<String, String>>): Boolean

        /** Tell of files deleted here, each with what it held. */
        fun gone(files: List<Pair<String, String>>): Boolean
    }

    /** How a file's crossing went; [STOP] ends the run. */
    enum class Went { OK, FAILED, STOP }

    /** What is remembered from run to run. */
    interface Memory {
        fun load(): Map<String, BothRule.Base>

        /** Keep [record], whole or not at all, and then forget what was open. */
        fun save(record: Map<String, BothRule.Base>)

        /** Names written down as being changed on the phone since the last [save]. */
        fun opened(): Set<String>

        /** Write [key] down, before the file is touched; false when it could not be. */
        fun open(key: String): Boolean

        /** A new private file for bytes on their way in. */
        fun arriving(key: String, there: BothRule.There): File
    }

    /** Why a run did not do all it might. */
    enum class Note {
        /** The computer did not say what it holds. */
        NO_LIST,

        /** The folder is not on the computer any more, though it was. */
        NOT_THERE,

        /** Most of what was kept is gone from one side: no deletion was passed on. */
        MANY_GONE,

        /** Names the two sides cannot both hold were left alone. */
        NAMES,
    }

    data class Outcome(
        val sent: Int = 0,
        val received: Int = 0,
        val removed: Int = 0,
        /** Files changed on both sides, now kept twice. */
        val keptBoth: Int = 0,
        val failed: Int = 0,
        /** Of [failed], those that were to come from the computer. */
        val failedToCome: Int = 0,
        /** Files the run began to bring from the computer. */
        val begunToCome: Int = 0,
        /** Files left for the next run, being changed as they were looked at. */
        val waiting: Int = 0,
        val note: Note? = null,
        /** The run ended before it was through. */
        val cut: Boolean = false,
    )

    private val record = LinkedHashMap<String, BothRule.Base>()
    private var unsaved = 0
    private var out = Outcome()

    /** When a file that was read began to be. */
    private val readAt = HashMap<String, Long>()

    /** How far the run is, should it end in an error. */
    val soFar: Outcome get() = out

    fun run(): Outcome {
        record += memory.load()
        val open = memory.opened()
        if (open.isNotEmpty()) {
            // Touched by a run that did not end: nothing is known of them.
            open.forEach { record.remove(it) }
            memory.save(record)
        }
        val plan = phone.walk().let { plan -> plan.copy(files = plan.files.filterNot { BothRule.isLitter(it.path.last()) }) }
        val listing = computer.list() ?: return out.copy(note = Note.NO_LIST, cut = true)
        if (!listing.there && record.isNotEmpty()) return out.copy(note = Note.NOT_THERE)

        val here = plan.files.associateBy { KeptRule.key(it.path) }
        val blocked = BothRule.blocked(here.keys + listing.files.keys, listing.left)
        val keys = (here.keys + listing.files.keys + record.keys).filterNot { BothRule.isBlocked(it, blocked) }
        if (blocked.isNotEmpty()) out = out.copy(note = Note.NAMES)

        val there = known(listing, keys, here)
        val hereShas = HashMap<String, String?>()
        val acts = LinkedHashMap<String, BothRule.Act>()
        for (key in keys) {
            if (stopped()) return end(cut = true)
            val file = here[key]
            val other = there[key]
            if ((file?.size ?: 0) > BothRule.MAX_FILE || (other?.size ?: 0) > BothRule.MAX_FILE) {
                out = out.copy(failed = out.failed + 1)
                continue
            }
            val base = record[key]
            // Read only where what it holds decides something.
            if (file != null && (base != null || other != null) && !(base != null && BothRule.isAsMarked(base.mark, file))) {
                hereShas[key] = read(key, file)
            }
            val act = BothRule.decide(
                base, file, hereShas[key], other, plan.whole, listing.whole, mirror, listing.deletes,
            )
            if (act == BothRule.Act.Fetch && file == null && phone.isFolder(KeptRule.path(key))) {
                // An empty folder has the name: seen before the bytes come for nothing.
                out = out.copy(note = Note.NAMES)
                continue
            }
            acts[key] = act
        }

        val held = holdRemovals(acts, plan, listing)
        val twice = acts.values.count { it is BothRule.Act.KeepBoth }
        planned(acts.values.count { it is BothRule.Act.Send } + twice, acts.values.count { it is BothRule.Act.Fetch } + twice)

        // Settled first: they cost nothing, and a run cut short keeps them.
        acts.forEach { (key, act) ->
            when (act) {
                is BothRule.Act.Settle -> settle(key, here.getValue(key), act.sha, readAt[key] ?: now())
                BothRule.Act.Forget -> forget(key)
                BothRule.Act.Wait -> out = out.copy(waiting = out.waiting + 1)
                else -> Unit
            }
        }
        val names = BothRule.names(here.keys + listing.files.keys + listing.left)
        val empties = mutableListOf<Triple<String, FolderWalk.File, String>>()
        for ((key, act) in acts) {
            if (stopped()) return end(cut = true)
            val file = here[key]
            val went = when (act) {
                is BothRule.Act.Send -> {
                    if (file!!.size == 0L) {
                        empties += Triple(key, file, act.was)
                        Went.OK
                    } else {
                        send(key, file, hereShas[key], act.was)
                    }
                }
                BothRule.Act.Fetch -> fetch(key, there.getValue(key), file)
                BothRule.Act.KeepBoth -> keepBoth(key, file!!, there.getValue(key), hereShas[key], names)
                BothRule.Act.RemoveHere -> removeHere(key, file!!)
                else -> Went.OK
            }
            if (went == Went.STOP) return end(cut = true)
        }
        // One being saved this moment may be empty only for now.
        val at = now()
        val (made, making) = empties.partition { (_, file, _) -> phone.unchanged(file) && !BothRule.isFresh(file, at) }
        out = out.copy(waiting = out.waiting + making.size)
        for (chunk in made.chunked(KeptRule.MAX_GONE_PER_PACKET)) {
            if (!computer.empty(chunk.map { it.first to it.third })) return end(cut = true)
            // It answers nothing, so what became of them is looked up.
            val there = computer.hash(chunk.map { it.first })?.files ?: return end(cut = true)
            val (done, not) = chunk.partition { there[it.first]?.size == 0L }
            done.forEach { (key, file, _) -> settle(key, file, BothRule.EMPTY_SHA, at) }
            out = out.copy(sent = out.sent + done.size, failed = out.failed + not.size)
        }
        val gone = acts.mapNotNull { (key, act) -> (act as? BothRule.Act.RemoveThere)?.let { key to it.was } }
        for (chunk in gone.chunked(KeptRule.MAX_GONE_PER_PACKET)) {
            // Written down first: from here on, one that is here again was
            // brought back, whatever becomes of the asking.
            chunk.forEach { (key, _) -> record[key]?.let { record[key] = it.copy(asked = true) } }
            memory.save(record)
            if (!computer.gone(chunk)) return end(cut = true)
            val still = computer.hash(chunk.map { it.first }) ?: return end(cut = true)
            // One it could not look at may be there yet: asked again next time.
            val unsure = still.left.toHashSet()
            val (left, went) = chunk.partition { it.first in still.files || it.first in unsure }
            went.forEach { (key, _) -> forget(key) }
            out = out.copy(removed = out.removed + chunk.size - left.size)
        }
        phone.clearOld()
        if (held) out = out.copy(note = Note.MANY_GONE)
        return end(cut = false)
    }

    private fun end(cut: Boolean): Outcome {
        memory.save(record)
        return out.copy(cut = cut)
    }

    /** The computer's files, with what they hold asked for where that decides something. */
    private fun known(listing: BothRule.Listing, keys: List<String>, here: Map<String, FolderWalk.File>): Map<String, BothRule.There> {
        val there = HashMap(listing.files)
        var wanted = keys.filter { key ->
            val file = there[key]
            file != null && file.sha == null && (key in record || key in here)
        }
        var idle = 0
        // The computer reads for as long as it takes and answers with what it
        // has; a file being written there stays unknown.
        while (wanted.isNotEmpty() && idle < MAX_IDLE_ASKS && !stopped()) {
            val asked = wanted.take(KeptRule.MAX_GONE_PER_PACKET)
            val answer = computer.hash(asked) ?: break
            var learned = false
            for (key in asked) {
                val file = answer.files[key]
                if (file?.sha != null) {
                    there[key] = file
                    learned = true
                }
            }
            val unknown = asked.filter { there[it]?.sha == null }
            // What it could not say goes last, so one file being written holds up no other.
            wanted = wanted.drop(asked.size) + unknown
            idle = if (learned) 0 else idle + 1
        }
        return there
    }

    /** Drop the deletions that are too many to believe; whether any was. */
    private fun holdRemovals(acts: MutableMap<String, BothRule.Act>, plan: FolderWalk.Plan, listing: BothRule.Listing): Boolean {
        val fromHere = acts.filterValues { it is BothRule.Act.RemoveThere }.keys
        val fromThere = acts.filterValues { it is BothRule.Act.RemoveHere }.keys
        var held = false
        if (fromHere.isNotEmpty() && (plan.files.isEmpty() || BothRule.tooMany(fromHere.size, record.size))) {
            fromHere.forEach { acts[it] = BothRule.Act.None }
            held = true
        }
        if (fromThere.isNotEmpty() && (listing.files.isEmpty() || BothRule.tooMany(fromThere.size, record.size))) {
            fromThere.forEach { acts[it] = BothRule.Act.None }
            held = true
        }
        return held
    }

    private fun changed() {
        if (++unsaved >= SAVE_EVERY) {
            memory.save(record)
            unsaved = 0
        }
    }

    /** What [file] holds; when that was looked at is kept, for [settle]. */
    private fun read(key: String, file: FolderWalk.File): String? {
        readAt[key] = now()
        return phone.sha(file)
    }

    /** Both hold [sha], which [file] was seen to hold at [at]: a change since may not show in its date. */
    private fun settle(key: String, file: FolderWalk.File, sha: String, at: Long) {
        record[key] = BothRule.Base(BothRule.mark(file, at), sha)
        changed()
    }

    private fun forget(key: String) {
        if (record.remove(key) != null) changed()
    }

    private fun send(key: String, file: FolderWalk.File, sha: String?, was: String, at: Long? = readAt[key]): Went {
        val holds = sha ?: read(key, file)
        if (holds == null) {
            out = out.copy(waiting = out.waiting + 1)
            return Went.OK
        }
        val went = computer.send(file, was)
        if (went == Went.OK) {
            out = out.copy(sent = out.sent + 1)
            settle(key, file, holds, (if (sha == null) readAt[key] else at) ?: now())
        } else {
            out = out.copy(failed = out.failed + 1)
        }
        return went
    }

    /** Bring the computer's [key], over [file] when the phone has one. */
    private fun fetch(key: String, other: BothRule.There, file: FolderWalk.File?): Went {
        out = out.copy(begunToCome = out.begunToCome + 1)
        val part = memory.arriving(key, other)
        if (other.size == 0L) {
            part.writeBytes(ByteArray(0))
        } else {
            val went = computer.fetch(key, other.size, part)
            if (went != Went.OK) {
                out = out.copy(failed = out.failed + 1, failedToCome = out.failedToCome + 1)
                return went
            }
        }
        try {
            // What came, not what was listed: it may have changed since.
            val sha = Sha.of(part)
            if (file != null && !phone.unchanged(file)) {
                out = out.copy(waiting = out.waiting + 1)
                return Went.OK
            }
            if (!memory.open(key)) return Went.STOP
            // Not known from here on, until it is in its place.
            val base = record.remove(key)
            val placed = phone.put(KeptRule.path(key), part, file)
            if (placed == null || placed.size != part.length()) {
                out = out.copy(failed = out.failed + 1, failedToCome = out.failedToCome + 1)
                // Not touched after all (no room, say): what was known still holds.
                if (base != null && file != null && phone.unchanged(file)) record[key] = base
                changed()
                return Went.OK
            }
            out = out.copy(received = out.received + 1)
            settle(key, placed, sha, now())
            return Went.OK
        } finally {
            part.delete()
        }
    }

    /** [key] was changed on both sides: the phone's takes another name, and each side gets the other's. */
    private fun keepBoth(key: String, file: FolderWalk.File, other: BothRule.There, sha: String?, names: MutableSet<String>): Went {
        val within = file.path.dropLast(1)
        val name = BothRule.otherName(file.path.last(), tag) {
            BothRule.fold(KeptRule.key(within + it)) in names || phone.isFolder(within + it)
        }
        if (name == null || !phone.unchanged(file)) {
            out = out.copy(waiting = out.waiting + 1)
            return Went.OK
        }
        val otherKey = KeptRule.key(within + name)
        if (!memory.open(key) || !memory.open(otherKey)) return Went.STOP
        record.remove(key)
        val renamed = phone.rename(file, name)
        if (renamed == null) {
            out = out.copy(failed = out.failed + 1)
            changed()
            return Went.OK
        }
        names += BothRule.fold(otherKey)
        out = out.copy(keptBoth = out.keptBoth + 1)
        val brought = fetch(key, other, null)
        if (brought == Went.STOP) return brought
        return send(otherKey, renamed, sha, "", readAt[key])
    }

    private fun removeHere(key: String, file: FolderWalk.File): Went {
        if (!phone.unchanged(file)) {
            out = out.copy(waiting = out.waiting + 1)
            return Went.OK
        }
        if (!memory.open(key)) return Went.STOP
        if (phone.aside(file)) {
            out = out.copy(removed = out.removed + 1)
            forget(key)
        } else {
            out = out.copy(failed = out.failed + 1)
        }
        return Went.OK
    }

    private companion object {
        /** How often the record is written as a run goes. */
        const val SAVE_EVERY = 25

        /** How many answers with nothing new end the asking (each waits up to 15 s there). */
        const val MAX_IDLE_ASKS = 12
    }
}

/** SHA-256, as both sides write it. */
object Sha {
    fun of(file: File): String = file.inputStream().use { of(it) }

    fun of(input: java.io.InputStream): String {
        val digest = java.security.MessageDigest.getInstance("SHA-256")
        val buffer = ByteArray(128 * 1024)
        while (true) {
            val n = input.read(buffer)
            if (n < 0) break
            digest.update(buffer, 0, n)
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }
}
