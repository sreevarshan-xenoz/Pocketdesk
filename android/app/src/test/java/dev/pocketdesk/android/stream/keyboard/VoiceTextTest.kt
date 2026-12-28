package dev.pocketdesk.android.stream.keyboard

import android.speech.SpeechRecognizer
import dev.pocketdesk.android.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceTextTest {
    @Test
    fun phrasesAreAWordApart() {
        val voice = VoiceText()
        assertEquals("Hello there", voice.phrase(" Hello there "))
        assertNull(voice.phrase("  "))
        assertNull(voice.phrase(null))
        assertEquals(" how are you", voice.phrase("how are you"))
        assertEquals("?", voice.phrase("?"))
        voice.newLine()
        assertEquals("Fine", voice.phrase("Fine"))
        assertEquals(" வணக்கம்", voice.phrase("வணக்கம்"))
    }

    @Test
    fun scriptsWithoutSpacesGetNone() {
        val voice = VoiceText()
        assertEquals("你好", voice.phrase("你好"))
        assertEquals("世界。", voice.phrase("世界。"))
        assertEquals("สวัสดี", voice.phrase("สวัสดี"))
    }

    @Test
    fun aPhraseIsNeverEnter() {
        assertEquals("rm all of it", VoiceText().phrase("rm all\nof\r\n it\n"))
        assertEquals("rm all of it", VoiceText().phrase("rm\u2028all\u0085of\u001b it\u0003"))
        assertNull(VoiceText().phrase("\u001b"))
    }

    @Test
    fun silenceIsNoFaultAndTheRestSaysWhy() {
        assertTrue(VoiceText.quiet(SpeechRecognizer.ERROR_SPEECH_TIMEOUT))
        assertFalse(VoiceText.quiet(SpeechRecognizer.ERROR_NETWORK))
        assertEquals(R.string.voice_nothing, VoiceText.why(SpeechRecognizer.ERROR_NO_MATCH))
        assertEquals(R.string.mic_busy, VoiceText.why(SpeechRecognizer.ERROR_AUDIO))
        assertEquals(R.string.voice_language, VoiceText.why(SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE))
        assertEquals(R.string.voice_unreachable, VoiceText.why(SpeechRecognizer.ERROR_SERVER))
        assertEquals(R.string.voice_stopped, VoiceText.why(SpeechRecognizer.ERROR_CLIENT))
    }
}
