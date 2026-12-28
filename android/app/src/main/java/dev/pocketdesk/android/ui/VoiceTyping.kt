package dev.pocketdesk.android.ui

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.lifecycle.compose.LifecycleResumeEffect
import dev.pocketdesk.android.Prefs
import dev.pocketdesk.android.R
import dev.pocketdesk.android.stream.keyboard.KeyboardSession
import dev.pocketdesk.android.stream.keyboard.VoiceText
import dev.pocketdesk.android.stream.keyboard.VoiceWait
import kotlinx.coroutines.flow.first

/**
 * Speech typed on the computer: the phone's own recognizer listens, and each
 * finished phrase is typed as the keyboard's text is. Only the words go to
 * the computer, never the sound. The recognizer that works on the phone
 * alone is used; the phone's speech service, which may send the sound to its
 * maker, only with the owner's second switch on.
 *
 * All of it on the main thread, as the recognizer asks.
 */
@Stable
class VoiceTyping internal constructor(
    private val context: Context,
    private val micShared: () -> Boolean,
    private val askPermission: () -> Unit,
    private val type: (String) -> Unit,
) {
    /** Its row stands in for the keys: listening, or saying why it stopped. */
    var shown by mutableStateOf(false)
        private set
    var listening by mutableStateOf(false)
        private set

    /** What it hears, before the phrase is finished and typed. */
    var hearing by mutableStateOf("")
        private set

    /** Why it stopped, or null. */
    var problem by mutableStateOf<Int?>(null)
        private set

    /** The phone is asking its owner for the microphone, and hides the keyboard for it. */
    var asking = false
        private set

    private val main = Handler(Looper.getMainLooper())
    private var recognizer: SpeechRecognizer? = null
    private var words = VoiceText()
    private val wait = VoiceWait()
    private var heard = false
    private var retried = false

    fun start() {
        if (listening) return
        shown = true
        problem = null
        hearing = ""
        when {
            micShared() -> stopped(R.string.voice_mic_shared)
            context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED -> {
                asking = true
                askPermission()
            }
            else -> listen()
        }
    }

    /** The answer; nothing once its row was closed, for then no Stop would be in sight. */
    internal fun permission(granted: Boolean) {
        if (!asking) return
        asking = false
        if (granted) start() else stopped(R.string.mic_permission_denied)
    }

    /** Stop was pressed: the words it shows are typed first. */
    fun stop() = afterWords(::close)

    /** Enter was pressed on its row: [press] it after the words it shows. */
    fun enter(press: () -> Unit) = afterWords {
        press()
        words.newLine()
    }

    private fun afterWords(act: () -> Unit) {
        if (!wait.after(hearing, act)) return
        recognizer?.stopListening()
        main.postDelayed(late, WORDS_WAIT_MS)
    }

    /** It says no more: the words as they are shown, and on with another, for this one may still say them. */
    private val late = Runnable {
        recognizer?.destroy()
        recognizer = null
        typeShown()
        wait.settled()
        if (listening) main.postDelayed(::hear, BUSY_WAIT_MS)
    }

    private fun typeShown() {
        typed(hearing)
        hearing = ""
    }

    private fun typed(phrase: String?) {
        words.phrase(phrase)?.let {
            heard = true
            type(it)
        }
    }

    /** The words are typed: what waited for them, then the next phrase if it still listens. */
    private fun goOn(after: Long) {
        main.removeCallbacks(late)
        wait.settled()
        val of = recognizer ?: return
        main.postDelayed({ if (of === recognizer) of.startListening(request()) }, after)
    }

    /** Stop at once, and give the keys back. */
    fun close() {
        asking = false
        release()
        shown = false
        problem = null
    }

    private fun listen() {
        words = VoiceText()
        heard = false
        retried = false
        listening = true
        hear()
    }

    private fun hear() {
        val made = make()
        if (made == null) {
            stopped(if (Prefs.voiceTypingService(context)) R.string.voice_none else R.string.voice_not_here)
            return
        }
        recognizer = made
        made.setRecognitionListener(Listener(made))
        made.startListening(request())
    }

    private fun make(): SpeechRecognizer? {
        if (Build.VERSION.SDK_INT >= 31 && SpeechRecognizer.isOnDeviceRecognitionAvailable(context)) {
            return SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
        }
        if (!Prefs.voiceTypingService(context) || !SpeechRecognizer.isRecognitionAvailable(context)) return null
        return SpeechRecognizer.createSpeechRecognizer(context)
    }

    private fun request() = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
        putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        if (Build.VERSION.SDK_INT >= 33) {
            // Full stops and capitals, where the recognizer can.
            putExtra(RecognizerIntent.EXTRA_ENABLE_FORMATTING, RecognizerIntent.FORMATTING_OPTIMIZE_QUALITY)
        }
    }

    private fun stopped(why: Int?) {
        release()
        problem = why
        if (why == null) shown = false
    }

    private fun release() {
        main.removeCallbacksAndMessages(null)
        wait.drop()
        recognizer?.destroy()
        recognizer = null
        listening = false
        hearing = ""
    }

    /** What [of] says; nothing once another took its place. */
    private inner class Listener(private val of: SpeechRecognizer) : RecognitionListener {
        private fun best(results: Bundle?): String? =
            results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()

        override fun onPartialResults(partial: Bundle?) {
            if (of !== recognizer) return
            best(partial)?.let { hearing = it }
        }

        override fun onResults(results: Bundle?) {
            if (of !== recognizer) return
            hearing = ""
            typed(best(results))
            retried = false
            // It ends with each phrase: on with the next.
            goOn(0)
        }

        override fun onError(error: Int) {
            if (of !== recognizer) return
            when {
                // It was told to end the phrase, and has no better words.
                wait.any -> {
                    typeShown()
                    goOn(BUSY_WAIT_MS)
                }
                // Asked again too soon after a phrase.
                error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY && !retried -> {
                    retried = true
                    of.cancel()
                    goOn(BUSY_WAIT_MS)
                }
                // Done speaking.
                VoiceText.quiet(error) && heard -> stopped(null)
                else -> {
                    if (Build.VERSION.SDK_INT >= 33 && error == SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE) {
                        // The phone asks its owner, and gets the language itself. The
                        // request is only queued: at once destroyed, it never leaves.
                        of.triggerModelDownload(request())
                        recognizer = null
                        Handler(Looper.getMainLooper()).postDelayed({ of.destroy() }, ASKED_WAIT_MS)
                    }
                    stopped(VoiceText.why(error))
                }
            }
        }

        override fun onReadyForSpeech(params: Bundle?) = Unit
        override fun onBeginningOfSpeech() = Unit
        override fun onRmsChanged(rmsdB: Float) = Unit
        override fun onBufferReceived(buffer: ByteArray?) = Unit
        override fun onEndOfSpeech() = Unit
        override fun onEvent(eventType: Int, params: Bundle?) = Unit
    }

    private companion object {
        const val BUSY_WAIT_MS = 300L

        /** How long the finished words are waited for once Stop or Enter is pressed. */
        const val WORDS_WAIT_MS = 2_000L
        const val ASKED_WAIT_MS = 5_000L
    }
}

