package dev.pocketdesk.android.ui

/**
 * The first steps Home shows someone new: a computer paired, its screen
 * seen, a file sent. Only on a phone that had no computer when this app
 * first opened, never on one that knows Pocketdesk already, and until they
 * are done or put away. What is kept is a word: "on" with the steps done
 * after it, or "off".
 */
object FirstSteps {
    enum class Step {
        /** The computer's screen, seen in a session. */
        SCREEN,

        /** A file sent to it. */
        FILE,
    }

    const val OFF = "off"
    private const val ON = "on"

    /** What to keep as Home opens, or null when [kept] is settled already. */
    fun begun(kept: String?, hasSaved: Boolean): String? = when {
        kept != null -> null
        hasSaved -> OFF
        else -> ON
    }

    /** The steps done, or null when none are shown. */
    fun done(kept: String?): Set<Step>? {
        val words = kept.orEmpty().split(',')
        if (words.first() != ON) return null
        return Step.entries.filterTo(mutableSetOf()) { it.name in words }
    }

    /** What to keep once [step] is done, or null when that changes nothing. */
    fun with(kept: String?, step: Step): String? {
        val done = done(kept) ?: return null
        if (step in done) return null
        return (listOf(ON) + (done + step).map { it.name }).joinToString(",")
    }

    /** The step to do next, or null when all of [done] is. */
    fun next(done: Set<Step>): Step? = Step.entries.firstOrNull { it !in done }
}
