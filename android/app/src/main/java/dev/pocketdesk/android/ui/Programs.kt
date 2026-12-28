package dev.pocketdesk.android.ui

import kotlin.math.roundToInt
import org.json.JSONObject

/** A program on the computer, all its processes as one ("End a stuck program"). [cpu] is of the whole computer. */
data class Program(val id: String, val name: String, val cpu: Int, val memory: Long, val stuck: Boolean)

/** What the computer said about its programs. */
sealed interface ProgramsReply {
    /** Those that use the most, the stuck ones first. */
    data class Listed(val programs: List<Program>) : ProgramsReply

    /** The end of one: gone, or [open] still after it was asked to close. */
    data class Ended(val open: Boolean) : ProgramsReply

    /** It will not, with its reason when it gave one. */
    data class Refused(val why: String?) : ProgramsReply

    /** It could not be asked. */
    data class Unreached(val why: String?) : ProgramsReply

    /** Its owner has not turned this on. */
    data object Off : ProgramsReply

    /** It said nothing: a Pocketdesk that does not know of this, or one kept busy. */
    data object Silent : ProgramsReply

    /** What to show after this once [next] came: a list stays when one ask of many goes unanswered. */
    fun then(next: ProgramsReply): ProgramsReply =
        if (this is Listed && (next is Unreached || next == Silent)) this else next

    companion object {
        /** Reads `kdeconnect.pocketdesk.programs`' answer, or the bridge's `{silent}`. */
        fun read(json: String): ProgramsReply = runCatching {
            val reply = JSONObject(json)
            when {
                reply.optBoolean("silent") -> Silent
                reply.optBoolean("off") -> Off
                !reply.optBoolean("ok") -> Refused(reply.optString("error").ifBlank { null })
                reply.has("open") -> Ended(reply.optBoolean("open"))
                else -> Listed(programs(reply))
            }
        }.getOrElse { Refused(null) }

        private fun programs(reply: JSONObject): List<Program> {
            val all = reply.optJSONArray("programs") ?: return emptyList()
            return (0 until all.length()).mapNotNull { at ->
                val said = all.optJSONObject(at) ?: return@mapNotNull null
                val id = said.optString("id").ifBlank { return@mapNotNull null }
                val cpu = said.optDouble("cpu", 0.0).takeIf { it.isFinite() } ?: 0.0
                Program(
                    id = id,
                    name = said.optString("name").ifBlank { "?" },
                    cpu = cpu.roundToInt().coerceIn(0, 100),
                    memory = said.optLong("memory").coerceAtLeast(0),
                    stuck = said.optBoolean("stuck"),
                )
            }.distinctBy { it.id }
        }
    }
}

/** How many asks in a row go unanswered before a computer that never answered one counts as too old to. */
private const val SILENCES = 3

/** The asks for a computer's programs so far: the [reply] to show, and whether to ask again. */
data class Asking(val reply: ProgramsReply? = null, private val knows: Boolean = false, private val silences: Int = 0) {
    val goesOn: Boolean get() = knows || silences < SILENCES

    fun after(now: ProgramsReply): Asking = when (now) {
        ProgramsReply.Silent -> copy(silences = silences + 1)
        is ProgramsReply.Unreached -> copy(reply = reply?.then(now) ?: now)
        else -> Asking(reply?.then(now) ?: now, knows = true)
    }

    /** The program [id] has ended: not shown again before the computer lists it anew. */
    fun without(id: String): Asking {
        val listed = reply as? ProgramsReply.Listed ?: return this
        return copy(reply = ProgramsReply.Listed(listed.programs.filter { it.id != id }))
    }
}
