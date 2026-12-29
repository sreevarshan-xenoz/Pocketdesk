package dev.pocketdesk.android.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.pocketdesk.android.Prefs
import dev.pocketdesk.android.R
import dev.pocketdesk.android.stream.Recorded
import dev.pocketdesk.android.stream.SessionRecorder
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.CoroutineScope

/** A session that lost its computer is recorded this much longer, for it may come back. */
private const val WAIT_FOR_SESSION_MS = 30_000L

/**
 * The session's recording: whether it is [on], how long it goes ([ms], read only where it is shown,
 * for it changes all the time), and [turn] it on or off. It ends with the session, or when the computer has been gone for a while ([up] is false);
 * what became of it is said in [snackbar], or in a toast once the session is over.
 */
class SessionRecording(private val time: State<Long?>, val turn: (Boolean) -> Unit) {
    val on by derivedStateOf { time.value != null }
    val ms get() = time.value ?: 0
}

@Composable
fun rememberSessionRecording(up: Boolean, snackbar: SnackbarHostState, scope: CoroutineScope): SessionRecording {
    val context = LocalContext.current
    val app = context.applicationContext
    val time = SessionRecorder.ms.collectAsState()
    var here by remember { mutableStateOf(true) }
    DisposableEffect(Unit) {
        onDispose {
            here = false
            if (context.findActivity()?.isChangingConfigurations != true) SessionRecorder.stop()
        }
    }
    val begin = {
        SessionRecorder.start(app, Prefs.recordSound(app)) { ended ->
            app.mainExecutor().execute {
                val said = said(app, ended)
                if (here) {
                    scope.launch {
                        val open = ended.uri?.let { app.getString(R.string.record_open) }
                        val done = snackbar.showSnackbar(said, actionLabel = open, duration = SnackbarDuration.Long)
                        if (done == SnackbarResult.ActionPerformed) ended.uri?.let { show(context, it) }
                    }
                } else {
                    Toast.makeText(app, said, Toast.LENGTH_LONG).show()
                }
            }
        }
    }
    val recording = remember { SessionRecording(time) { on -> if (on) begin() else SessionRecorder.stop() } }
    LaunchedEffect(up, recording.on) {
        if (!up && recording.on) {
            delay(WAIT_FOR_SESSION_MS)
            SessionRecorder.stop()
        }
    }
    return recording
}

private fun Context.mainExecutor() = androidx.core.content.ContextCompat.getMainExecutor(this)

private fun said(app: Context, ended: SessionRecorder.Ended): String {
    val saved = when {
        ended.saved == 0 -> null
        Build.VERSION.SDK_INT < Build.VERSION_CODES.Q -> app.getString(R.string.record_saved_app)
        else -> app.resources.getQuantityString(R.plurals.record_saved, ended.saved, ended.saved)
    }
    val why = when {
        ended.full -> app.getString(R.string.record_full)
        ended.error == SessionRecorder.SLOW ->
            app.getString(R.string.record_failed, app.getString(R.string.record_slow))
        ended.error == SessionRecorder.NO_FILE ->
            app.getString(R.string.record_failed, app.getString(R.string.record_no_file))
        ended.error != null -> app.getString(R.string.record_failed, app.plainErrorText(ended.error))
        saved == null -> app.getString(R.string.record_nothing)
        else -> null
    }
    return listOfNotNull(why, saved).joinToString(" ")
}

private fun show(context: Context, video: Uri) {
    val intent = Intent(Intent.ACTION_VIEW).setDataAndType(video, "video/mp4")
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    runCatching { context.startActivity(intent) }
}

/** The red dot and the time, over the picture while it is recorded: a tap ends the recording. */
@Composable
fun RecordingMark(recording: SessionRecording, modifier: Modifier = Modifier) {
    // Without the seconds that go by, which a screen reader would say each time.
    val stop = stringResource(R.string.record_stop)
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .chromePlate(RoundedCornerShape(8.dp))
            .clickable { recording.turn(false) }
            .clearAndSetSemantics {
                contentDescription = stop
                role = Role.Button
                onClick { recording.turn(false); true }
            }
            .heightIn(min = 48.dp)
            .padding(horizontal = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Dot(Modifier.size(12.dp))
        val clock by remember(recording) { derivedStateOf { Recorded.clock(recording.ms) } }
        Text(clock, color = Color.White, fontSize = 13.sp, fontWeight = FontWeight.Medium)
    }
}

/** What stays of [RecordingMark] while the controls are away. It takes no touch: those are the computer's. */
@Composable
fun RecordingDot(modifier: Modifier = Modifier) {
    val on = stringResource(R.string.record_on)
    Dot(modifier.semantics { contentDescription = on }.size(14.dp).border(2.dp, Color.Black.copy(alpha = 0.6f), CircleShape))
}

@Composable
private fun Dot(modifier: Modifier) = Box(modifier.background(Color(0xFFFF5449), CircleShape))
