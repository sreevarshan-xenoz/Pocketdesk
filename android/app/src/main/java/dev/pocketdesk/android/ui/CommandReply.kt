package dev.pocketdesk.android.ui

import org.json.JSONObject

/** What came of a command run on the computer. */
sealed interface CommandOutcome {
    /** It ended with [code] ([stopped]: at the computer's time limit instead). [cut]: only the end of its output came. */
    data class Ran(
        val code: Int,
        val output: String,
        val errors: String,
        val cut: Boolean = false,
        val stopped: Boolean = false,
    ) : CommandOutcome

    /** The computer did not run it, and why. */
    data class Refused(val why: String?) : CommandOutcome
}

/**
 * Reads the answers to `kdeconnect.pocketdesk.exec`: `{stdout, stderr,
 * exit_code, truncated?, timed_out?}`, or `{refused, stderr}` with the reason.
 */
object CommandReply {
    fun read(json: String): CommandOutcome = runCatching {
        val reply = JSONObject(json)
        val errors = reply.optString("stderr").trimEnd()
        if (reply.optBoolean("refused")) return@runCatching CommandOutcome.Refused(errors.ifBlank { null })
        val stopped = reply.optBoolean("timed_out")
        CommandOutcome.Ran(
            code = reply.optInt("exit_code", -1),
            output = reply.optString("stdout").trimEnd(),
            // The time limit is said in the phone's own words.
            errors = if (stopped) "" else errors,
            cut = reply.optBoolean("truncated"),
            stopped = stopped,
        )
    }.getOrElse { CommandOutcome.Refused(null) }
}
