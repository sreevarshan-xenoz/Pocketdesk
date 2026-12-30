package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class OpenProgramsTest {
    private val firefox = MenuProgram("firefox.desktop", "Firefox", "Web Browser")
    private val files = MenuProgram("nautilus", "Files", "")
    private val filezilla = MenuProgram("fz", "The FileZilla", "")

    @Test
    fun `the computer's programs are read, each once`() {
        val json = """{"ok":true,"programs":[
            {"id":"firefox.desktop","name":"Firefox","about":"Web Browser"},
            {"id":"nautilus","name":"Files"},{"id":"nautilus","name":"Files"},
            {"id":"","name":"x"},{"id":"y","name":" "},3]}"""
        assertEquals(OpenReply.Listed(listOf(firefox, files)), OpenReply.read(json))
        assertEquals(OpenReply.Listed(emptyList()), OpenReply.read("""{"ok":true,"programs":[]}"""))
    }

    @Test
    fun `other answers are told apart`() {
        assertEquals(OpenReply.Opened("Firefox"), OpenReply.read("""{"ok":true,"opened":"Firefox"}"""))
        assertEquals(OpenReply.Off, OpenReply.read("""{"ok":false,"off":true}"""))
        assertEquals(OpenReply.Silent, OpenReply.read("""{"silent":true}"""))
        assertEquals(OpenReply.Refused("locked"), OpenReply.read("""{"ok":false,"error":"locked"}"""))
        assertEquals(OpenReply.Refused(null), OpenReply.read("nonsense"))
    }

    @Test
    fun `a search fits every word, names that start with it first`() {
        val all = listOf(firefox, filezilla, files)
        assertEquals(all, OpenReply.fitting(all, "  "))
        assertEquals(listOf(files, filezilla), OpenReply.fitting(all, "FILE"))
        assertEquals(listOf(firefox), OpenReply.fitting(all, "browser fire"))
        assertEquals(emptyList<MenuProgram>(), OpenReply.fitting(all, "file fire"))
        val cafe = MenuProgram("c", "Café", "")
        assertEquals(listOf(cafe), OpenReply.fitting(listOf(cafe), "cafe"))
    }
}
