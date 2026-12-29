package dev.pocketdesk.android.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.widget.Toast
import androidx.compose.foundation.background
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
import androidx.compose.runtime.collectAsState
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
 * The session's recording: how long it goes ([ms], null while there is none), and [turn] it on or
 * off. It ends with the session, or when the computer has been gone for a while ([up] is false);
 * what became of it is said in [snackbar], or in a toast once the session is over.
 */
class SessionRecording(val ms: Long?, val turn: (Boolean) -> Unit)

@Composable
fun rememberSessionRecording(up: Boolean, snackbar: SnackbarHostState, scope: CoroutineScope): SessionRecording {
    val context = LocalContext.current
    val app = context.applicationContext
    val ms by SessionRecorder.ms.collectAsState()
    var here by remember { mutableStateOf(true) }
    LaunchedEffect(up, ms != null) {
        if (!up && ms != null) {
            delay(WAIT_FOR_SESSION_MS)
            SessionRecorder.stop()
        }
    }
    DisposableEffect(Unit) {
        onDispose {
            here = false
            if (context.findActivity()?.isChangingConfigurations != true) SessionRecorder.stop()
        }
    }
    return SessionRecording(ms) { on ->
        if (!on) return@SessionRecording SessionRecorder.stop()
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
fun RecordingMark(ms: Long, onStop: () -> Unit, modifier: Modifier = Modifier) {
    val clock = Recorded.clock(ms)
    // Without the seconds that go by, which a screen reader would say each time.
    val stop = stringResource(R.string.record_stop)
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .chromePlate(RoundedCornerShape(8.dp))
            .clickable(onClick = onStop)
            .clearAndSetSemantics {
                contentDescription = stop
                role = Role.Button
                onClick { onStop(); true }
            }
            .heightIn(min = 48.dp)
            .padding(horizontal = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(12.dp).background(Color(0xFFFF5449), CircleShape))
        Text(clock, color = Color.White, fontSize = 13.sp, fontWeight = FontWeight.Medium)
    }
}
