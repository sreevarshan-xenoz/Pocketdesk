package dev.pocketdesk.android.stream

import org.junit.Assert.assertEquals
import org.junit.Test

class RecordedTest {
    @Test
    fun `the bridge's word on a recording is read`() {
        assertEquals(
            Recorded(on = true, wants = true, done = 1, ms = 62_000, error = null),
            Recorded.read("""{"on":true,"wants":true,"done":1,"ms":62000,"bytes":9,"error":null}"""),
        )
        assertEquals("full", Recorded.read("""{"on":false,"error":"full"}""").error)
        assertEquals(Recorded(false, false, 0, 0, null), Recorded.read("no"))
    }

    @Test
    fun `the clock counts hours only once there is one`() {
        assertEquals("0:07", Recorded.clock(7_900))
        assertEquals("12:30", Recorded.clock(750_000))
        assertEquals("1:02:03", Recorded.clock(3_723_000))
    }
}
