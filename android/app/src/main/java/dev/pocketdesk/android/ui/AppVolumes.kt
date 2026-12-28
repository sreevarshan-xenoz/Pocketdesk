package dev.pocketdesk.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.pocketdesk.android.R
import org.json.JSONObject

/** One program that has sound open on the computer, as its `apps` answer lists it. */
data class AppVolume(
    val id: String,
    val name: String,
    val volume: Int,
    val muted: Boolean,
    val playing: Boolean,
)

/** What came of a request about the programs. */
sealed interface AppAnswer {
    data class Told(val body: JSONObject) : AppAnswer

    /** The computer said no; [why] in its words, if it had any. */
    data class Refused(val why: String?) : AppAnswer

    /** No answer came, or none that can be read. */
    data class Lost(val why: String?) : AppAnswer
}

/** The programs of an `apps` answer, and the requests that change one. Pure, for JVM tests. */
object AppVolumes {
    /** The most programs shown, as the computer lists at most. */
    const val MAX_APPS = 32

    /** The programs in [body]; null from a computer too old to list them. */
    fun parse(body: JSONObject): List<AppVolume>? {
        val list = body.optJSONArray("apps") ?: return null
        return (0 until list.length()).mapNotNull { i ->
            val o = list.optJSONObject(i) ?: return@mapNotNull null
            val id = o.optString("id").ifEmpty { return@mapNotNull null }
            AppVolume(
                id = id,
                name = o.optString("name").ifBlank { id },
                volume = o.optInt("volume").coerceIn(0, 100),
                muted = o.optBoolean("muted"),
                playing = o.optBoolean("playing"),
            )
        }.distinctBy { it.id }.take(MAX_APPS)
    }

    fun answer(result: Result<String>): AppAnswer {
        val text = result.getOrElse { return AppAnswer.Lost(it.message?.ifBlank { null }) }
        val body = runCatching { JSONObject(text) }.getOrNull() ?: return AppAnswer.Lost(null)
        return if (body.optBoolean("ok", true)) {
            AppAnswer.Told(body)
        } else {
            AppAnswer.Refused(body.optString("error").ifBlank { null })
        }
    }

    fun setVolume(app: AppVolume, volume: Int): JSONObject =
        JSONObject().put("action", "setAppVolume").put("app", app.id).put("volume", volume.coerceIn(0, 100))

    fun setMuted(app: AppVolume, muted: Boolean): JSONObject =
        JSONObject().put("action", "setAppMuted").put("app", app.id).put("muted", muted)
}

/**
 * A program's row: mute, its name and its volume. [onVolume] and [onMuted]
 * tell the computer, and call `done` once what it then has was read, so the
 * slider does not jump back to the old volume in between.
 */
@Composable
internal fun AppVolumeRow(
    app: AppVolume,
    onVolume: (Int, done: () -> Unit) -> Unit,
    onMuted: (Boolean) -> Unit,
) {
    var moved by remember(app.id) { mutableStateOf<Float?>(null) }
    val volume = moved ?: app.volume.toFloat()
    val percent = stringResource(R.string.app_volume_percent, volume.toInt())
    Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        IconToggleButton(checked = app.muted, onCheckedChange = onMuted) {
            LlIcon(
                if (app.muted) LlIcons.VolumeOff else LlIcons.Volume,
                stringResource(R.string.app_volume_mute, app.name),
                tint = if (app.playing && !app.muted) {
                    MaterialTheme.colorScheme.primary
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
            )
        }
        Column(modifier = Modifier.weight(1f).padding(start = 8.dp)) {
            Row(modifier = Modifier.fillMaxWidth().padding(top = 8.dp)) {
                Text(
                    app.name,
                    style = MaterialTheme.typography.bodyLarge,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    percent,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            val label = stringResource(R.string.app_volume_of, app.name)
            Slider(
                value = volume,
                onValueChange = { moved = it },
                valueRange = 0f..100f,
                onValueChangeFinished = { moved?.let { v -> onVolume(v.toInt()) { if (moved == v) moved = null } } },
                modifier = Modifier.semantics { contentDescription = label },
            )
        }
    }
}
