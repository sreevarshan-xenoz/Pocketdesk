package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class BrightnessTest {
    @Test
    fun `the screens are read, held to their bounds, each once`() {
        val said = """{"ok":true,"request":"a","screens":[
            {"id":"panel:x","name":"","built_in":true,"percent":0},
            {"id":"ddc:4","name":" U2415 ","built_in":false,"percent":140},
            {"id":"ddc:4","name":"again","percent":5},
            {"name":"no id","percent":5}, 7]}"""
        assertEquals(
            BrightnessReply.Listed(
                listOf(
                    ComputerScreen("panel:x", "", builtIn = true, percent = 1),
                    ComputerScreen("ddc:4", "U2415", builtIn = false, percent = 100),
                ),
            ),
            BrightnessReply.read(said),
        )
        assertEquals(BrightnessReply.Listed(emptyList()), BrightnessReply.read("""{"ok":true,"screens":[]}"""))
    }

    @Test
    fun `every other answer says what came of it`() {
        assertEquals(BrightnessReply.Set(40), BrightnessReply.read("""{"ok":true,"percent":40}"""))
        assertEquals(BrightnessReply.Off, BrightnessReply.read("""{"ok":false,"off":true}"""))
        assertEquals(BrightnessReply.Refused("no"), BrightnessReply.read("""{"ok":false,"error":"no"}"""))
        assertEquals(BrightnessReply.Refused(null), BrightnessReply.read("""{"ok":false}"""))
        assertEquals(BrightnessReply.Silent, BrightnessReply.read("""{"silent":true}"""))
        assertEquals(BrightnessReply.Silent, BrightnessReply.read("""{"ok":false,"unsure":true,"error":"late"}"""))
        assertEquals(BrightnessReply.Refused(null), BrightnessReply.read("nonsense"))
    }
}
