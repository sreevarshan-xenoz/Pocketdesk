package dev.pocketdesk.android.ui

import dev.pocketdesk.android.R
import org.json.JSONObject

/**
 * The computer's deck (F1), as the phone shows it: the buttons its owner
 * set up, by index, label and kind. The rules are kept apart from Android
 * so they are tested; [parse] and [outcome] only read the JSON into them.
 */
object Deck {
    /** One button: [index] in the computer's list, pressed with [label]. */
    data class Button(val index: Int, val label: String, val kind: String, val page: String? = null)

    /**
     * The computer's answer: its buttons, its [pages] by name (BF5), and the
     * page of the program in [front] there, if one is tied to it;
     * [frontKnown] is false when the computer could not tell this time.
     */
    data class Listing(
        val buttons: List<Button>,
        val pages: List<String>,
        val front: String?,
        val frontKnown: Boolean = true,
    )

    /**
     * How a press went: [ok], or the computer's [reason]; [waiting] when it
     * waits for the computer's owner (a task that asks first); [steps] for a
     * button of recorded steps, which go on after the answer.
     */
    data class Outcome(
        val ok: Boolean,
        val reason: String?,
        val waiting: Boolean = false,
        val steps: Steps? = null,
    )

    /** What a press did to the computer's recorded steps: began them, or ended those going on. */
    enum class Steps { STARTED, STOPPED }

    /** The kinds a button may have; any other is shown as keys. */
    val KINDS = listOf("keys", "task", "media", "link", "text", "steps")

    /**
     * Each kind's icon, on the deck sheet and the widget (I2): keys a
     * keyboard, a task a gear, media play, a link the globe, text the
     * clipboard, recorded steps a finger.
     */
    fun iconRes(kind: String): Int = when (kind) {
        "task" -> R.drawable.ic_ll_settings
        "media" -> R.drawable.ic_ll_play
        "link" -> R.drawable.ic_ll_language
        "text" -> R.drawable.ic_ll_clipboard
        "steps" -> R.drawable.ic_ll_touch
        else -> R.drawable.ic_ll_keyboard
    }

    /** Buttons a row holds: the owner's choice, 2 to 4. */
    const val DEFAULT_COLUMNS = 3
    fun columns(choice: Int): Int = choice.coerceIn(2, 4)

    /** A listed entry as a button, or null when it cannot be one. */
    fun button(index: Int, label: String, kind: String): Button? {
        if (index < 0 || label.isBlank()) return null
        return Button(index, label, kind.takeIf { it in KINDS } ?: "keys")
    }

    /** A press's answer: ok, or why not (null when the computer gave none). */
    fun outcome(ok: Boolean, reason: String?, waiting: Boolean = false, steps: String? = null): Outcome =
        Outcome(
            ok,
            if (ok) null else reason?.takeIf { it.isNotBlank() },
            ok && waiting,
            when (steps.takeIf { ok }) {
                "started" -> Steps.STARTED
                "stopped" -> Steps.STOPPED
                else -> null
            },
        )

    /** The buttons in rows of [columns], the last row short. */
    fun rows(buttons: List<Button>, columns: Int): List<List<Button>> =
        buttons.chunked(columns(columns))

    /** The buttons in the computer's answer, in its order; bad entries left out. */
    fun parse(json: String): List<Button> {
        val array = JSONObject(json).optJSONArray("buttons") ?: return emptyList()
        return (0 until array.length()).mapNotNull { i ->
            val entry = array.optJSONObject(i) ?: return@mapNotNull null
            button(entry.optInt("index", -1), entry.optString("label"), entry.optString("kind"))
                ?.copy(page = entry.optString("page").ifBlank { null })
        }
    }

    /** The computer's whole answer; one from before pages has none. */
    fun listing(json: String): Listing {
        val body = JSONObject(json)
        val names = body.optJSONArray("pages")
        val pages = (0 until (names?.length() ?: 0)).mapNotNull { names?.optString(it)?.ifBlank { null } }
        return Listing(
            parse(json),
            pages,
            body.optString("front").takeIf { it in pages },
            body.optBoolean("front_known", true),
        )
    }

    /** [now], with the front page last heard while the computer cannot tell: not a change of program. */
    fun heard(before: Listing?, now: Listing): Listing =
        if (now.frontKnown) now else now.copy(front = before?.front)

    /** The answer as the widget keeps it: without what was in front just then. */
    fun toKeep(json: String): String = runCatching {
        JSONObject(json).apply {
            remove("front")
            remove("front_known")
        }.toString()
    }.getOrDefault(json)

    /**
     * The page to show after an answer (null for all the buttons): the one
     * of the program that just came to the front, else the one [shown], so a
     * page picked here stays until another program comes to the front.
     */
    fun turn(shown: String?, frontBefore: String?, now: Listing, follow: Boolean): String? = when {
        follow && now.front != null && now.front != frontBefore -> now.front
        else -> shown?.takeIf { it in now.pages }
    }

    /** What page [page] shows: its own buttons and those on every page; all of them with no page. */
    fun onPage(buttons: List<Button>, page: String?): List<Button> =
        if (page == null) buttons else buttons.filter { it.page == null || it.page == page }

    /** A press's answer as JSON. */
    fun outcome(json: String): Outcome {
        val body = JSONObject(json)
        return outcome(
            body.optBoolean("ok", false),
            body.optString("reason"),
            body.optBoolean("waiting", false),
            body.optString("steps"),
        )
    }
}
