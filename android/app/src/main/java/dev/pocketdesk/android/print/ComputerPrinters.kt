package dev.pocketdesk.android.print

import dev.pocketdesk.android.HostStore
import org.json.JSONObject

/** A printer of a computer; [papers] by their names in the protocol, the one it is set to first. */
data class ComputerPrinter(
    val id: String,
    val name: String,
    val colour: Boolean,
    val bothSides: Boolean,
    val papers: List<String>,
)

/** What to print a document on, and how. */
data class PrintAsk(
    val printer: String,
    val title: String,
    val copies: Int,
    val colour: Boolean,
    val sides: Sides,
    val paper: String?,
) {
    enum class Sides(val word: String) { ONE("one"), LONG("long"), SHORT("short") }

    fun json(): String = JSONObject()
        .put("printer", printer)
        .put("title", title)
        .put("copies", copies.coerceIn(1, MOST_COPIES))
        .put("colour", colour)
        .put("sides", sides.word)
        // Left out when null: the printer's own.
        .put("paper", paper)
        .toString()

    private companion object {
        const val MOST_COPIES = 99
    }
}

/** The computers' printers as Android's print dialog knows them; kept apart from Android so it is tested. */
object ComputerPrinters {
    /** The largest document a computer takes. */
    const val MOST_BYTES = 64L shl 20

    /** The printers in the computer's answer; null when it told of none it would let the phone use. */
    fun read(json: String): List<ComputerPrinter>? = runCatching {
        val reply = JSONObject(json)
        if (!reply.optBoolean("ok")) return null
        val all = reply.optJSONArray("printers") ?: return emptyList()
        (0 until all.length()).mapNotNull { at ->
            val said = all.optJSONObject(at) ?: return@mapNotNull null
            val id = said.optString("id").ifBlank { return@mapNotNull null }
            val papers = said.optJSONArray("papers")
            ComputerPrinter(
                id = id,
                name = said.optString("name").trim().ifBlank { id },
                // Null when it did not say: the print dialog has both then.
                colour = said.optBoolean("colour", true),
                bothSides = said.optBoolean("both_sides"),
                papers = (0 until (papers?.length() ?: 0)).map { papers!!.optString(it) },
            )
        }.distinctBy { it.id }
    }.getOrNull()

    /**
     * What Android remembers a printer by: the computer's own id, which stays when its address
     * changes, and the printer's.
     */
    fun localId(computer: String, printer: String): String = "$computer\n$printer"

    /** The computer and the printer in [localId], or null when it is none of ours. */
    fun parts(localId: String): Pair<String, String>? {
        val at = localId.indexOf('\n')
        return if (at <= 0 || at == localId.lastIndex) null else localId.take(at) to localId.substring(at + 1)
    }

    /** The saved computer that [computer] of a [localId] names; [idOf] is its own id, when it is known. */
    fun host(computer: String, hosts: List<HostStore.Host>, idOf: (String) -> String?): HostStore.Host? =
        hosts.firstOrNull { name(it, idOf) == computer } ?: hosts.firstOrNull { it.address == computer }

    /** What a [localId] calls [host]. */
    fun name(host: HostStore.Host, idOf: (String) -> String?): String =
        idOf(host.address)?.ifBlank { null } ?: host.address

    /**
     * The papers to offer, the first one chosen at first: the printer's, or the two most used when it
     * told of none, by where the phone is.
     */
    fun papers(known: List<String>, country: String): List<String> = known.ifEmpty {
        if (country.uppercase() in LETTER_COUNTRIES) listOf("letter", "a4") else listOf("a4", "letter")
    }

    private val LETTER_COUNTRIES = setOf("US", "CA", "MX", "CL", "CO", "PH", "PR", "VE", "GT", "CR", "DO", "SV", "NI", "PA")
}
