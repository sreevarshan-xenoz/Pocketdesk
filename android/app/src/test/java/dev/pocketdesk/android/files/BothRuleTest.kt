package dev.pocketdesk.android.files

import dev.pocketdesk.android.service.FolderWalk
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BothRuleTest {
    private val sha = "a".repeat(64)

    @Test fun `the computer's list is read, and what this phone could not have is left alone`() {
        val text = "pocketdesk-kept\t1\t1\t0\t1\n$sha\t3\t5\ta b/c.txt\n-\t4\t6\td\n!\t0\t0\tlink\n-\t1\t1\t../x\n-\t1\t1\t.h/x\n"
        val listing = BothRule.listing(text)!!
        assertTrue(listing.there && !listing.whole && listing.deletes)
        assertEquals(mapOf("a b/c.txt" to BothRule.There(3, 5, sha), "d" to BothRule.There(4, 6, null)), listing.files)
        assertEquals(listOf("link", "../x", ".h/x"), listing.left)
        assertNull(BothRule.listing(""))
        assertNull(BothRule.listing("pocketdesk-kept\t2\t1\t1\t1\n"))
        assertNull("cut short", BothRule.listing("pocketdesk-kept\t1\t1\t1\t1\n$sha\t3\n"))
    }

    @Test fun `a record is of one computer`() {
        val record = mapOf("a/b" to BothRule.Base(KeptRule.Mark(1, 2), sha), "c d" to BothRule.Base(KeptRule.Mark(0, 0), BothRule.EMPTY_SHA, asked = true))
        val text = BothRule.write("pc", record)
        assertEquals(record, BothRule.read(text, "pc"))
        assertEquals(emptyMap<String, BothRule.Base>(), BothRule.read(text, "other"))
        assertEquals(emptyMap<String, BothRule.Base>(), BothRule.read("", "pc"))
    }

    @Test fun `a file changed just now is not trusted by its date`() {
        val file = FolderWalk.File("1", listOf("a"), 3, 10_000)
        assertEquals(0, BothRule.mark(file, 11_000).modified)
        assertEquals(10_000, BothRule.mark(file, 20_000).modified)
        assertEquals("a date of its own", 10_000, BothRule.mark(file, 5_000).modified)
        assertFalse(BothRule.isAsMarked(KeptRule.Mark(3, 0), file.copy(modified = 0)))
        assertTrue(BothRule.isAsMarked(KeptRule.Mark(3, 10_000), file))
    }

    @Test fun `the other name keeps the ending and fits a disk`() {
        assertEquals("a (phone).txt", BothRule.otherName("a.txt", "phone") { false })
        assertEquals("a (phone 2).txt", BothRule.otherName("a.txt", "phone") { it == "a (phone).txt" })
        assertEquals("notes (phone)", BothRule.otherName("notes", "phone") { false })
        val long = BothRule.otherName("ற".repeat(83) + ".txt", "phone") { false }!!
        assertTrue(long.toByteArray().size <= 250 && long.endsWith(" (phone).txt"))
        val pairs = BothRule.otherName("😀".repeat(62) + ".txt", "phone") { false }!!
        assertTrue(FolderWalk.sendable(pairs) && !pairs.contains('?'))
        assertEquals(pairs, String(pairs.toByteArray()))
    }

    @Test fun `a name above blocks what is below it`() {
        val blocked = BothRule.blocked(listOf("Docs/a", "docs/b", "x/y", "x", "ok/z", "caf\u00e9", "cafe\u0301"), listOf("l"))
        assertTrue("one name written two ways", BothRule.isBlocked("caf\u00e9", blocked))
        assertTrue(BothRule.isBlocked("Docs/a", blocked))
        assertTrue(BothRule.isBlocked("docs/new", blocked))
        assertTrue(BothRule.isBlocked("x/y", blocked) && BothRule.isBlocked("x", blocked))
        assertTrue(BothRule.isBlocked("l/deep/er", blocked))
        assertFalse(BothRule.isBlocked("ok/z", blocked))
        assertFalse(BothRule.isBlocked("lx", blocked))
    }
}
