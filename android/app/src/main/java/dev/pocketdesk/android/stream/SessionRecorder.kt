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
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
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
    /** Ends the recording that goes on, once complete. */
    private var end: CompletableDeferred<Unit>? = null

    /** How far it is, in ms; null while nothing is recorded. */
    private val going = MutableStateFlow<Long?>(null)
    val ms: StateFlow<Long?> = going

    /** Begin; [onEnd] hears, on another thread, what became of it, however it ends. */
    fun start(context: Context, sound: Boolean, onEnd: (Ended) -> Unit) = synchronized(lock) {
        if (end != null) return@synchronized
        val app = context.applicationContext
        // One that was just ended is made whole first.
        val before = job
        val ending = CompletableDeferred<Unit>()
        end = ending
        going.value = 0
        job = scope.launch {
            before?.join()
            onEnd(record(app, sound, ending))
        }
    }

    /** End it; its last video is saved in a moment. */
    fun stop() = synchronized(lock) {
        end?.complete(Unit)
        end = null
        going.value = null
    }

    private suspend fun record(app: Context, sound: Boolean, ending: CompletableDeferred<Unit>): Ended {
        val files = mutableListOf<DownloadTarget.Target>()
        var full = false
        var failed: String? = null
        if (!ending.isCompleted) RustCore.recordStart(sound)
        var state = Recorded.read(RustCore.recordState())
        while (state.on && !ending.isCompleted && !full) {
            // One at a time: the last must be whole before another is wanted.
            if (state.wants && files.size == state.done) {
                val name = "Pocketdesk ${SimpleDateFormat("yyyy-MM-dd HH-mm-ss", Locale.ROOT).format(Date())}.mp4"
                val file = DownloadTarget.createVideo(app, name)?.also { files += it }
                val given = runCatching { RustCore.recordFile(checkNotNull(file).descriptor.dup()) }
                if (given.isFailure) {
                    failed = NO_FILE
                    break
                }
            }
            place(files, state.done)
            synchronized(lock) { if (end === ending) going.value = state.ms }
            withTimeoutOrNull(TELL_MS) { ending.await() }
            full = room(app) < Recorded.ROOM_KEPT
            state = Recorded.read(RustCore.recordState())
        }
        val ended = Recorded.read(RustCore.recordStop())
        place(files, ended.done)
        val saved = files.filter { it.published }
        files.forEach { it.discard() }
        synchronized(lock) {
            if (end === ending) {
                end = null
                going.value = null
            }
        }
        // Ended by the person as it filled up, it is just ended.
        return Ended(saved.size, saved.lastOrNull()?.viewUri, full && !ending.isCompleted, failed ?: ended.error)
    }

    /** The first [done] files are whole: people can see them now. */
    private fun place(files: List<DownloadTarget.Target>, done: Int) =
        files.take(done).filterNot { it.published }.forEach {
            runCatching { it.descriptor.close() }
            it.publish()
        }

    private fun room(context: Context): Long {
        val dir = context.getExternalFilesDir(null) ?: Environment.getDataDirectory()
        return runCatching { StatFs(dir.path).availableBytes }.getOrDefault(Long.MAX_VALUE)
    }

    private const val TELL_MS = 500L

    /** What [Ended.error] says when the phone made no file, and (the bridge's) when it was too slow. */
    const val NO_FILE = "no file"
    const val SLOW = "slow"
}
