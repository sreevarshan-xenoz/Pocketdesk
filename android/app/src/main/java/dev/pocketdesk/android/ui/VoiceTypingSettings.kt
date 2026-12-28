package dev.pocketdesk.android.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import dev.pocketdesk.android.Prefs
import dev.pocketdesk.android.R

/** Voice typing, and under it whether the phone's speech service may help. */
@Composable
fun VoiceTypingSetting() {
    val context = LocalContext.current
    // Kept here: nothing else draws these again once a choice is saved.
    var on by remember { mutableStateOf(Prefs.voiceTyping(context)) }
    var service by remember { mutableStateOf(Prefs.voiceTypingService(context)) }
    SettingSwitch(
        stringResource(R.string.settings_voice_typing),
        stringResource(R.string.settings_voice_typing_summary),
        on,
        {
            on = it
            Prefs.setVoiceTyping(context, it)
        },
    )
    UnderSwitch(on) {
        SettingSwitch(
            stringResource(R.string.settings_voice_service),
            stringResource(R.string.settings_voice_service_summary),
            service,
            {
                service = it
                Prefs.setVoiceTypingService(context, it)
            },
            indent = true,
        )
    }
}
