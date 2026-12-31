package dev.pocketdesk.android.files

import dev.pocketdesk.android.service.FolderWalk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.Random

/** A folder kept the same on both sides, run between two folders in memory. */
class BothRunTest {
    private lateinit var temp: File

    @Before fun before() {
        temp = Files.createTempDirectory("both").toFile()
    }

    @After fun after() {
        temp.deleteRecursively()
    }

    /** The app was killed. */
    private class Killed : RuntimeException()

    /** Both folders, what each put aside, and a clock; a run can be killed at any step. */
    private inner class World {
        var clock = 1_000_000L
        val phone = sortedMapOf<String, Pair<String, Long>>()
        val computer = sortedMapOf<String, String>()
        val asidePhone = mutableListOf<String>()
        val asideComputer = mutableListOf<String>()
        val unknown = mutableSetOf<String>()
        var record = mapOf<String, BothRule.Base>()
        val open = mutableSetOf<String>()
        var there = true
        var phoneWhole = true
        var computerWhole = true
        var deletes = true
        var stepsLeft = Int.MAX_VALUE
        var crossed = 0

        /** The phone has no room for a file. */
        var full = false

        /** The computer takes a packet of deletions or of empty files and does nothing with it. */
        var deaf = false
        val emptyFolders = mutableSetOf<String>()

        /** The computer cannot look at the files it was asked to delete. */
        var blind = false
        val unseen = mutableSetOf<String>()

        /** How long a file takes to cross. */
        var takes = 0L

        /** Called at each step, as a person may edit in the middle of a run. */
        var meanwhile: () -> Unit = {}

        fun step() {
            meanwhile()
            if (stepsLeft-- <= 0) throw Killed()
        }

        fun onPhone(key: String, text: String) {
            clock += 10_000
            phone[key] = text to clock
        }

        private fun file(key: String) = phone.getValue(key).let { (text, at) ->
            FolderWalk.File(key, KeptRule.path(key), text.length.toLong(), at)
        }

        val phoneSide = object : BothRun.Phone {
            override fun walk() = FolderWalk.Plan(phone.keys.map { file(it) }, 0, truncated = !phoneWhole)

            override fun unchanged(file: FolderWalk.File) = phone[KeptRule.key(file.path)] != null && file(KeptRule.key(file.path)) == file

            override fun sha(file: FolderWalk.File): String? {
                step()
                return if (unchanged(file)) sha(phone.getValue(KeptRule.key(file.path)).first) else null
            }

            override fun isFolder(path: List<String>) = KeptRule.key(path) in emptyFolders

            override fun put(path: List<String>, from: File, over: FolderWalk.File?): FolderWalk.File? {
                step()
                if (full) return null
                val key = KeptRule.key(path)
                if (over == null) {
                    if (key in phone) return null
                } else {
                    if (!unchanged(over)) return null
                    asidePhone += phone.remove(key)!!.first
                }
                step()
                // Someone may have made one in that moment.
                if (key in phone) return null
                clock += 10_000
                phone[key] = from.readText() to clock
                step()
                return if (key in phone) file(key) else null
            }

            override fun rename(file: FolderWalk.File, name: String): FolderWalk.File? {
                step()
                if (!unchanged(file)) return null
                val key = KeptRule.key(file.path.dropLast(1) + name)
                if (key in phone) return null
                phone[key] = phone.remove(KeptRule.key(file.path))!!
                step()
                return if (key in phone) file(key) else null
            }

            override fun aside(file: FolderWalk.File): Boolean {
                step()
                if (!unchanged(file)) return false
                asidePhone += phone.remove(KeptRule.key(file.path))!!.first
                step()
                return true
            }

            override fun clearOld() = Unit
        }

        private fun listed(keys: Collection<String>, known: Boolean) = keys.filter { it in computer }.associateWith {
            val text = computer.getValue(it)
            BothRule.There(text.length.toLong(), 5, sha(text).takeIf { _ -> (text.isEmpty() || known) && it !in unknown })
        }

        val computerSide = object : BothRun.Computer {
            override fun list(): BothRule.Listing {
                step()
                return BothRule.Listing(there, computerWhole, deletes, listed(computer.keys, false), emptyList())
            }

            override fun hash(keys: List<String>): BothRule.Listing {
                step()
                return BothRule.Listing(there = true, whole = false, deletes, listed(keys - unseen, true), keys.filter { it in unseen })
            }

            override fun fetch(key: String, size: Long, into: File): BothRun.Went {
                step()
                into.writeText(computer[key] ?: return BothRun.Went.FAILED)
                crossed++
                return BothRun.Went.OK
            }

            private fun room(key: String, was: String): Boolean {
                val text = computer[key] ?: return true
                if (sha(text) != was) return false
                asideComputer += text
                computer.remove(key)
                return true
            }

            override fun send(file: FolderWalk.File, was: String): BothRun.Went {
                step()
                val key = KeptRule.key(file.path)
                val text = phone[key]?.first ?: return BothRun.Went.FAILED
                if (!room(key, was)) return BothRun.Went.FAILED
                // A program may save it in that moment: then that one stays,
                // and the older copy is where it was put.
                step()
                if (key in computer) return BothRun.Went.FAILED
                computer[key] = text
                crossed++
                clock += takes
                step()
                return BothRun.Went.OK
            }

            override fun empty(files: List<Pair<String, String>>): Boolean {
                step()
                if (!deaf) files.forEach { (key, was) -> if (room(key, was)) computer[key] = "" }
                return true
            }

            override fun gone(files: List<Pair<String, String>>): Boolean {
                step()
                if (deletes && !deaf) files.forEach { (key, was) -> room(key, was) }
                if (blind) unseen += files.map { it.first }
                return true
            }
        }

        val memory = object : BothRun.Memory {
            override fun load() = record

            override fun save(record: Map<String, BothRule.Base>) {
                // As it is kept: through its text.
                this@World.record = BothRule.read(BothRule.write("pc", record), "pc")
                open.clear()
            }

            override fun opened() = open.toSet()

            override fun open(key: String) = open.add(key) || true

            override fun arriving(key: String, there: BothRule.There) = File(temp, "arriving")
        }

        fun run(mirror: Boolean = true): BothRun.Outcome {
            clock += 60_000
            return BothRun(phoneSide, computerSide, memory, mirror, "phone 2026-12-31", { clock }, { false }).run()
        }

        fun texts() = phone.mapValues { it.value.first }

        /** Everything there is to be found anywhere. */
        fun all() = (phone.values.map { it.first } + computer.values + asidePhone + asideComputer).toSet()
    }

