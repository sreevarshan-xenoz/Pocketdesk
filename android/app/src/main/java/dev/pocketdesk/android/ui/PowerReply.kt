package dev.pocketdesk.android.ui

import org.json.JSONObject

/** What a phone may ask of the computer's power; [wire] is its name there. */
enum class PowerAction(val wire: String) {
    SLEEP("sleep"),
    HIBERNATE("hibernate"),
    RESTART("restart"),
    SHUT_DOWN("shutdown"),
    ;

    /** Whether it ends the programs open there, and so is asked about first. */
    val endsPrograms: Boolean get() = this == RESTART || this == SHUT_DOWN
}

/** What came of asking for a [PowerAction]. */
sealed interface PowerOutcome {
    /** The computer is doing it. */
    data object Done : PowerOutcome

    /** It will not, with its reason when it gave one. */
    data class Refused(val why: String?) : PowerOutcome

    /** Asked, but it did not say: one up to 0.9.1 never does. */
    data object Silent : PowerOutcome
}

/** Reads the answers to `kdeconnect.pocketdesk.power`: `{action, ok, error?}`, or `{silent}` from the bridge. */
object PowerReply {
    fun read(json: String): PowerOutcome = runCatching {
        val reply = JSONObject(json)
        when {
            reply.optBoolean("silent") -> PowerOutcome.Silent
            reply.optBoolean("ok") -> PowerOutcome.Done
            else -> PowerOutcome.Refused(reply.optString("error").ifBlank { null })
        }
    }.getOrElse { PowerOutcome.Refused(null) }
}
