package dev.pocketdesk.android.ui

import android.content.Intent
import android.provider.Settings
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import dev.pocketdesk.android.R
import dev.pocketdesk.android.print.ComputerPrintService

/** The computers' printers in the phone's print dialog, and the way to Android's own switch for them. */
@Composable
fun PrintingSetting() {
    val context = LocalContext.current
    // Held here: Android keeps it, not the app's settings, so nothing else redraws the switch.
    var offered by remember { mutableStateOf(ComputerPrintService.offered(context)) }
    SettingSwitch(
        stringResource(R.string.settings_print),
        stringResource(R.string.settings_print_summary),
        offered,
        {
            ComputerPrintService.setOffered(context, it)
            offered = it
        },
    )
    UnderSwitch(offered) {
        SettingLink(stringResource(R.string.settings_print_android), stringResource(R.string.settings_print_android_summary)) {
            runCatching { context.startActivity(Intent(Settings.ACTION_PRINT_SETTINGS)) }
        }
    }
}
