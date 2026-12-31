package dev.pocketdesk.android.ui

import org.json.JSONObject

/** A window open on the computer; [front] when it has the keyboard there. */
data class ComputerWindow(
    val id: String,
    val title: String,
    val program: String,
    val minimized: Boolean,
    val front: Boolean,
)

/** What can be done with a window; [word] is what the computer calls it. */
enum class WindowAct(val word: String) {
    SHOW("show"),
    MINIMIZE("minimize"),
    CLOSE("close"),
}

/** What the computer said about its open windows. */
sealed interface WindowsReply {
    /** Those open, the last used first where it knows, and what it can do with one. */
    data class Listed(val windows: List<ComputerWindow>, val can: Set<WindowAct>) : WindowsReply

    /** It asked the window; [done] when the window did so. */
    data class Asked(val done: Boolean) : WindowsReply

    /** It will not, or could not be asked, with the reason when there is one. */
    data class Refused(val why: String?) : WindowsReply

    /** Its desktop does not tell of its windows. */
    data object Unsupported : WindowsReply

    /** Its owner has turned this off. */
    data object Off : WindowsReply

    /** It said nothing: a Pocketdesk that does not know of this. */
    data object Silent : WindowsReply

    companion object {
        /** Reads `kdeconnect.pocketdesk.open_windows`'s answer, or the bridge's `{silent}`. */
        fun read(json: String): WindowsReply = runCatching {
            val reply = JSONObject(json)
            when {
                reply.optBoolean("silent") -> Silent
                reply.optBoolean("off") -> Off
                reply.optBoolean("unsupported") -> Unsupported
                !reply.optBoolean("ok") -> Refused(reply.optString("error").ifBlank { null })
                reply.has("done") -> Asked(reply.optBoolean("done"))
                else -> Listed(windows(reply), can(reply))
            }
        }.getOrElse { Refused(null) }

        private fun windows(reply: JSONObject): List<ComputerWindow> {
            val all = reply.optJSONArray("windows") ?: return emptyList()
            return (0 until all.length()).mapNotNull { at ->
                val said = all.optJSONObject(at) ?: return@mapNotNull null
                val id = said.optString("id").ifBlank { return@mapNotNull null }
                val program = said.optString("program")
                ComputerWindow(
                    id = id,
                    title = said.optString("title").ifBlank { program }.ifBlank { return@mapNotNull null },
                    program = program,
                    minimized = said.optBoolean("minimized"),
                    front = said.optBoolean("front"),
                )
            }.distinctBy { it.id }
        }

        private fun can(reply: JSONObject): Set<WindowAct> {
            val all = reply.optJSONArray("can") ?: return emptySet()
            val words = (0 until all.length()).map { all.optString(it) }
            return WindowAct.entries.filter { it.word in words }.toSet()
        }
    }
}
