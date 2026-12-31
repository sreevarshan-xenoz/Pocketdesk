package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FirstStepsTest {
    @Test
    fun onlyAPhoneThatHadNoComputerIsNew() {
        assertEquals(emptySet<FirstSteps.Step>(), FirstSteps.done(FirstSteps.begun(null, hasSaved = false)))
        assertNull(FirstSteps.done(FirstSteps.begun(null, hasSaved = true)))
        assertNull("settled once", FirstSteps.begun("on", hasSaved = true))
        assertNull("settled once", FirstSteps.begun(FirstSteps.OFF, hasSaved = false))
    }

    @Test
    fun stepsAreTickedInAnyOrder() {
        val file = FirstSteps.with("on", FirstSteps.Step.FILE)
        assertEquals(setOf(FirstSteps.Step.FILE), FirstSteps.done(file))
        assertEquals(FirstSteps.Step.SCREEN, FirstSteps.next(FirstSteps.done(file)!!))
        assertNull("once", FirstSteps.with(file, FirstSteps.Step.FILE))
        val both = FirstSteps.done(FirstSteps.with(file, FirstSteps.Step.SCREEN))!!
        assertNull(FirstSteps.next(both))
    }

    @Test
    fun nothingIsKeptOfStepsNotShown() {
        assertNull(FirstSteps.with(null, FirstSteps.Step.FILE))
        assertNull(FirstSteps.with(FirstSteps.OFF, FirstSteps.Step.SCREEN))
        assertNull(FirstSteps.done(null))
        assertNull(FirstSteps.done("something else"))
    }

    @Test
    fun aDeviceIsToldOnlyOfWhatItCanDo() {
        val all = Feature.Group.entries.flatMap { Feature.of(it, camera = true, phoneSound = true) }
        assertEquals(Feature.entries, all)
        val tv = Feature.Group.entries.flatMap { Feature.of(it, camera = false, phoneSound = false) }
        assertFalse(tv.any { it == Feature.SCAN || it == Feature.CAMERA || it == Feature.PHONE_SOUND })
        assertTrue(tv.size == all.size - 3)
    }
}
