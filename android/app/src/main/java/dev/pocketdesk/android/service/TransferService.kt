package dev.pocketdesk.android.service

import dev.pocketdesk.android.clip.ReceivedImageClip
import dev.pocketdesk.android.clip.ReceivedImageRule
import dev.pocketdesk.android.ui.plainErrorText

import dev.pocketdesk.android.automation.PhoneEventBroadcast
import dev.pocketdesk.android.automation.PhoneEvents
import dev.pocketdesk.android.files.BothMemory
import dev.pocketdesk.android.files.BothPhone
import dev.pocketdesk.android.files.BothRule
import dev.pocketdesk.android.files.BothRun
import dev.pocketdesk.android.files.KeptFolders
import dev.pocketdesk.android.files.KeptRule
import dev.pocketdesk.android.files.PhoneFilesRule
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.Uri
import androidx.core.net.toUri
import android.os.Build
import android.os.IBinder
import android.os.SystemClock
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.util.Log
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.Prefs
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bluetooth.BluetoothAudio
import dev.pocketdesk.android.bluetooth.BluetoothRoad
import dev.pocketdesk.android.bluetooth.BluetoothRoadRule
import dev.pocketdesk.android.bluetooth.TransferVerdict
import dev.pocketdesk.android.bridge.RustCore
import java.io.File
import java.util.concurrent.Executors

/**
 * Moves files between the phone and the computer in a foreground service,
 * so a transfer outlives the screen that started it: shared files go to the
 * computer (F7), and files from the computer are saved to Downloads (F7b).
 * One notification shows the running transfer with a progress bar, and
 * then what the batch did.
 *
 * Each file sent is streamed from the content provider's file descriptor;
 * only a provider that does not know the size is copied to the cache first.
 * Each file received is written straight into its download entry.
 */
class TransferService : Service() {
    /** One unit of work on the queue. */
    private sealed interface Job {
        val address: String
        val port: Int

        class Send(
            override val address: String,
            override val port: Int,
            val uris: List<Uri>,
            /** The computer's drive asked for it (D8): its share says so. */
            val drive: String? = null,
            /** Handed over by the camera's or the screenshots' uploads, not by the person. */
            val automatic: Boolean = false,
        ) : Job

        /** Every file under a folder the person picked (T6b). */
        class SendFolder(override val address: String, override val port: Int, val tree: Uri) : Job

        /** A run of the folders kept on the computer: what is new or changed in each, then its deletions and its end. */
        class Keep(override val address: String, override val port: Int) : Job

        class Receive(
            override val address: String,
            override val port: Int,
            val isOffer: Boolean,
            val value: String,
            val name: String,
            val size: Long,
            /** The file's id at its source, so a retry continues it (T6a); "" for none. */
            val source: String,
            /** Where it sits in a folder the computer sends (T6b), if it does. */
            val folder: RustCore.FolderPart?,
            /** Its date where it came from, ms since 1970 (K1); 0 for none. */
            val lastModified: Long = 0L,
            /** The shared folder it goes into (N6), and the folders below it; null for Downloads. */
            val into: Pair<Int, List<String>>? = null,
        ) : Job
    }

    // One transfer at a time: jobs started back to back queue here instead
    // of racing (the desktop takes two at once, and progress is per transfer).
    private val worker = Executors.newSingleThreadExecutor()

    // Start and stop are decided under this lock, so a job arriving as the
    // last one finishes is never left running out of the foreground.
    private val lock = Any()
    private var queued = 0
    /** The computer's offers among them, in hand until they end ([OfferHand]). */
    private val offersQueued = HashSet<String>()
    /** Destroyed: a job still winding down no longer counts. */
    private var gone = false
    /** The job the worker is in; it keeps its count and its offer until it ends. */
    private var running: Job? = null
    /** The newest start, a Cancel's included: Android stops the service only for it (C1 review). */
    private var lastStartId = 0
    private var current: Notification? = null

    // Only the worker thread touches these.
    private var sentTotal = 0
    private var sendCount = 0
    /** The files the current send means to send, for FILES_SENT (ecosystem 1f). */
    private var plannedSends = 0
    private var savedTotal = 0
    private var receiveCount = 0
    private var lastSaved: Uri? = null
    private var lastAddress = ""
    private var lastError: String? = null
    private var notice: String? = null

    /** The speed the progress notification shows (C1); 0 for none yet. */
    @Volatile private var speed = 0L

    // Cancel (C1): every job queued up to the press stops. Jobs are
    // numbered as they are queued, under [lock].
    private var enqueued = 0L
    @Volatile private var cancelThrough = 0L
    /** The job the worker runs now, by its number. */
    @Volatile private var runningJob = 0L
    /** Whether a cancel stopped anything since the last summary. */
    private var cancelledAny = false

    private fun stopped() = runningJob <= cancelThrough

    /** Woken by a Cancel, so a wait between attempts ends at once. */
    private val pause = Object()

    /** Wait [ms] between attempts, or until a Cancel (C1). */
    private fun pauseFor(ms: Long) {
        val until = SystemClock.elapsedRealtime() + ms
        synchronized(pause) {
            while (!stopped()) {
                val left = until - SystemClock.elapsedRealtime()
                if (left <= 0) return
                pause.wait(left)
            }
        }
    }

