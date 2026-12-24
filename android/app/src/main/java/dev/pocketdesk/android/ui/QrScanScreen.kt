package dev.pocketdesk.android.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import dev.pocketdesk.android.R
import dev.pocketdesk.android.pair.firstPairingCode
import android.util.Log
import android.util.Size
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import zxingcpp.BarcodeReader

/**
 * Scans a Pocketdesk pairing code with the camera (CameraX preview and
 * zxing-cpp, all free software, nothing sent anywhere) and hands the first
 * `pocketdesk://pair` value to [onCode].
 */
@Composable
fun QrScanScreen(onCode: (String) -> Unit, onBack: () -> Unit) {
    val context = LocalContext.current
    var granted by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                PackageManager.PERMISSION_GRANTED,
        )
    }
    // Given in Android's settings meanwhile: seen on the way back.
    val resumes = rememberResumes()
    LaunchedEffect(resumes) {
        granted = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
            PackageManager.PERMISSION_GRANTED
    }
    var pressed by remember { mutableStateOf(false) }
    val askCamera = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        granted = ok
        val rationale = context.findActivity()?.let {
            ActivityCompat.shouldShowRequestPermissionRationale(it, Manifest.permission.CAMERA)
        } ?: true
        // Only for a press of the button, not the first ask by itself.
        if (pressed && BluetoothSettingRule.deniedForGood(ok, rationale)) {
            // Android no longer asks: the button did nothing. The permission
            // is given in the app's own page.
            runCatching {
                context.startActivity(
                    Intent(
                        Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        Uri.fromParts("package", context.packageName, null),
                    ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                )
            }
        }
    }
    LaunchedEffect(Unit) { if (!granted) askCamera.launch(Manifest.permission.CAMERA) }

    if (!granted) {
        Column(
            Modifier.fillMaxSize().padding(32.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(stringResource(R.string.scan_need_camera), textAlign = TextAlign.Center)
            Spacer(Modifier.height(16.dp))
            Button(
                onClick = {
                    pressed = true
                    askCamera.launch(Manifest.permission.CAMERA)
                },
            ) {
                Text(stringResource(R.string.scan_allow_camera))
            }
            TextButton(onClick = onBack) { Text(stringResource(R.string.cancel)) }
        }
        return
    }

    Box(Modifier.fillMaxSize()) {
        CameraPreview(onCode)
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

@Composable
private fun CameraPreview(onCode: (String) -> Unit) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val analysisExecutor = remember { Executors.newSingleThreadExecutor() }
    // A code on a monitor: glare and moiré are the hard cases, hence
    // tryHarder; tryInvert reads a code shown light-on-dark (a dark-themed
    // page, or a screenshot of one).
    val reader = remember {
        BarcodeReader(
            BarcodeReader.Options(
                formats = setOf(BarcodeReader.Format.QR_CODE),
                tryHarder = true,
                tryInvert = true,
                tryDownscale = true,
            ),
        )
    }
    val delivered = remember { AtomicBoolean(false) }
    // The camera binds to the Activity, which outlives this screen: without
    // an explicit unbind it stays on (and keeps analysing) after the user
    // leaves. `provider` is touched on the main thread only; the analyser
    // also reads `disposed`.
    val camera = remember { CameraHold() }
    DisposableEffect(Unit) {
        onDispose {
            camera.disposed = true
            camera.provider?.unbindAll()
            camera.provider = null
            analysisExecutor.shutdown()
        }
    }
    AndroidView(
        modifier = Modifier.fillMaxSize(),
        factory = { ctx ->
            val view = PreviewView(ctx)
            val providerFuture = ProcessCameraProvider.getInstance(ctx)
            providerFuture.addListener({
                // The screen may have gone before the provider was ready.
                if (camera.disposed) return@addListener
                val provider = providerFuture.get()
                val preview = Preview.Builder().build().also { it.surfaceProvider = view.surfaceProvider }
                // Not CameraX's default 640x480: a code on a monitor at arm's
                // length needs a few pixels per module, and a large one (relay
                // and address details) has small modules. Only the latest
                // frame is kept, so a slower decode just skips frames.
                val analysis = ImageAnalysis.Builder()
                    .setResolutionSelector(
                        ResolutionSelector.Builder()
                            .setResolutionStrategy(
                                // About 2 MP, at the sensor's usual 4:3: enough for
                                // a code at arm's length, without decoding a 5 MP
                                // frame every time.
                                ResolutionStrategy(
                                    Size(1920, 1440),
                                    ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER_THEN_HIGHER,
                                ),
                            )
                            .build(),
                    )
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()
                analysis.setAnalyzer(analysisExecutor) { proxy ->
                    // read() leaves the frame open; it is closed here, always.
                    proxy.use { frame ->
                        if (delivered.get() || camera.disposed) return@use
                        // The reader applies the frame's rotation and crop itself.
                        val texts = runCatching { reader.read(frame) }
                            .onFailure { e ->
                                if (camera.failureSaid.compareAndSet(false, true)) {
                                    Log.w("QrScan", "decoding a frame failed", e)
                                }
                            }
                            .getOrDefault(emptyList()).map { it.text }
                        val code = firstPairingCode(texts)
                        // A frame read as the screen left must not reopen
                        // the pairing prompt after Back.
                        if (code != null && !camera.disposed && delivered.compareAndSet(false, true)) {
                            ContextCompat.getMainExecutor(ctx).execute {
                                if (!camera.disposed) onCode(code)
                            }
                        }
                    }
                }
                provider.unbindAll()
                provider.bindToLifecycle(
                    lifecycleOwner,
                    CameraSelector.DEFAULT_BACK_CAMERA,
                    preview,
                    analysis,
                )
                camera.provider = provider
            }, ContextCompat.getMainExecutor(context))
            view
        },
    )
}

/** The camera this screen bound, so it can let go of it. */
private class CameraHold {
    @Volatile var disposed = false

    /** The first decode failure is logged, not every frame's. */
    val failureSaid = AtomicBoolean(false)
    var provider: ProcessCameraProvider? = null
}
