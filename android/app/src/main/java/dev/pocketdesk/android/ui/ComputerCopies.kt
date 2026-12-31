package dev.pocketdesk.android.ui

import org.json.JSONObject

/** A text the computer keeps of its clipboard's history. */
data class ComputerCopy(
    val id: String,
    /** Its beginning, which is all of it unless [more]. */
    val text: String,
    val more: Boolean,
    val from: From,
    /** When it was copied, in seconds since 1970; 0 when the computer did not say. */
    val at: Long,
) {
    enum class From(val word: String) {
        COMPUTER("computer"),
        THIS_PHONE("you"),
        ANOTHER("other"),
    }
}

/** What the computer said about its clipboard's history. */
sealed interface CopiesReply {
    /** Those found, the newest first; [any] when it keeps some at all. */
    data class Listed(val copies: List<ComputerCopy>, val any: Boolean) : CopiesReply

    /** One whole, or as much as the computer kept when it is [cut]. */
    data class Whole(val text: String, val cut: Boolean) : CopiesReply

    /** One is on the computer's clipboard again. */
    data object Put : CopiesReply

    /** It will not, or could not be asked, with the reason when there is one. */
    data class Refused(val why: String?) : CopiesReply

    /** It keeps none, or does not show them. */
    data object Off : CopiesReply

    /** It said nothing: a Pocketdesk that does not know of this. */
    data object Silent : CopiesReply

    companion object {
        /** Reads `kdeconnect.pocketdesk.clip_history`'s answer, or the bridge's `{silent}`. */
        fun read(json: String): CopiesReply = runCatching {
            val reply = JSONObject(json)
            when {
                reply.optBoolean("silent") -> Silent
                reply.optBoolean("off") -> Off
                !reply.optBoolean("ok") -> Refused(reply.optString("error").ifBlank { null })
                reply.optBoolean("put") -> Put
                reply.has("text") -> Whole(reply.getString("text"), reply.optBoolean("cut"))
                else -> Listed(copies(reply), reply.optBoolean("any"))
            }
        }.getOrElse { Refused(null) }

        private fun copies(reply: JSONObject): List<ComputerCopy> {
            val all = reply.optJSONArray("entries") ?: return emptyList()
            return (0 until all.length()).mapNotNull { at ->
                val said = all.optJSONObject(at) ?: return@mapNotNull null
                val from = said.optString("from")
                ComputerCopy(
                    id = said.optString("id").ifBlank { return@mapNotNull null },
                    text = said.optString("text").ifBlank { return@mapNotNull null },
                    more = said.optBoolean("more"),
                    from = ComputerCopy.From.entries.firstOrNull { it.word == from } ?: ComputerCopy.From.ANOTHER,
                    at = said.optLong("at"),
                )
            }.distinctBy { it.id }
        }
    }
}