    @Test fun `what is new on either side crosses, and nothing crosses twice`() {
        val w = World()
        w.onPhone("a/one.txt", "1")
        w.onPhone("empty", "")
        w.computer["two.txt"] = "22"
        w.computer["b/none"] = ""
        val out = w.run()
        assertEquals(w.computer.toMap(), w.texts())
        assertEquals(4, w.phone.size)
        assertEquals(2 to 2, out.sent to out.received)
        assertNull(out.note)
        val before = w.crossed
        assertEquals(BothRun.Outcome(), w.run())
        assertEquals(before, w.crossed)
    }

    @Test fun `a change on one side replaces the other's, which is put aside`() {
        val w = World()
        w.onPhone("a", "old a")
        w.onPhone("b", "old b")
        w.run()
        w.onPhone("a", "new a")
        w.computer["b"] = "new b"
        w.run()
        assertEquals(mapOf("a" to "new a", "b" to "new b"), w.texts())
        assertEquals(w.computer.toMap(), w.texts())
        assertEquals(listOf("old b"), w.asidePhone)
        assertEquals(listOf("old a"), w.asideComputer)
    }

    @Test fun `a file changed on both sides is kept twice on both`() {
        val w = World()
        w.onPhone("d/plan.txt", "start")
        w.run()
        w.onPhone("d/plan.txt", "phone's")
        w.computer["d/plan.txt"] = "computer's"
        val out = w.run()
        assertEquals(1, out.keptBoth)
        val both = mapOf("d/plan.txt" to "computer's", "d/plan (phone 2026-12-31).txt" to "phone's")
        assertEquals(both, w.texts())
        assertEquals(both, w.computer.toMap())
        w.run()
        assertEquals("and no more after", both, w.texts())
    }

