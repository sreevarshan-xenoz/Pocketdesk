package dev.pocketdesk.android.nfc

import dev.pocketdesk.android.ui.Deck
import java.security.SecureRandom
import org.json.JSONArray
import org.json.JSONObject

/** What a tag does when the phone touches it; [word] is how it is kept. */
enum class TagDoes(val word: String) {
    /** Opens the computer's screen. */
    SCREEN("screen"),
    WAKE("wake"),
    SLEEP("sleep"),

    /** Presses a button of the computer's deck. */
    BUTTON("button"),
}

/**
 * A tag this phone wrote: [id] is all there is on it. The computer is the one saved at [address],
 * or, once paired, [pairedId] wherever it is now. [button] is a deck button's label, and [place] where
 * in the deck it was, for a deck may have two of a name.
 */
data class NfcTag(
    val id: String,
    val address: String,
    val pairedId: String?,
    val does: TagDoes,
    val button: String? = null,
    val place: Int? = null,
)

/**
 * The tags' rules, kept apart from Android so they are tested. A tag holds a random number and
 * nothing else: what it does is kept on the phone that wrote it, so one that somebody else wrote,
 * or changed, does nothing here, and one that is read says nothing of the computer.
 */
object NfcTags {
    /** The record's type on the tag, `dev.pocketdesk:tag`. The manifest has it too. */
    const val DOMAIN = "dev.pocketdesk"
    const val TYPE = "tag"

    /** Touched again within this, it is the same touch: a tag at the edge of its reach comes and goes. */
    const val SAME_TOUCH_MS = 2_000L

    private val ID = Regex("[0-9a-f]{32}")

    fun newId(): String = ByteArray(16).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }

    /** [id] as it is on the tag: sixteen bytes, for the smallest stickers have room for little more. */
    fun payload(id: String): ByteArray = id.chunked(2).map { it.toInt(16).toByte() }.toByteArray()

    /** The id in a record's [payload], or null when it is none. */
    fun idOf(payload: ByteArray): String? =
        payload.takeIf { it.size == 16 }?.joinToString("") { "%02x".format(it) }

    /** The tags kept as [json]; those that do not read are left out. */
    fun read(json: String?): List<NfcTag> {
        val all = runCatching { JSONArray(json.orEmpty()) }.getOrNull() ?: return emptyList()
        return (0 until all.length()).mapNotNull { at ->
            val said = all.optJSONObject(at) ?: return@mapNotNull null
            val does = TagDoes.entries.firstOrNull { it.word == said.optString("does") } ?: return@mapNotNull null
            val button = said.optString("button").ifBlank { null }
            NfcTag(
                id = said.optString("id").takeIf(ID::matches) ?: return@mapNotNull null,
                address = said.optString("address").ifBlank { return@mapNotNull null },
                pairedId = said.optString("paired").ifBlank { null },
                does = does,
                button = button,
                place = said.optInt("place", -1).takeIf { it >= 0 },
            ).takeIf { does != TagDoes.BUTTON || button != null }
        }.distinctBy { it.id }
    }

    fun write(tags: List<NfcTag>): String = JSONArray().apply {
        for (tag in tags) {
            put(
                JSONObject()
                    .put("id", tag.id)
                    .put("address", tag.address)
                    .put("paired", tag.pairedId)
                    .put("does", tag.does.word)
                    .put("button", tag.button)
                    .put("place", tag.place),
            )
        }
    }.toString()

    /**
     * The button of a deck that [tag] presses, wherever it is there now. Of two with its name it is
     * the one in its old place; when neither is, null: another would be pressed for it.
     */
    fun button(deck: List<Deck.Button>, tag: NfcTag): Deck.Button? {
        val named = deck.filter { it.label == tag.button }
        return named.singleOrNull() ?: named.firstOrNull { it.index == tag.place }
    }

    /** What [button] is called among those of its [deck]: with its number where another has its name. */
    fun called(deck: List<Deck.Button>, button: Deck.Button): String =
        if (deck.count { it.label == button.label } > 1) "${button.label} (${button.index + 1})" else button.label

    /** Whether tag [id], at [nowMs], is the touch that [last] (an id and when) already was. */
    fun sameTouch(last: Pair<String, Long>?, id: String, nowMs: Long): Boolean =
        last != null && last.first == id && nowMs - last.second in 0 until SAME_TOUCH_MS
}
