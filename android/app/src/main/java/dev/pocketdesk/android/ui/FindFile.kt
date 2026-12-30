package dev.pocketdesk.android.ui

import org.json.JSONObject

/** What the computer said to a search for a file by its name. */
sealed interface FindReply {
    /**
     * Those it [found], the best fit first, below its [home] folder. There were [more] than it
     * names, or it looked in a [part] of its folders only.
     */
    data class Listed(val found: List<RemoteEntry>, val home: String, val more: Boolean, val part: Boolean) : FindReply

    /** It will not, or could not be asked, with the reason when there is one. */
    data class Refused(val why: String?) : FindReply

    /** Its owner has turned this off. */
    data object Off : FindReply

    /** It said nothing: a Pocketdesk that does not know of this. */
    data object Silent : FindReply

    companion object {
        /** The longest name to look for, in characters. */
        const val MOST_CHARS = 80

        /** Reads `kdeconnect.pocketdesk.find_file`'s answer, or the bridge's `{silent}`. */
        fun read(json: String): FindReply = runCatching {
            val reply = JSONObject(json)
            when {
                reply.optBoolean("silent") -> Silent
                reply.optBoolean("off") -> Off
                !reply.optBoolean("ok") -> Refused(reply.optString("error").ifBlank { null })
                else -> Listed(
                    found = remoteEntries(reply, "files").distinctBy { it.path },
                    home = reply.optString("home"),
                    more = reply.optBoolean("more"),
                    part = reply.optBoolean("part"),
                )
            }
        }.getOrElse { Refused(null) }
    }
}
