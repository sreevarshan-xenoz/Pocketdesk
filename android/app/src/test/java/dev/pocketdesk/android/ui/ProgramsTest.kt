package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class ProgramsTest {
    @Test
    fun theProgramsAreReadInTheirOrder() {
        val said = """{"ok":true,"programs":[
            {"id":"a","name":"Game","cpu":0.4,"memory":1024,"stuck":true},
            {"id":"b","name":"Browser","cpu":41.6,"memory":2048,"stuck":false},
            {"id":"b","name":"Again","cpu":1,"memory":1},
            {"name":"No id"}, 7]}"""
        assertEquals(
            ProgramsReply.Listed(
                listOf(
                    Program("a", "Game", 0, 1024, stuck = true),
                    Program("b", "Browser", 42, 2048, stuck = false),
                ),
            ),
            ProgramsReply.read(said),
        )
    }

    @Test
    fun oneAskedToCloseIsGoneOrStillOpen() {
        assertEquals(ProgramsReply.Ended(open = false), ProgramsReply.read("""{"ok":true,"open":false}"""))
        assertEquals(ProgramsReply.Ended(open = true), ProgramsReply.read("""{"ok":true,"open":true}"""))
    }

    @Test
    fun aRefusalAnOffSwitchAndSilenceAreEachTheirOwn() {
        assertEquals(ProgramsReply.Refused("no"), ProgramsReply.read("""{"ok":false,"error":"no"}"""))
        assertEquals(ProgramsReply.Off, ProgramsReply.read("""{"ok":false,"off":true}"""))
        assertEquals(ProgramsReply.Silent, ProgramsReply.read("""{"silent":true}"""))
        assertEquals(ProgramsReply.Refused(null), ProgramsReply.read("nonsense"))
    }

    @Test
    fun aListStaysWhenOneAskGoesUnanswered() {
        val list = ProgramsReply.Listed(listOf(Program("a", "Game", 1, 1, stuck = false)))
        assertEquals(list, list.then(ProgramsReply.Unreached("away")))
        assertEquals(list, list.then(ProgramsReply.Silent))
        assertEquals(ProgramsReply.Off, list.then(ProgramsReply.Off))
        assertEquals(ProgramsReply.Refused("no"), list.then(ProgramsReply.Refused("no")))
        assertEquals(list, ProgramsReply.Unreached("away").then(list))
    }

    @Test
    fun onlyAComputerThatNeverAnswersIsAskedNoMore() {
        val list = ProgramsReply.Listed(listOf(Program("a", "Game", 1, 1, stuck = false)))
        val twice = Asking().after(ProgramsReply.Silent).after(ProgramsReply.Silent)
        assertEquals(true, twice.goesOn)
        assertEquals(null, twice.reply)
        assertEquals(false, twice.after(ProgramsReply.Silent).goesOn)
        assertEquals(true, twice.after(ProgramsReply.Unreached("away")).goesOn)
        // One that has answered is only busy, however long.
        var known = twice.after(list)
        repeat(9) { known = known.after(ProgramsReply.Silent) }
        assertEquals(true, known.goesOn)
        assertEquals(list, known.reply)
        // What was ended stays away while nothing is heard, and is back once it is listed.
        val ended = known.without("a").after(ProgramsReply.Unreached("away")).after(ProgramsReply.Silent)
        assertEquals(ProgramsReply.Listed(emptyList()), ended.reply)
        assertEquals(list, ended.after(list).reply)
    }
}
