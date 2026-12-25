package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class CommandReplyTest {
    @Test
    fun `what a command said`() {
        assertEquals(
            CommandOutcome.Ran(code = 2, output = "a\n b", errors = "oops", cut = true),
            CommandReply.read("""{"stdout":"a\n b\r\n","stderr":"oops\n","exit_code":2,"truncated":true}"""),
        )
    }

    @Test
    fun `one stopped at the time limit keeps what it had written`() {
        assertEquals(
            CommandOutcome.Ran(code = -1, output = "so far", errors = "", stopped = true),
            CommandReply.read("""{"stdout":"so far","stderr":"Stopped after 60 s","exit_code":-1,"timed_out":true}"""),
        )
    }

    @Test
    fun `one the computer did not run says why`() {
        assertEquals(
            CommandOutcome.Refused("busy"),
            CommandReply.read("""{"stdout":"","stderr":"busy","exit_code":-1,"refused":true}"""),
        )
        assertEquals(CommandOutcome.Refused(null), CommandReply.read(""))
    }
}
