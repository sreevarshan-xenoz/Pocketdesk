package dev.pocketdesk.android.ui

import java.time.ZoneId
import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Test

class PowerLaterTest {
    @Test
    fun `a plan, none, refused with why, and no word`() {
        assertEquals(
            PowerLaterReply.Now(PowerPlan(PowerAction.SHUT_DOWN, 1_800)),
            PowerLaterReply.read("""{"ok":true,"plan":{"action":"shutdown","in_secs":1800}}"""),
        )
        assertEquals(PowerLaterReply.Now(null), PowerLaterReply.read("""{"ok":true,"plan":null}"""))
        assertEquals(PowerLaterReply.Refused("no"), PowerLaterReply.read("""{"ok":false,"error":"no","plan":null}"""))
        assertEquals(PowerLaterReply.Silent, PowerLaterReply.read("""{"silent":true}"""))
        assertEquals(PowerLaterReply.Refused(null), PowerLaterReply.read("nonsense"))
    }

    @Test
    fun `no word is asked about once more, any other is taken`() {
        val now = PowerLaterReply.Now(PowerPlan(PowerAction.SLEEP, 60))
        assertEquals(now, PowerLaterReply.Silent.orLook { now })
        assertEquals(PowerLaterReply.Silent, PowerLaterReply.Silent.orLook { PowerLaterReply.Silent })
        assertEquals(now, now.orLook { error("not asked") })
    }

    private fun at(text: String, zone: String = "Europe/Madrid") =
        ZonedDateTime.of(java.time.LocalDateTime.parse(text), ZoneId.of(zone))

    @Test
    fun `a time still to come is today, one gone by tomorrow`() {
        val now = at("2026-06-10T22:00:30")
        assertEquals(89 * 60 + 30, PowerLaterTime.until(now, 23, 30))
        assertEquals("a second begun counts", 5_370, PowerLaterTime.until(now.plusNanos(1), 23, 30))
        assertEquals(9 * 3_600 - 30, PowerLaterTime.until(now, 7, 0))
        assertEquals(86_400 - 30, PowerLaterTime.until(now, 22, 0))
        // Half a minute away is too soon to warn of: the next day's.
        assertEquals(86_400 + 30, PowerLaterTime.until(now, 22, 1))
    }

    @Test
    fun `the night the clocks change is counted as long as it is`() {
        // 25 October 2026: 3:00 becomes 2:00, so seven o'clock is nine hours off.
        assertEquals(9 * 3_600, PowerLaterTime.until(at("2026-10-24T23:00:00"), 7, 0))
        // 29 March 2026: 2:00 becomes 3:00.
        assertEquals(7 * 3_600, PowerLaterTime.until(at("2026-03-28T23:00:00"), 7, 0))
        // At that very minute, the day after: an hour more than a day.
        assertEquals(25 * 3_600, PowerLaterTime.until(at("2026-10-24T23:00:00"), 23, 0))
    }
}
