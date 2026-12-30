package dev.pocketdesk.android.scan

import kotlin.math.abs
import kotlin.math.hypot
import org.json.JSONObject

/**
 * A code in the camera's picture. [across] and [down] say how far its middle
 * is from that of the part shown: 0 in the middle, 1 at an edge. [checked] is
 * false for a kind of code that cannot tell it was misread, or read in part.
 */
data class SeenCode(val text: String, val across: Float, val down: Float, val checked: Boolean = true) {
    /** Whether it is about in the frame its owner aims with. */
    val aimedAt: Boolean get() = abs(across) <= 0.7f && abs(down) <= 0.7f

    val fromMiddle: Float get() = hypot(across, down)

    companion object {
        /**
         * The code with its middle at [x], [y] of a picture [wide] by [high],
         * shown in a view of [viewWide] by [viewHigh] that it fills: what
         * does not fit is cut off alike at both sides.
         */
        fun at(text: String, x: Float, y: Float, wide: Int, high: Int, viewWide: Int, viewHigh: Int): SeenCode {
            val scale = maxOf(viewWide.toFloat() / wide, viewHigh.toFloat() / high)
            val fits = viewWide > 0 && viewHigh > 0
            val shownWide = if (fits) viewWide / scale else wide.toFloat()
            val shownHigh = if (fits) viewHigh / scale else high.toFloat()
            return SeenCode(text, across = (2 * x - wide) / shownWide, down = (2 * y - high) / shownHigh)
        }
    }
}

/**
 * Which of the codes in view is to be typed: the one nearest the middle,
 * read alike twice ([UNCHECKED_READS] times when it is not checked), and once
 * each time it comes into view. Pure, for JVM tests.
 */
class CodeWatch {
    private class Taken(var seenAt: Long, var missed: Int = 0)

    private val taken = HashMap<String, Taken>()
    private var candidate: String? = null
    private var alike = 0

    /**
     * The code to type of a picture at [now] (ms) that shows [codes]. None
     * is taken while not [free], as when the last one is still being typed.
     */
    fun look(codes: List<SeenCode>, now: Long, free: Boolean): String? {
        val inView = codes.mapTo(HashSet()) { it.text }
        taken.entries.removeAll { (text, last) ->
            if (text in inView) {
                last.seenAt = now
                last.missed = 0
            } else {
                last.missed++
            }
            // By pictures too: none are taken while the app is away.
            last.missed >= GONE_PICTURES && now - last.seenAt >= GONE_MS
        }
        val nearest = codes.filter { it.aimedAt }.minByOrNull { it.fromMiddle }
        alike = if (nearest != null && nearest.text == candidate) alike + 1 else 1
        candidate = nearest?.text
        if (!free || nearest == null || nearest.text in taken) return null
        if (alike < if (nearest.checked) READS else UNCHECKED_READS) return null
        taken[nearest.text] = Taken(now)
        return nearest.text
    }

    private companion object {
        const val READS = 2
        const val UNCHECKED_READS = 4
        const val GONE_PICTURES = 3

        /** Longer than a camera takes to focus again on a code it is held on. */
        const val GONE_MS = 3_000L
    }
}

/** The key pressed after each code, as the computer calls it. */
enum class ThenKey(val wire: String) {
    NONE(""),
    ENTER("enter"),
    TAB("tab"),
    ;

    companion object {
        fun of(wire: String?): ThenKey = entries.firstOrNull { it.wire == wire } ?: NONE
    }
}

/** What the computer said about a code it was to type. */
sealed interface CodeReply {
    data object Typed : CodeReply

    /** It will not, or could not be asked, with the reason when there is one. */
    data class Refused(val why: String?) : CodeReply

    /** Its owner has turned this off. */
    data object Off : CodeReply

    /** It said nothing: one that does not know of this, or it was cut off. */
    data object Silent : CodeReply

    companion object {
        /** Reads `kdeconnect.pocketdesk.type_text`'s answer, or the bridge's `{silent}`. */
        fun read(json: String): CodeReply = runCatching {
            val reply = JSONObject(json)
            when {
                reply.optBoolean("silent") -> Silent
                reply.optBoolean("off") -> Off
                reply.optBoolean("ok") -> Typed
                else -> Refused(reply.optString("error").ifBlank { null })
            }
        }.getOrElse { Refused(null) }
    }
}
