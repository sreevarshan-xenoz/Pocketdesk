package dev.pocketdesk.android.print

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.os.ParcelFileDescriptor
import android.print.PrintAttributes
import android.print.PrintAttributes.MediaSize
import android.print.PrinterCapabilitiesInfo
import android.print.PrinterId
import android.print.PrinterInfo
import android.printservice.PrintJob
import android.printservice.PrintService
import android.printservice.PrinterDiscoverySession
import android.util.Log
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.ui.plainErrorText
import java.io.File
import java.io.IOException
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The computers' printers in the phone's own print dialog, from any app: only Android binds this,
 * while that dialog is open or a document of ours is on its way. A document comes from Android as a
 * PDF; it is kept in the app's cache until the computer has it.
 */
class ComputerPrintService : PrintService() {
    // Android's print calls are for the main thread alone.
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    override fun onCreate() {
        super.onCreate()
        // What a process that ended in the middle left.
        scope.launch(Dispatchers.IO) { folder().listFiles()?.filter { it.name !in sending }?.forEach { it.delete() } }
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    override fun onCreatePrinterDiscoverySession(): PrinterDiscoverySession = Discovery()

    override fun onPrintJobQueued(job: PrintJob) {
        val info = job.info
        val parts = info.printerId?.localId?.let(ComputerPrinters::parts)
        val host = parts?.let { (computer, _) -> ComputerPrinters.host(computer, reachedFirst(computer)) { idOf(it) } }
        // Asked for last: what it gives is ours to close.
        val document = if (host == null) null else job.document.data
        if (parts == null || host == null || document == null) {
            job.fail(getString(R.string.print_no_computer))
            return
        }
        val ask = PrintAsk(
            printer = parts.second,
            title = info.label.orEmpty(),
            copies = info.copies,
            colour = info.attributes.colorMode != PrintAttributes.COLOR_MODE_MONOCHROME,
            sides = when (info.attributes.duplexMode) {
                PrintAttributes.DUPLEX_MODE_LONG_EDGE -> PrintAsk.Sides.LONG
                PrintAttributes.DUPLEX_MODE_SHORT_EDGE -> PrintAsk.Sides.SHORT
                else -> PrintAsk.Sides.ONE
            },
            paper = info.attributes.mediaSize?.let(::paperOf),
        )
        val name = nameOf(job)
        // Now, for a cancel may be the next call.
        stopped -= name
        sending += name
        job.start()
        scope.launch {
            val sent = withContext(Dispatchers.IO) { send(host, name, document, ask) }
            val why = sent.exceptionOrNull()
            when {
                job.isCancelled -> Unit
                why == null -> job.complete()
                else -> {
                    Log.w(TAG, "A document was not printed", why)
                    job.fail(getString(R.string.print_failed, plainErrorText(why.message)))
                }
            }
        }
    }

    override fun onRequestCancelPrintJob(job: PrintJob) {
        val name = nameOf(job)
        if (name in sending) stopped += name
        job.cancel()
        // Again until it ended: it may not have come to the bridge yet.
        scope.launch(Dispatchers.IO) {
            while (name in sending) {
                runCatching { RustCore.cancelPrint(name) }
                delay(200)
            }
        }
    }

    private fun send(host: HostStore.Host, name: String, document: ParcelFileDescriptor, ask: PrintAsk): Result<Unit> {
        val kept = File(folder(), name)
        return try {
            keep(document, kept)
            RustCore.start(applicationContext)
            if (name in stopped) throw IOException("cancelled")
            val file = ParcelFileDescriptor.open(kept, ParcelFileDescriptor.MODE_READ_ONLY)
            RustCore.print(host.address, host.controlPort, file, name, ask.json())
        } catch (e: Throwable) {
            Result.failure(e)
        } finally {
            kept.delete()
            sending -= name
            stopped -= name
        }
    }

    /** The document, which Android gives as a pipe, in [into]: the computer wants its size first. */
    private fun keep(document: ParcelFileDescriptor, into: File) {
        ParcelFileDescriptor.AutoCloseInputStream(document).use { from ->
            into.outputStream().use { to ->
                val room = ByteArray(64 * 1024)
                var size = 0L
                while (true) {
                    val read = from.read(room)
                    if (read < 0) break
                    size += read
                    if (size > ComputerPrinters.MOST_BYTES) throw IOException(getString(R.string.print_too_large))
                    to.write(room, 0, read)
                }
            }
        }
    }

    /** The saved computers, the one [computer] last answered at first. */
    private fun reachedFirst(computer: String) =
        HostStore.hosts(this).sortedBy { it.address != answered[computer] }

    private fun folder() = File(cacheDir, "print").apply { mkdirs() }

    private fun nameOf(job: PrintJob) = "${job.id.hashCode().toUInt()}.pdf"

    private fun idOf(address: String): String? = HostStore.pairedDesktopId(this, address)

    /** One look for printers, as long as the dialog is open. */
    private inner class Discovery : PrinterDiscoverySession() {
        private var look: Job? = null

        override fun onStartPrinterDiscovery(priorityList: MutableList<PrinterId>) = lookNow()

        override fun onStopPrinterDiscovery() {
            look?.cancel()
        }

        // Android asks right after the start, about those it remembers: that look finds them.
        override fun onValidatePrinters(printerIds: MutableList<PrinterId>) {
            if (look?.isActive != true) lookNow()
        }

        override fun onStartPrinterStateTracking(printerId: PrinterId) {
            // One Android remembers, picked before the look came to it.
            if (printers.none { it.id == printerId && it.capabilities != null } && look?.isActive != true) lookNow()
        }

        override fun onStopPrinterStateTracking(printerId: PrinterId) = Unit

        override fun onDestroy() {
            look?.cancel()
        }

        /** Ask every saved computer at once; each one's printers show as it answers. */
        private fun lookNow() {
            look?.cancel()
            look = scope.launch {
                val app = applicationContext
                val told = mutableSetOf<String>()
                for (host in HostStore.hosts(app)) {
                    launch {
                        val answer = withContext(Dispatchers.IO) {
                            runCatching {
                                RustCore.start(app)
                                RustCore.printers(host.address, host.controlPort).getOrThrow()
                            }
                        }
                        val found = answer.getOrNull()?.let(ComputerPrinters::read)
                        if (found == null) Log.i(TAG, "A computer told of no printers", answer.exceptionOrNull())
                        val computer = ComputerPrinters.name(host, ::idOf)
                        if (found != null) {
                            told += computer
                            answered[computer] = host.address
                        }
                        // Silent at one address and heard at another: it is there.
                        val there = found == null && computer in told
                        if (!isDestroyed && !there) show(host, computer, found.orEmpty())
                    }
                }
            }
        }

        private fun show(host: HostStore.Host, computer: String, found: List<ComputerPrinter>) {
            val now = found.map { printer(computer, HostStore.shownName(applicationContext, host.address), it) }
            val ids = now.map { it.id }.toSet()
            val gone = printers.map { it.id }.filter { it !in ids && ComputerPrinters.parts(it.localId)?.first == computer }
            if (gone.isNotEmpty()) removePrinters(gone)
            if (now.isNotEmpty()) addPrinters(now)
        }
    }

    private fun printer(computer: String, computerName: String, of: ComputerPrinter): PrinterInfo {
        val id = generatePrinterId(ComputerPrinters.localId(computer, of.id))
        val can = PrinterCapabilitiesInfo.Builder(id)
            .setMinMargins(PrintAttributes.Margins(MARGIN, MARGIN, MARGIN, MARGIN))
            .addResolution(PrintAttributes.Resolution("300", getString(R.string.print_resolution), 300, 300), true)
        val papers = ComputerPrinters.papers(of.papers, Locale.getDefault().country).mapNotNull { PAPERS[it] }
        papers.ifEmpty { listOf(MediaSize.ISO_A4) }.forEachIndexed { at, paper -> can.addMediaSize(paper, at == 0) }
        val mono = PrintAttributes.COLOR_MODE_MONOCHROME
        val colour = PrintAttributes.COLOR_MODE_COLOR
        if (of.colour) can.setColorModes(mono or colour, colour) else can.setColorModes(mono, mono)
        val one = PrintAttributes.DUPLEX_MODE_NONE
        val both = PrintAttributes.DUPLEX_MODE_LONG_EDGE or PrintAttributes.DUPLEX_MODE_SHORT_EDGE
        can.setDuplexModes(if (of.bothSides) one or both else one, one)
        return PrinterInfo.Builder(id, of.name, PrinterInfo.STATUS_IDLE)
            .setDescription(computerName)
            .setCapabilities(can.build())
            .build()
    }

    companion object {
        private const val TAG = "ComputerPrint"

        /** What few printers reach, in thousandths of an inch: 4.2 mm. */
        private const val MARGIN = 167

        /** The documents on their way. */
        private val sending: MutableSet<String> = ConcurrentHashMap.newKeySet()

        /** Those of them that were cancelled. */
        private val stopped: MutableSet<String> = ConcurrentHashMap.newKeySet()

        /** The address each computer last answered at: one may be saved under several. */
        private val answered = ConcurrentHashMap<String, String>()

        private val PAPERS: Map<String, MediaSize> by lazy {
            mapOf(
                "a4" to MediaSize.ISO_A4,
                "letter" to MediaSize.NA_LETTER,
                "legal" to MediaSize.NA_LEGAL,
                "a3" to MediaSize.ISO_A3,
                "a5" to MediaSize.ISO_A5,
                "a6" to MediaSize.ISO_A6,
                "b5" to MediaSize.JIS_B5,
                "tabloid" to MediaSize.NA_TABLOID,
                "4x6" to MediaSize.NA_INDEX_4X6,
                "5x7" to MediaSize("na_5x7_5x7in", "5 × 7 in", 5000, 7000),
            )
        }

        /** The protocol's name for [size], whichever way it lies. */
        private fun paperOf(size: MediaSize): String? {
            val upright = size.asPortrait()
            return PAPERS.entries.firstOrNull { it.value.id == upright.id }?.key
        }

        private fun component(ctx: Context) = ComponentName(ctx, ComputerPrintService::class.java)

        /** Whether Android offers the computers' printers; on until turned off. */
        fun offered(ctx: Context): Boolean =
            ctx.packageManager.getComponentEnabledSetting(component(ctx)) != PackageManager.COMPONENT_ENABLED_STATE_DISABLED

        fun setOffered(ctx: Context, offered: Boolean) {
            ctx.packageManager.setComponentEnabledSetting(
                component(ctx),
                if (offered) PackageManager.COMPONENT_ENABLED_STATE_DEFAULT else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP,
            )
        }
    }
}
