package dev.pocketdesk.android.nfc

import android.nfc.NdefMessage
import android.nfc.NdefRecord
import android.nfc.Tag
import android.nfc.tech.Ndef
import android.nfc.tech.NdefFormatable
import android.util.Log

/** Puts a tag's number on it, in place of what was there. */
object TagWriter {
    enum class Outcome {
        WRITTEN,

        /** Its maker or an earlier owner closed it for good. */
        READ_ONLY,
        TOO_SMALL,

        /** Not one that takes such a message: a bank card, a ticket. */
        WRONG_KIND,

        /** Taken away too soon, most likely. */
        LOST,
    }

    fun message(id: String) =
        NdefMessage(NdefRecord.createExternal(NfcTags.DOMAIN, NfcTags.TYPE, NfcTags.payload(id)))

    /** Pocketdesk's number in a tag's [messages], if one is there. */
    fun idIn(messages: List<NdefMessage>): String? {
        val type = "${NfcTags.DOMAIN}:${NfcTags.TYPE}"
        return messages.flatMap { it.records.toList() }
            .firstOrNull { it.tnf == NdefRecord.TNF_EXTERNAL_TYPE && String(it.type, Charsets.US_ASCII) == type }
            ?.let { NfcTags.idOf(it.payload) }
    }

    /** The number [tag] had as it came to the phone. */
    fun idOn(tag: Tag): String? =
        runCatching { Ndef.get(tag)?.cachedNdefMessage }.getOrNull()?.let { idIn(listOf(it)) }

    /** Write [id] on [tag]. Blocks while the tag is asked: call it off the main thread. */
    fun write(tag: Tag, id: String): Outcome = try {
        val message = message(id)
        val ndef = Ndef.get(tag)
        val empty = NdefFormatable.get(tag)
        when {
            ndef != null -> ndef.use {
                it.connect()
                when {
                    !it.isWritable -> Outcome.READ_ONLY
                    it.maxSize < message.toByteArray().size -> Outcome.TOO_SMALL
                    else -> {
                        it.writeNdefMessage(message)
                        // Read from the tag again: Android may say nothing of one that was not written.
                        if (idIn(listOfNotNull(it.ndefMessage)) == id) Outcome.WRITTEN else Outcome.LOST
                    }
                }
            }
            empty != null -> empty.use {
                it.connect()
                it.format(message)
                Outcome.WRITTEN
            }
            else -> Outcome.WRONG_KIND
        }
    } catch (e: Exception) {
        // Taken away (an IOException), or out of date as another came.
        Log.i("NfcTag", "A tag was not written", e)
        Outcome.LOST
    }
}
