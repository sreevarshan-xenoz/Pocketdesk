package dev.pocketdesk.android.ui

import androidx.annotation.StringRes
import dev.pocketdesk.android.R

/**
 * What "What Pocketdesk can do" tells of: the features people look for, each
 * by the name it has where it is, with a sentence of what it does and where.
 * Not all of them: the guide has those.
 */
enum class Feature(
    val group: Group,
    @param:StringRes val label: Int,
    @param:StringRes val about: Int,
    internal val icon: LlGlyph,
) {
    SCREEN(Group.COMPUTER, R.string.feature_screen, R.string.feature_screen_about, LlIcons.Desktop),
    REMOTE(Group.COMPUTER, R.string.remote_button, R.string.feature_remote_about, LlIcons.Mouse),
    DECK(Group.COMPUTER, R.string.card_deck, R.string.feature_deck_about, LlIcons.Grid),
    PEEK(Group.COMPUTER, R.string.card_peek, R.string.feature_peek_about, LlIcons.Eye),
    WINDOWS(Group.COMPUTER, R.string.open_windows, R.string.feature_windows_about, LlIcons.Monitor),
    TEXTS(Group.COMPUTER, R.string.saved_texts, R.string.feature_texts_about, LlIcons.Keyboard),
    VOICE(Group.COMPUTER, R.string.settings_voice_typing, R.string.feature_voice_about, LlIcons.Mic),
    SLIDES(Group.COMPUTER, R.string.slides_open, R.string.feature_slides_about, LlIcons.Play),
    POWER(Group.COMPUTER, R.string.feature_power, R.string.feature_power_about, LlIcons.Power),
    AWAY(Group.COMPUTER, R.string.feature_away, R.string.feature_away_about, LlIcons.Language),

    SEND(Group.FILES, R.string.feature_send, R.string.feature_send_about, LlIcons.ArrowOut),
    BROWSE(Group.FILES, R.string.feature_browse, R.string.feature_browse_about, LlIcons.Folder),
    SCAN(Group.FILES, R.string.card_scan, R.string.feature_scan_about, LlIcons.File),
    COPIES(Group.FILES, R.string.computer_copies, R.string.feature_copies_about, LlIcons.Clipboard),
    KEPT(Group.FILES, R.string.kept_title, R.string.feature_kept_about, LlIcons.History),
    PRINT(Group.FILES, R.string.settings_print, R.string.feature_print_about, LlIcons.File),

    NOTIFICATIONS(Group.PHONE, R.string.settings_notifications_texts, R.string.feature_notifications_about, LlIcons.Notifications),
    CAST(Group.PHONE, R.string.cast_button, R.string.feature_cast_about, LlIcons.Phone),
    CAMERA(Group.PHONE, R.string.card_show_camera, R.string.feature_camera_about, LlIcons.Camera),
    PHONE_SOUND(Group.PHONE, R.string.card_phone_sound, R.string.feature_phone_sound_about, LlIcons.Music),
    ;

    enum class Group(@param:StringRes val label: Int) {
        COMPUTER(R.string.card_menu_on_computer),
        FILES(R.string.features_files),
        PHONE(R.string.card_menu_from_phone),
    }

    companion object {
        /** Those of [group] this device can do. */
        fun of(group: Group, camera: Boolean, phoneSound: Boolean): List<Feature> = entries.filter {
            it.group == group && when (it) {
                SCAN, CAMERA -> camera
                PHONE_SOUND -> phoneSound
                else -> true
            }
        }
    }
}
