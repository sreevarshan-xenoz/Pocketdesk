package dev.pocketdesk.android.files

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.time.LocalDate

class BothPhoneTest {
    private lateinit var temp: File
    private val sha = "a".repeat(64)

    @Before fun before() {
        temp = Files.createTempDirectory("both-memory").toFile()
    }

    @After fun after() {
        temp.deleteRecursively()
    }

    @Test fun `only days this app wrote are let go of, the oldest first`() {
        val today = LocalDate.of(2026, 12, 31)
        val days = listOf("2026-12-31", "2026-11-30", "2026-12-20", "2026-12-01", "mine", "2026-1-1", "20261101")
        assertEquals(listOf("2026-11-30"), BothPhone.clearable(days, today) { 10 })
        val half = BothPhone.KEEP_BYTES / 2 + 1
        assertEquals(listOf("2026-11-30", "2026-12-01", "2026-12-20"), BothPhone.clearable(days, today) { half })
        val last = listOf("2026-12-31", "2026-12-30", "2026-12-24")
        assertEquals("the last days stay", emptyList<String>(), BothPhone.clearable(last, today) { Long.MAX_VALUE / 8 })
    }

    @Test fun `a file on its way in is known by its name alone`() {
        assertTrue(BothPhone.isArriving(".pocketdesk-new-0123456789abcdef"))
        assertFalse(BothPhone.isArriving(".pocketdesk-new-notes"))
        assertFalse(BothPhone.isArriving("pocketdesk-new-0123456789abcdef"))
    }

    @Test fun `what is open stays open until the record is kept`() {
        val memory = BothMemory(temp, "id", "pc")
        assertEquals(emptyMap<String, BothRule.Base>(), memory.load())
        val record = mapOf("a" to BothRule.Base(KeptRule.Mark(1, 2), sha))
        memory.save(record)
        assertTrue(memory.open("a") && memory.open("d/b c"))
        assertEquals(setOf("a", "d/b c"), BothMemory(temp, "id", "pc").opened())
        assertEquals(record, BothMemory(temp, "id", "pc").load())
        assertEquals("its date is not to be trusted", KeptRule.Mark(1, 0), memory.left().getValue("a").mark)
        memory.save(record)
        assertEquals(emptySet<String>(), memory.opened())
        assertEquals(record, memory.left())
        val other = BothMemory(temp, "id", "other")
        assertEquals("another computer knows nothing", emptyMap<String, BothRule.Base>(), other.load())
        other.save(emptyMap())
        assertEquals("nor does it take away what this one does", record, memory.load())
        memory.clear()
        assertEquals(emptyMap<String, BothRule.Base>(), memory.load())
    }

    @Test fun `what a date does not tell is kept for the next copy, until the folder is forgotten`() {
        val memory = BothMemory(temp, "id", "pc")
        val new = "new" to BothRule.Base(KeptRule.Mark(3, 0), sha)
        memory.saveUnsure(mapOf("dated" to BothRule.Base(KeptRule.Mark(1, 2), sha), new))
        assertEquals(mapOf(new), BothMemory(temp, "id", "pc").unsure())
        assertEquals(emptyMap<String, BothRule.Base>(), BothMemory(temp, "id", "other").unsure())
        memory.clear()
        assertEquals(emptyMap<String, BothRule.Base>(), memory.unsure())
    }

    @Test fun `a file has room when each storage has it, twice where both are one`() {
        assertTrue(BothPhone.roomFor(size = 10, own = 25, there = 25, same = true, left = 5))
        assertFalse(BothPhone.roomFor(size = 10, own = 24, there = 24, same = true, left = 5))
        assertTrue(BothPhone.roomFor(size = 10, own = 15, there = 15, same = false, left = 5))
        assertFalse("no room on the card", BothPhone.roomFor(size = 10, own = 99, there = 14, same = false, left = 5))
        assertFalse("nor in the app's own", BothPhone.roomFor(size = 10, own = 14, there = 99, same = false, left = 5))
        assertTrue("not told", BothPhone.roomFor(size = 10, own = 15, there = null, same = false, left = 5))
    }

    @Test fun `a download goes on only for the same file as it was`() {
        val memory = BothMemory(temp, "id", "pc")
        val there = BothRule.There(5, 6, null)
        assertEquals(memory.source("a", there), memory.source("a", there.copy(sha = sha)))
        assertFalse(memory.source("a", there) == memory.source("a", there.copy(modified = 7)))
        assertFalse(memory.source("a", there) == memory.source("b", there))
        assertEquals(32, memory.source("a", there).length)
    }
}
