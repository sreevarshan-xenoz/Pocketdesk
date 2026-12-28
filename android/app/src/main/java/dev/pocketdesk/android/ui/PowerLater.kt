package dev.pocketdesk.android.ui

import java.time.Duration
import java.time.ZonedDateTime
import org.json.JSONObject

/** What the computer does with its power in [inSecs] ("Power off later"). */
data class PowerPlan(val action: PowerAction, val inSecs: Long)

/** What the computer said about its plan. */
sealed interface PowerLaterReply {
    /** The plan as it stands now; none when [plan] is null. */
    data class Now(val plan: PowerPlan?) : PowerLaterReply

    /** It will not, with its reason when it gave one. */
    data class Refused(val why: String?) : PowerLaterReply

    /** It said nothing: a Pocketdesk that does not know of plans, or a word lost. */
    data object Silent : PowerLaterReply

    /** This, or what [look] finds when nothing was said: it may have been done and its word lost. */
    fun orLook(look: () -> PowerLaterReply): PowerLaterReply = if (this == Silent) look() else this

    companion object {
        /** Reads `kdeconnect.pocketdesk.power_later`'s answer: `{ok, error?, plan}`, or the bridge's `{silent}`. */
        fun read(json: String): PowerLaterReply = runCatching {
            val reply = JSONObject(json)
            when {
                reply.optBoolean("silent") -> Silent
                reply.optBoolean("ok") -> Now(plan(reply.optJSONObject("plan")))
                else -> Refused(reply.optString("error").ifBlank { null })
            }
        }.getOrElse { Refused(null) }

        private fun plan(said: JSONObject?): PowerPlan? {
            val action = PowerAction.entries.find { it.wire == said?.optString("action") } ?: return null
            return PowerPlan(action, said?.optLong("in_secs") ?: 0)
        }
    }
}

object PowerLaterTime {
    /** The choices, in minutes from now. */
    val MINUTES = listOf(15, 30, 60, 120)

    /** Seconds from [now] until the clock next says [hour]:[minute], a minute away at least. */
    fun until(now: ZonedDateTime, hour: Int, minute: Int): Int {
        val today = now.toLocalDate().atTime(hour, minute).atZone(now.zone)
        val left = secs(now, today)
        if (left >= SOONEST_SECS) return left.toInt()
        val tomorrow = now.toLocalDate().plusDays(1).atTime(hour, minute).atZone(now.zone)
        // More than a day by a minute, or by the hour the clocks go back: the computer takes that.
        return secs(now, tomorrow).toInt()
    }

    /** Whole seconds, the last one begun counted: a moment early would be the minute before. */
    private fun secs(from: ZonedDateTime, to: ZonedDateTime): Long =
        Duration.between(from, to).let { if (it.nano > 0) it.seconds + 1 else it.seconds }

    private const val SOONEST_SECS = 60L
}
