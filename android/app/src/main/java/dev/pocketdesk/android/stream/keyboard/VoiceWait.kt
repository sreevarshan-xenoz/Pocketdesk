package dev.pocketdesk.android.stream.keyboard

/**
 * What waits for the words voice typing still shows: they are typed a
 * second or so after they are said, and Stop or Enter pressed before that
 * is done after them, not in their place.
 */
class VoiceWait {
    private var waiting: List<() -> Unit> = emptyList()

    val any: Boolean get() = waiting.isNotEmpty()

    /**
     * Do [act] now, or after the words in [hearing] if there are some; true
     * when it is the first to wait, so the phrase is to be ended.
     */
    fun after(hearing: String, act: () -> Unit): Boolean {
        if (hearing.isBlank() && !any) {
            act()
            return false
        }
        waiting = waiting + act
        return waiting.size == 1
    }

    /** The words are typed: all that waited, in the order it was pressed. */
    fun settled() {
        val acts = waiting
        waiting = emptyList()
        acts.forEach { it() }
    }

    /** Closed meanwhile: nothing more is done. */
    fun drop() {
        waiting = emptyList()
    }
}
