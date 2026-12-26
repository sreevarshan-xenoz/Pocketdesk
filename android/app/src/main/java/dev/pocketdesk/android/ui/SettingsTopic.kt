package dev.pocketdesk.android.ui

import androidx.annotation.StringRes
import dev.pocketdesk.android.R

/**
 * Settings' pages: about a hundred rows in one scroll were too many to look
 * through, so Settings opens on this list and each topic is a page of its
 * own. A search still goes through them all.
 */
enum class SettingsTopic(@param:StringRes val label: Int, @param:StringRes val hint: Int, internal val icon: LlGlyph) {
    THIS_PHONE(R.string.settings_this_phone, R.string.settings_this_phone_hint, LlIcons.Phone),
    SESSION(R.string.settings_session, R.string.settings_session_hint, LlIcons.Desktop),
    INPUT(R.string.settings_input, R.string.settings_input_hint, LlIcons.Mouse),
    FILES(R.string.settings_files_links, R.string.settings_files_links_hint, LlIcons.Folder),
    BACKGROUND(R.string.settings_background, R.string.settings_background_hint, LlIcons.History),
    NOTIFICATIONS(R.string.settings_notifications_texts, R.string.settings_notifications_texts_hint, LlIcons.Notifications),
    AUTOMATION(R.string.settings_automation, R.string.settings_automation_hint, LlIcons.Bolt),
    PAIRING(R.string.settings_pairing, R.string.settings_pairing_hint, LlIcons.Lock),
    WAKE(R.string.settings_wake, R.string.settings_wake_hint, LlIcons.Power),
    APPEARANCE(R.string.settings_appearance, R.string.settings_appearance_hint, LlIcons.Sun),
    SYSTEM(R.string.settings_system, R.string.settings_system_hint, LlIcons.Settings),
    ABOUT(R.string.settings_about, R.string.settings_about_hint, LlIcons.Info),
    ;

    companion object {
        /**
         * Whether [topic]'s rows are drawn: on its own page, or in a search,
         * which goes through every topic. The list of topics draws none.
         */
        fun rowsDrawn(topic: SettingsTopic, open: SettingsTopic?, query: String): Boolean =
            SettingsSearch.searching(query) || topic == open
    }
}
