package dev.pocketdesk.android.print

import dev.pocketdesk.android.HostStore
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class ComputerPrintersTest {
    @Test
    fun `the printers are read, each once`() {
        val said = """{"ok":true,"printers":[
            {"id":"Office_HP","name":" Office HP ","default":true,"colour":true,"both_sides":true,"papers":["a4","letter"]},
            {"id":"Office_HP","name":"again"}, {"name":"no id"}, {"id":"Plain","name":"","colour":null}, {"id":"Grey","colour":false}, 7]}"""
        assertEquals(
            listOf(
                ComputerPrinter("Office_HP", "Office HP", colour = true, bothSides = true, papers = listOf("a4", "letter")),
                ComputerPrinter("Plain", "Plain", colour = true, bothSides = false, papers = emptyList()),
                ComputerPrinter("Grey", "Grey", colour = false, bothSides = false, papers = emptyList()),
            ),
            ComputerPrinters.read(said),
        )
        assertEquals(emptyList<ComputerPrinter>(), ComputerPrinters.read("""{"ok":true,"printers":[]}"""))
        listOf("""{"silent":true}""", """{"ok":false,"off":true}""", "what").forEach { assertNull(it, ComputerPrinters.read(it)) }
    }

    @Test
    fun `a printer is found again after its computer's address changed`() {
        val ids = mapOf("192.0.2.7" to "desk-id")
        val before = HostStore.Host("192.0.2.4", 4716)
        val after = HostStore.Host("192.0.2.7", 4716)
        val unknown = HostStore.Host("192.0.2.9", 4716)
        val remembered = ComputerPrinters.localId(ComputerPrinters.name(before) { "desk-id" }, "HP #2")
        assertEquals("desk-id" to "HP #2", ComputerPrinters.parts(remembered))
        assertEquals(after, ComputerPrinters.host("desk-id", listOf(unknown, after), ids::get))
        // One whose own id is not known goes by its address.
        assertEquals("192.0.2.9", ComputerPrinters.name(unknown, ids::get))
        assertEquals(unknown, ComputerPrinters.host("192.0.2.9", listOf(after, unknown), ids::get))
        assertNull(ComputerPrinters.host("gone", listOf(after, unknown), ids::get))
        listOf("", "\nx", "x\n", "x").forEach { assertNull(ComputerPrinters.parts(it)) }
    }

    @Test
    fun `an ask holds its bounds and leaves out a paper not picked`() {
        val ask = PrintAsk("P", "A \"b\"", copies = 0, colour = false, sides = PrintAsk.Sides.LONG, paper = null)
        val said = JSONObject(ask.json())
        assertEquals("A \"b\"", said.getString("title"))
        assertEquals(1, said.getInt("copies"))
        assertEquals("long", said.getString("sides"))
        assertFalse(said.getBoolean("colour"))
        assertFalse(said.has("paper"))
        // Not fewer in silence: the computer refuses them.
        assertEquals(500, JSONObject(ask.copy(copies = 500, paper = "a4").json()).getInt("copies"))
    }

    @Test
    fun `a printer that told of no paper gets the two most used`() {
        assertEquals(listOf("a3"), ComputerPrinters.papers(listOf("a3"), "US"))
        assertEquals(listOf("letter", "a4"), ComputerPrinters.papers(emptyList(), "us"))
        assertEquals(listOf("a4", "letter"), ComputerPrinters.papers(emptyList(), "IN"))
    }
}
