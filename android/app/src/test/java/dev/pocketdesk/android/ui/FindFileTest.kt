package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class FindFileTest {
    @Test
    fun `the computer's answer is read, the best fit first as it sent them`() {
        val json = """{"ok":true,"home":"/home/me","more":true,"part":false,"files":[
            {"name":"plan.odt","path":"/home/me/Work/2026/plan.odt","isDirectory":false,"size":5,"modified":9},
            {"name":"plan.odt","path":"/home/me/Work/2026/plan.odt","isDirectory":false,"size":5,"modified":9},
            {"name":"no path"},
            {"name":"Planning","path":"/home/me/Planning","isDirectory":true}]}"""
        val said = FindReply.read(json) as FindReply.Listed
        assertEquals(listOf("plan.odt", "Planning"), said.found.map { it.name })
        assertEquals(listOf(true, false), listOf(said.more, said.part))
        assertEquals(listOf("Work/2026", ""), said.found.map { RemoteFiles.placeOf(it, said.home) })
    }

    @Test
    fun `off, too old, refused and unreadable are told apart`() {
        assertEquals(FindReply.Off, FindReply.read("""{"ok":false,"off":true}"""))
        assertEquals(FindReply.Silent, FindReply.read("""{"silent":true}"""))
        assertEquals(FindReply.Refused("why"), FindReply.read("""{"ok":false,"error":"why"}"""))
        assertEquals(FindReply.Refused(null), FindReply.read("""{"ok":false}"""))
        assertEquals(FindReply.Refused(null), FindReply.read("not json"))
    }

    @Test
    fun `a place is told as the computer writes it`() {
        fun at(path: String, home: String) =
            RemoteFiles.placeOf(RemoteEntry(path.substringAfterLast('/').substringAfterLast('\\'), path, false, 0, 0), home)
        assertEquals("""Work\2026""", at("""C:\Users\me\Work\2026\a.txt""", """C:\Users\me"""))
        assertEquals("", at("""C:\Users\me\a.txt""", """C:\Users\me\"""))
        assertEquals("/elsewhere", at("/elsewhere/a.txt", "/home/me"))
        assertEquals("/home/me2", at("/home/me2/a.txt", "/home/me"))
    }
}