    @Test fun `the same change on both sides is no conflict`() {
        val w = World()
        w.onPhone("a", "x")
        w.run()
        w.onPhone("a", "y")
        w.computer["a"] = "y"
        assertEquals(0, w.run().keptBoth)
        assertEquals(mapOf("a" to "y"), w.texts())
    }

    @Test fun `a folder that both had already is compared, not sent again`() {
        val w = World()
        w.onPhone("same", "1")
        w.onPhone("other", "phone's")
        w.computer["same"] = "1"
        w.computer["other"] = "computer's"
        w.run()
        assertEquals("one each way", 2, w.crossed)
        assertEquals(3, w.phone.size)
        assertEquals(w.computer.toMap(), w.texts())
    }

    @Test fun `deletions pass on only when mirrored, and what goes is put aside`() {
        val w = World()
        listOf("a", "b", "c", "d", "e", "f").forEach { w.onPhone(it, "text $it") }
        w.run()
        w.phone.remove("a")
        w.computer.remove("b")
        w.run(mirror = false)
        assertTrue("a" in w.computer && "a" !in w.phone)
        assertTrue("b" in w.phone && "b" !in w.computer)
        w.deletes = false
        w.run()
        assertTrue("the computer does not allow it", "a" in w.computer)
        assertFalse("b" in w.phone)
        w.deletes = true
        w.run()
        assertFalse("a" in w.computer)
        assertEquals(listOf("text b"), w.asidePhone)
        assertEquals(listOf("text a"), w.asideComputer)
        w.run()
        assertEquals(setOf("c", "d", "e", "f"), w.record.keys)
    }

    @Test fun `a change wins over a deletion`() {
        val w = World()
        listOf("a", "b", "c", "d", "e").forEach { w.onPhone(it, "text $it") }
        w.run()
        w.phone.remove("a")
        w.computer["a"] = "still used"
        w.computer.remove("b")
        w.onPhone("b", "used too")
        w.run()
        assertEquals("still used", w.texts()["a"])
        assertEquals("used too", w.computer["b"])
    }

    @Test fun `a side that is empty, gone or read in part deletes nothing`() {
        val w = World()
        (1..9).forEach { w.onPhone("f$it", "text $it") }
        w.run()
        val phone = w.phone.toMap()
        val computer = w.computer.toMap()

        w.phone.clear()
        assertEquals(BothRun.Note.MANY_GONE, w.run().note)
        assertEquals(computer, w.computer.toMap())
        w.phone.putAll(phone)

        w.phone.remove("f1")
        w.phoneWhole = false
        w.run()
        assertEquals(computer, w.computer.toMap())
        w.phone["f1"] = phone.getValue("f1")
        w.phoneWhole = true

        (1..6).forEach { w.computer.remove("f$it") }
        assertEquals(BothRun.Note.MANY_GONE, w.run().note)
        assertEquals(9, w.phone.size)
        w.computerWhole = false
        w.run()
        assertEquals(9, w.phone.size)
        w.computerWhole = true

        w.computer.clear()
        w.there = false
        assertEquals(BothRun.Note.NOT_THERE, w.run().note)
        assertEquals(9, w.phone.size)
        assertTrue("nor is it filled again", w.computer.isEmpty())
    }

    /** Six files, the same on both. */
    private fun six() = World().also { w ->
        listOf("a", "b", "c", "d", "e", "f").forEach { w.onPhone(it, "text $it") }
        w.run()
    }

    @Test fun `a file deleted and brought back stays, on whichever side`() {
        val w = six()
        val a = w.phone.remove("a")!!
        w.run()
        assertFalse("a" in w.computer)
        // From the phone's trash: the same words, the same date.
        w.phone["a"] = a
        w.run()
        assertEquals("text a", w.computer["a"])
        assertEquals(a, w.phone["a"])

        w.computer.remove("b")
        w.run()
        assertFalse("b" in w.phone)
        w.computer["b"] = "text b"
        w.run()
        assertEquals("text b", w.texts()["b"])
    }

