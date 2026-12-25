package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class PowerReplyTest {
    @Test
    fun `done, refused with why, and no word`() {
        assertEquals(PowerOutcome.Done, PowerReply.read("""{"action":"sleep","ok":true}"""))
        assertEquals(
            PowerOutcome.Refused("the computer cannot do that"),
            PowerReply.read("""{"action":"hibernate","ok":false,"error":"the computer cannot do that"}"""),
        )
        assertEquals(PowerOutcome.Silent, PowerReply.read("""{"silent":true}"""))
        assertEquals("unreadable is not done", PowerOutcome.Refused(null), PowerReply.read("nonsense"))
    }

    @Test
    fun `what ends the open programs is asked about first`() {
        assertEquals(
            listOf(PowerAction.RESTART, PowerAction.SHUT_DOWN),
            PowerAction.entries.filter { it.endsPrograms },
        )
    }

    @Test
    fun `the names are the ones the computer knows`() {
        assertEquals(listOf("sleep", "hibernate", "restart", "shutdown"), PowerAction.entries.map { it.wire })
    }
}
