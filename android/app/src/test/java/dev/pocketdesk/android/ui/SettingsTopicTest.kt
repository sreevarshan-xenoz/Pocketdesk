package dev.pocketdesk.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class SettingsTopicTest {
    private fun drawn(open: SettingsTopic?, query: String) =
        SettingsTopic.entries.filter { SettingsTopic.rowsDrawn(it, open, query) }

    @Test
    fun `the list of topics draws no rows`() = assertEquals(emptyList<SettingsTopic>(), drawn(null, " "))

    @Test
    fun `a page draws its own rows only`() =
        assertEquals(listOf(SettingsTopic.INPUT), drawn(SettingsTopic.INPUT, ""))

    @Test
    fun `a search goes through every topic, whatever page was open`() {
        assertEquals(SettingsTopic.entries, drawn(null, "ring"))
        assertEquals(SettingsTopic.entries, drawn(SettingsTopic.WAKE, "ring"))
    }

    @Test
    fun `each topic has a name, words and an icon of its own`() {
        assertEquals(SettingsTopic.entries.size, SettingsTopic.entries.map { it.label }.toSet().size)
        assertEquals(SettingsTopic.entries.size, SettingsTopic.entries.map { it.hint }.toSet().size)
        assertEquals(SettingsTopic.entries.size, SettingsTopic.entries.map { it.icon }.toSet().size)
    }
}
