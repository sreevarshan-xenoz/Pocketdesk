package dev.pocketdesk.android.ui

import org.json.JSONObject

/** A screen of the computer whose brightness can be changed; its [name] is blank when the computer knows none. */
data class ComputerScreen(val id: String, val name: String, val builtIn: Boolean, val percent: Int)

/** What the computer said about how bright its screens are. */
sealed interface BrightnessReply {
    /** Those it can change, none on many a computer. */
    data class Listed(val screens: List<ComputerScreen>) : BrightnessReply

    /** One was set. */
    data class Set(val percent: Int) : BrightnessReply

    /** It will not, or could not be asked, with the reason when there is one. */
    data class Refused(val why: String?) : BrightnessReply

    /** Its owner has turned this off. */
    data object Off : BrightnessReply

    /** It said nothing, or that a monitor did not: a Pocketdesk that does not know of this, or a change that may have been made. */
    data object Silent : BrightnessReply

    companion object {
        /** The least there is: no screen goes out. */
        const val LEAST = 1

        /** Reads `kdeconnect.pocketdesk.brightness`' answer, or the bridge's `{silent}`. */
        fun read(json: String): BrightnessReply = runCatching {
            val reply = JSONObject(json)
            when {
                reply.optBoolean("silent") || reply.optBoolean("unsure") -> Silent
                reply.optBoolean("off") -> Off
                !reply.optBoolean("ok") -> Refused(reply.optString("error").ifBlank { null })
                reply.has("percent") -> Set(held(reply.optInt("percent")))
                else -> Listed(screens(reply))
            }
        }.getOrElse { Refused(null) }

        private fun held(percent: Int): Int = percent.coerceIn(LEAST, 100)

        private fun screens(reply: JSONObject): List<ComputerScreen> {
            val all = reply.optJSONArray("screens") ?: return emptyList()
            return (0 until all.length()).mapNotNull { at ->
                val said = all.optJSONObject(at) ?: return@mapNotNull null
                val id = said.optString("id").ifBlank { return@mapNotNull null }
                ComputerScreen(id, said.optString("name").trim(), said.optBoolean("built_in"), held(said.optInt("percent")))
            }.distinctBy { it.id }
        }
    }
}
