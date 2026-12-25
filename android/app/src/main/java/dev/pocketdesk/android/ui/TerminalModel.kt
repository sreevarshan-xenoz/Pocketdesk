package dev.pocketdesk.android.ui

import android.view.KeyEvent
import dev.pocketdesk.android.stream.keyboard.KeyAction
import org.json.JSONObject

/** A run of a terminal row's cells drawn alike, from column [col]; colours are ARGB, null for the usual ones. */
data class TerminalRun(
    val col: Int,
    val text: String,
    val fore: Int?,
    val ground: Int?,
    val bold: Boolean,
    val dim: Boolean,
    val italic: Boolean,
    val underlined: Boolean,
)

/** What a terminal shows now, as the bridge reads it. */
data class TerminalView(
    val version: Long,
    val state: State,
    /** Why it was refused or ended, in the computer's words; often empty. */
    val why: String,
    val rows: List<List<TerminalRun>>,
    /** The cursor's row and column, or null while it is hidden or out of sight. */
    val cursor: Pair<Int, Int>?,
    /** How many lines above the end it shows. */
    val back: Int,
) {
    enum class State { WAITING, OPEN, REFUSED, ENDED }

    /** Its text, for a copy or a screen reader: no empty lines at the end. */
    val text: String by lazy {
        rows.joinToString("\n") { row ->
            buildString {
                for (run in row) {
                    while (length < run.col) append(' ')
                    append(run.text)
                }
            }.trimEnd()
        }.trimEnd()
    }

    companion object {
        /** Read the bridge's JSON; null when nothing changed, or for what cannot be read. */
        fun read(json: String): TerminalView? = if (json.isEmpty()) {
            null
        } else {
            runCatching {
                val o = JSONObject(json)
                val rows = o.getJSONArray("rows")
                val cursor = o.optJSONArray("cursor")
                TerminalView(
                    version = o.getLong("version"),
                    state = when (o.getString("state")) {
                        "open" -> State.OPEN
                        "refused" -> State.REFUSED
                        "ended" -> State.ENDED
                        else -> State.WAITING
                    },
                    why = o.optString("why"),
                    rows = List(rows.length()) { r ->
                        val row = rows.getJSONArray(r)
                        List(row.length()) { i -> run(row.getJSONObject(i)) }
                    },
                    cursor = cursor?.let { it.getInt(0) to it.getInt(1) },
                    back = o.optInt("back"),
                )
            }.getOrNull()
        }

        private fun run(o: JSONObject): TerminalRun {
            val style = o.optInt("s")
            fun colour(key: String) = if (o.has(key)) o.getInt(key) or OPAQUE else null
            return TerminalRun(
                col = o.getInt("x"),
                text = o.getString("t"),
                fore = colour("f"),
                ground = colour("b"),
                bold = style and 1 != 0,
                dim = style and 2 != 0,
                italic = style and 4 != 0,
                underlined = style and 8 != 0,
            )
        }

        private const val OPAQUE = 0xFF shl 24
    }
}

/** How the keyboard's actions are typed into a terminal. */
object TerminalKeys {
    /** A key by the bridge's name for it, with 1 Ctrl, 2 Alt, 4 Shift. */
    data class Press(val name: String, val modifiers: Int)

    /** The press for a key [action], or null for one a terminal has no use for. */
    fun press(action: KeyAction): Press? = when (action) {
        is KeyAction.Text -> null
        is KeyAction.Tap -> name(action.keyCode)?.let { Press(it, 0) }
        is KeyAction.Combo -> {
            val held = action.modifiers.sumOf {
                when (it) {
                    KeyEvent.KEYCODE_CTRL_LEFT -> 1
                    KeyEvent.KEYCODE_ALT_LEFT -> 2
                    KeyEvent.KEYCODE_SHIFT_LEFT -> 4
                    // The Windows key is no terminal's: the key alone would type something else.
                    else -> SUPER
                }
            }
            if (held >= SUPER) null else name(action.keyCode)?.let { Press(it, held) }
        }
    }

    private const val SUPER = 8

    private fun name(keyCode: Int): String? = when (keyCode) {
        KeyEvent.KEYCODE_DPAD_UP -> "up"
        KeyEvent.KEYCODE_DPAD_DOWN -> "down"
        KeyEvent.KEYCODE_DPAD_LEFT -> "left"
        KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
        KeyEvent.KEYCODE_MOVE_HOME -> "home"
        KeyEvent.KEYCODE_MOVE_END -> "end"
        KeyEvent.KEYCODE_PAGE_UP -> "pageup"
        KeyEvent.KEYCODE_PAGE_DOWN -> "pagedown"
        KeyEvent.KEYCODE_INSERT -> "insert"
        KeyEvent.KEYCODE_FORWARD_DEL -> "delete"
        KeyEvent.KEYCODE_DEL -> "backspace"
        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> "enter"
        KeyEvent.KEYCODE_ESCAPE -> "escape"
        KeyEvent.KEYCODE_TAB -> "tab"
        in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "f${keyCode - KeyEvent.KEYCODE_F1 + 1}"
        in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> ('a' + (keyCode - KeyEvent.KEYCODE_A)).toString()
        in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> ('0' + (keyCode - KeyEvent.KEYCODE_0)).toString()
        KeyEvent.KEYCODE_SPACE -> " "
        KeyEvent.KEYCODE_MINUS -> "-"
        KeyEvent.KEYCODE_EQUALS -> "="
        KeyEvent.KEYCODE_LEFT_BRACKET -> "["
        KeyEvent.KEYCODE_RIGHT_BRACKET -> "]"
        KeyEvent.KEYCODE_BACKSLASH -> "\\"
        KeyEvent.KEYCODE_SEMICOLON -> ";"
        KeyEvent.KEYCODE_APOSTROPHE -> "'"
        KeyEvent.KEYCODE_COMMA -> ","
        KeyEvent.KEYCODE_PERIOD -> "."
        KeyEvent.KEYCODE_SLASH -> "/"
        KeyEvent.KEYCODE_GRAVE -> "`"
        else -> null
    }
}
