package dev.pocketdesk.android.ui

import android.content.Context
import dev.pocketdesk.android.Prefs
import org.json.JSONArray
import org.json.JSONObject

/** A text its owner types often, kept on this phone only. */
data class SavedText(
    val id: String,
    /** What it is called, or empty: its first line stands in the list then. */
    val name: String,
    val text: String,
    /** Whether Enter is pressed after it. */
    val enter: Boolean,
) {
    /** How it is called in the list. */
    val shown: String
        get() = name.ifBlank { text.lineSequence().firstOrNull { it.isNotBlank() }.orEmpty().trim() }
}

/** The saved texts, by name. Kept apart from the page so it is tested. */
object SavedTexts {
    /** The longest one, in the bytes the computer counts. */
    const val MAX_BYTES = 8 * 1024

    /** The most there can be. */
    const val MOST = 200

    fun all(context: Context): List<SavedText> = read(Prefs.savedTexts(context))

    fun save(context: Context, text: SavedText) = Prefs.setSavedTexts(context, write(with(all(context), text)))

    fun delete(context: Context, id: String) =
        Prefs.setSavedTexts(context, write(all(context).filterNot { it.id == id }))

    /** Whether [text] can be saved: it holds something, and the computer would take it. */
    fun fits(text: String): Boolean = text.isNotBlank() && text.toByteArray().size <= MAX_BYTES

    /** [texts] with [text] in the place of the one it was, or beside them. */
    fun with(texts: List<SavedText>, text: SavedText): List<SavedText> =
        sorted(texts.filterNot { it.id == text.id } + text)

    private fun sorted(texts: List<SavedText>) =
        texts.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.shown })

    fun read(json: String?): List<SavedText> = runCatching {
        val all = JSONArray(json.orEmpty().ifEmpty { return emptyList() })
        val texts = (0 until all.length()).mapNotNull { at ->
            val said = all.optJSONObject(at) ?: return@mapNotNull null
            SavedText(
                id = said.optString("id").ifEmpty { return@mapNotNull null },
                name = said.optString("name"),
                text = said.optString("text").ifBlank { return@mapNotNull null },
                enter = said.optBoolean("enter"),
            )
        }
        sorted(texts.distinctBy { it.id })
    }.getOrDefault(emptyList())

    fun write(texts: List<SavedText>): String = JSONArray().apply {
        for (text in texts) {
            put(
                JSONObject()
                    .put("id", text.id)
                    .put("name", text.name)
                    .put("text", text.text)
                    .put("enter", text.enter),
            )
        }
    }.toString()
}
