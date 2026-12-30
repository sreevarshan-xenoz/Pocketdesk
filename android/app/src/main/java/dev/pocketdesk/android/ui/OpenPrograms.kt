package dev.pocketdesk.android.ui

import org.json.JSONObject

/** A program of the computer's menu; [about] is what it is ("Web browser"), empty when the menu does not say. */
data class MenuProgram(val id: String, val name: String, val about: String)

/** What the computer said about the programs it can open. */
sealed interface OpenReply {
    /** Those of its menu, by name. */
    data class Listed(val programs: List<MenuProgram>) : OpenReply

    /** It opened the one called [name]. */
    data class Opened(val name: String) : OpenReply

    /** It will not, or could not be asked, with the reason when there is one. */
    data class Refused(val why: String?) : OpenReply

    /** Its owner has turned this off. */
    data object Off : OpenReply

    /** It said nothing: a Pocketdesk that does not know of this. */
    data object Silent : OpenReply

    companion object {
        /** Reads `kdeconnect.pocketdesk.open_program`'s answer, or the bridge's `{silent}`. */
        fun read(json: String): OpenReply = runCatching {
            val reply = JSONObject(json)
            when {
                reply.optBoolean("silent") -> Silent
                reply.optBoolean("off") -> Off
                !reply.optBoolean("ok") -> Refused(reply.optString("error").ifBlank { null })
                reply.has("opened") -> Opened(reply.optString("opened"))
                else -> Listed(programs(reply))
            }
        }.getOrElse { Refused(null) }

        private fun programs(reply: JSONObject): List<MenuProgram> {
            val all = reply.optJSONArray("programs") ?: return emptyList()
            return (0 until all.length()).mapNotNull { at ->
                val said = all.optJSONObject(at) ?: return@mapNotNull null
                val id = said.optString("id").ifBlank { return@mapNotNull null }
                val name = said.optString("name").ifBlank { return@mapNotNull null }
                MenuProgram(id, name, said.optString("about"))
            }.distinctBy { it.id }
        }

        /** Those of [programs] with every word of [typed] in their name or in what they are; a name that starts with it first. */
        fun fitting(programs: List<MenuProgram>, typed: String): List<MenuProgram> {
            val whole = SettingsSearch.plain(typed.trim())
            val words = whole.split(' ').filter { it.isNotEmpty() }
            if (words.isEmpty()) return programs
            return programs
                .filter { program ->
                    val text = SettingsSearch.plain("${program.name} ${program.about}")
                    words.all { it in text }
                }
                .sortedBy { !SettingsSearch.plain(it.name).startsWith(whole) }
        }
    }
}
