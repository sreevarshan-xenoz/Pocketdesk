package dev.pocketdesk.android.nfc

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NfcTagsTest {
    private val id = "0123456789abcdef0123456789abcdef"

    @Test
    fun `a tag's number is random and read back from its record`() {
        val one = NfcTags.newId()
        assertNotEquals(one, NfcTags.newId())
        assertEquals(one, NfcTags.idOf(one.toByteArray()))
        val others = listOf("", "0", id.uppercase(), id + "0", id.dropLast(1) + "g", "é".repeat(16))
        others.forEach { assertNull(it, NfcTags.idOf(it.toByteArray())) }
    }

    @Test
    fun `the tags are kept as they are`() {
        val tags = listOf(
            NfcTag(id, "192.0.2.4", "desk-id", TagDoes.BUTTON, "Say \"hi\""),
            NfcTag(id.reversed(), "desk.local", null, TagDoes.SLEEP),
        )
        assertEquals(tags, NfcTags.read(NfcTags.write(tags)))
        assertEquals(emptyList<NfcTag>(), NfcTags.read(null))
        assertEquals(emptyList<NfcTag>(), NfcTags.read("{}"))
    }

    @Test
    fun `a tag that does not read is left out`() {
        val bad = listOf(
            """{"id":"x","address":"a","does":"wake"}""",
            """{"id":"$id","address":"","does":"wake"}""",
            """{"id":"$id","address":"a","does":"explode"}""",
            // A button without its label.
            """{"id":"$id","address":"a","does":"button"}""",
            "7",
        )
        bad.forEach { assertTrue(it, NfcTags.read("[$it]").isEmpty()) }
        val good = """{"id":"$id","address":"a","does":"wake"}"""
        assertEquals(1, NfcTags.read("[${bad.joinToString()},$good,$good]").size)
    }

    @Test
    fun `a tag that comes and goes at the phone is one touch`() {
        val last = id to 10_000L
        assertTrue(NfcTags.sameTouch(last, id, 10_500))
        assertFalse(NfcTags.sameTouch(last, id, 10_000 + NfcTags.SAME_TOUCH_MS))
        assertFalse(NfcTags.sameTouch(last, id.reversed(), 10_500))
        assertFalse(NfcTags.sameTouch(null, id, 10_500))
        // The phone restarted: its clock too.
        assertFalse(NfcTags.sameTouch(last, id, 500))
    }
}
