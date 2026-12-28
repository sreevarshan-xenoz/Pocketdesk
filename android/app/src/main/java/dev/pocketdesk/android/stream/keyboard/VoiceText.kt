package dev.pocketdesk.android.stream.keyboard

import android.speech.SpeechRecognizer
import dev.pocketdesk.android.R

/**
 * What voice typing types and what it says when it stops, apart from the
 * phone's recognizer (`ui/VoiceTyping.kt`), so that it is tested without one.
 */
class VoiceText {
    /** The end of what was typed so far, by voice and since it began. */
    private var last: Char? = null

    /**
     * The words to type for a finished phrase, or null when it has none: a
     * space goes before the next phrase, where the script puts spaces
     * between words.
     */
    fun phrase(said: String?): String? {
        // Never a line of its own: in a terminal that would be Enter.
        val words = said?.replace(BLANKS, " ")?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        val before = last
        last = words.last()
        val spaced = before != null && !unspaced(before) && !unspaced(words.first()) && words.first() !in CLOSING
        return if (spaced) " $words" else words
    }

    /** Enter was pressed: the next phrase begins a line. */
    fun newLine() {
        last = null
    }

    companion object {
        /** Line and control characters too: a terminal would act on them. */
        private val BLANKS = Regex("[\\s\\p{Cc}\\p{Z}]+")
        private const val CLOSING = ".,;:!?)…。、，！？"

        /** Of a script that is written without spaces between words. */
        private fun unspaced(c: Char): Boolean = when (Character.UnicodeScript.of(c.code)) {
            Character.UnicodeScript.HAN,
            Character.UnicodeScript.HIRAGANA,
            Character.UnicodeScript.KATAKANA,
            Character.UnicodeScript.THAI,
            Character.UnicodeScript.LAO,
            Character.UnicodeScript.KHMER,
            Character.UnicodeScript.MYANMAR,
            -> true
            else -> c in "。、，！？"
        }

        /** Nothing was said for a while, which is no fault. */
        fun quiet(error: Int): Boolean =
            error == SpeechRecognizer.ERROR_NO_MATCH || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT

        /** Why the recognizer stopped, as the words to show. */
        fun why(error: Int): Int = when (error) {
            SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> R.string.voice_nothing
            SpeechRecognizer.ERROR_AUDIO, SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> R.string.mic_busy
            SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> R.string.mic_permission_denied
            SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED, SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE ->
                R.string.voice_language
            SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT, SpeechRecognizer.ERROR_SERVER,
            SpeechRecognizer.ERROR_SERVER_DISCONNECTED,
            -> R.string.voice_unreachable
            else -> R.string.voice_stopped
        }
    }
}
