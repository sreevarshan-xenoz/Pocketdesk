package dev.pocketdesk.android.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import android.util.Log
import android.util.Size
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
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
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.Observer
import dev.pocketdesk.android.R
import dev.pocketdesk.android.scan.SeenCode
import java.util.concurrent.Executors
import zxingcpp.BarcodeReader

/** [content] once the camera is allowed; until then [why] it is needed, and a button to allow it. */
@Composable
fun WithCamera(why: String, onBack: () -> Unit, content: @Composable () -> Unit) {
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

    if (granted) return content()
    Column(
        Modifier.fillMaxSize().padding(32.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(why, textAlign = TextAlign.Center)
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
}

/**
 * The camera's picture, and the codes of [formats] in it (CameraX and
 * zxing-cpp, all free software, nothing sent anywhere). [onCodes] is told of
 * every picture, also of one with none, on the main thread. [onLight] says
 * whether there is a light for [light] to turn on.
 */
@Composable
fun CodeCamera(
    formats: Set<BarcodeReader.Format>,
    onCodes: (List<SeenCode>) -> Unit,
    light: Boolean = false,
    onLight: (Boolean) -> Unit = {},
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val told by rememberUpdatedState(onCodes)
    val analysisExecutor = remember { Executors.newSingleThreadExecutor() }
    // A code on a monitor: glare and moiré are the hard cases, hence
    // tryHarder; tryInvert reads a code shown light-on-dark (a dark-themed
    // page, or a screenshot of one). PLAIN: as a hand scanner types it, with
    // no brackets put around a shop code's parts.
    val reader = remember {
        BarcodeReader(
            BarcodeReader.Options(
                formats = formats,
                tryHarder = true,
                tryInvert = true,
                tryDownscale = true,
                textMode = BarcodeReader.TextMode.PLAIN,
            ),
        )
    }
    // The camera binds to the Activity, which outlives this screen: without
    // an explicit unbind it stays on (and keeps analysing) after the user
    // leaves. `provider` is touched on the main thread only; the analyser
    // also reads `disposed`.
    val hold = remember { CameraHold() }
    var camera by remember { mutableStateOf<Camera?>(null) }
    LaunchedEffect(camera, light) {
        val bound = camera ?: return@LaunchedEffect
        if (bound.cameraInfo.hasFlashUnit()) bound.cameraControl.enableTorch(light)
    }
    DisposableEffect(Unit) {
        onDispose {
            hold.disposed = true
            hold.provider?.unbindAll()
            hold.provider = null
            analysisExecutor.shutdown()
        }
    }
    // It could not start, or another app has it.
    var lost by remember { mutableStateOf(false) }
    DisposableEffect(camera) {
        val state = camera?.cameraInfo?.cameraState
        val watcher = Observer<CameraState> { lost = it.error != null }
        state?.observe(lifecycleOwner, watcher)
        onDispose { state?.removeObserver(watcher) }
    }
    AndroidView(
        modifier = Modifier.fillMaxSize(),
        factory = { ctx ->
            val view = PreviewView(ctx)
            view.keepScreenOn = true
            val main = ContextCompat.getMainExecutor(ctx)
            val providerFuture = ProcessCameraProvider.getInstance(ctx)
            providerFuture.addListener({
                // The screen may have gone before the provider was ready.
                if (hold.disposed) return@addListener
                runCatching {
                    val provider = providerFuture.get()
                    val preview = Preview.Builder().setResolutionSelector(sensorShaped().build()).build().also { it.surfaceProvider = view.surfaceProvider }
                    val analysis = analysis()
                    analysis.setAnalyzer(analysisExecutor) { proxy ->
                        // read() leaves the frame open; it is closed here, always.
                        proxy.use { frame ->
                            if (hold.disposed) return@use
                            val codes = runCatching { reader.codesIn(frame, view.width, view.height) }
                                .onFailure { e ->
                                    if (!hold.failureSaid) Log.w("CodeCamera", "decoding a frame failed", e)
                                    hold.failureSaid = true
                                }
                                .getOrDefault(emptyList())
                            // A frame read as the screen left is nobody's.
                            main.execute {
                                val shown = lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)
                                if (shown && !hold.disposed) told(codes)
                            }
                        }
                    }
                    provider.unbindAll()
                    val back = CameraSelector.DEFAULT_BACK_CAMERA
                    val side = if (provider.hasCamera(back)) back else CameraSelector.DEFAULT_FRONT_CAMERA
                    val bound = provider.bindToLifecycle(lifecycleOwner, side, preview, analysis)
                    hold.provider = provider
                    camera = bound
                    onLight(bound.cameraInfo.hasFlashUnit())
                }.onFailure { e ->
                    Log.w("CodeCamera", "the camera did not start", e)
                    lost = true
                }
            }, main)
            view
        },
    )
    if (lost) {
        Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
            Text(
                stringResource(R.string.cast_camera_lost),
                color = Color.White,
                textAlign = TextAlign.Center,
                modifier = Modifier.background(Color.Black.copy(alpha = 0.7f)).padding(16.dp).announced(),
            )
        }
    }
}

