package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class OpenWindowsTest {
    @Test
    fun `the computer's windows are read, each once and named`() {
        val json = """{"ok":true,"can":["show","close","dance"],"windows":[
            {"id":"0x1","title":"Notes","program":"gedit","minimized":false,"front":true},
            {"id":"0x2","title":" ","program":"kitty","minimized":true},
            {"id":"0x1","title":"Notes","program":"gedit"},
            {"id":"","title":"x"},{"id":"0x3","title":""},7]}"""
        val windows = listOf(
            ComputerWindow("0x1", "Notes", "gedit", minimized = false, front = true),
            ComputerWindow("0x2", "kitty", "kitty", minimized = true, front = false),
        )
        assertEquals(
            WindowsReply.Listed(windows, setOf(WindowAct.SHOW, WindowAct.CLOSE)),
            WindowsReply.read(json),
        )
        assertEquals(WindowsReply.Listed(emptyList(), emptySet()), WindowsReply.read("""{"ok":true,"windows":[]}"""))
    }

    @Test
    fun `other answers are told apart`() {
        assertEquals(WindowsReply.Asked(true), WindowsReply.read("""{"ok":true,"done":true}"""))
        assertEquals(WindowsReply.Asked(false), WindowsReply.read("""{"ok":true,"done":false}"""))
        assertEquals(WindowsReply.Off, WindowsReply.read("""{"ok":false,"off":true}"""))
        assertEquals(WindowsReply.Unsupported, WindowsReply.read("""{"ok":false,"unsupported":true}"""))
        assertEquals(WindowsReply.Silent, WindowsReply.read("""{"silent":true}"""))
        assertEquals(WindowsReply.Refused("locked"), WindowsReply.read("""{"ok":false,"error":"locked"}"""))
        assertEquals(WindowsReply.Refused(null), WindowsReply.read("nonsense"))
    }
}
