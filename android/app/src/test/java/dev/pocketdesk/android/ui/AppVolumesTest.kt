package dev.pocketdesk.android.ui

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AppVolumesTest {
    @Test
    fun `the programs are read as the computer lists them`() {
        val body = JSONObject(
            """{"ok":true,"apps":[
                {"id":"firefox","name":"Firefox","volume":70,"muted":false,"playing":true},
                {"id":"vlc.exe","volume":170,"muted":true},
                {"id":"firefox","name":"again"},
                {"name":"no id"},
                7
            ]}""",
        )
        assertEquals(
            listOf(
                AppVolume("firefox", "Firefox", 70, muted = false, playing = true),
                AppVolume("vlc.exe", "vlc.exe", 100, muted = true, playing = false),
            ),
            AppVolumes.parse(body),
        )
        assertEquals(emptyList<AppVolume>(), AppVolumes.parse(JSONObject("""{"ok":true,"apps":[]}""")))
    }

    /** An older computer answers an action it does not know with its own volume. */
    @Test
    fun `an older computer lists none`() {
        assertNull(AppVolumes.parse(JSONObject("""{"ok":true,"volume":40,"muted":false,"action":"apps"}""")))
    }

    @Test
    fun `what did not work is told apart`() {
        fun said(text: String) = AppVolumes.answer(Result.success(text))
        assertEquals("vlc", (said("""{"ok":true,"app":"vlc"}""") as AppAnswer.Told).body.getString("app"))
        assertEquals(AppAnswer.Refused("gone"), said("""{"ok":false,"error":"gone"}"""))
        assertEquals(AppAnswer.Refused(null), said("""{"ok":false}"""))
        assertEquals(AppAnswer.Lost(null), said("not json"))
        assertEquals(AppAnswer.Lost("timed out"), AppVolumes.answer(Result.failure(Exception("timed out"))))
    }

    @Test
    fun `a change names its program`() {
        val app = AppVolume("firefox", "Firefox", 70, muted = false, playing = true)
        val volume = AppVolumes.setVolume(app, 130)
        assertEquals("setAppVolume", volume.getString("action"))
        assertEquals("firefox", volume.getString("app"))
        assertEquals(100, volume.getInt("volume"))
        val muted = AppVolumes.setMuted(app, true)
        assertEquals("setAppMuted", muted.getString("action"))
        assertEquals(true, muted.getBoolean("muted"))
    }
}
