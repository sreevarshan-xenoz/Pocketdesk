package dev.pocketdesk.android.scan

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.ui.CodeScanScreen
import dev.pocketdesk.android.ui.linkFromAway
import dev.pocketdesk.android.ui.theme.PocketdeskTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** Barcodes and QR codes typed on the computer it was opened for, where the cursor is. */
class CodeScanActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val address = intent.getStringExtra(EXTRA_ADDRESS).orEmpty()
        val port = intent.getIntExtra(EXTRA_PORT, 0)
        if (address.isEmpty() || port <= 0) return finish()
        setContent {
            PocketdeskTheme {
                CodeScanScreen(
                    computer = HostStore.shownName(this, address),
                    type = { text, then ->
                        withContext(Dispatchers.IO) {
                            linkFromAway(this@CodeScanActivity, address, port)
                            // Left meanwhile: nothing more is typed.
                            ensureActive()
                            RustCore.typeText(address, port, text, then.wire)
                                .fold(CodeReply::read) { CodeReply.Refused(it.message) }
                        }
                    },
                    onBack = ::finish,
                )
            }
        }
    }

    companion object {
        private const val EXTRA_ADDRESS = "address"
        private const val EXTRA_PORT = "port"

        fun intent(context: Context, address: String, port: Int): Intent =
            Intent(context, CodeScanActivity::class.java).putExtra(EXTRA_ADDRESS, address).putExtra(EXTRA_PORT, port)

        /** Whether this phone can: it has a camera. */
        fun offered(context: Context): Boolean =
            context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
    }
}
