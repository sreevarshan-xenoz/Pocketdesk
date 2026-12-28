package dev.pocketdesk.android.scan

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.util.Log
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.withStarted
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.R
import dev.pocketdesk.android.service.TransferService
import dev.pocketdesk.android.ui.ClipboardImages
import dev.pocketdesk.android.ui.theme.PocketdeskTheme
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Paper to the computer as a PDF: the phone's camera app takes each page,
 * the page is found and straightened here, and all of them go as one file.
 * Nothing leaves the phone but that file, to the computer it was opened for.
 */
class ScanActivity : ComponentActivity() {
    private var address = ""
    private var port = 0

    /** The photo the camera app is taking. */
    private var taking: File? = null
    private var drawn by mutableStateOf<List<ScanPage>>(emptyList())
    private var pages: List<ScanPage>
        get() = drawn
        set(now) {
            drawn = now
            unsent?.let { ScanFiles.keep(it, now) }
        }

    /** The page whose corners are shown; [pages]' size for one just taken. */
    private var editing by mutableStateOf<Pair<Int, ScanPage>?>(null)

    /** The page a new photo is taken in the place of; as it was if none is. */
    private var again: Pair<Int, ScanPage>? = null

    /** The new photo the page is being looked for in. */
    private var finding by mutableStateOf<File?>(null)

    /** The pages are of a scan that never reached the computer. */
    private var returned by mutableStateOf(false)

    /** That scan's note, kept in step until it is sent again or given up. */
    private var unsent: File? = null

    /** The PDF is the transfer service's, and the photos stay until it arrived. */
    private var handed = false

    /**
     * Its owner left it, and with it the photos. Closing the app from the
     * list of recent ones finishes this too, and is not that.
     */
    private var givenUp = false

    /** Pages written so far, while the PDF is made. */
    private var written by mutableStateOf<Int?>(null)

    private val take = registerForActivityResult(ActivityResultContracts.TakePicture()) { taken ->
        val photo = taking
        taking = null
        if (taken && photo != null) {
            look(photo)
        } else {
            photo?.delete()
            asItWas()
            if (pages.isEmpty() && editing == null) giveUp()
        }
    }