    @Test fun `a deletion that was asked for and never answered takes nothing back`() {
        val w = six()
        val a = w.phone.remove("a")!!
        // The computer deletes it, and the run is killed before it knows.
        w.stepsLeft = 2
        try {
            w.run()
            fail("not killed")
        } catch (_: Killed) {
        }
        w.stepsLeft = Int.MAX_VALUE
        w.computer.remove("a")
        w.phone["a"] = a
        w.run()
        assertTrue("a" in w.phone && "a" in w.computer)
        // One the computer did not do is asked for again.
        w.phone.remove("c")
        w.deaf = true
        assertEquals(0, w.run().removed)
        w.deaf = false
        assertEquals(1, w.run().removed)
        assertFalse("c" in w.computer)
    }

    @Test fun `no room on the phone is no conflict`() {
        val w = six()
        w.computer["a"] = "newer"
        w.full = true
        assertEquals(1, w.run().failed)
        w.full = false
        assertEquals(0, w.run().keptBoth)
        assertEquals("newer", w.texts()["a"])
        assertEquals(6, w.phone.size)
    }

    @Test fun `an empty file is known there only once it is`() {
        val w = six()
        w.onPhone("none", "")
        w.deaf = true
        assertEquals(1, w.run().failed)
        w.deaf = false
        w.run()
        assertEquals("", w.computer["none"])
        assertTrue("none" in w.phone)
        // One emptied this moment, there, may be half written.
        w.computer["a"] = ""
        w.unknown += "a"
        assertEquals(1, w.run().waiting)
        assertEquals("text a", w.texts()["a"])
    }

    @Test fun `Windows' own files and a folder with a file's name cross nothing`() {
        val w = six()
        w.onPhone("d2/Thumbs.db", "x")
        w.emptyFolders += "g"
        w.computer["g"] = "a file"
        val before = w.crossed
        assertEquals(BothRun.Note.NAMES, w.run().note)
        assertEquals(before, w.crossed)
        w.run()
        assertTrue("d2/Thumbs.db" in w.phone)
    }

    @Test fun `a file being written is left for the next run`() {
        val w = World()
        w.onPhone("a", "old")
        w.run()
        w.computer["a"] = "half"
        w.unknown += "a"
        assertEquals(1, w.run().waiting)
        assertEquals(mapOf("a" to "old"), w.texts())
        w.unknown.clear()
        w.computer["a"] = "whole"
        w.run()
        assertEquals(mapOf("a" to "whole"), w.texts())
    }

    @Test fun `names that differ only by case are left alone`() {
        val w = World()
        w.onPhone("Photo.jpg", "p")
        w.computer["photo.JPG"] = "c"
        w.computer["dir/x"] = "x"
        w.onPhone("dir", "a file here")
        w.onPhone("fine", "f")
        assertEquals(BothRun.Note.NAMES, w.run().note)
        assertEquals(setOf("photo.JPG", "dir/x", "fine"), w.computer.keys)
        assertEquals(setOf("Photo.jpg", "dir", "fine"), w.phone.keys)
    }

    @Test fun `a file changed as it was read is read again, however long it took to cross`() {
        val w = World()
        w.onPhone("a", "one")
        w.takes = 60_000
        // Just saved when the run begins: a second save may have the same date.
        val saved = w.clock + 60_000
        w.phone["a"] = "one" to saved
        w.run()
        assertEquals("one", w.computer["a"])
        w.phone["a"] = "two" to saved
        w.run()
        assertEquals("two", w.computer["a"])
    }

    @Test fun `a deletion the computer cannot vouch for is not forgotten`() {
        val w = six()
        w.phone.remove("a")
        w.blind = true
        w.deaf = true
        assertEquals(0, w.run().removed)
        assertTrue("or it would come back", w.record.getValue("a").asked)
        w.blind = false
        w.unseen.clear()
        w.deaf = false
        assertEquals(1, w.run().removed)
        assertFalse("a" in w.computer || "a" in w.phone)
    }