/**
 * Voice typing into [keyboard], or null while its switch is off. It stops
 * when the app leaves the screen; [micShared] while the mic is the
 * computer's, which only one can have.
 */
@Composable
fun rememberVoiceTyping(keyboard: KeyboardSession, micShared: Boolean = false): VoiceTyping? {
    val context = LocalContext.current
    if (!Prefs.voiceTyping(context)) return null
    val window = LocalWindowInfo.current
    val shared by rememberUpdatedState(micShared)
    var reply by remember { mutableStateOf<Boolean?>(null) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { reply = it }
    val voice = remember(keyboard) {
        VoiceTyping(
            context,
            { shared },
            { launcher.launch(Manifest.permission.RECORD_AUDIO) },
            { keyboard.typeText(it, pressEnter = false, remember = false) },
        )
    }
    // After the question itself has gone, which pauses the screen.
    LaunchedEffect(reply) {
        reply?.let {
            // The question hid the keyboard, which its row stands above; it
            // opens only for a window in use again.
            snapshotFlow { window.isWindowFocused }.first { it }
            if (voice.asking) keyboard.open()
            voice.permission(it)
        }
        reply = null
    }
    LifecycleResumeEffect(voice) {
        onPauseOrDispose { if (voice.listening) voice.close() }
    }
    LaunchedEffect(micShared) { if (micShared && voice.listening) voice.close() }
    return voice
}