    private fun cancelledHere(): Result<Nothing> =
        Result.failure(java.io.IOException(TransferRetry.CANCELLED_ON_PHONE))

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        // Unfinished downloads are kept a day for a retry, or not at all
        // when retries are off; what is dropped is deleted here.
        worker.execute {
            val hours = if (Prefs.retryTransfers(this)) KEEP_PARTIAL_HOURS else 0
            RustCore.sweepPartials(hours).forEach { DownloadTarget.delete(this, it) }
        }
    }

    override fun onDestroy() {
        synchronized(lock) {
            // The jobs still queued never run: what other parts of the app
            // read of them must not outlive this service. The one running
            // may still save its file, so it lets go of its own at its end.
            gone = true
            val left = if (running == null) 0 else 1
            jobs.addAndGet(left - queued)
            queued = left
            val held = (running as? Job.Receive)?.value
            offersQueued.filter { it != held }.forEach(OfferHand.shared::release)
            offersQueued.retainAll { it == held }
        }
        worker.shutdownNow()
        super.onDestroy()
    }

    // Android 15 caps dataSync services; when the cap is hit, stop.
    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "foreground time limit reached; stopping")
        worker.shutdownNow()
        stopSelf()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        createChannel()
        if (intent?.action == ACTION_CANCEL) {
            synchronized(lock) {
                lastStartId = startId
                cancelThrough = enqueued
                // Under the lock: a job queued after the press cannot have
                // started its call yet, so only what was asked stops.
                RustCore.cancelTransfer()
                if (queued == 0) stopSelf(startId)
            }
            synchronized(pause) { pause.notifyAll() }
            return START_NOT_STICKY
        }
        val job = intent?.let(::jobOf)
        val number: Long
        synchronized(lock) {
            // A started foreground service must enter the foreground even
            // when it has nothing to do; keep what is showing if a job runs.
            val entered = runCatching {
                enterForeground(current ?: progressNotification(getString(R.string.channel_transfers), "", 0))
            }
            lastStartId = startId
            entered.onFailure {
                // Android 15 refuses it once the day's dataSync time is used
                // up. The job is left for a later start, not the app ended;
                // an offer is declined, so the computer does not wait on it.
                Log.w(TAG, "could not go to the foreground: $it")
                if (job is Job.Receive && job.isOffer) {
                    Thread {
                        refuse(job, OUT_OF_TIME)
                        OfferHand.shared.release(job.value)
                    }.start()
                }
                if (queued == 0) stopSelf(startId)
                return START_NOT_STICKY
            }
            // An offer fetched here already is not fetched twice: the
            // computer offers it again when the link comes back (S2).
            val twice = job is Job.Receive && job.isOffer &&
                !OfferHand.shared.run(job.value, android.os.SystemClock.elapsedRealtime())
            if (job == null || twice) {
                if (job != null) Log.i(TAG, "an offer already in hand, not fetched again")
                if (queued == 0) stopSelf(startId)
                return START_NOT_STICKY
            }
            queued++
            jobs.incrementAndGet()
            if (job is Job.Receive && job.isOffer) offersQueued.add(job.value)
            number = ++enqueued
        }
        worker.execute { run(job ?: return@execute, startId, number) }
        return START_NOT_STICKY
    }

    private fun jobOf(intent: Intent): Job? {
        val address = intent.getStringExtra(EXTRA_ADDRESS) ?: return null
        val port = intent.getIntExtra(EXTRA_PORT, 0).takeIf { it > 0 } ?: return null
        if (intent.getBooleanExtra(EXTRA_RECEIVE, false)) {
            val value = intent.getStringExtra(EXTRA_VALUE) ?: return null
            return Job.Receive(
                address,
                port,
                intent.getBooleanExtra(EXTRA_IS_OFFER, false),
                value,
                intent.getStringExtra(EXTRA_NAME) ?: "download",
                intent.getLongExtra(EXTRA_SIZE, 0L),
                intent.getStringExtra(EXTRA_SOURCE) ?: "",
                folderOf(intent),
                intent.getLongExtra(EXTRA_LAST_MODIFIED, 0L),
                intent.getIntExtra(EXTRA_INTO_ROOT, -1).takeIf { it >= 0 }?.let { root ->
                    root to intent.getStringArrayListExtra(EXTRA_INTO_PATH).orEmpty()
                },
            )
        }
        if (intent.getBooleanExtra(EXTRA_KEEP, false)) return Job.Keep(address, port)
        androidx.core.content.IntentCompat.getParcelableExtra(intent, EXTRA_TREE, Uri::class.java)?.let { return Job.SendFolder(address, port, it) }
        val uris = intent.clipData
            ?.let { clip -> (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri } }
            .orEmpty()
        val drive = intent.getStringExtra(EXTRA_DRIVE)?.takeIf { PhoneFilesRule.validDrive(it) }
        return if (uris.isEmpty()) null else Job.Send(address, port, uris, drive, intent.getBooleanExtra(EXTRA_AUTOMATIC, false))
    }

    /**
     * The wait for a network during an outage (R6i), shared by every job,
     * since a folder from the computer is one job per file. Only [worker]
     * touches it.
     */
    private val offline = TransferRetry.OfflineBudget()

    /** Runs on [worker]; the last job queued reports everything done since. */
    private fun run(job: Job, startId: Int, number: Long) {
        synchronized(lock) {
            // Destroyed before its turn: let go of there already.
            if (gone) return
            running = job
        }
        runningJob = number
        lastAddress = job.address
        // What the person asks for waits its own turn on the Bluetooth road,
        // whatever an earlier one gave up on; an uploader's batch, a kept
        // folders' run or the next file of a folder from the computer does not.
        val byHand = when (job) {
            is Job.Send -> !job.automatic
            is Job.SendFolder -> true
            is Job.Keep -> false
            is Job.Receive -> job.folder == null
        }
        if (byHand) roadGaveUp.remove(job.address)
        // A job that starts with a network ends any outage.
        if (NetworkWait.reachable(this, job.address)) offline.reset()
        val (sentBefore, countBefore) = sentTotal to sendCount
        plannedSends = 0
        var threw = false
        // AA2: each job's start and end, never a file's name, so a share
        // that never reaches the computer can be followed.
        Log.i(
            TAG,
            "job $number: " + when (job) {
                is Job.Send -> "send ${job.uris.size} file(s)"
                is Job.SendFolder -> "send a folder"
                is Job.Keep -> "keep folders"
                is Job.Receive -> "receive"
            },
        )
        try {
            when (job) {
                is Job.Send -> sendAll(job)
                is Job.SendFolder -> sendFolder(job)
                is Job.Keep -> keepAll(job)
                is Job.Receive -> receive(job)
            }
        } catch (t: Throwable) {
            threw = true
            lastError = t.message ?: t.toString()
            Log.e(TAG, "transfer job failed", t)
        } finally {
            if (job !is Job.Receive) {
                // Ecosystem 1f: how this send went, without the names. Every
                // file it meant to send and did not is failed, whatever
                // stopped it (a throw, the service's time running out).
                val sent = sentTotal - sentBefore
                val failed = TransferSummary.failedOf(plannedSends, sendCount - countBefore, sent, threw)
                Log.i(TAG, "job $number: $sent sent, $failed failed")
                PhoneEventBroadcast.send(
                    this,
                    PhoneEvents.Kind.FILES_SENT,
                    job.address,
                    mapOf("count" to sent, "failed" to failed),
                )
            }
            if (job is Job.Receive && job.isOffer) {
                synchronized(lock) { if (offersQueued.remove(job.value)) OfferHand.shared.release(job.value) }
            }
            finishJob(startId)
        }
    }

    private fun sendAll(job: Job.Send) {
        plannedSends = job.uris.size
        job.uris.forEachIndexed { index, uri ->
            val name = try {
                displayName(uri)
            } catch (_: Throwable) {
                "shared.bin"
            }
            val title = getString(R.string.transfer_sending, index + 1, job.uris.size)
            if (stopped()) {
                cancelledAny = true
                sendCount++
                // Not sent, and not to go again by itself (BB4).
                dev.pocketdesk.android.files.SendOutcomes.record(uri, dev.pocketdesk.android.files.SendOutcome.CANCELLED)
                return@forEachIndexed
            }
            sendCounted(job.address, job.port, uri, name, null, title, job.drive)
        }
    }

    /**
     * Send every file under the folder the person picked (T6b), each with
     * its path under it, as one send the computer puts in a new folder.
     */
    private fun sendFolder(job: Job.SendFolder) {
        val rootId = DocumentsContract.getTreeDocumentId(job.tree)
        val folder = documentName(job.tree, rootId) ?: "Folder"
        val plan = FolderWalk.plan(rootId) { children(job.tree, it) }
        plannedSends = plan.files.size
        if (plan.files.isEmpty()) {
            // Nothing could be read or sent: a failure, not "0 sent".
            sendCount++
            lastError = getString(R.string.transfer_folder_empty, folder)
            Log.w(TAG, "folder $folder: nothing to send (${plan.skipped} left out)")
            return
        }
        val folderId = java.util.UUID.randomUUID().toString().replace("-", "")
        val streak = TransferRetry.FolderStreak()
        for ((index, file) in plan.files.withIndex()) {
            val uri = DocumentsContract.buildDocumentUriUsingTree(job.tree, file.id)
            val part = RustCore.FolderPart(folderId, folder, file.path)
            val title = getString(R.string.transfer_sending_folder, folder, index + 1, plan.files.size)
            if (stopped()) {
                // Cancelled (C1): the rest of the folder is not sent.
                cancelledAny = true
                sendCount += plan.files.size - index
                return
            }
            val result = sendCounted(job.address, job.port, uri, file.path.last(), part, title)
            if (TransferRetry.isCancel(result.exceptionOrNull()?.message)) {
                // Cancelled on either side (C1 review): the whole folder stops.
                cancelledAny = true
                sendCount += plan.files.size - index - 1
                return
            }
            // A file that waited for Wi-Fi is no sign the computer stopped answering.
            if (!TransferRetry.held(result.exceptionOrNull()) && !streak.record(result.isSuccess, result.exceptionOrNull()?.message)) {
                // The computer stopped answering: the rest are not sent.
                val left = plan.files.size - index - 1
                sendCount += left
                lastError = getString(R.string.transfer_folder_stopped, folder, left)
                Log.w(TAG, "folder $folder: stopped with $left files left (${result.exceptionOrNull()?.message})")
                return
            }
        }
        if (plan.skipped > 0 || plan.truncated) {
            notice = getString(R.string.transfer_folder_partial, folder, plan.skipped)
            Log.w(TAG, "folder $folder: ${plan.skipped} names skipped, cut short: ${plan.truncated}")
        }
    }

    /**
     * A run of the kept folders: for each, what is new or changed since the
     * last run (by size and modified time) goes to the computer through the
     * ordinary send, each file whole-file checked and resumable, replacing
     * its older copy there. Then, only when the owner mirrors deletions and
     * the whole folder was read, what was deleted on the phone is named to
     * the computer, which deletes it only if its own setting allows. Never
     * a word of deletion otherwise.
     */
    private fun keepAll(job: Job.Keep) {
        val folders = KeptFolders.folders(this)
        if (folders.isEmpty()) return
        val mirror = KeptFolders.mirror(this)
        val computerId = HostStore.pairedDesktopId(this, job.address) ?: job.address
        // The run's start: it reaches the computer, and tells whether it
        // keeps folders (an older one would take the files as folder sends
        // and pile a copy into Downloads at every run).
        val first = folders.first()
        val hello = keepPacket(job, first, mirror)
        if (hello.isFailure || !RustCore.takesKept(job.address)) {
            val why = if (hello.isFailure) getString(R.string.kept_unreachable) else getString(R.string.kept_old_computer)
            plannedSends = 1
            sendCount++
            lastError = why
            folders.forEach { keepStatus(it, sent = 0, failed = 0, note = why) }
            return
        }
        for (folder in folders) {
            if (stopped()) {
                cancelledAny = true
                return
            }
            if (!keepOne(job, folder, computerId, mirror)) return
        }
    }

    /** One of the run's packets to the computer: [extra] added to the folder's id, name and the mirror switch. */
    private fun keepPacket(
        job: Job.Keep,
        folder: KeptFolders.Folder,
        mirror: Boolean,
        extra: org.json.JSONObject.() -> Unit = {},
    ): Result<Unit> {
        val body = org.json.JSONObject()
            .put("folderId", folder.id)
            .put("folder", folder.label)
            .put("mirror", mirror)
            .apply(extra)
        return RustCore.sendPhonePacket(job.address, job.port, KEEP_RUN, body.toString())
    }

    private fun keepStatus(
        folder: KeptFolders.Folder,
        sent: Int,
        failed: Int,
        note: String?,
        held: KeptRule.Held? = null,
    ) = KeptFolders.setStatus(
        this,
        folder.id,
        KeptFolders.Status(System.currentTimeMillis(), sent, failed, note, held),
    )

    /** One kept folder's run; false when the whole run should stop (the computer is full, will not keep folders, or stopped answering). */
    private fun keepOne(
        job: Job.Keep,
        folder: KeptFolders.Folder,
        computerId: String,
        mirror: Boolean,
    ): Boolean {
        if (!KeptFolders.readable(this, folder)) {
            // Taken back in Android's settings, or its storage removed: said, not skipped silently.
            val why = getString(R.string.kept_access_lost, folder.label)
            plannedSends++
            sendCount++
            lastError = why
            keepStatus(folder, sent = 0, failed = 0, note = why)
            return true
        }
        val tree = folder.uri.toUri()
        val rootId = runCatching { DocumentsContract.getTreeDocumentId(tree) }.getOrNull()
        if (rootId == null) {
            keepStatus(folder, sent = 0, failed = 0, note = getString(R.string.kept_access_lost, folder.label))
            return true
        }
        if (folder.both) return keepBoth(job, folder, tree, rootId, computerId, mirror)
        val plan = FolderWalk.plan(rootId, KEPT_LIMITS) { children(tree, it, sizeRequired = true) }
        val record = KeptFolders.record(this, folder, computerId).toMutableMap()
        val memory = KeptFolders.bothMemory(this, folder, computerId)
        val unsure = memory.unsure()
        var unread = emptySet<String>()
        if (unsure.isNotEmpty()) {
            val left = KeptRule.settle(plan, record, unsure, ::stopped, bothPhone(tree, rootId)::sha)
            KeptFolders.saveRecord(this, folder, computerId, record)
            if (left == null) {
                cancelledAny = true
                return false
            }
            unread = left
        }
        val diff = KeptRule.diff(plan, record).let { diff ->
            // Whether these are newer than the computer's is not known: next time.
            diff.copy(send = diff.send.filterNot { KeptRule.key(it.path) in unread })
        }
        // A file of no bytes cannot be shared (a share names its bytes), so
        // it is told in the run's own packet: a file emptied on the phone is
        // emptied there too, and not left holding its old content.
        val (empties, send) = diff.send.partition { it.size == 0L }
        plannedSends += send.size + empties.size
        var sent = 0
        var failed = 0
        var stop = false
        var note: String? = null
        val streak = TransferRetry.FolderStreak()
        for ((index, file) in send.withIndex()) {
            if (stopped()) {
                cancelledAny = true
                sendCount += send.size - index
                stop = true
                break
            }
            val uri = DocumentsContract.buildDocumentUriUsingTree(tree, file.id)
            val part = RustCore.FolderPart(folder.id, folder.label, file.path, keep = true)
            val title = getString(R.string.transfer_sending_folder, folder.label, index + 1, send.size)
            val result = sendCounted(job.address, job.port, uri, file.path.last(), part, title)
            if (result.isSuccess) {
                sent++
                record[KeptRule.key(file.path)] = KeptRule.Mark(file.size, file.modified)
                // Kept as it goes: a run cut short continues where it was.
                if (sent % RECORD_EVERY == 0) KeptFolders.saveRecord(this, folder, computerId, record)
                continue
            }
            failed++
            val error = result.exceptionOrNull()?.message
            val left = send.size - index - 1
            when {
                KeptRule.isFull(error) -> note = getString(R.string.kept_full)
                KeptRule.isNotKept(error) -> note = getString(R.string.kept_refused)
                TransferRetry.isCancel(error) -> cancelledAny = true
                // Held for the Bluetooth road: the next run sends it.
                TransferRetry.held(result.exceptionOrNull()) -> continue
                !streak.record(false, error) -> note = getString(R.string.transfer_folder_stopped, folder.label, left)
                else -> continue
            }
            sendCount += left
            stop = true
            break
        }
        if (!stop) {
            for (chunk in empties.chunked(KeptRule.MAX_GONE_PER_PACKET)) {
                val told = keepPacket(job, folder, mirror) {
                    put("empty", org.json.JSONArray(chunk.map { org.json.JSONArray(it.path) }))
                }
                sendCount += chunk.size
                if (told.isSuccess) {
                    sentTotal += chunk.size
                    sent += chunk.size
                    chunk.forEach { record[KeptRule.key(it.path)] = KeptRule.Mark(0, it.modified) }
                } else {
                    failed += chunk.size
                    lastError = told.exceptionOrNull()?.message
                    break
                }
            }
        }
        // Deletions: only from a whole read of the folder, only when the
        // owner mirrors them, and told only after the files are sent.
        val gone = diff.gone
        if (!stop && gone.isNotEmpty()) {
            if (!mirror) {
                // Nothing to tell the computer: the record forgets them.
                gone.forEach { record.remove(it) }
            } else {
                for (chunk in gone.chunked(KeptRule.MAX_GONE_PER_PACKET)) {
                    val told = keepPacket(job, folder, true) {
                        put("gone", org.json.JSONArray(chunk.map { org.json.JSONArray(KeptRule.path(it)) }))
                    }
                    if (told.isFailure) break
                    chunk.forEach { record.remove(it) }
                }
            }
        }
        KeptFolders.saveRecord(this, folder, computerId, record)
        if (unsure.isNotEmpty()) memory.saveUnsure(KeptRule.stillUnsure(unsure, record))
        // The run's end: the computer counts the folder again and records it.
        keepPacket(job, folder, mirror) {
            put("done", true)
            put("sent", sent)
            put("failed", failed)
        }.onFailure { Log.w(TAG, "the computer was not told a kept folder's run ended: ${it.message}") }
        val heldNote = diff.held?.let { getString(if (it == KeptRule.Held.MANY) R.string.kept_held_many else R.string.kept_held_part) }
        val unreadNote = unread.size.takeIf { it > 0 }?.let { resources.getQuantityString(R.plurals.kept_both_waiting, it, it) }
        keepStatus(folder, sent, failed, note ?: heldNote ?: unreadNote, diff.held)
        if (plan.skipped > 0) Log.i(TAG, "a kept folder: ${plan.skipped} names left out (hidden, or the computer would refuse them)")
        return !stop
    }

    /** A run of a folder kept the same on both sides ([BothRun]); false when the whole run should stop. */
    private fun keepBoth(
        job: Job.Keep,
        folder: KeptFolders.Folder,
        tree: Uri,
        rootId: String,
        computerId: String,
        mirror: Boolean,
    ): Boolean {
        val why = when {
            !KeptFolders.writable(this, folder) -> getString(R.string.kept_both_no_write)
            !RustCore.keepsBothWays(job.address) -> getString(R.string.kept_both_old)
            else -> null
        }
        if (why != null) {
            plannedSends++
            sendCount++
            lastError = why
            keepStatus(folder, sent = 0, failed = 0, note = why)
            return true
        }
        val memory = KeptFolders.bothMemory(this, folder, computerId)
        memory.sweep(System.currentTimeMillis())
        val phone = bothPhone(tree, rootId)
        val computer = BothOverLink(job, folder, tree, memory, mirror)
        val before = plannedSends
        var plannedFetches = 0
        val run = BothRun(
            phone, computer, memory, mirror,
            tag = getString(R.string.kept_both_tag, java.time.LocalDate.now().toString()),
            now = System::currentTimeMillis,
            stopped = ::stopped,
            planned = { sends, fetches ->
                plannedSends += sends
                plannedFetches = fetches
            },
        )
        val result = runCatching { run.run() }.onFailure { Log.w(TAG, "a folder kept both ways stopped", it) }
        val out = result.getOrElse { run.soFar.let { it.copy(failed = it.failed + 1, cut = true) } }
        // A run cut short did not send what it had not reached; one that was
        // not leaves some for the next, which is no failure.
        val unreached = if (out.cut) (plannedSends - before - computer.sends).coerceAtLeast(0) else 0
        val sends = maxOf(computer.sends, out.sent + out.failed - out.failedToCome) + unreached
        plannedSends = before + sends
        sendCount += sends - computer.sends
        // Empty files are sent once the computer has them.
        sentTotal += (out.sent - computer.sent).coerceAtLeast(0)
        // And a file has come once it is in its place.
        savedTotal += out.received
        receiveCount += out.received + out.failedToCome
        if (out.cut) receiveCount += (plannedFetches - out.begunToCome).coerceAtLeast(0)
        if (stopped()) cancelledAny = true
        keepPacket(job, folder, mirror) {
            put("both", true)
            put("done", true)
            put("sent", out.sent)
            put("failed", out.failed)
        }.onFailure { Log.w(TAG, "the computer was not told a kept folder's run ended: ${it.message}") }
        val notes = listOfNotNull(
            computer.refused,
            when (out.note) {
                BothRun.Note.NO_LIST -> getString(R.string.kept_unreachable).takeIf { computer.refused == null }
                BothRun.Note.NOT_THERE -> getString(R.string.kept_both_not_there)
                BothRun.Note.MANY_GONE -> getString(R.string.kept_held_many)
                BothRun.Note.NAMES -> getString(R.string.kept_both_names)
                null -> null
            },
            out.keptBoth.takeIf { it > 0 }?.let { resources.getQuantityString(R.plurals.kept_both_twice, it, it) },
            out.waiting.takeIf { it > 0 }?.let { resources.getQuantityString(R.plurals.kept_both_waiting, it, it) },
        )
        if (out.note == BothRun.Note.NO_LIST) lastError = notes.first()
        KeptFolders.setStatus(
            this,
            folder.id,
            KeptFolders.Status(
                System.currentTimeMillis(), out.sent, out.failed, notes.joinToString("\n").ifEmpty { null },
                received = out.received,
            ),
        )
        return !out.cut
    }

    /** The phone's side of a folder kept the same on both, its files read as they are sent. */
    private fun bothPhone(tree: Uri, rootId: String) = BothPhone(
        contentResolver, tree, rootId, KEPT_LIMITS,
        children = { children(tree, it, sizeRequired = true) },
        open = { uri ->
            // A photo without its place holds other bytes.
            dev.pocketdesk.android.files.PhotoPlacePrefs.open(this, uri) { contentResolver.openFileDescriptor(it, "r") }.value
        },
    )

    /** The computer's side of a folder kept the same on both, over the link. */
    private inner class BothOverLink(
        private val job: Job.Keep,
        private val folder: KeptFolders.Folder,
        private val tree: Uri,
        private val memory: BothMemory,
        private val mirror: Boolean,
    ) : BothRun.Computer {
        /** Files that went or failed to, each counted once, and those of them that are there. */
        var sends = 0
        var sent = 0

        /** Why the computer takes no part, in words for the owner. */
        var refused: String? = null
        private val streak = TransferRetry.FolderStreak()

        private fun ask(fields: org.json.JSONObject.() -> Unit, into: java.io.File, source: String = ""): Result<Long> = runCatching {
            ensureLink(job.address, job.port)
            val fd = android.os.ParcelFileDescriptor.open(
                into,
                android.os.ParcelFileDescriptor.MODE_READ_WRITE or android.os.ParcelFileDescriptor.MODE_CREATE,
            ).detachFd()
            val body = org.json.JSONObject().put("folderId", folder.id).apply(fields)
            RustCore.fetchKept(job.address, job.port, body, fd, source, if (source.isEmpty()) "" else into.path).getOrThrow()
        }

        private fun listing(fields: org.json.JSONObject.() -> Unit): BothRule.Listing? {
            val file = java.io.File(cacheDir, "kept-list-${folder.id}")
            try {
                repeat(LIST_TRIES) { attempt ->
                    if (stopped()) return null
                    file.delete()
                    val got = ask(fields, file)
                    if (got.isSuccess) return BothRule.listing(file.readText())
                    val error = got.exceptionOrNull()?.message
                    Log.w(TAG, "a kept folder's list did not come: $error")
                    if (KeptRule.isNotKept(error)) {
                        refused = getString(R.string.kept_both_refused)
                        return null
                    }
                    if (attempt < LIST_TRIES - 1) pauseFor(3_000)
                }
                return null
            } finally {
                file.delete()
            }
        }

        override fun list() = listing { put("list", true) }

        override fun hash(keys: List<String>) = listing { put("hash", paths(keys)) }

        private fun paths(keys: List<String>) = org.json.JSONArray(keys.map { org.json.JSONArray(KeptRule.path(it)) })

        override fun fetch(key: String, size: Long, into: java.io.File): BothRun.Went {
            val name = key.substringAfterLast('/')
            val title = getString(R.string.transfer_receiving_folder, folder.label)
            // Its bytes come to the app's own storage first, then to the folder.
            if (!BothPhone.hasRoom(tree, size, filesDir.usableSpace, ROOM_LEFT)) {
                lastError = getString(R.string.transfer_no_space, name)
                return BothRun.Went.FAILED
            }
            waitForRoad(job.address, size, name, receiving = true)?.let {
                lastError = it.message
                return if (stopped()) BothRun.Went.STOP else BothRun.Went.FAILED
            }
            val source = into.name
            // A part no record tells of is not one to go on from.
            if (RustCore.partialLocation(job.address, source) != into.path) into.delete()
            show(progressNotification(title, name, 0))
            var got = Result.failure<Long>(IllegalStateException("not started"))
            for (attempt in 1..FETCH_TRIES) {
                if (stopped()) return BothRun.Went.STOP
                got = withProgress({ size }, { show(progressNotification(title, name, it)) }) {
                    ask({ put("path", org.json.JSONArray(KeptRule.path(key))) }, into, source)
                }
                if (got.isSuccess || attempt == FETCH_TRIES) break
                pauseFor(2_000L * attempt)
            }
            return went(got.map { })
        }

        override fun send(file: FolderWalk.File, was: String): BothRun.Went {
            val uri = DocumentsContract.buildDocumentUriUsingTree(tree, file.id)
            val part = RustCore.FolderPart(folder.id, folder.label, file.path, keep = true, was = was)
            val title = getString(R.string.transfer_sending_kept, folder.label)
            sends++
            val result = sendCounted(job.address, job.port, uri, file.path.last(), part, title)
            if (result.isSuccess) sent++
            return went(result, counted = true)
        }

        private fun went(result: Result<Unit>, counted: Boolean = false): BothRun.Went {
            val error = result.exceptionOrNull()?.message
            if (result.isSuccess) {
                streak.record(true, null)
                return BothRun.Went.OK
            }
            Log.w(TAG, "a file of a folder kept both ways did not cross: $error")
            if (!counted) lastError = error
            return when {
                KeptRule.isFull(error) -> stop(R.string.kept_full)
                KeptRule.isNotKept(error) -> stop(R.string.kept_both_refused)
                TransferRetry.isCancel(error) -> BothRun.Went.STOP
                TransferRetry.held(result.exceptionOrNull()) -> BothRun.Went.FAILED
                !streak.record(false, error) -> BothRun.Went.STOP
                else -> BothRun.Went.FAILED
            }
        }

        private fun stop(why: Int): BothRun.Went {
            refused = getString(why)
            return BothRun.Went.STOP
        }

        override fun empty(files: List<Pair<String, String>>): Boolean {
            sends += files.size
            sendCount += files.size
            return tell("empty", files)
        }

        override fun gone(files: List<Pair<String, String>>) = tell("gone", files)

        private fun tell(what: String, files: List<Pair<String, String>>): Boolean =
            keepPacket(job, folder, mirror) {
                put("both", true)
                put(what, paths(files.map { it.first }))
                put("${what}Was", org.json.JSONArray(files.map { it.second }))
            }.onFailure { lastError = it.message }.isSuccess
    }

    /** One file sent, retried as the settings say, and counted; how it went. */
    private fun sendCounted(
        address: String,
        port: Int,
        uri: Uri,
        name: String,
        part: RustCore.FolderPart?,
        title: String,
        drive: String? = null,
    ): Result<Unit> {
        show(progressNotification(title, name, 0))
        var result = if (stopped()) {
            cancelledHere()
        } else {
            sendOne(address, port, uri, name, part, drive) { percent ->
                show(progressNotification(title, name, percent))
            }
        }
        // A failed file goes again a few times: the computer kept what
        // arrived, so each retry continues where the last one stopped. With
        // no network it first waits for one (R6i).
        var attempt = 1
        retry@ while (result.isFailure) {
            val error = result.exceptionOrNull()
            when (val next = TransferRetry.next(attempt, error, Prefs.retryTransfers(this), NetworkWait.reachable(this, address), offline.waited(SystemClock.elapsedRealtime()))) {
                is TransferRetry.Next.Stop -> {
                    if (next.noNetwork) result = Result.failure(java.io.IOException(getString(R.string.transfer_no_network)))
                    break@retry
                }
                is TransferRetry.Next.WhenOnline -> {
                    Log.i(TAG, "sending $name failed (${error?.message}) with no network; waiting up to ${next.seconds} s")
                    show(progressNotification(getString(R.string.transfer_waiting_network), name, 0))
                    val started = SystemClock.elapsedRealtime()
                    val back = NetworkWait.await(this, address, next.seconds, ::stopped)
                    val ended = SystemClock.elapsedRealtime()
                    offline.add((ended - started + 999) / 1000, ended)
                    if (!back) continue@retry
                }
                is TransferRetry.Next.After -> {
                    Log.i(TAG, "sending $name failed (${error?.message}); trying again in ${next.seconds} s")
                    show(progressNotification(getString(R.string.transfer_retrying, attempt), name, 0))
                    pauseFor(next.seconds * 1000)
                    attempt++
                }
            }
            result = if (stopped()) {
                cancelledHere()
            } else {
                sendOne(address, port, uri, name, part, drive) { percent ->
                    show(progressNotification(title, name, percent))
                }
            }
        }
        sendCount++
        // How it went, for the camera's and the screenshots' retries (BB4).
        dev.pocketdesk.android.files.SendOutcomes.record(
            uri,
            when {
                result.isSuccess -> dev.pocketdesk.android.files.SendOutcome.SENT
                // A Cancel on either side, or the computer refusing it, is
                // not undone by sending again (BB4 review).
                stopped() || TransferRetry.isCancel(result.exceptionOrNull()?.message) ||
                    result.exceptionOrNull() is TransferRetry.Refusal ->
                    dev.pocketdesk.android.files.SendOutcome.CANCELLED
                // Held for the Bluetooth road (here, or refused by the
                // computer for its size): it goes again, never given up.
                TransferRetry.held(result.exceptionOrNull()) -> dev.pocketdesk.android.files.SendOutcome.WAITED
                else -> dev.pocketdesk.android.files.SendOutcome.FAILED
            },
        )
        // A file that went before the press is sent, not cancelled.
        if (result.isFailure && stopped()) cancelledAny = true
        if (result.isSuccess) {
            sentTotal++
            offline.reset()
            dev.pocketdesk.android.scan.ScanFiles.arrived(this, uri)
            dev.pocketdesk.android.Prefs.didFirstStep(this, dev.pocketdesk.android.ui.FirstSteps.Step.FILE)
        } else {
            lastError = result.exceptionOrNull()?.message
            Log.w(TAG, "sending $name failed: $lastError")
        }
        return result
    }

    /** The children of folder [id] in the picked [tree]; null when the provider could not list it. */
    private fun children(tree: Uri, id: String, sizeRequired: Boolean = false): List<FolderWalk.Entry>? {
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
        return runCatching {
            contentResolver.query(uri, projection, null, null, null)?.use { cursor ->
                buildList {
                    while (cursor.moveToNext()) {
                        val rowId = cursor.getString(0)
                        val rowName = cursor.getString(1)
                        val isDir = cursor.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR
                        // A row with no id or name cannot be sent, and is said so;
                        // with [sizeRequired] (a kept folder, where size 0 means an
                        // emptied file) a file with no size is as unreadable.
                        if (rowId == null || rowName == null || (sizeRequired && !isDir && cursor.isNull(3))) {
                            add(FolderWalk.Entry("", "", isDir = false, size = 0, unreadable = true))
                            continue
                        }
                        add(
                            FolderWalk.Entry(
                                id = rowId,
                                name = rowName,
                                isDir = isDir,
                                size = if (cursor.isNull(3)) 0 else cursor.getLong(3),
                                modified = if (cursor.isNull(4)) 0 else cursor.getLong(4),
                            ),
                        )
                    }
                }
            }
        }.onFailure { Log.w(TAG, "could not list a folder: ${it.message}") }.getOrNull()
    }

    /** The display name of document [id] in [tree]. */
    private fun documentName(tree: Uri, id: String): String? =
        runCatching {
            val uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)
            contentResolver.query(uri, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)
                ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
        }.getOrNull()?.takeIf { FolderWalk.sendable(it) }

    private fun receive(job: Job.Receive) {
        val title = getString(R.string.transfer_receiving)
        receiveCount++
        if (stopped()) {
            cancelledAny = true
            if (job.isOffer) declineCancelled(job)
            return
        }
        show(progressNotification(title, job.name, 0))
        var result: Result<Uri?> = receiveOne(job) { percent -> show(progressNotification(title, job.name, percent)) }
        // A broken download goes again a few times, continuing what it kept;
        // with no network it first waits for one (R6i).
        var attempt = 1
        retry@ while (result.isFailure) {
            val error = result.exceptionOrNull()
            when (val next = TransferRetry.next(attempt, error, Prefs.retryTransfers(this), NetworkWait.reachable(this, job.address), offline.waited(SystemClock.elapsedRealtime()))) {
                is TransferRetry.Next.Stop -> {
                    if (next.noNetwork) result = Result.failure(java.io.IOException(getString(R.string.transfer_no_network)))
                    break@retry
                }
                is TransferRetry.Next.WhenOnline -> {
                    Log.i(TAG, "receiving ${job.name} failed (${error?.message}) with no network; waiting up to ${next.seconds} s")
                    show(progressNotification(getString(R.string.transfer_waiting_network), job.name, 0))
                    val started = SystemClock.elapsedRealtime()
                    val back = NetworkWait.await(this, job.address, next.seconds, ::stopped)
                    val ended = SystemClock.elapsedRealtime()
                    offline.add((ended - started + 999) / 1000, ended)
                    if (!back) continue@retry
                }
                is TransferRetry.Next.After -> {
                    Log.i(TAG, "receiving ${job.name} failed (${error?.message}); trying again in ${next.seconds} s")
                    show(progressNotification(getString(R.string.transfer_retrying, attempt), job.name, 0))
                    pauseFor(next.seconds * 1000)
                    attempt++
                }
            }
            result = if (stopped()) cancelledHere() else receiveOne(job) { percent -> show(progressNotification(title, job.name, percent)) }
        }
        result.onSuccess { uri ->
            savedTotal++
            lastSaved = uri
            offline.reset()
            // Ecosystem 1f: its type and size, never its name.
            val mime = uri?.let { runCatching { contentResolver.getType(it) }.getOrNull() } ?: "application/octet-stream"
            // Apps part 2: a file dropped on the screen window, shared into the app in front when one was asked for.
            dev.pocketdesk.android.control.ShareDrops.arrived(this, job.address, job.name, job.size, uri, mime)
            PhoneEventBroadcast.send(
                this,
                PhoneEvents.Kind.FILE_RECEIVED,
                job.address,
                mapOf("mime" to mime, "size" to job.size),
            )
            // O7: an image the computer sent on its own goes onto the
            // clipboard too; never a file asked for here, as from the
            // computer's files (O7 review).
            val onItsOwn = job.isOffer && job.folder == null && job.into == null
            if (uri != null && ReceivedImageRule.takes(Prefs.receivedImagesToClipboard(this), onItsOwn, job.size)) {
                ReceivedImageClip.put(this, uri)
            }
        }.onFailure {
            lastError = it.message
            Log.w(TAG, "receiving ${job.name} failed: $lastError")
            if (stopped()) {
                cancelledAny = true
                if (job.isOffer) declineCancelled(job)
            }
        }
    }

    /** Tell the computer an offer was cancelled here, so its Sent list says so (C1). */
    private fun declineCancelled(job: Job.Receive) {
        RustCore.declineOffer(job.address, job.port, job.value, CANCELLED_HERE)
            .onFailure { Log.w(TAG, "could not decline ${job.value}: ${it.message}") }
    }

    private fun finishJob(startId: Int) {
        synchronized(lock) {
            running = null
            queued--
            jobs.decrementAndGet()
            // The next service's jobs have the notification now.
            if (gone && busy()) return
            if (queued > 0) return
            if (cancelledAny) notice = getString(R.string.transfer_cancelled)
            // A scheduled run of the kept folders that found nothing new is
            // no news: no "0 files sent" left in the shade.
            if (sentTotal == 0 && sendCount == 0 && savedTotal == 0 && receiveCount == 0 && lastError == null && notice == null) {
                runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
                runCatching { manager().cancel(NOTIFICATION_ID) }
                current = null
                stopSelf(lastStartId)
                return
            }
            val done = doneNotification()
            cancelledAny = false
            sentTotal = 0
            sendCount = 0
            savedTotal = 0
            receiveCount = 0
            lastSaved = null
            lastError = null
            notice = null
            current = null
            runCatching { stopForeground(STOP_FOREGROUND_DETACH) }
            runCatching { manager().notify(NOTIFICATION_ID, done) }
            // The newest start (a Cancel's too): Android ignores an older
            // one, and a job that arrived since keeps it running anyway.
            stopSelf(lastStartId)
        }
    }

    /** Run [transfer] while a watcher reports its percentage about twice a second. */
    private fun <T> withProgress(size: () -> Long, onProgress: (Int) -> Unit, transfer: () -> T): T {
        val meter = TransferProgress.Speed()
        speed = 0L
        val watcher = Thread {
            try {
                while (true) {
                    Thread.sleep(PROGRESS_MS)
                    val (done, total) = RustCore.transferProgress()
                    // The bridge's counters are this file's only once they say so.
                    speed = if (size() > 0 && total == size()) meter.add(SystemClock.elapsedRealtime(), done) else 0L
                    onProgress(TransferProgress.forFile(done, total, size()))
                }
            } catch (_: InterruptedException) {
                // The file is done.
            }
        }
        watcher.start()
        try {
            return transfer()
        } finally {
            // Joined, so no late progress update can land on top of the
            // result notification.
            watcher.interrupt()
            // The service stopping interrupts this thread too: that must not
            // hide what the transfer returned, so it is passed on after.
            var stopping = false
            while (watcher.isAlive) {
                try {
                    watcher.join()
                } catch (_: InterruptedException) {
                    stopping = true
                }
            }
            speed = 0L
            if (stopping) Thread.currentThread().interrupt()
        }
    }

    /** Send one file. */
    private fun sendOne(
        address: String,
        port: Int,
        uri: Uri,
        name: String,
        part: RustCore.FolderPart?,
        drive: String?,
        onProgress: (Int) -> Unit,
    ): Result<Unit> = try {
        ensureLink(address, port)
        // M5: a photo's place kept, when the person allowed it.
        val opened = dev.pocketdesk.android.files.PhotoPlacePrefs.open(this, uri) {
            contentResolver.openFileDescriptor(it, "r")
        }
        val descriptor = opened.value
            ?: return Result.failure(IllegalStateException("cannot open $name"))
        val size = descriptor.statSize
        when {
            size == 0L -> {
                descriptor.close()
                Result.failure(IllegalStateException("$name is empty"))
            }
            size > 0L -> {
                waitForRoad(address, size, name)?.let {
                    descriptor.close()
                    return Result.failure(it)
                }
                val modified = lastModified(uri)
                // The original and the place-less copy differ in their bytes:
                // never resumed one from the other (M5 review).
                val source = SourceId.of(sourceKey(uri, opened.original), size, modified)
                withProgress({ size }, onProgress) {
                    RustCore.sendFileFd(
                        address, port, descriptor.detachFd(), name, size, source, part, drive,
                        FileDates.toSend(Prefs.keepFileDates(this), modified),
                    )
                }
            }
            else -> {
                // A provider that cannot say how big the file is (a
                // stream): copy it so the desktop is told an exact size.
                descriptor.close()
                sendCopy(address, port, uri, name, drive, part)
            }
        }
    } catch (t: Throwable) {
        Result.failure(t)
    }

    /**
     * By computer, the last wait for the Bluetooth road's rules that ran
     * out, and when, so a file held for the same reason soon after (the
     * next of a folder or of an uploader's batch) fails at once, not after
     * another wait. Only [worker] touches it.
     */
    private val roadGaveUp = HashMap<String, Pair<TransferVerdict, Long>>()

    /**
     * Whether a file of [bytes] may cross with the computer at [address]
     * now ([BluetoothRoadRule.transferMayStart]): over Bluetooth, one over
     * 8 MiB waits for Wi-Fi, and any waits while a call or music to a
     * Bluetooth headset holds the radio. While it waits the progress says
     * why, up to [ROAD_WAIT_MS] (under the computer's 10 minutes for an
     * offer). Null once it may go; else why not, in sending or
     * [receiving] words.
     */
    private fun waitForRoad(address: String, bytes: Long, name: String, receiving: Boolean = false): Throwable? {
        val started = SystemClock.elapsedRealtime()
        while (true) {
            // A Cancel during or before the wait: nothing starts.
            if (stopped()) return cancelledHere().exceptionOrNull()
            val road = if (BluetoothRoad.carries(address)) BluetoothRoadRule.ROAD_BLUETOOTH else 0
            val verdict = BluetoothRoadRule.transferMayStart(road, bytes, BluetoothAudio.busyNow(this))
            if (verdict == TransferVerdict.Go) {
                roadGaveUp.remove(address)
                return null
            }
            val wifi = verdict == TransferVerdict.WaitForWifi
            val now = SystemClock.elapsedRealtime()
            val gaveUpJustNow = roadGaveUp[address]?.let { (was, at) -> was == verdict && now - at < ROAD_WAIT_MS } == true
            if (gaveUpJustNow || now - started >= ROAD_WAIT_MS) {
                roadGaveUp[address] = verdict to now
                Log.i(TAG, "a file waited for ${if (wifi) "Wi-Fi" else "the audio"} and did not cross")
                val why = when {
                    receiving && wifi -> R.string.transfer_not_received_wifi
                    receiving -> R.string.transfer_not_received_audio
                    wifi -> R.string.transfer_waited_wifi
                    else -> R.string.transfer_waited_audio
                }
                return TransferRetry.Waited(getString(why), forWifi = wifi)
            }
            show(progressNotification(getString(if (wifi) R.string.transfer_waits_for_wifi else R.string.transfer_waits_for_audio), name, 0))
            pauseFor(ROAD_POLL_MS)
        }
    }

    /** Download one file into Downloads/Pocketdesk; the uri to open it, if any. */
    /**
     * A control link to the computer at [address] before an attempt (2d):
     * away from home a transfer rides it, and a share from another app, or a
     * retry after the link went, may find none up. At home it is a TLS link,
     * away the internet road's; the same call the background features make.
     */
    private fun ensureLink(address: String, port: Int) {
        if (RustCore.controlPeer() == address to port) return
        val wan = HostStore.wanIdentity(this, address) ?: return
        RustCore.connectToPeer(address, port, wan)
    }

    private fun receiveOne(job: Job.Receive, onProgress: (Int) -> Unit): Result<Uri?> {
        ensureLink(job.address, job.port)
        if (job.size > MAX_RECEIVE_BYTES || !DownloadTarget.hasRoomFor(this, job.size)) {
            // The drive's copy says so in words the computer reads (N6 review).
            val why = if (job.into != null) dev.pocketdesk.android.files.AddRule.NO_ROOM else getString(R.string.transfer_no_space, job.name)
            return refuse(job, why)
        }
        // Over Bluetooth a big file waits for Wi-Fi, any file for a call or music to end.
        // Given up, an offer is declined, so the computer's Sent list says why.
        if (job.size > 0L) {
            waitForRoad(job.address, job.size, job.name, receiving = true)?.let { held ->
                if (held !is TransferRetry.Waited) return Result.failure(held)
                return refuse(job, if (held.forWifi) HELD_FOR_WIFI else HELD_FOR_AUDIO, held)
            }
        }
        // N6: into a shared folder its owner marked, never anywhere else.
        job.into?.let { (root, path) ->
            val folder = dev.pocketdesk.android.files.PhoneFolders.all(this).firstOrNull { it.id == root && it.add }
                ?: return refuse(job, dev.pocketdesk.android.files.AddRule.NOT_MARKED)
            if (dev.pocketdesk.android.files.AddRule.decide(true, true, path, job.name) != dev.pocketdesk.android.files.AddRule.Decision.ADD) {
                return refuse(job, dev.pocketdesk.android.files.AddRule.BAD_NAME)
            }
            val target = DownloadTarget.createIn(this, folder.uri.toUri(), job.name, path)
                ?: return refuse(job, "cannot create ${job.name}")
            return try {
                val saved = withProgress({ job.size }, onProgress) {
                    RustCore.fetchFile(job.address, job.port, true, job.value, target.descriptor.detachFd(), "", job.name, target.location, target::publish)
                }
                // In its place, it is kept, even if the stop came just after.
                if (saved.isSuccess || target.published) {
                    Result.success(target.viewUri)
                } else {
                    target.discard()
                    Result.failure(saved.exceptionOrNull() ?: IllegalStateException("not saved"))
                }
            } catch (t: Throwable) {
                target.discard()
                Result.failure(t)
            }
        }
        // A file of a folder from the computer (T6b) goes under that send's
        // own new folder, at its place, every name checked again here.
        val folders = job.folder?.let { part ->
            if (!FolderWalk.receivable(part.folder, part.path)) {
                return refuse(job, "unsafe place in a folder: ${part.path.joinToString("/")}")
            }
            val top = synchronized(folderTops) {
                folderTops.getOrPut(part.folderId) { DownloadTarget.freeFolder(this, part.folder) }
            }
            listOf(top) + part.path.dropLast(1)
        }.orEmpty()
        // A part an earlier attempt kept is continued in place (T6a).
        // With retries off nothing is kept for one: no source, no record.
        val source = if (Prefs.retryTransfers(this)) job.source else ""
        val kept = source.takeIf { it.isNotEmpty() }
            ?.let { RustCore.partialLocation(job.address, it) }
            ?.let { DownloadTarget.reopen(this, it) }
        val target = kept ?: DownloadTarget.create(this, job.name, folders)
            ?: return refuse(job, "cannot create ${job.name}")
        // The picked folder can no longer be written (C2): the owner hears
        // where the file went instead.
        if (kept == null && (DownloadTarget.treeLost(this) || DownloadTarget.fellBack)) {
            notice = getString(R.string.transfer_folder_gone)
        }
        return try {
            val saved = withProgress({ job.size }, onProgress) {
                RustCore.fetchFile(
                    job.address,
                    job.port,
                    job.isOffer,
                    job.value,
                    target.descriptor.detachFd(),
                    source,
                    job.name,
                    target.location,
                    target::publish,
                )
            }
            if (saved.isSuccess || target.published) {
                // Its date where it came from, where Android lets it be set (K1).
                FileDates.toKeep(Prefs.keepFileDates(this), job.lastModified, System.currentTimeMillis())
                    ?.let { if (!target.date(it)) Log.i(TAG, "${job.name} keeps its arrival date here") }
                Result.success(target.viewUri)
            } else {
                // Kept for a retry only when the bridge recorded this place.
                val resumable = source.isNotEmpty() &&
                    RustCore.partialLocation(job.address, source) == target.location
                if (TransferRetry.keepsPart(resumable, saved.exceptionOrNull()?.message)) target.keepForRetry() else target.discard()
                Result.failure(saved.exceptionOrNull() ?: IllegalStateException("not saved"))
            }
        } catch (t: Throwable) {
            target.discard()
            Result.failure(t)
        }
    }

    /**
     * Give up on [job] before fetching it. An offer is declined, so the
     * desktop's sent list says why instead of waiting on it.
     */
    private fun refuse(job: Job.Receive, reason: String, shown: Throwable = TransferRetry.Refusal(reason)): Result<Uri?> {
        if (job.isOffer) {
            RustCore.declineOffer(job.address, job.port, job.value, reason)
                .onFailure { Log.w(TAG, "could not decline ${job.value}: ${it.message}") }
        }
        return Result.failure(shown)
    }

    /** What a file's resume is keyed on: its original apart from its place-less copy (M5). */
    private fun sourceKey(uri: Uri, original: Boolean): String =
        if (original) "$uri#original" else uri.toString()

    private fun sendCopy(address: String, port: Int, uri: Uri, name: String, drive: String?, part: RustCore.FolderPart? = null): Result<Unit> {
        val dir = File(cacheDir, "share").apply { mkdirs() }
        // The bridge names the file after its path: copy straight to a name
        // that is a plain file name here (the desktop makes it safe there).
        val safe = name.replace('/', '_').replace('\\', '_').take(120)
            .takeUnless { it.isBlank() || it == "." || it == ".." } ?: "shared.bin"
        val copy = File(dir, safe)
        return try {
            val opened = dev.pocketdesk.android.files.PhotoPlacePrefs.open(this, uri) { contentResolver.openInputStream(it) }
            opened.value.use { input ->
                requireNotNull(input) { "content stream unavailable" }
                copy.outputStream().use { output -> input.copyTo(output) }
            }
            val size = copy.length()
            val held = if (size > 0L) waitForRoad(address, size, name) else null
            when {
                size == 0L -> Result.failure(IllegalStateException("$name is empty"))
                held != null -> Result.failure(held)
                // Sent from the copy as any file is, with its date (K1
                // review: the plain send carried none) and, for one the
                // computer's drive asked for, saying so (D8 review).
                else -> {
                    val descriptor = android.os.ParcelFileDescriptor.open(copy, android.os.ParcelFileDescriptor.MODE_READ_ONLY)
                    val modified = lastModified(uri)
                    val source = SourceId.of(sourceKey(uri, opened.original), size, modified)
                    RustCore.sendFileFd(
                        address, port, descriptor.detachFd(), name, size, source, part, drive,
                        FileDates.toSend(Prefs.keepFileDates(this), modified),
                    )
                }
            }
        } finally {
            copy.delete()
        }
    }

    /** When the provider says [uri] last changed, if it says. */
    private fun lastModified(uri: Uri): Long? =
        runCatching {
            contentResolver.query(uri, null, null, null, null)?.use { cursor ->
                if (!cursor.moveToFirst()) return@use null
                listOf(DocumentsContract.Document.COLUMN_LAST_MODIFIED, MediaStore.MediaColumns.DATE_MODIFIED)
                    .map { cursor.getColumnIndex(it) }
                    .firstOrNull { it >= 0 && !cursor.isNull(it) }
                    ?.let { column ->
                        val value = cursor.getLong(column)
                        // MediaStore counts seconds, DocumentsContract milliseconds.
                        if (cursor.getColumnName(column) == MediaStore.MediaColumns.DATE_MODIFIED) value * 1000 else value
                    }
            }
        }.getOrNull()

    private fun displayName(uri: Uri): String =
        runCatching {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
        }.getOrNull()
            ?: uri.lastPathSegment?.substringAfterLast('/')
            ?: "shared.bin"

    private fun enterForeground(notification: Notification) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    /** Post a progress notification, unless the batch has already finished. */
    private fun show(notification: Notification) {
        synchronized(lock) {
            if (queued == 0) return
            current = notification
            runCatching { manager().notify(NOTIFICATION_ID, notification) }
        }
    }

    private fun createChannel() {
        val channel = NotificationChannel(
            CHANNEL_ID,
            getString(R.string.channel_transfers),
            NotificationManager.IMPORTANCE_LOW,
        )
        channel.setShowBadge(false)
        channel.description = getString(R.string.channel_transfers_desc)
        manager().createNotificationChannel(channel)
    }

    private fun progressNotification(title: String, name: String, percent: Int): Notification {
        val rate = speed
        val text = if (percent > 0 && rate > 0) {
            getString(R.string.transfer_name_speed, name, android.text.format.Formatter.formatShortFileSize(this, rate))
        } else {
            name
        }
        val cancel = PendingIntent.getService(
            this,
            1,
            Intent(this, TransferService::class.java).setAction(ACTION_CANCEL),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_pocketdesk)
            .setContentTitle(title)
            .setContentText(text)
            .setProgress(100, percent, percent == 0)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .addAction(
                Notification.Action.Builder(
                    android.graphics.drawable.Icon.createWithResource(this, R.drawable.ic_notif_disconnect),
                    getString(R.string.cancel),
                    cancel,
                ).build(),
            )
            .build()
    }

    private fun doneNotification(): Notification {
        val outcome = TransferSummary.of(sentTotal, sendCount, savedTotal, receiveCount)
        val title = when (outcome) {
            is TransferSummary.Outcome.Sent ->
                resources.getQuantityString(
                    R.plurals.transfer_sent,
                    outcome.count,
                    outcome.count,
                    dev.pocketdesk.android.HostStore.shownName(this, lastAddress),
                )
            is TransferSummary.Outcome.Saved ->
                resources.getQuantityString(R.plurals.transfer_saved, outcome.count, outcome.count)
            is TransferSummary.Outcome.Mixed ->
                getString(R.string.transfer_done_mixed, outcome.sent, outcome.saved)
            is TransferSummary.Outcome.NotSent ->
                getString(R.string.transfer_failed, outcome.failed, outcome.count)
            is TransferSummary.Outcome.Failed ->
                getString(R.string.transfer_some_failed, outcome.failed, outcome.count)
        }
        val failed = outcome is TransferSummary.Outcome.NotSent || outcome is TransferSummary.Outcome.Failed
        val detail = TransferSummary.detail(failed, lastError?.let { plainErrorText(it) }, notice)
        val builder = Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_pocketdesk)
            .setContentTitle(title)
            .setContentText(detail)
            .setAutoCancel(true)
        // A detail is often longer than one line.
        detail?.let { builder.setStyle(Notification.BigTextStyle().bigText(it)) }
        // Tapping a finished download opens it.
        val saved = lastSaved
        if (!failed && saved != null) {
            val view = Intent(Intent.ACTION_VIEW)
                .setDataAndType(saved, contentResolver.getType(saved))
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            builder.setContentIntent(
                PendingIntent.getActivity(this, 0, view, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT),
            )
        }
        return builder.build()
    }

    private fun manager(): NotificationManager = getSystemService(NotificationManager::class.java)

    companion object {
        private const val TAG = "TransferService"

        /** Jobs queued or running now (T3: new camera photos wait for them, so Wi-Fi only holds). */
        private val jobs = java.util.concurrent.atomic.AtomicInteger()

        /** Whether a transfer is queued or running now. */
        fun busy(): Boolean = jobs.get() > 0
        private const val CHANNEL_ID = "transfers"
        private const val NOTIFICATION_ID = 7
        private const val PROGRESS_MS = 500L

        /**
         * How long a file waits for the Bluetooth road's rules (Wi-Fi back,
         * a call or music over) before it gives up: well under the 10
         * minutes the computer keeps an offer (`server/src/offers.rs`).
         */
        private const val ROAD_WAIT_MS = 8 * 60_000L

        /** How often a waiting file looks again. */
        private const val ROAD_POLL_MS = 2_000L
        private const val ACTION_CANCEL = "dev.pocketdesk.android.action.CANCEL_TRANSFER"
        /** What the computer's Sent list says of an offer the phone held for Wi-Fi until the wait ran out. */
        private const val HELD_FOR_WIFI = "over 8 MiB over Bluetooth: the file waits for Wi-Fi; not received"

        /** What it says of one held while a call or music used the phone's Bluetooth. */
        private const val HELD_FOR_AUDIO = "a call or music used the phone's Bluetooth until the wait ran out; not received"

        /** What the computer's Sent list says of an offer cancelled here (C1). */
        private const val CANCELLED_HERE = TransferRetry.CANCELLED_ON_PHONE
        /** What the computer hears of an offer Android refused the time for. */
        private const val OUT_OF_TIME = "Android let the phone run no transfer now; open Pocketdesk on it and send again"
        private const val MAX_RECEIVE_BYTES = 8L * 1024 * 1024 * 1024
        private const val EXTRA_ADDRESS = "address"
        private const val EXTRA_PORT = "port"
        private const val EXTRA_RECEIVE = "receive"
        private const val EXTRA_IS_OFFER = "is_offer"
        private const val EXTRA_VALUE = "value"
        private const val EXTRA_NAME = "name"
        private const val EXTRA_SIZE = "size"
        private const val EXTRA_SOURCE = "source"
        private const val EXTRA_LAST_MODIFIED = "last_modified"
        private const val EXTRA_TREE = "tree"
        private const val EXTRA_KEEP = "keep"
        private const val EXTRA_FOLDER_ID = "folder_id"
        private const val EXTRA_FOLDER = "folder"
        private const val EXTRA_PATH = "path"
        private const val EXTRA_DRIVE = "drive"
        private const val EXTRA_AUTOMATIC = "automatic"
        private const val EXTRA_INTO_ROOT = "into_root"
        private const val EXTRA_INTO_PATH = "into_path"

        /**
         * The top folder each folder send from the computer was saved in
         * (T6b), for the sends still arriving: the least recently used go
         * past [MAX_FOLDER_SENDS].
         */
        private val folderTops = object : LinkedHashMap<String, String>(16, 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, String>?) =
                size > MAX_FOLDER_SENDS
        }
        private const val MAX_FOLDER_SENDS = 32

        private fun folderOf(intent: Intent): RustCore.FolderPart? {
            val id = intent.getStringExtra(EXTRA_FOLDER_ID)?.takeIf { it.isNotEmpty() } ?: return null
            val folder = intent.getStringExtra(EXTRA_FOLDER) ?: return null
            val path = intent.getStringArrayListExtra(EXTRA_PATH)?.takeIf { it.isNotEmpty() } ?: return null
            return RustCore.FolderPart(id, folder, path)
        }
        private const val KEEP_PARTIAL_HOURS = 24

        /** The packet that tells the computer how a kept folder's run went (`core::protocol::kept::KEEP_RUN`). */
        private const val KEEP_RUN = "kdeconnect.pocketdesk.keep_run"

        /** A kept folder's walk is cut far later than a folder send a person waits for. */
        private val KEPT_LIMITS = FolderWalk.Limits(maxFiles = 200_000, maxBytes = Long.MAX_VALUE)

        /** A kept folder's record is saved after this many files, so a run cut short continues. */
        private const val RECORD_EVERY = 25

        /** Tries at a kept folder's list, and at one of its files. */
        private const val LIST_TRIES = 3
        private const val FETCH_TRIES = 3

        /** What a file on its way in leaves free. */
        private const val ROOM_LEFT = 200L * 1024 * 1024

        /**
         * Send [uris] to the desktop at [address]; the caller's read grant
         * passes on. [automatic] for an uploader's batch, not the person's
         * own share: one held for the Bluetooth road soon after another
         * gave up fails at once.
         */
        fun start(context: Context, address: String, port: Int, uris: List<Uri>, drive: String? = null, automatic: Boolean = false) {
            val clip = android.content.ClipData.newRawUri("", uris.first())
            uris.drop(1).forEach { clip.addItem(android.content.ClipData.Item(it)) }
            val intent = Intent(context, TransferService::class.java)
                .putExtra(EXTRA_ADDRESS, address)
                .putExtra(EXTRA_PORT, port)
                .putExtra(EXTRA_DRIVE, drive)
                .putExtra(EXTRA_AUTOMATIC, automatic)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            intent.clipData = clip
            context.startForegroundService(intent)
        }

        /**
         * Send every file under the folder [tree] the person picked (T6b).
         * The app's own picker granted this app the tree, so the service
         * reads it with no grant passed on (one would not cover an extra).
         */
        fun sendFolder(context: Context, address: String, port: Int, tree: Uri) {
            val intent = Intent(context, TransferService::class.java)
                .putExtra(EXTRA_ADDRESS, address)
                .putExtra(EXTRA_PORT, port)
                .putExtra(EXTRA_TREE, tree)
            context.startForegroundService(intent)
        }

        /**
         * A run of the folders kept on the computer at [address]: each
         * folder's changes go, as the settings say. The folders' grants are
         * this app's own (the picker's), so nothing is passed on.
         */
        fun keep(context: Context, address: String, port: Int) {
            val intent = Intent(context, TransferService::class.java)
                .putExtra(EXTRA_ADDRESS, address)
                .putExtra(EXTRA_PORT, port)
                .putExtra(EXTRA_KEEP, true)
            context.startForegroundService(intent)
        }

        /**
         * Save a file from the desktop at [address] to Downloads: the browsed
         * path [value], or the offer id [value] when [isOffer]. [size] is
         * what the desktop said it holds, and [source] the file's id, so a
         * retry continues a broken download ("" for none). [lastModified] is
         * its date where it came from (ms, 0 for none; K1).
         */
        fun receive(
            context: Context,
            address: String,
            port: Int,
            isOffer: Boolean,
            value: String,
            name: String,
            size: Long,
            source: String,
            folder: RustCore.FolderPart? = null,
            lastModified: Long = 0L,
        ) {
            context.startForegroundService(receiveIntent(context, address, port, isOffer, value, name, size, source, folder, lastModified))
        }

        /**
         * Fetch the computer's offer [id] into the shared folder [root],
         * under [path], as [name] (N6: a file copied onto its drive).
         */
        fun receiveInto(context: Context, address: String, port: Int, id: String, name: String, size: Long, root: Int, path: List<String>) {
            val intent = receiveIntent(context, address, port, true, id, name, size, "")
                .putExtra(EXTRA_INTO_ROOT, root)
                .putStringArrayListExtra(EXTRA_INTO_PATH, ArrayList(path))
            context.startForegroundService(intent)
        }

        /** The intent that starts a download, to start now or from a notification's tap (T10d). */
        fun receiveIntent(
            context: Context,
            address: String,
            port: Int,
            isOffer: Boolean,
            value: String,
            name: String,
            size: Long,
            source: String,
            folder: RustCore.FolderPart? = null,
            lastModified: Long = 0L,
        ): Intent {
            val intent = Intent(context, TransferService::class.java)
                .putExtra(EXTRA_ADDRESS, address)
                .putExtra(EXTRA_PORT, port)
                .putExtra(EXTRA_RECEIVE, true)
                .putExtra(EXTRA_IS_OFFER, isOffer)
                .putExtra(EXTRA_VALUE, value)
                .putExtra(EXTRA_NAME, name)
                .putExtra(EXTRA_SIZE, size)
                .putExtra(EXTRA_SOURCE, source)
                .putExtra(EXTRA_LAST_MODIFIED, lastModified)
            folder?.let {
                intent.putExtra(EXTRA_FOLDER_ID, it.folderId)
                    .putExtra(EXTRA_FOLDER, it.folder)
                    .putStringArrayListExtra(EXTRA_PATH, ArrayList(it.path))
            }
            return intent
        }
    }
}