    @Test fun `the other name of a file changed on both sides is not a folder's`() {
        val w = World()
        w.onPhone("d/plan", "phone's")
        w.computer["d/plan"] = "computer's"
        w.computer["d/plan (phone 2026-12-31)/x"] = "in a folder there"
        w.emptyFolders += "d/plan (phone 2026-12-31 2)"
        w.run()
        assertEquals("phone's", w.computer["d/plan (phone 2026-12-31 3)"])
        assertEquals("computer's", w.texts()["d/plan"])
    }

    @Test fun `what fails to come is told apart from what fails to go`() {
        val w = World()
        w.onPhone("mine", "1")
        w.computer["theirs"] = "2"
        w.full = true
        val out = w.run()
        assertEquals(listOf(1, 0, 1, 1), listOf(out.sent, out.received, out.failed, out.failedToCome))
        w.full = false
        w.computer["none"] = ""
        assertEquals("one of no bytes too", listOf(2, 2), w.run().let { listOf(it.received, it.begunToCome) })
    }

    /**
     * Thousands of random days: edits, deletions and new files on both
     * sides, also in the middle of a run, and runs killed at any step.
     * Whatever was ever written and not deleted or replaced by the person
     * is somewhere, and once left in peace both sides are the same.
     */
    @Test fun `nothing is ever lost, whatever happens and wherever a run is cut`() {
        for (seed in 0 until 3_000) {
            val random = Random(seed.toLong())
            val w = World()
            var made = 0
            val alive = mutableSetOf<String>()
            val names = listOf("a", "b.txt", "d/a", "d/b", "e/f/g")
            // What a person deleted, for bringing back as it was.
            val trash = mutableMapOf<String, Pair<String, Long>>()

            fun edit() {
                val key = names[random.nextInt(names.size)]
                trash[key]?.takeIf { key !in w.phone && random.nextInt(3) == 0 }?.let {
                    w.phone[key] = it
                    alive += it.first
                    return
                }
                // Now and then a file of nothing.
                val text = if (random.nextInt(12) == 0) "" else "text ${made++}"
                if (random.nextBoolean()) {
                    val old = w.phone[key]?.first
                    if (random.nextInt(4) == 0) w.phone.remove(key)?.let { trash[key] = it } else { w.onPhone(key, text); alive += text }
                    // Its own words are gone by the person's hand, unless the other side still has them.
                    if (old != null) alive -= old
                } else {
                    val old = w.computer[key]
                    if (random.nextInt(4) == 0) w.computer.remove(key) else { w.computer[key] = text; alive += text }
                    if (old != null) alive -= old
                }
            }
            try {
                repeat(6) {
                    repeat(random.nextInt(4)) { edit() }
                    w.stepsLeft = if (random.nextInt(3) == 0) random.nextInt(12) else Int.MAX_VALUE
                    w.meanwhile = { if (random.nextInt(10) == 0) edit() }
                    w.full = random.nextInt(8) == 0
                    w.deaf = random.nextInt(8) == 0
                    try {
                        w.run(mirror = random.nextBoolean())
                    } catch (_: Killed) {
                    }
                    w.meanwhile = {}
                    val lost = alive - w.all()
                    if (lost.isNotEmpty()) fail("seed $seed, round $it: lost $lost")
                }
                w.stepsLeft = Int.MAX_VALUE
                w.full = false
                w.deaf = false
                repeat(3) { w.run(mirror = true) }
                // What was deleted while too much was gone stays, on one side.
                val both = w.phone.keys.intersect(w.computer.keys)
                both.forEach { assertEquals("seed $seed: $it", w.computer[it], w.texts()[it]) }
                val before = w.crossed
                w.run()
                assertEquals("seed $seed: at rest", before, w.crossed)
            } catch (e: RuntimeException) {
                throw AssertionError("seed $seed", e)
            }
        }
    }

    private companion object {
        fun sha(text: String) = Sha.of(text.byteInputStream())
    }
}