    private val askCamera = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) launchCamera() else gone(R.string.camera_denied)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        address = intent.getStringExtra(EXTRA_ADDRESS).orEmpty()
        port = intent.getIntExtra(EXTRA_PORT, 0)
        if (address.isEmpty() || port <= 0) return finish()
        if (savedInstanceState != null) {
            taking = savedInstanceState.getString(KEY_TAKING)?.let(::File)
            // Photos left for hours are gone.
            pages = ScanPage.read(savedInstanceState.getString(KEY_PAGES).orEmpty()).filter { it.photo.isFile }
            returned = savedInstanceState.getBoolean(KEY_RETURNED)
            unsent = savedInstanceState.getString(KEY_UNSENT)?.let(::File)
            ScanPage.read(savedInstanceState.getString(KEY_EDITING).orEmpty()).firstOrNull()?.let {
                editing = savedInstanceState.getInt(KEY_EDITING_AT) to it
            }
            ScanPage.read(savedInstanceState.getString(KEY_AGAIN).orEmpty()).firstOrNull()?.let {
                again = savedInstanceState.getInt(KEY_AGAIN_AT) to it
            }
        }
        savedInstanceState?.getString(KEY_FINDING)?.let { look(File(it)) }
        setContent {
            PocketdeskTheme(alwaysDark = editing != null) {
                val shown = editing
                if (shown != null) {
                    ScanCorners(
                        page = shown.second,
                        onChange = { editing = shown.first to it },
                        onAgain = {
                            again = shown
                            photo()
                        },
                        onKeep = { keep(shown.first, shown.second) },
                        onBack = { leaveCorners(shown.first, shown.second) },
                    )
                } else {
                    ScanPages(
                        pages = pages,
                        computer = HostStore.shownName(this, address),
                        finding = finding != null,
                        written = written,
                        returned = returned,
                        onEdit = { editing = it to pages[it] },
                        onTurn = { i -> pages = pages.mapIndexed { at, p -> if (at == i) p.copy(turns = (p.turns + 1) % 4) else p } },
                        onRemove = ::drop,
                        onAdd = ::photo,
                        onSend = ::send,
                        onBack = ::giveUp,
                    )
                }
            }
        }
        when {
            // Android made this anew while the PDF was made: that one stopped.
            savedInstanceState != null -> if (savedInstanceState.getBoolean(KEY_SENDING)) send()
            else -> {
                if (!TransferService.busy()) {
                    ScanFiles.takeBack(ScanFiles.folder(this))?.let {
                        pages = it.pages
                        unsent = it.note
                    }
                }
                returned = pages.isNotEmpty()
                // Else straight to the camera.
                if (!returned) photo()
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(KEY_TAKING, taking?.path)
        outState.putString(KEY_FINDING, finding?.path)
        outState.putString(KEY_PAGES, ScanPage.write(pages))
        outState.putBoolean(KEY_RETURNED, returned)
        outState.putString(KEY_UNSENT, unsent?.path)
        outState.putBoolean(KEY_SENDING, written != null)
        editing?.let { (at, page) ->
            outState.putInt(KEY_EDITING_AT, at)
            outState.putString(KEY_EDITING, ScanPage.write(listOf(page)))
        }
        again?.let { (at, page) ->
            outState.putInt(KEY_AGAIN_AT, at)
            outState.putString(KEY_AGAIN, ScanPage.write(listOf(page)))
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        if (givenUp && !handed && written == null) {
            unsent?.delete()
            mine().forEach { it.delete() }
        }
    }

    private fun giveUp() {
        givenUp = true
        finish()
    }

    private fun mine(): Set<File> =
        (pages.map { it.photo } + listOfNotNull(editing?.second?.photo, again?.second?.photo, finding)).toSet()

    /** No new photo came: back to the page it was to replace. */
    private fun asItWas() {
        editing = again ?: editing
        again = null
    }

    private fun photo() {
        // The app holds the camera permission (its QR scanner), so Android
        // asks it to be granted before another app's camera may be used.
        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            launchCamera()
        } else {
            askCamera.launch(Manifest.permission.CAMERA)
        }
    }

    private fun launchCamera() {
        val now = System.currentTimeMillis()
        val dir = ScanFiles.folder(this)
        ScanFiles.sweep(dir, mine(), now)
        val file = File(dir, "photo-$now.jpg")
        taking = file
        editing = null
        runCatching { take.launch(FileProvider.getUriForFile(this, ClipboardImages.authority(this), file)) }.onFailure {
            Log.w(TAG, "no camera app", it)
            taking = null
            gone(R.string.camera_none)
        }
    }

    /** Say [why], and close when there is nothing to come back to. */
    private fun gone(why: Int) {
        asItWas()
        Toast.makeText(this, why, Toast.LENGTH_LONG).show()
        if (pages.isEmpty() && editing == null) giveUp()
    }

    private fun look(photo: File) {
        finding = photo
        lifecycleScope.launch {
            val quad = withContext(Dispatchers.Default) {
                runCatching { ScanRender.find(ScanRender.preview(photo, PREVIEW)) }
                    .onFailure { Log.w(TAG, "the photo could not be looked at", it) }
            }
            finding = null
            if (quad.isFailure) {
                photo.delete()
                gone(R.string.scan_bad_photo)
            } else {
                val at = again?.first ?: pages.size
                // One among the pages stays until the new one is kept; a photo
                // that was only to replace it goes.
                again?.second?.photo?.takeIf { it != pages.getOrNull(at)?.photo }?.delete()
                again = null
                editing = at to ScanPage(photo, quad.getOrNull() ?: Quad.WHOLE)
            }
        }
    }

    private fun keep(at: Int, page: ScanPage) {
        val before = pages.getOrNull(at)?.photo
        pages = if (at < pages.size) pages.mapIndexed { i, p -> if (i == at) page else p } else pages + page
        if (before != page.photo) before?.delete()
        editing = null
    }

    private fun drop(at: Int) {
        val gone = pages.getOrNull(at)?.photo
        pages = pages.filterIndexed { i, _ -> i != at }
        gone?.delete()
    }

    /** Back from the corners: a new page goes, one there before stays as it was. */
    private fun leaveCorners(at: Int, page: ScanPage) {
        editing = null
        if (pages.getOrNull(at)?.photo == page.photo) return
        page.photo.delete()
        if (pages.isEmpty()) giveUp()
    }

    private fun send() {
        if (written != null || pages.isEmpty()) return
        written = 0
        val all = pages
        val app = applicationContext
        val name = SimpleDateFormat("yyyy-MM-dd HH.mm.ss", Locale.ROOT).format(Date())
        lifecycleScope.launch {
            val file = runCatching { ScanFiles.fresh(ScanFiles.folder(app), "Scan $name") }.getOrElse {
                return@launch notMade(it)
            }
            try {
                withContext(Dispatchers.Default) {
                    ScanRender.pdf(all, file) { done ->
                        ensureActive()
                        runOnUiThread { written = done }
                    }
                }
                // Android lets only an app in front begin a transfer: one
                // left meanwhile sends as soon as it is back.
                lifecycle.withStarted {
                    ScanFiles.handOver(file, all)
                    TransferService.start(
                        app,
                        address,
                        port,
                        listOf(FileProvider.getUriForFile(app, ClipboardImages.authority(app), file)),
                    )
                    handed = true
                    // The new one's note keeps the pages from here.
                    unsent?.delete()
                }
                finish()
            } catch (t: Throwable) {
                ScanFiles.drop(file)
                if (t is CancellationException) throw t
                notMade(t)
            }
        }
    }

    private fun notMade(why: Throwable) {
        written = null
        Log.w(TAG, "the scan was not made", why)
        Toast.makeText(applicationContext, R.string.scan_not_made, Toast.LENGTH_LONG).show()
    }

    companion object {
        private const val TAG = "Pocketdesk"
        private const val EXTRA_ADDRESS = "address"
        private const val EXTRA_PORT = "port"
        private const val KEY_TAKING = "taking"
        private const val KEY_FINDING = "finding"
        private const val KEY_PAGES = "pages"
        private const val KEY_EDITING = "editing"
        private const val KEY_EDITING_AT = "editing_at"
        private const val KEY_AGAIN = "again"
        private const val KEY_AGAIN_AT = "again_at"
        private const val KEY_RETURNED = "returned"
        private const val KEY_UNSENT = "unsent"
        private const val KEY_SENDING = "sending"

        /** The long side of the photo as shown and looked at. */
        const val PREVIEW = 1600

        fun intent(context: Context, address: String, port: Int): Intent =
            Intent(context, ScanActivity::class.java).putExtra(EXTRA_ADDRESS, address).putExtra(EXTRA_PORT, port)

        /** Whether this phone can: it has a camera, and the owner left it on. */
        fun offered(context: Context): Boolean =
            dev.pocketdesk.android.Prefs.scanPaper(context) &&
                context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
    }
}