/**
 * The sensor's usual 4:3 for both the picture shown and the one read, so that
 * where a code is in one is where it is in the other.
 */
private fun sensorShaped() = ResolutionSelector.Builder()
    .setAspectRatioStrategy(AspectRatioStrategy.RATIO_4_3_FALLBACK_AUTO_STRATEGY)

/**
 * Not CameraX's default 640x480: a code on a monitor at arm's length needs a
 * few pixels per module, and a large one (relay and address details) has
 * small modules. Only the latest frame is kept, so a slower decode just skips
 * frames.
 */
private fun analysis(): ImageAnalysis = ImageAnalysis.Builder()
    .setResolutionSelector(
        sensorShaped()
            .setResolutionStrategy(
                // About 2 MP: enough for a code at
                // arm's length, without decoding a 5 MP frame every time.
                ResolutionStrategy(
                    Size(1920, 1440),
                    ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER_THEN_HIGHER,
                ),
            )
            .build(),
    )
    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
    .build()

/** The codes in [frame], shown in a view of this size, that hold text. The reader applies the frame's rotation and crop itself. */
private fun BarcodeReader.codesIn(frame: ImageProxy, viewWide: Int, viewHigh: Int): List<SeenCode> {
    val found = read(frame)
    if (found.isEmpty()) return emptyList()
    val onItsSide = frame.imageInfo.rotationDegrees % 180 != 0
    val wide = (if (onItsSide) frame.cropRect.height() else frame.cropRect.width()).coerceAtLeast(1)
    val high = (if (onItsSide) frame.cropRect.width() else frame.cropRect.height()).coerceAtLeast(1)
    return found.mapNotNull { code ->
        val text = code.text
        if (text.isNullOrBlank() || code.contentType == BarcodeReader.ContentType.BINARY) return@mapNotNull null
        val at = code.position
        val x = (at.topLeft.x + at.topRight.x + at.bottomRight.x + at.bottomLeft.x) / 4f
        val y = (at.topLeft.y + at.topRight.y + at.bottomRight.y + at.bottomLeft.y) / 4f
        SeenCode.at(text, x, y, wide, high, viewWide, viewHigh).copy(checked = code.format !in UNCHECKED)
    }
}

/** Without a check digit of their own: part of one reads as a shorter one. */
private val UNCHECKED = setOf(
    BarcodeReader.Format.CODE_39,
    BarcodeReader.Format.CODE_39_EXT,
    BarcodeReader.Format.CODABAR,
    BarcodeReader.Format.ITF,
)

/** The camera a screen bound, so it can let go of it. */
private class CameraHold {
    @Volatile var disposed = false

    /** The first decode failure is logged, not every frame's. */
    @Volatile var failureSaid = false
    var provider: ProcessCameraProvider? = null
}
