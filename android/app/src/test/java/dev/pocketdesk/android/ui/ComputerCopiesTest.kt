package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class ComputerCopiesTest {
    @Test
    fun `the computer's copies are read, each once and with its place`() {
        val json = """{"ok":true,"any":true,"entries":[
            {"id":"a","text":"one","more":false,"from":"computer","at":1700000000},
            {"id":"b","text":"two","more":true,"from":"you"},
            {"id":"c","text":"three","from":"elsewhere","at":5},
            {"id":"a","text":"one"},{"id":"","text":"x"},{"id":"d","text":" "},3]}"""
        val copies = listOf(
            ComputerCopy("a", "one", more = false, ComputerCopy.From.COMPUTER, 1700000000),
            ComputerCopy("b", "two", more = true, ComputerCopy.From.THIS_PHONE, 0),
            ComputerCopy("c", "three", more = false, ComputerCopy.From.ANOTHER, 5),
        )
        assertEquals(CopiesReply.Listed(copies, any = true), CopiesReply.read(json))
        assertEquals(CopiesReply.Listed(emptyList(), any = false), CopiesReply.read("""{"ok":true,"entries":[]}"""))
    }

    @Test
    fun `other answers are told apart`() {
        assertEquals(CopiesReply.Whole(" a\nb", cut = true), CopiesReply.read("""{"ok":true,"text":" a\nb","cut":true}"""))
        assertEquals(CopiesReply.Put, CopiesReply.read("""{"ok":true,"put":true}"""))
        assertEquals(CopiesReply.Off, CopiesReply.read("""{"ok":false,"off":true}"""))
        assertEquals(CopiesReply.Silent, CopiesReply.read("""{"silent":true}"""))
        assertEquals(CopiesReply.Refused("busy"), CopiesReply.read("""{"ok":false,"error":"busy"}"""))
        assertEquals(CopiesReply.Refused(null), CopiesReply.read("?"))
    }
}
