package dev.pocketdesk.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.R
import dev.pocketdesk.android.pair.firstPairingCode
import zxingcpp.BarcodeReader

/**
 * Scans a Pocketdesk pairing code with the camera and hands the first
 * `pocketdesk://pair` value to [onCode].
 */
@Composable
fun QrScanScreen(onCode: (String) -> Unit, onBack: () -> Unit) {
    var delivered by remember { mutableStateOf(false) }
    WithCamera(stringResource(R.string.scan_need_camera), onBack) {
        Box(Modifier.fillMaxSize()) {
            CodeCamera(
                formats = setOf(BarcodeReader.Format.QR_CODE),
                onCodes = { codes ->
                    val code = firstPairingCode(codes.map { it.text })
                    if (code != null && !delivered) {
                        delivered = true
                        onCode(code)
                    }
                },
            )
            Column(
                Modifier
                    .align(Alignment.BottomCenter)
                    .navigationBarsPadding()
                    .padding(24.dp)
                    // The camera points at a bright monitor: white words on it
                    // need a plate of their own.
                    .background(Color.Black.copy(alpha = 0.6f), RoundedCornerShape(12.dp))
                    .padding(12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    stringResource(R.string.scan_hint),
                    color = Color.White,
                    style = MaterialTheme.typography.bodyLarge,
                    textAlign = TextAlign.Center,
                )
                TextButton(onClick = onBack) { Text(stringResource(R.string.cancel), color = Color.White) }
            }
        }
    }
}
