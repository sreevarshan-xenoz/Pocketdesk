package dev.pocketdesk.android.stream

import android.content.Context
import android.net.Uri
import android.os.Environment
import android.os.StatFs
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.service.DownloadTarget
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONObject

/** How a recording goes, as the bridge tells it; kept apart from Android so it is tested. */
data class Recorded(
    val on: Boolean,
    /** It waits for a file. */
    val wants: Boolean,
    /** The files that are whole, in the order they were given. */
    val done: Int,
    val ms: Long,
    /** Why it ended by itself. */
    val error: String?,
) {
    companion object {
        /** Room the phone keeps for itself, and for the list at the file's end. */
        const val ROOM_KEPT = 300L shl 20

        fun read(json: String): Recorded {
            val said = runCatching { JSONObject(json) }.getOrDefault(JSONObject())
            return Recorded(
                on = said.optBoolean("on"),
                wants = said.optBoolean("wants"),
                done = said.optInt("done"),
                ms = said.optLong("ms"),
                error = if (said.isNull("error")) null else said.optString("error"),
            )
        }

        /** What a clock beside the red dot says: `0:07`, `12:30`, `1:02:03`. */
        fun clock(ms: Long): String {
            val all = ms / 1000
            val (hours, minutes, seconds) = Triple(all / 3600, all / 60 % 60, all % 60)
            return if (hours > 0) {
                String.format(Locale.ROOT, "%d:%02d:%02d", hours, minutes, seconds)
            } else {
                String.format(Locale.ROOT, "%d:%02d", minutes, seconds)
            }
        }
    }
}

/**
 * "Record a session": the video the computer sends, saved in the phone's Movies as it came. The
 * bridge writes it; this gives it the files, and puts each in its place once it is whole.
 */
object SessionRecorder {
    /** What became of a recording: [saved] videos, the last one at [uri], or [error]. */
    data class Ended(val saved: Int, val uri: Uri?, val full: Boolean, val error: String?)

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = Any()
    private var job: Job? = null
    private val files = mutableListOf<DownloadTarget.Target>()

    /** How far it is, in ms; null while nothing is recorded. */
    private val going = MutableStateFlow<Long?>(null)
    val ms: StateFlow<Long?> = going

    /** Begin; [onEnd] hears, on another thread, what became of it, however it ends. */
    fun start(context: Context, sound: Boolean, onEnd: (Ended) -> Unit) = synchronized(lock) {
        if (job != null) return@synchronized
        val app = context.applicationContext
        going.value = 0
        job = scope.launch {
            RustCore.recordStart(sound)
            var full = false
            var failed: String? = null
            var state = Recorded.read(RustCore.recordState())
            while (state.on && going.value != null && !full) {
                // One at a time: the last must be whole before another is wanted.
                if (state.wants && files.size == state.done) {
                    val name = "Pocketdesk ${SimpleDateFormat("yyyy-MM-dd HH-mm-ss", Locale.ROOT).format(Date())}.mp4"
                    val file = DownloadTarget.createVideo(app, name)
                    if (file == null) {
                        failed = "the phone could not make the file"
                        break
                    }
                    files += file
                    RustCore.recordFile(file.descriptor.dup())
                }
                place(state.done)
                going.update { if (it == null) null else state.ms }
                delay(TELL_MS)
                full = room(app) < Recorded.ROOM_KEPT
                state = Recorded.read(RustCore.recordState())
            }
            val ended = Recorded.read(RustCore.recordStop())
            place(ended.done)
            val saved = files.filter { it.published }
            files.forEach { it.discard() }
            files.clear()
            synchronized(lock) {
                going.value = null
                job = null
            }
            onEnd(Ended(saved.size, saved.lastOrNull()?.viewUri, full, failed ?: ended.error))
        }
    }

    /** End it; its last video is saved in a moment. */
    fun stop() {
        going.value = null
    }

    /** The first [done] files are whole: people can see them now. */
    private fun place(done: Int) = files.take(done).filterNot { it.published }.forEach {
        runCatching { it.descriptor.close() }
        it.publish()
    }

    private fun room(context: Context): Long {
        val dir = context.getExternalFilesDir(null) ?: Environment.getDataDirectory()
        return runCatching { StatFs(dir.path).availableBytes }.getOrDefault(Long.MAX_VALUE)
    }

    private const val TELL_MS = 500L
}
