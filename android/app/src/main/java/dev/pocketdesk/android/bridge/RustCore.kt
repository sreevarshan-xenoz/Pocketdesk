package dev.pocketdesk.android.bridge

import dev.pocketdesk.android.stream.DrawStep
import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.media.MediaCodec
import org.json.JSONObject
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.roundToInt

/**
 * Kotlin facade over the Rust JNI bridge (`libpocketdesk_android_bridge.so`).
 *
 * Async Rust calls are bridged via `block_on`, so every method here blocks the
 * calling thread; invoke them from a background coroutine/dispatcher, never
 * the main thread. Fallible calls return a JSON envelope `{"ok": ...}` or
 * `{"error": "..."}` which is unwrapped into [Result].
 */
object RustCore {
    init {
        System.loadLibrary("pocketdesk_android_bridge")
    }

    private external fun nativeVersion(): String
    private external fun nativeInit(context: Context)
    private external fun nativeSetDataDir(path: String)
    private external fun nativeSetDeviceName(name: String)
    private external fun nativeNetworkChanged()

    private external fun nativeRetryInternetNow(address: String)
    private external fun nativeUnpairedBy(address: String): Boolean
    private external fun nativeSetInternetFiles(enabled: Boolean)
    private external fun nativePinPeerCertificate(address: String, fingerprintHex: String): String
    private external fun nativeForgetPeerCertificate(address: String): String
    private external fun nativeCloseControlLinkTo(address: String): Boolean
    private external fun nativeIsDiscoveryActive(): Boolean
    private external fun nativeConnectToPeer(address: String, port: Int, wanIdentity: String): String

    // The Bluetooth road (protocol.md 1.4a); the app's side dials RFCOMM and
    // hands each stream over as one end of a socket pair (`detachFd`).
    /** The control link over [fd], taken in every case; the envelope of [nativeConnectToPeer]. */
    private external fun nativeConnectOverBluetooth(address: String, port: Int, fd: Int): String
    /** `{address, service, link}` the computer at [address] last said, `""` if none. */
    private external fun nativeBluetoothInfo(address: String): String
    /** The oldest transfer link asked for, as a `Long` in decimal (`toLong()`), `""` if none. */
    private external fun nativeTakeBluetoothLinkRequest(): String
    /** Answer link [id] on [fd], a new connection to the transfer service; [fd] taken in every case. */
    private external fun nativeOfferBluetoothLink(id: Long, fd: Int): Boolean
    /** The live control link's road: 0 home (or none), 1 the internet, 2 Bluetooth. */
    private external fun nativeControlRoad(): Int

    private external fun nativeSendClipboard(address: String, port: Int, content: String): String
    private external fun nativeGetClipboard(address: String, port: Int): String
    private external fun nativeGetClipboardState(address: String, port: Int): String
    private external fun nativeSendNotificationAcked(address: String, port: Int, body: String): String
    private external fun nativeSendPhonePacket(address: String, port: Int, packetType: String, body: String): String
    private external fun nativeSendPhonePacketOnLink(address: String, port: Int, packetType: String, body: String): String
    private external fun nativeConnectExtra(address: String, port: Int): String
    private external fun nativeSendOnExtra(address: String, port: Int, packetType: String, body: String): String
    private external fun nativeKeepExtra(keep: String): String
    private external fun nativeTakeSmsRequests(): String
    private external fun nativeControlPeer(): String
    private external fun nativePeerName(address: String): String
    private external fun nativePeerVersion(address: String): String
    private external fun nativeSendClipboardImage(address: String, port: Int, path: String): String
    private external fun nativeFetchClipboardImage(
        address: String,
        port: Int,
        id: String,
        path: String,
    ): String
    private external fun nativeFetchPeek(address: String, port: Int, path: String): String
    private external fun nativeFetchPeekText(address: String, port: Int, path: String): String
    private external fun nativePollIncomingPackets(): String
    private external fun nativeIsStreamingActive(): Boolean
    private external fun nativeTakesLive(address: String): Boolean
    private external fun nativeTakesKept(address: String): Boolean
    private external fun nativeStreamClosedReason(): String
    private external fun nativeGetStreamingRtt(): Int
    private external fun nativeGetStreamingStats(): String
    private external fun nativeRecordSample(kind: Int, micros: Long)
    private external fun nativeStopStreaming(): String
    private external fun nativeConnectStreaming(
        address: String,
        port: Int,
        monitorIndex: Int,
        codecCaps: Int,
    ): String
    private external fun nativeGetWanIdentity(address: String, port: Int): String
    private external fun nativeConnectRemote(address: String, port: Int): String
    private external fun nativeConnectRemoteWan(address: String, identityJson: String): String
    private external fun nativeConnectSound(address: String, port: Int): String
    private external fun nativeConnectSoundWan(address: String, identityJson: String): String
    private external fun nativeRemoteState(): String
    private external fun nativeConnectCast(address: String, port: Int, soundAlone: Boolean, webcam: Boolean, windows: Boolean): String
    private external fun nativeConnectCastWan(address: String, identityJson: String, soundAlone: Boolean, webcam: Boolean, windows: Boolean): String
    private external fun nativeCastWindowConfig(window: Int, width: Int, height: Int, input: Boolean): Int
    private external fun nativeCastWindowFrame(
        window: Int,
        buffer: java.nio.ByteBuffer,
        offset: Int,
        size: Int,
        keyframe: Boolean,
        seq: Long,
    ): Int
    private external fun nativeCastWindowClosed(window: Int): Int
    private external fun nativeCastWindowKeyframeWanted(window: Int): Boolean
    private external fun nativeCastConfig(width: Int, height: Int): Int
    private external fun nativeCastFrame(
        buffer: java.nio.ByteBuffer,
        offset: Int,
        size: Int,
        keyframe: Boolean,
        seq: Long,
    ): Int
    private external fun nativeCastKeyframeWanted(): Boolean
    private external fun nativeCastControlState(on: Boolean): Int
    private external fun nativeCastControlTake(timeoutMs: Int): String?
    private external fun nativeCastState(): String
    private external fun nativeListTasks(address: String, port: Int): String
    private external fun nativeListDeck(address: String, port: Int): String
    private external fun nativeSystemState(address: String, port: Int): String
    private external fun nativeSlides(address: String, port: Int, wish: String): String
    private external fun nativeAllowed(address: String, port: Int): String
    private external fun nativeDevicesThere(address: String, port: Int, request: String): String
    private external fun nativeRemoveThere(address: String, port: Int, deviceId: String, request: String): String
    private external fun nativeIntroductions(address: String, port: Int, request: String): String
    private external fun nativeIntroduce(address: String, port: Int, deviceId: String, request: String): String
    private external fun nativePressDeck(address: String, port: Int, index: Int, label: String): String
    private external fun nativeRunTask(address: String, port: Int, name: String, id: String): String
    private external fun nativeTaskResult(id: String): String
    private external fun nativeStopCast()

    private external fun nativeConnectStreamingBluetooth(
        address: String,
        fd: Int,
        monitorIndex: Int,
        codecCaps: Int,
    ): String

    private external fun nativeReceiveFrames(timeoutMs: Int): ByteArray
    private external fun nativeReceiveAudio(timeoutMs: Int): ByteArray
    private external fun nativeSendMouseEvent(
        address: String,
        port: Int,
        x: Float,
        y: Float,
        button: Int,
        isPressed: Boolean,
    ): String

    private external fun nativeSendMouseAbs(xNorm: Int, yNorm: Int): String
    private external fun nativeSendPen(xNorm: Int, yNorm: Int, pressure: Int, tiltX: Int, tiltY: Int, flags: Int): String
    private external fun nativePenSupported(): Boolean
    private external fun nativeDrawingSupported(): Boolean
    private external fun nativeSendDraw(stroke: Int, colour: Int, width: Int, arrow: Boolean, points: IntArray): String
    private external fun nativeSendLaser(dx: Int, dy: Int, show: Boolean): String
    private external fun nativeLaserSupported(): Boolean
    private external fun nativeSendMouseClick(button: Int, pressed: Boolean): String

    private external fun nativeSendScroll(dx: Int, dy: Int, x120: Int, y120: Int, fine: Boolean): String

    private external fun nativeSendKeyboardEvent(
        address: String,
        port: Int,
        keyCode: Int,
        text: String,
    ): String

    private external fun nativeSendGamepadEvent(axes: IntArray, buttons: Int): String
    private external fun nativeSendFileFd(
        address: String,
        port: Int,
        fd: Int,
        name: String,
        size: Long,
        source: String,
        folderId: String,
        folder: String,
        pathJson: String,
        drive: String,
        lastModified: Long,
        keep: Boolean,
        was: String,
    ): String
    private external fun nativeFetchKept(
        address: String,
        port: Int,
        fields: String,
        fd: Int,
        source: String,
        location: String,
    ): String
    private external fun nativeKeepsBothWays(address: String): Boolean
    private external fun nativeTransferProgress(): LongArray?
    private external fun nativeCancelTransfer()
    private external fun nativeFetchFile(
        address: String,
        port: Int,
        isOffer: Boolean,
        value: String,
        fd: Int,
        source: String,
        name: String,
        location: String,
        place: java.util.function.BooleanSupplier,
    ): String
    private external fun nativePartialLocation(address: String, source: String): String
    private external fun nativeSweepPartials(maxAgeHours: Int): String
    private external fun nativeTakeFileOffers(): String
    private external fun nativeSendLink(address: String, port: Int, url: String): String
    private external fun nativeSendNote(address: String, port: Int, text: String): String
    private external fun nativeTakeLinks(): String
    private external fun nativeTakeCommands(): String
    private external fun nativeTakeDials(): String
    private external fun nativeTakeAsks(): String
    private external fun nativeTakePhoneActions(): String
    private external fun nativeTypeTake(waitMs: Int): String
    private external fun nativeSharedInputTake(waitMs: Int): String
    private external fun nativeSharedInputRefuse()
    private external fun nativeControlLinkCount(): Long
    private external fun nativeSharedInputScreen(address: String, port: Int, report: String): String
    private external fun nativeTakeMediaPresses(): String
    private external fun nativeTakeComputerMedia(): String
    private external fun nativeInUseAnswers(): String
    private external fun nativeTakeClipboardPush(): String
    private external fun nativeTakeNotificationAnswers(): String
    private external fun nativeTakePhoneFileRequests(): String
    private external fun nativeTakePhotoRequests(): String

    private external fun nativeTakeLocationRequests(): String

    private external fun nativeTakeQuiet(): String
    private external fun nativeDeclineOffer(address: String, port: Int, id: String, reason: String): String
    private external fun nativeFetchFolder(address: String, port: Int, path: String): String
    private external fun nativeVideoBytes(): Long

    private external fun nativeStreamQuietMs(): Long

    private external fun nativeConnectStreamingRace(
        address: String,
        port: Int,
        identityJson: String,
        monitorIndex: Int,
        codecCaps: Int,
    ): String
    private external fun nativeTerminalOpen(address: String, port: Int, cols: Int, rows: Int): String
    private external fun nativeTerminalText(id: String, text: String, paste: Boolean): String
    private external fun nativeTerminalKey(id: String, name: String, modifiers: Int): String
    private external fun nativeTerminalResize(id: String, cols: Int, rows: Int): String
    private external fun nativeTerminalScroll(id: String, lines: Int)
    private external fun nativeTerminalScreen(id: String, version: Long): String
    private external fun nativeTerminalClose(id: String)
    private external fun nativeListRemoteFiles(address: String, port: Int, remotePath: String, recent: Boolean): String
    private external fun nativeGetMonitors(address: String, port: Int): String
    private external fun nativeVirtualScreen(address: String, port: Int, action: String, width: Int, height: Int): String
    private external fun nativeGetBattery(address: String, port: Int): String
    private external fun nativeCheckSiren(): String
    private external fun nativeSendFindMyDevice(address: String, port: Int): String
    private external fun nativeRequestPairPin(address: String, port: Int): String
    private external fun nativeCheckIdentity(address: String, port: Int): String
    private external fun nativeCheckIdentityAs(address: String, port: Int, pinned: String): String
    private external fun nativeCopyPeerCertificate(from: String, to: String): String
    private external fun nativePairWithPin(address: String, port: Int, pin: String): String
    private external fun nativeCheckPairResult(waitSecs: Long): String
    private external fun nativeTakePendingNotifications(): String
    private external fun nativeTakePendingAlerts(): String
    private external fun nativeDesktopPrivacy(
        address: String,
        port: Int,
        action: String,
        lock: Boolean,
    ): String
    private external fun nativeAudioControl(
        address: String,
        port: Int,
        bodyJson: String,
    ): String
    private external fun nativeSendNotificationReply(
        address: String,
        port: Int,
        id: String,
        text: String,
    ): String
    private external fun nativeGetWindows(address: String, port: Int): String
    private external fun nativeSendWindowCrop(
        x: Int,
        y: Int,
        width: Int,
        height: Int,
        address: String,
    ): String
    private external fun nativeSetViewOnly(enabled: Boolean): String
    private external fun nativeSetFullQuality(enabled: Boolean): String
    private external fun nativeSendQualityPreset(preset: Int): String
    private external fun nativeStartMic(): String
    private external fun nativeSendMicOpus(opus: ByteArray): String
    private external fun nativeStopMic(): String
    private external fun nativeSendPowerCommand(address: String, port: Int, action: String): String
    private external fun nativePowerLater(address: String, port: Int, action: String, inSecs: Int): String
    private external fun nativeBrightness(address: String, port: Int, screen: String, percent: Int): String
    private external fun nativePrinters(address: String, port: Int): String
    private external fun nativePrint(address: String, port: Int, fd: Int, id: String, job: String): String
    private external fun nativeCancelPrint(id: String)
    private external fun nativeRecordStart(sound: Boolean)
    private external fun nativeRecordState(): String
    private external fun nativeRecordFile(fd: Int)
    private external fun nativeRecordStop(): String
    private external fun nativeFindFiles(address: String, port: Int, name: String): String
    private external fun nativeOpenProgram(address: String, port: Int, open: String): String
    private external fun nativeOpenWindows(address: String, port: Int, act: String, id: String): String
    private external fun nativeComputerCopies(address: String, port: Int, find: String, get: String, put: String): String
    private external fun nativeTypeText(address: String, port: Int, text: String, then: String, saved: Boolean): String
    private external fun nativePrograms(address: String, port: Int, end: String, force: Boolean): String
    private external fun nativeExecuteRemoteCommand(
        address: String,
        port: Int,
        command: String,
    ): String

    private external fun nativeWake(mac: String, targetsJson: String): String

    private external fun nativeWakeInfo(address: String, port: Int): String

    private external fun nativeControlState(address: String, port: Int): String

    private external fun nativeWakeViaRelay(
        address: String,
        port: Int,
        mac: String,
        broadcast: String,
    ): String

    private external fun nativeWakeHelperStart(): String

    private external fun nativeWakeHelperStop(): String

    private external fun nativeWakeHelperStatus(): String

    private external fun nativeWakeHelperSetDuties(dutiesJson: String): String

    private external fun nativeWakeHelperSetNetworks(networksJson: String): String

    private external fun nativeTakeWakeHelper(): String

    private external fun nativeWakeViaHelper(infoJson: String): String

    val version: String
        get() = nativeVersion()

    /** The name this phone gives computers from its next connection (U3). */
    fun setDeviceName(name: String) {
        runCatching { nativeSetDeviceName(name) }
    }

    /**
     * Initialize logging, hand the bridge the application context (iroh reads
     * the network's DNS servers through it; without it, relay names went to
     * public resolvers), and point it at the app-private data dir.
     */
    fun start(context: Context) {
        appContext = context.applicationContext
        nativeInit(context.applicationContext)
        nativeSetDataDir(context.filesDir.absolutePath)
        // U3: what this phone calls itself to computers.
        nativeSetDeviceName(dev.pocketdesk.android.PhoneName.current(context))
        nativeSetInternetFiles(dev.pocketdesk.android.Prefs.internetFiles(context))
        watchNetwork(context.applicationContext)
    }

    @Volatile
    private var watchingNetwork = false

    /** The application, for the Bluetooth road a connect may take; set by [start]. */
    @Volatile
    private var appContext: Context? = null

    /**
     * Tell the bridge when the phone's default network changes (2b): its
     * iroh endpoints outlive one network now, and Android gives iroh no
     * such event. Once per process; the first report is the current network.
     */
    private fun watchNetwork(context: Context) {
        synchronized(this) {
            if (watchingNetwork) return
            watchingNetwork = true
        }
        val cm = context.getSystemService(ConnectivityManager::class.java) ?: return
        runCatching {
            cm.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                private var current: Network? = null

                /** The first report is where the phone already is. */
                private var seen = false

                override fun onAvailable(network: Network) {
                    val was = current
                    current = network
                    // Any later new network is a change, one back after a
                    // loss included (BB5 review: the loss alone cleared the
                    // internet road's rest while nothing could be reached).
                    if (seen && was != network) nativeNetworkChanged()
                    // A network back, or the first one after a start with
                    // none: Bluetooth may be dialed again at once, and a live
                    // Bluetooth road checks once whether to move off it.
                    if (was != network) dev.pocketdesk.android.bluetooth.BluetoothRoad.networkBack(context)
                    seen = true
                }

                override fun onLost(network: Network) {
                    if (network == current) {
                        current = null
                        nativeNetworkChanged()
                        // No network now: the computer over Bluetooth, at once.
                        dev.pocketdesk.android.bluetooth.BluetoothRoad.networkGone(context)
                    }
                }
            })
        }.onFailure { android.util.Log.w("RustCore", "No network callback: ${it.message}") }
    }

    /** Settings "Files over the internet" (2d): transfers ride an internet link. */
    fun setInternetFiles(enabled: Boolean) = nativeSetInternetFiles(enabled)

    // ---- Session / discovery ----

    val isDiscoveryActive: Boolean
        get() = nativeIsDiscoveryActive()

    /**
     * The control link to [address]: TLS over TCP, else, with the computer's
     * cached [wanIdentity], over the internet (T10a), else by Bluetooth
     * (protocol.md 1.4a). With no usable network at all Bluetooth goes
     * first. What the computer said of its Bluetooth road is kept after
     * each connect, for the day Wi-Fi is gone.
     */
    fun connectToPeer(address: String, port: Int, wanIdentity: String? = null): Result<String> {
        val ctx = appContext ?: return envelope(nativeConnectToPeer(address, port, wanIdentity ?: ""))
        val linked = controlPeer() == (address to port)
        val network = linked || dev.pocketdesk.android.service.NetworkWait.usable(ctx, address)
        var bluetooth: Result<String>? = null
        if (!network) {
            bluetooth = runCatching {
                dev.pocketdesk.android.bluetooth.BluetoothRoad.dial(ctx, address, port, hasUsableNetwork = false, otherRoadsFailed = false)
            }.getOrNull()
            if (bluetooth != null && controlPeer() == (address to port)) return bluetooth
        }
        val result = envelope(nativeConnectToPeer(address, port, wanIdentity ?: ""))
        if (controlPeer() == (address to port)) {
            keepBluetoothInfo(ctx, address)
            return result
        }
        if (network) {
            bluetooth = runCatching {
                dev.pocketdesk.android.bluetooth.BluetoothRoad.dial(ctx, address, port, hasUsableNetwork = true, otherRoadsFailed = true)
            }.getOrNull()
            if (bluetooth != null && controlPeer() == (address to port)) return bluetooth
        }
        // A Bluetooth refusal no retry changes (a computer not verified at
        // home yet) says more than the other roads' failure.
        if (bluetooth != null && dev.pocketdesk.android.bluetooth.BluetoothRoadRule.finalRefusal(bluetooth.getOrNull())) return bluetooth
        return result
    }

    /** Keep what the computer at [address] said of its Bluetooth road with its saved record. */
    private fun keepBluetoothInfo(ctx: Context, address: String) {
        runCatching {
            val info = nativeBluetoothInfo(address)
            if (info.isNotEmpty()) dev.pocketdesk.android.HostStore.saveBluetoothInfo(ctx, address, info)
        }
    }

    /** The control link over [fd], one end of a socket pair pumped to an RFCOMM socket; [fd] is the bridge's in every case. */
    internal fun connectOverBluetooth(address: String, port: Int, fd: Int): Result<String> =
        envelope(nativeConnectOverBluetooth(address, port, fd))

    /** The oldest transfer link the computer asked for over a Bluetooth control link, or null. */
    internal fun takeBluetoothLinkRequest(): Long? =
        runCatching { nativeTakeBluetoothLinkRequest() }.getOrNull()?.toLongOrNull()

    /** Answer transfer link [id] on [fd] (blocks while the hello and TLS run); [fd] is the bridge's in every case. */
    internal fun offerBluetoothLink(id: Long, fd: Int): Boolean =
        runCatching { nativeOfferBluetoothLink(id, fd) }.getOrDefault(false)

    /** The live control link's road: 0 home (or none), 1 the internet, 2 Bluetooth. */
    fun controlRoad(): Int = runCatching { nativeControlRoad() }.getOrDefault(0)

    /**
     * The person asked for [address] (Home's Connect): the internet road's
     * rest after failures is let go for it, so a computer that woke is
     * reached at once (BB5 review).
     */
    fun retryInternetNow(address: String) {
        runCatching { nativeRetryInternetNow(address) }
    }

    /**
     * Whether the computer at [address] said, when last heard, that this
     * phone is not paired with it (BB1): what goes there is dropped.
     */
    fun unpairedBy(address: String): Boolean = runCatching { nativeUnpairedBy(address) }.getOrDefault(false)

    /** Drain pending KDE Connect packets; each element is a JSON string. */
    fun pollIncomingPackets(): List<String> = parseStringArray(nativePollIncomingPackets())

    // ---- Clipboard ----

    /**
     * Pin the desktop certificate for [address] from a scanned pairing code,
     * so the streaming (QUIC) connection is verified from the first one on.
     * Refused when this phone already trusts a different certificate there;
     * true when the pin is new.
     */
    fun pinPeerCertificate(address: String, fingerprintHex: String): Result<Boolean> =
        envelope(nativePinPeerCertificate(address, fingerprintHex)).map { it.toBooleanStrictOrNull() == true }

    /** Forget the certificate trusted for [address] (the computer was removed). */
    fun forgetPeerCertificate(address: String): Result<Unit> =
        envelope(nativeForgetPeerCertificate(address)).map { }

    /**
     * Close the live control link if it goes to the computer at [address]
     * (AX1: one removed kept its link, still able to ring the phone, and the
     * next own computer was never linked); whether it did.
     */
    fun closeControlLinkTo(address: String): Boolean = runCatching { nativeCloseControlLinkTo(address) }.getOrDefault(false)

    fun sendClipboard(address: String, port: Int, content: String): Result<Unit> =
        envelope(nativeSendClipboard(address, port, content)).map { }

    fun getClipboard(address: String, port: Int): Result<String> =
        envelope(nativeGetClipboard(address, port))

    /** The desktop's clipboard: its text, or the id and size of its image (N4). */
    fun getClipboardState(address: String, port: Int): Result<RemoteClip> =
        envelope(nativeGetClipboardState(address, port)).mapCatching { json ->
            val obj = JSONObject(json)
            val image = obj.optJSONObject("image")
            if (image != null) {
                RemoteClip.Image(image.getString("id"), image.getLong("size"))
            } else {
                RemoteClip.Text(obj.optString("content", ""))
            }
        }

    /**
     * Show one of this phone's notifications on the desktop, asking it to
     * say it read it (C3): what became of it, as [dev.pocketdesk.android.notify.NotificationDelivery]
     * reads it.
     */
    fun sendNotificationAcked(address: String, port: Int, body: String): Result<String> =
        envelope(nativeSendNotificationAcked(address, port, body))

    /** Send the phone's texts or a reply's result to the desktop (N5b). */
    /** [sendPhonePacket] only over the control link already up to that computer: never a connection of its own. */
    /** Open a link to another computer the owner picked (L8 part 2), on the home road. */
    fun connectExtra(address: String, port: Int): Result<Unit> =
        runCatching { envelope(nativeConnectExtra(address, port)).map { } }.getOrElse { Result.failure(it) }

    /** Send a notification, its cancel or how an answer went on the link to another computer (L8 part 2). */
    fun sendOnExtra(address: String, port: Int, packetType: String, body: String): Result<Unit> =
        runCatching { envelope(nativeSendOnExtra(address, port, packetType, body)).map { } }.getOrElse { Result.failure(it) }

    /** Close the links to other computers not in [keep], and say which are up. */
    fun keepExtra(keep: List<Pair<String, Int>>): Set<Pair<String, Int>> =
        runCatching {
            val body = org.json.JSONArray(keep.map { org.json.JSONObject().put("host", it.first).put("port", it.second) })
            val array = org.json.JSONArray(envelope(nativeKeepExtra(body.toString())).getOrDefault("[]"))
            (0 until array.length()).map { i ->
                val link = array.getJSONObject(i)
                link.getString("host") to link.getInt("port")
            }.toSet()
        }.getOrDefault(emptySet())

    fun sendPhonePacketOnLink(address: String, port: Int, packetType: String, body: String): Result<Unit> =
        envelope(nativeSendPhonePacketOnLink(address, port, packetType, body)).map { }

    fun sendPhonePacket(address: String, port: Int, packetType: String, body: String): Result<Unit> =
        envelope(nativeSendPhonePacket(address, port, packetType, body)).map { }

    /** The name the computer at [address] gave itself when last connected (U3), or null. */
    fun peerName(address: String): String? =
        runCatching { nativePeerName(address) }.getOrNull()?.takeIf { it.isNotBlank() }

    /**
     * What the computer at [address] said of its Pocketdesk release at its
     * latest identity on this run (item 4): null when none was heard, else
     * the release it said, [dev.pocketdesk.android.PeerVersion.Heard.version]
     * null when it said none.
     */
    fun peerVersion(address: String): dev.pocketdesk.android.PeerVersion.Heard? {
        val said = runCatching { nativePeerVersion(address) }.getOrNull()?.takeIf { it.isNotBlank() } ?: return null
        return runCatching {
            val json = JSONObject(said)
            dev.pocketdesk.android.PeerVersion.Heard(if (json.isNull("version")) null else json.getString("version"))
        }.getOrNull()
    }

    /** The computer the live control connection is to, or null. */
    fun controlPeer(): Pair<String, Int>? =
        nativeControlPeer().takeIf { it.isNotBlank() }?.let { json ->
            runCatching { JSONObject(json).let { it.getString("host") to it.getInt("port") } }.getOrNull()
        }

    /** The replies the desktop asked this phone to text (N5b). */
    fun takeSmsRequests(): List<dev.pocketdesk.android.notify.SmsRequest> =
        envelope(nativeTakeSmsRequests()).mapCatching { json ->
            val array = org.json.JSONArray(json)
            List(array.length()) { i ->
                val o = array.getJSONObject(i)
                dev.pocketdesk.android.notify.SmsRequest(
                    o.getString("id"),
                    o.getString("address"),
                    o.getString("body"),
                    o.optString("fromHost"),
                    o.optInt("fromPort"),
                )
            }
        }.getOrDefault(emptyList())

    /** Put the PNG at [path] on the desktop's clipboard (N4). */
    fun sendClipboardImage(address: String, port: Int, path: String): Result<Unit> =
        envelope(nativeSendClipboardImage(address, port, path)).map { }

    /**
     * One still of the computer's screen into [path], a JPEG (BF2). A refusal
     * fails with the computer's reason alone (see [dev.pocketdesk.android.ui.Peek]).
     */
    fun fetchPeek(address: String, port: Int, path: String): Result<Long> =
        envelope(nativeFetchPeek(address, port, path)).mapCatching { it.toLong() }

    /** The words on the computer's screen into [path], as text it read itself. Fails as [fetchPeek]. */
    fun fetchPeekText(address: String, port: Int, path: String): Result<Long> =
        envelope(nativeFetchPeekText(address, port, path)).mapCatching { it.toLong() }

    /** Download the desktop's clipboard image [id] into [path] (N4). */
    fun fetchClipboardImage(address: String, port: Int, id: String, path: String): Result<Long> =
        envelope(nativeFetchClipboardImage(address, port, id, path)).mapCatching { it.toLong() }

    // ---- Trust store ----

    // ---- Streaming ----

    val isStreamingActive: Boolean
        get() = nativeIsStreamingActive()

    /** Whether the computer at [address] shows ongoing updates as one card (N4); false when unknown. */
    fun takesLive(address: String): Boolean = runCatching { nativeTakesLive(address) }.getOrDefault(false)

    /** Whether the computer at [address] said it keeps a phone's folders, when last heard. */
    fun takesKept(address: String): Boolean = runCatching { nativeTakesKept(address) }.getOrDefault(false)

    /** Why the desktop closed the stream (e.g. "session refused"); null while open. */
    val streamClosedReason: String?
        get() = nativeStreamClosedReason().ifEmpty { null }

    /** This session's streaming RTT in microseconds: a median of recent polls, see [StreamingStats.rttUs]. */
    val streamingRttUs: Int
        get() = nativeGetStreamingRtt()

    /** Parsed streaming stats snapshot including the live QUIC RTT. */
    fun streamingStats(): StreamingStats {
        val obj = JSONObject(nativeGetStreamingStats())
        return StreamingStats(
            fps = obj.optDouble("fps", 0.0),
            bitrateKbps = obj.optLong("bitrate_kbps", 0L),
            rateWindowMs = obj.optLong("rate_window_ms", 0L),
            rttSamples = obj.optInt("rtt_samples", 0),
            e2eLatencyMs = obj.optLong("e2e_latency_ms", 0L),
            frameDrops = obj.optLong("frame_drops", 0L),
            linkState = obj.optString("link_state", "none"),
            rttUs = nativeGetStreamingRtt().toLong(),
        )
    }

    data class StreamingStats(
        /** Received-video rate over [rateWindowMs], not over the session. */
        val fps: Double,
        val bitrateKbps: Long,
        /**
         * How much of a link [fps] and [bitrateKbps] are divided by, in ms.
         * The bridge measures over a 3 s window, so this is short right after a
         * connect — and a figure measured over 0.6 s looks exactly like one
         * measured over 3 s unless the display says otherwise (roadmap 2056).
         * 0 when there is nothing to measure yet.
         */
        val rateWindowMs: Long,
        /**
         * How many one-second RTT polls [rttUs] is the median of. The transport
         * reports no variance, so this count is the whole of the link figure's
         * confidence: 0 after a reconnect, 8 once the history is full.
         */
        val rttSamples: Int,
        /**
         * R4 E3 compositor-true end-to-end estimate, ms: capture→send age
         * measured on the desktop clock (carried in every video packet
         * header) + one transport leg (RTT/2). Excludes the phone's own
         * decode→panel latency; 0 until the first video packet arrives.
         */
        val e2eLatencyMs: Long,
        val frameDrops: Long,
        /** "lan" | "wan_direct" | "wan_relayed" | "wan" | "none" (R4 A1). */
        val linkState: String,
        /** Median of this session's last [rttSamples] transport polls, µs. */
        val rttUs: Long,
    ) {
        val rttMs: Long get() = rttUs / 1000
        /**
         * Whether the rates cover the bridge's whole 3 s window. The threshold is
         * deliberately below it: the span is the distance between two polls on the
         * display's own ~500 ms cadence, so a jittered pair lands at 2.7 s and a
         * figure that flickers between settled and not teaches nobody anything.
         */
        val ratesSettled: Boolean get() = rateWindowMs >= 2_500
    }

    /**
     * Hand the bridge one duration this device measured, in microseconds, for
     * the kind in [SAMPLE_DECODE] / [SAMPLE_RENDER]. The streaming session
     * reports what has accumulated to the desktop once a second and the desktop
     * turns it into the session record's percentile tails — encode and RTT are
     * measured there, decode and render only ever here.
     *
     * Unlike every other call here this one does not block on the Rust runtime:
     * it pushes into a bounded batch, so the decode thread can call it per
     * frame. A negative duration is dropped; a kind this device does not own
     * (the e2e probe, taken in the Rust client) is ignored.
     */
    fun recordSample(kind: Int, micros: Long) {
        if (micros >= 0) nativeRecordSample(kind, micros)
    }

    // Wire ids shared with SAMPLE_* in core's input_packet.rs.
    const val SAMPLE_DECODE = 0
    const val SAMPLE_RENDER = 1

    /** `monitorIndex = -1` selects the server default. */
    fun connectStreaming(address: String, port: Int, monitorIndex: Int = -1): Result<Unit> =
        envelope(nativeConnectStreaming(address, port, monitorIndex, videoCodecCaps())).map { }

    /**
     * Connect to the screen with the home and the internet road dialed at once (BG6), the first
     * to answer carrying the session: `"lan"` or `"wan"`, the road it came by. The internet road
     * starts a moment after home, so a computer on the same network is still reached at home.
     * For a computer with a cached endpoint identity ([identityJson]).
     */
    fun connectStreamingRace(
        address: String,
        port: Int,
        identityJson: String,
        monitorIndex: Int = -1,
    ): Result<String> =
        envelope(nativeConnectStreamingRace(address, port, identityJson, monitorIndex, videoCodecCaps()))

    /**
     * A screen session over the Bluetooth road (phase 2c), on [fd], the
     * bridge's end of a stream link `BluetoothRoad.openStream` opened: the
     * bridge owns and closes it from here on.
     */
    fun connectStreamingBluetooth(address: String, fd: Int, monitorIndex: Int = -1): Result<Unit> =
        envelope(nativeConnectStreamingBluetooth(address, fd, monitorIndex, videoCodecCaps())).map { }

    /** Connect the phone as a remote (T10i): input only, no picture or sound. */
    fun connectRemote(address: String, port: Int): Result<Unit> = envelope(nativeConnectRemote(address, port)).map { }

    /** [connectRemote] over the iroh WAN path, with the desktop's cached endpoint identity. */
    fun connectRemoteWan(address: String, identityJson: String): Result<Unit> =
        envelope(nativeConnectRemoteWan(address, identityJson)).map { }

    /** Connect the phone as the computer's speaker and mic (N5): sound both ways, no picture or input. */
    fun connectSound(address: String, port: Int): Result<Unit> = envelope(nativeConnectSound(address, port)).map { }

    /** [connectSound] over the iroh WAN path, with the desktop's cached endpoint identity. */
    fun connectSoundWan(address: String, identityJson: String): Result<Unit> =
        envelope(nativeConnectSoundWan(address, identityJson)).map { }

    /** The remote (or sound) session's state as the bridge reports it: `{"state": none | waiting | ready | tooOld}`. */
    fun remoteState(): String = nativeRemoteState()

    /**
     * Show this phone's screen on the computer at [address] (T10k): a cast
     * session on the LAN; with [soundAlone], its sound and nothing else (M7);
     * with [webcam], the camera's picture as the computer's camera (F6 part 2);
     * with [windows], app windows only and no screen of the phone's (Phone
     * apps tier 2).
     */
    fun connectCast(
        address: String,
        port: Int,
        soundAlone: Boolean = false,
        webcam: Boolean = false,
        windows: Boolean = false,
    ): Result<Unit> = envelope(nativeConnectCast(address, port, soundAlone, webcam, windows)).map { }

    /** [connectCast] over the iroh WAN path, with the desktop's cached endpoint identity. */
    fun connectCastWan(
        address: String,
        identityJson: String,
        soundAlone: Boolean = false,
        webcam: Boolean = false,
        windows: Boolean = false,
    ): Result<Unit> = envelope(nativeConnectCastWan(address, identityJson, soundAlone, webcam, windows)).map { }

    /**
     * App window [window]'s encoder (re)started at [width]×[height] (Phone
     * apps tier 2); [input]: the phone takes the computer's touch and typing
     * there. QUEUED, FULL or NO_CAST, as [castConfig].
     */
    fun castWindowConfig(window: Int, width: Int, height: Int, input: Boolean): Int =
        nativeCastWindowConfig(window, width, height, input)

    /** One access unit of app window [window], as [castFrame] takes one of the screen's. */
    fun castWindowFrame(window: Int, buffer: java.nio.ByteBuffer, offset: Int, size: Int, keyframe: Boolean, seq: Long): Int =
        nativeCastWindowFrame(window, buffer, offset, size, keyframe, seq)

    /** App window [window] ended on the phone. */
    fun castWindowClosed(window: Int): Int = nativeCastWindowClosed(window)

    /** Whether the computer asked for a keyframe of app window [window] since the last look. */
    fun castWindowKeyframeWanted(window: Int): Boolean = nativeCastWindowKeyframeWanted(window)

    /**
     * The cast's encoder (re)started at [width]×[height]; waits up to 2 s for
     * room. [dev.pocketdesk.android.cast.CastPlan.QUEUED], FULL or NO_CAST.
     */
    fun castConfig(width: Int, height: Int): Int = nativeCastConfig(width, height)

    /**
     * One access unit, [size] bytes at [offset] of a direct [buffer], copied
     * before this returns; never waits. QUEUED, FULL (dropped: send a
     * keyframe) or NO_CAST.
     */
    fun castFrame(buffer: java.nio.ByteBuffer, offset: Int, size: Int, keyframe: Boolean, seq: Long): Int =
        nativeCastFrame(buffer, offset, size, keyframe, seq)

    /** Whether the computer asked the cast for a keyframe since the last look. */
    fun castKeyframeWanted(): Boolean = nativeCastKeyframeWanted()

    /** Tell the computer whether this phone takes control now (C8); QUEUED, FULL or NO_CAST. */
    fun castControlState(on: Boolean): Int = nativeCastControlState(on)

    /** The next control batch from the computer as JSON, waiting up to [timeoutMs], or null (C8). */
    fun castControlTake(timeoutMs: Int): String? = nativeCastControlTake(timeoutMs)

    /** The cast session's state, as [remoteState]'s, but `none` while the phone's session is not a cast. */
    fun castState(): String = nativeCastState()

    /** No cast session: what [castAudio] answers then (K5). */
    const val CAST_NONE = 2

    /** One Opus packet of the phone's sound with its cast (K5): 0 queued, 1 dropped, [CAST_NONE] no cast. */
    fun castAudio(packet: ByteArray): Int = runCatching { nativeCastAudio(packet) }.getOrDefault(CAST_NONE)

    private external fun nativeCastAudio(packet: ByteArray): Int

    /** End the phone's session if it is a cast, and no other session the person opened since. */
    fun stopCast() = nativeStopCast()

    /** The computer's state (F2): CPU, memory, disks, battery and uptime, or `{"off": true}`. */
    fun systemState(address: String, port: Int): Result<String> = envelope(nativeSystemState(address, port))

    /** The presenter view: make [wish] (`{"do", "slide"}`) of the slideshow there, and what shows after it. */
    fun slides(address: String, port: Int, wish: String): Result<String> = envelope(nativeSlides(address, port, wish))

    /** M2a: what the computer allows this phone, `{"allowed": {<feature>: {"permission", "setting"}}}`. */
    fun allowed(address: String, port: Int): Result<String> = envelope(nativeAllowed(address, port))

    /** Remote revoke: the devices paired with the computer, or its refusal for a phone not the owner's. */
    /** [request] is this ask's id: the answer names it, and only that answer is taken. */
    fun devicesThere(address: String, port: Int, request: String): Result<String> =
        envelope(nativeDevicesThere(address, port, request))

    /** Remote revoke: remove [deviceId] from the computer: `{"removed", "reason"}` or `{"refused"}`. */
    fun removeThere(address: String, port: Int, deviceId: String, request: String): Result<String> =
        envelope(nativeRemoveThere(address, port, deviceId, request))

    /** Ecosystem phase 4: the owner's other computers this computer could introduce the phone to. */
    fun introductions(address: String, port: Int, request: String): Result<String> =
        envelope(nativeIntroductions(address, port, request))

    /** Ecosystem phase 4: be introduced to [deviceId]: `{"link"}` to pair with, or `{"refused"}`. */
    fun introduce(address: String, port: Int, deviceId: String, request: String): Result<String> =
        envelope(nativeIntroduce(address, port, deviceId, request))

    /** The computer's deck (F1): `{"buttons": [{"index", "label", "kind"}]}`. */
    fun listDeck(address: String, port: Int): Result<String> = envelope(nativeListDeck(address, port))

    /** Press the deck's button at [index], listed as [label] (F1): `{"index", "ok", "reason"}`. */
    fun pressDeck(address: String, port: Int, index: Int, label: String): Result<String> =
        envelope(nativePressDeck(address, port, index, label))

    /** The computer's named tasks (ecosystem 1c): `{"tasks": [{"name", "ask"}]}`. */
    fun listTasks(address: String, port: Int): Result<String> = envelope(nativeListTasks(address, port))

    /** Start the computer's task [name] as run [id]; its results come to [taskResult]. */
    fun runTask(address: String, port: Int, name: String, id: String): Result<Unit> =
        envelope(nativeRunTask(address, port, name, id)).map { }

    /** Run [id]'s latest result as JSON, or empty while none came. */
    fun taskResult(id: String): String = nativeTaskResult(id)

    /** The WAN identity the computer at [address]:[port] announced, or null (AQ3: never another's). */
    fun getWanIdentity(address: String, port: Int): String? = runCatching {
        val obj = JSONObject(nativeGetWanIdentity(address, port))
        when (val v = obj.opt("ok")) {
            null, JSONObject.NULL -> null
            else -> v.toString().takeIf { it.isNotBlank() }
        }
    }.getOrNull()

    /**
     * Codec capability bits advertised to the server at stream connect
     * (R4 C1; mirrors `CODEC_CAP_HEVC` in core client.rs). Bit 0 = the
     * device exposes a H.265/HEVC decoder via MediaCodec; H.264 is assumed
     * for every device. Cached — decoder availability cannot change mid-app.
     */
    @Volatile
    private var cachedCodecCaps = -1

    private fun videoCodecCaps(): Int {
        var caps = cachedCodecCaps
        if (caps < 0) {
            caps = runCatching {
                // Instantiate-and-release probe: API 37's android.jar removed
                // MediaCodecInfo.isDecoder(), so the codec-list scan C1 used
                // no longer compiles. createDecoderByType throws exactly when
                // no decoder for the type exists.
                val hevc = runCatching {
                    MediaCodec.createDecoderByType("video/hevc").release()
                }.isSuccess
                if (hevc) 0b1 else 0
            }.getOrDefault(0)
            cachedCodecCaps = caps
        }
        return caps
    }

    fun stopStreaming(): Result<Unit> = envelope(nativeStopStreaming()).map { }

    /**
     * Drain encoded H.264 frames, ready for MediaCodec.
     *
     * Decodes the bridge wire format (big-endian): `u32 count`, then per frame
     * `u32 len`, `u8 flags` (bit 0 = keyframe), `u64 sequence`, `len` NAL bytes.
     */
    fun receiveFrames(timeoutMs: Int = 50): List<EncodedFrame> {
        val buf = ByteBuffer.wrap(nativeReceiveFrames(timeoutMs)).order(ByteOrder.BIG_ENDIAN)
        if (buf.remaining() < 4) return emptyList()
        val count = buf.int
        val frames = ArrayList<EncodedFrame>(count.coerceAtMost(16))
        repeat(count) {
            // Per frame: u32 len + u8 flags + u64 sequence (13 bytes), then len.
            if (buf.remaining() < 13) return frames
            val len = buf.int
            if (len < 0 || buf.remaining() < 9 + len) return frames
            val flags = buf.get()
            val sequence = buf.long
            val data = ByteArray(len)
            buf.get(data)
            frames += EncodedFrame(data, flags.toInt() and 1 != 0, sequence)
        }
        return frames
    }

    /** Drain the desktop's Opus packets (20 ms @ 48 kHz stereo each), with sequences. */
    fun receiveAudio(timeoutMs: Int = 20): List<AudioChunk> =
        AudioPayload.parse(nativeReceiveAudio(timeoutMs))

    // ---- Input ----

    fun sendMouseEvent(
        address: String,
        port: Int,
        x: Float,
        y: Float,
        button: Int,
        isPressed: Boolean,
    ): Result<Unit> = envelope(nativeSendMouseEvent(address, port, x, y, button, isPressed)).map { }

    /**
     * Normalized absolute pointer position for direct-touch input. Both axes
     * are 0..=65535, independent of display resolution; compute with
     * [normalizedCoord]. Requires an active QUIC streaming connection.
     */
    fun sendMouseAbs(xNorm: Int, yNorm: Int): Result<Unit> =
        envelope(nativeSendMouseAbs(xNorm, yNorm)).map { }

    /** A pen sample (E3): its flags (pen in contact, in range, side button, eraser). */
    const val PEN_CONTACT = 1
    const val PEN_IN_RANGE = 2
    const val PEN_BARREL = 4
    const val PEN_ERASER = 8

    /**
     * One pen sample on the screen session (E3): position as [sendMouseAbs],
     * pressure 0..=65535, tilt in degrees (-90..=90), and the `PEN_*` flags.
     */
    fun sendPen(xNorm: Int, yNorm: Int, pressure: Int, tiltX: Int, tiltY: Int, flags: Int): Result<Unit> =
        envelope(nativeSendPen(xNorm, yNorm, pressure, tiltX, tiltY, flags)).map { }

    /** Whether the screen session's computer takes a pen (E3): it said so as the session began. */
    fun penSupported(): Boolean = nativePenSupported()

    /** Whether the screen session's computer shows what the phone draws. */
    fun drawingSupported(): Boolean = nativeDrawingSupported()

    /** Draw [step] over the screen session's screen. */
    fun sendDraw(step: DrawStep): Result<Unit> =
        envelope(nativeSendDraw(step.stroke, step.colour, step.width, step.arrow, step.points)).map { }

    /** Move the laser dot by [dx]/[dy] pointer pixels, or hide it (G4). */
    fun sendLaser(dx: Int, dy: Int, show: Boolean): Result<Unit> = envelope(nativeSendLaser(dx, dy, show)).map { }

    /** Whether the remote's computer draws a laser dot (G4). */
    fun laserSupported(): Boolean = runCatching { nativeLaserSupported() }.getOrDefault(false)

    /**
     * Mouse button press/release. [button] is the wire encoding:
     * 0=Left, 1=Middle, 2=Right, 3=Back, 4=Forward. Unlike [sendMouseEvent]
     * this can address the left button (its `button=0` means "movement").
     * In direct-touch mode a left release lifts the virtual finger.
     */
    fun sendMouseClick(button: Int, isPressed: Boolean): Result<Unit> =
        envelope(nativeSendMouseClick(button, isPressed)).map { }

    /**
     * A wheel turn with smooth scrolling: [dx]/[dy] whole notches (right,
     * up) for a computer older than fine scrolling, and the same turn in
     * 120ths of a notch ([x120], [y120]) for one that scrolls by them.
     * Requires an active QUIC streaming connection.
     */
    fun sendScroll(dx: Int, dy: Int, x120: Int, y120: Int): Result<Unit> =
        envelope(nativeSendScroll(dx, dy, x120, y120, true)).map { }

    /** Map a view-local pixel offset to the 0..=65535 normalized axis range. */
    fun normalizedCoord(offset: Float, size: Int): Int =
        (offset / size.coerceAtLeast(1) * NORM_COORD_MAX).roundToInt().coerceIn(0, NORM_COORD_MAX)

    /**
     * Direct-touch tap: warp the pointer to the normalized point, then press
     * and release the left button. Absolute motion alone moves the cursor and
     * puts nothing down — the server's pointer device reports the button
     * separately from the axes — so a tap that skips the press is invisible to
     * anything that acts on button-down.
     */
    fun tapAbsolute(xNorm: Int, yNorm: Int): Result<Unit> {
        val moved = sendMouseAbs(xNorm, yNorm)
        if (moved.isFailure) return moved
        val down = sendMouseClick(0, true)
        if (down.isFailure) return down
        return sendMouseClick(0, false)
    }

    fun sendKeyboardEvent(address: String, port: Int, keyCode: Int, text: String): Result<Unit> =
        envelope(nativeSendKeyboardEvent(address, port, keyCode, text)).map { }

    /**
     * Tap a key (server sends press+release, one round trip). [keyCode] is an
     * `android.view.KeyEvent.KEYCODE_*`; the bridge maps it to evdev.
     */
    fun tapKey(address: String, port: Int, keyCode: Int): Result<Unit> =
        sendKeyboardEvent(address, port, keyCode, "")

    /** Hold a modifier down / release it (combo building on the server side). */
    fun holdKey(address: String, port: Int, keyCode: Int): Result<Unit> =
        sendKeyboardEvent(address, port, keyCode + MOD_PRESS_OFFSET, "")

    fun releaseKey(address: String, port: Int, keyCode: Int): Result<Unit> =
        sendKeyboardEvent(address, port, keyCode + MOD_RELEASE_OFFSET, "")

    /**
     * Send `modifiers + key` as a combo: press modifiers in order, tap the
     * key, release modifiers in reverse. Modifiers use `KEYCODE_*` constants.
     */
    fun hotkey(address: String, port: Int, key: Int, vararg modifiers: Int): Result<Unit> {
        for ((index, mod) in modifiers.withIndex()) {
            holdKey(address, port, mod).onFailure { failure ->
                // Let go of what is already held, or it stays down on the desktop.
                for (held in modifiers.take(index).reversed()) releaseKey(address, port, held)
                return Result.failure(failure)
            }
        }
        val tapped = tapKey(address, port, key)
        for (mod in modifiers.reversed()) {
            releaseKey(address, port, mod)
        }
        return tapped
    }

    /** IME/text input path (server injects as Unicode text). */
    fun sendText(address: String, port: Int, text: String): Result<Unit> =
        sendKeyboardEvent(address, port, 0, text)

    fun sendGamepadEvent(axes: IntArray, buttons: Int): Result<Unit> =
        envelope(nativeSendGamepadEvent(axes, buttons)).map { }

    // ---- Files / device control ----

    /** Send [size] bytes from [fd], which the bridge takes over and closes (F7). */
    /**
     * Send [size] bytes from [fd] as [name]; [source] names the file so a
     * retry continues it (T6a). With a [part], it is one file of a folder
     * send and lands at its path under that folder (T6b). With a [drive],
     * the computer's drive asked for it (D8). [lastModified] (ms, 0 for
     * none) goes with it, for the computer to date it so (K1).
     */
    fun sendFileFd(
        address: String,
        port: Int,
        fd: Int,
        name: String,
        size: Long,
        source: String,
        part: FolderPart? = null,
        drive: String? = null,
        lastModified: Long = 0L,
    ): Result<Unit> =
        envelope(
            nativeSendFileFd(
                address,
                port,
                fd,
                name,
                size,
                source,
                part?.folderId.orEmpty(),
                part?.folder.orEmpty(),
                org.json.JSONArray(part?.path.orEmpty()).toString(),
                drive.orEmpty(),
                lastModified,
                part?.keep == true,
                part?.was ?: "any",
            ),
        ).map { }

    /**
     * Where a file sits in a folder the phone sends (T6b). With [keep] it is
     * one file of a folder this phone keeps on the computer: [folderId] is
     * that folder's id for good, [folder] its name, and the file replaces
     * its older copy there. In a folder kept the same on both sides [was]
     * is the SHA-256 of what it may replace, empty for nothing.
     */
    data class FolderPart(
        val folderId: String,
        val folder: String,
        val path: List<String>,
        val keep: Boolean = false,
        val was: String? = null,
    )

    /**
     * Ask the computer about a folder kept the same on both sides ([fields],
     * a `keep_fetch`'s), its answer into [fd], which this takes over; with
     * [source] it continues the part kept at [location].
     */
    fun fetchKept(address: String, port: Int, fields: org.json.JSONObject, fd: Int, source: String = "", location: String = ""): Result<Long> =
        envelope(nativeFetchKept(address, port, fields.toString(), fd, source, location)).mapCatching { it.toLong() }

    /** Whether the computer at [address] can keep a folder the same on both sides, as it last said. */
    fun keepsBothWays(address: String): Boolean = runCatching { nativeKeepsBothWays(address) }.getOrDefault(false)

    /** The running file transfer as (bytes sent, total). */
    /** Stop the file transfer running now, if any (C1): its call fails with "cancelled on the phone". */
    fun cancelTransfer() = nativeCancelTransfer()

    fun transferProgress(): Pair<Long, Long> {
        val values = nativeTransferProgress() ?: return 0L to 0L
        return if (values.size == 2) values[0] to values[1] else 0L to 0L
    }

    /**
     * Download from the desktop into [fd], which the bridge takes over and
     * closes (F7b): the browsed path [value], or the offer id [value] when
     * [isOffer]. The bytes saved.
     */
    /**
     * Download into [fd] (opened read-write). With a [source], a broken
     * download keeps its part at [location], the place [fd] opens, and a
     * retry continues it (T6a). [place] puts the whole file where it is kept
     * and says whether it did: the computer hears "saved" only then.
     */
    fun fetchFile(
        address: String,
        port: Int,
        isOffer: Boolean,
        value: String,
        fd: Int,
        source: String,
        name: String,
        location: String,
        place: java.util.function.BooleanSupplier,
    ): Result<Long> =
        envelope(nativeFetchFile(address, port, isOffer, value, fd, source, name, location, place))
            .mapCatching { it.toLong() }

    /** Where an earlier download of [address]'s file [source] kept its part, if it did. */
    fun partialLocation(address: String, source: String): String? =
        nativePartialLocation(address, source).ifEmpty { null }

    /** Forget unfinished downloads older than [maxAgeHours]; where their bytes are, to delete. */
    fun sweepPartials(maxAgeHours: Int): List<String> =
        runCatching {
            val list = org.json.JSONArray(nativeSweepPartials(maxAgeHours))
            (0 until list.length()).map { list.getString(it) }
        }.getOrDefault(emptyList())

    /** Tell the desktop this phone will not fetch offer [id], and why (F7b). */
    fun declineOffer(address: String, port: Int, id: String, reason: String): Result<Unit> =
        envelope(nativeDeclineOffer(address, port, id, reason)).map { }

    /**
     * Ask the desktop for the whole folder at [path] (as the remote browser
     * names it); its files then arrive as offers in this session (T6b).
     * Fails with the desktop's reason when it will not send it.
     */
    fun fetchFolder(address: String, port: Int, path: String): Result<Unit> =
        envelope(nativeFetchFolder(address, port, path)).map { }

    /** Video bytes the live session has received, counted as frames arrive (0 with none). */
    fun videoBytes(): Long = nativeVideoBytes()

    /**
     * How long the live session's connection has heard nothing from the computer, in ms (0 with
     * none). The connection pings every second, so on a live link this stays near zero whether
     * or not a picture is coming (BG6).
     */
    fun streamQuietMs(): Long = nativeStreamQuietMs()

    /**
     * Nudge the network layer (BG6): the live internet road's endpoint looks at the phone's
     * interfaces and, on a real change, rebinds and finds its relay again. Harmless when nothing
     * changed; asked when a session's link has been quiet for a few seconds.
     */
    fun networkMayHaveChanged() = nativeNetworkChanged()

    /** Files the desktop offered since the last call, as a JSON array of `{id, name, size}`. */
    fun takeFileOffers(): String = envelope(nativeTakeFileOffers()).getOrDefault("[]")

    /** Hand [url] to the computer, which opens it in its browser (T8a). */
    fun sendLink(address: String, port: Int, url: String): Result<Unit> =
        envelope(nativeSendLink(address, port, url)).map { }

    /** Add [text] to the computer's notes file (BF4); a refusal fails with its reason alone. */
    fun sendNote(address: String, port: Int, text: String): Result<Unit> =
        envelope(nativeSendNote(address, port, text)).map { }

    /** Each computer's last word on whether it is in use (N7), by "address:port". */
    fun inUseAnswers(): Map<String, dev.pocketdesk.android.notify.ToastWhere.Answer> =
        runCatching {
            val json = JSONObject(envelope(nativeInUseAnswers()).getOrDefault("{}"))
            json.keys().asSequence().associateWith { key ->
                val o = json.getJSONObject(key)
                dev.pocketdesk.android.notify.ToastWhere.Answer(
                    if (o.isNull("inUse")) null else o.optBoolean("inUse"),
                    o.optLong("ageMs", Long.MAX_VALUE),
                )
            }
        }.getOrDefault(emptyMap())

    /** The computer's music as it last pushed it (N5), taken; null when none came since. */
    fun takeComputerMedia(): org.json.JSONObject? =
        runCatching {
            envelope(nativeTakeComputerMedia()).getOrNull()?.takeIf { it.isNotEmpty() }?.let { org.json.JSONObject(it) }
        }.getOrNull()

    /** The computer's presses for the phone's player since the last call, oldest first (T8d). */
    fun takeMediaPresses(): List<String> =
        parseStringArray(envelope(nativeTakeMediaPresses()).getOrDefault("[]"))

    /**
     * The computer's clipboard as it last arrived (T10b), taken: its text,
     * or an image to fetch (M3); null when nothing came.
     */
    fun takeClipboardPush(): ClipboardPushed? =
        envelope(nativeTakeClipboardPush()).getOrNull()?.takeIf { it.isNotBlank() }?.let { json ->
            runCatching {
                val o = JSONObject(json)
                val image = o.optJSONObject("image")?.let { PushedImage(it.getString("id"), it.getLong("size")) }
                val content = if (o.has("content")) o.getString("content") else null
                if (content == null && image == null) null else ClipboardPushed(o.getString("host"), o.getInt("port"), content, image)
            }.getOrNull()
        }

    /** The computer's requests to browse this phone's shared folders, as a JSON array (T10g). */
    fun takePhoneFileRequests(): String = envelope(nativeTakePhoneFileRequests()).getOrDefault("[]")

    /** The computer's requests for this phone's recent photos since the last call (C7), as a JSON array. */
    fun takePhotoRequests(): String = envelope(nativeTakePhotoRequests()).getOrDefault("[]")

    /** The computer's asks for this phone's location since the last call (GeoClue): `[{host, port, precision}]`. */
    fun takeLocationRequests(): String = envelope(nativeTakeLocationRequests()).getOrDefault("[]")

    /** D2: the computer's newest mute since the last call, as `{host, port, minutes}`, or "null". */
    fun takeQuiet(): String = envelope(nativeTakeQuiet()).getOrDefault("null")

    /** The computer's answers to this phone's notifications since the last call (T10c). */
    fun takeNotificationAnswers(): List<NotificationAnswer> =
        runCatching {
            val array = org.json.JSONArray(envelope(nativeTakeNotificationAnswers()).getOrDefault("[]"))
            (0 until array.length()).map { i ->
                val a = array.getJSONObject(i)
                NotificationAnswer(
                    a.getString("host"),
                    a.getInt("port"),
                    a.getString("key"),
                    a.optString("action").takeIf { a.has("action") },
                    a.optString("message").takeIf { a.has("message") },
                    a.optString("answerId").takeIf { a.has("answerId") },
                    a.optBoolean("cancel", false),
                    a.optBoolean("open", false),
                )
            }
        }.getOrDefault(emptyList())

    /** One answer from the computer at [host]:[port] to notification [key]: a button, or a reply. */
    data class NotificationAnswer(
        val host: String,
        val port: Int,
        val key: String,
        val action: String?,
        val message: String?,
        /** The computer's id for it, to say how it went (E1); null from a computer before E1. */
        val answerId: String? = null,
        /** A clear (L1): the notification was closed on the computer. */
        val cancel: Boolean = false,
        /** An open (N3): show the notification's app on this phone. */
        val open: Boolean = false,
    )

    /** One `kdeconnect.clipboard` text from the computer at [host]:[port]. */
    data class ClipboardPushed(val host: String, val port: Int, val content: String?, val image: PushedImage? = null)

    /** An image the computer's clipboard holds (M3), to fetch by its id. */
    data class PushedImage(val id: String, val size: Long)

    /** The links the computer handed over since the last call, oldest first (T8a). */
    fun takeLinks(): List<String> = parseStringArray(envelope(nativeTakeLinks()).getOrDefault("[]"))

    /** A number the computer at [host]:[port] asked this phone to dial (L4). */
    data class Dial(val host: String, val port: Int, val number: String)

    /**
     * What the computer types here (M4): the oldest batch, waiting up to
     * [waitMs] for one; null when none came.
     */
    fun typeTake(waitMs: Int): TypedBatch? =
        envelope(nativeTypeTake(waitMs)).getOrNull()?.takeIf { it.isNotBlank() }?.let { json ->
            runCatching {
                val o = JSONObject(json)
                TypedBatch(o.getString("host"), o.getInt("port"), o.getJSONArray("events").toString())
            }.getOrNull()
        }

    /** A batch the computer typed: its computer, and its events as a JSON array. */
    data class TypedBatch(val host: String, val port: Int, val events: String)

    /**
     * The computer's keyboard and mouse on this phone as a screen (BK5): the
     * oldest batch, waiting up to [waitMs] for one; null when none came.
     * Taking is what keeps it coming and its pings answered.
     */
    fun sharedInputTake(waitMs: Int): TypedBatch? =
        envelope(nativeSharedInputTake(waitMs)).getOrNull()?.takeIf { it.isNotBlank() }?.let { json ->
            runCatching {
                val o = JSONObject(json)
                TypedBatch(o.getString("host"), o.getInt("port"), o.getJSONArray("events").toString())
            }.getOrNull()
        }

    /** How many control links the bridge has opened (BK5): -1 when it cannot say. */
    fun controlLinkCount(): Long = runCatching { nativeControlLinkCount() }.getOrDefault(-1L)

    /** The phone refuses the computer's keyboard and mouse now (BK5): for two seconds its pings go unanswered. */
    fun sharedInputRefuse() {
        runCatching { nativeSharedInputRefuse() }
    }

    /** Tell the computer at [address] what this phone says of itself as a screen (BK5), on the live link. */
    fun sharedInputScreen(address: String, port: Int, report: String): Result<Unit> =
        runCatching { nativeSharedInputScreen(address, port, report) }.mapCatching { envelope(it).getOrThrow() }.map { }

    /** The numbers waiting (L4), taken. */
    fun takeDials(): List<Dial> =
        runCatching {
            val array = org.json.JSONArray(envelope(nativeTakeDials()).getOrDefault("[]"))
            (0 until array.length()).map { i ->
                val d = array.getJSONObject(i)
                Dial(d.getString("host"), d.getInt("port"), d.getString("number"))
            }
        }.getOrDefault(emptyList())

    /** A question the computer at [host]:[port] put to this phone (BF3). */
    data class AskQuestion(
        val host: String,
        val port: Int,
        val id: String,
        val question: String,
        val expiresUnix: Long,
        /** An approval request's fields as JSON (approve with my phone), or null for a plain question. */
        val approve: String? = null,
    )

    /** The questions waiting (BF3), taken. */
    fun takeAsks(): List<AskQuestion> =
        runCatching {
            val array = org.json.JSONArray(envelope(nativeTakeAsks()).getOrDefault("[]"))
            (0 until array.length()).map { i ->
                val a = array.getJSONObject(i)
                AskQuestion(
                    a.getString("host"),
                    a.getInt("port"),
                    a.getString("id"),
                    a.getString("question"),
                    a.getLong("expires_unix"),
                    a.optJSONObject("approve")?.toString(),
                )
            }
        }.getOrDefault(emptyList())

    /** A screenshot or a lock the computer at [host]:[port] asked for (O2). */
    data class PhoneActionAsk(
        val host: String,
        val port: Int,
        val action: String,
        val app: String = "",
        /** Apps part 1: for a list, the icons the computer keeps (package to version). */
        val have: Map<String, Long> = emptyMap(),
        /** Apps part 1: for an open, the phone's screen is wanted shown there too. */
        val screen: Boolean = false,
        /** Apps part 2: for a share, the file the computer is sending: its name and size. */
        val name: String = "",
        val size: Long = -1,
        /** Phone apps tier 2: for an open, the app is wanted in a window of its own (and no screen of the phone's). */
        val window: dev.pocketdesk.android.windows.WindowRule.Ask? = null,
        /** For an offered window of the computer's: its address, with its title in [name]. */
        val front: String = "",
    )

    /** The screenshots and locks waiting (O2), taken. */
    fun takePhoneActions(): List<PhoneActionAsk> =
        runCatching {
            val array = org.json.JSONArray(envelope(nativeTakePhoneActions()).getOrDefault("[]"))
            (0 until array.length()).map { i ->
                val a = array.getJSONObject(i)
                val have = a.optJSONObject("have")?.let { h ->
                    h.keys().asSequence().associateWith { h.optLong(it, -1L) }.filterValues { it >= 0 }
                } ?: emptyMap()
                PhoneActionAsk(
                    a.getString("host"),
                    a.getInt("port"),
                    a.getString("action"),
                    a.optString("app"),
                    have,
                    a.optBoolean("screen", false),
                    a.optString("name"),
                    a.optLong("size", -1),
                    dev.pocketdesk.android.windows.WindowRule.parseAsk(a.optJSONObject("window")),
                    a.optString("front"),
                )
            }
        }.getOrDefault(emptyList())

    /** A command from the computer at [host]:[port] for the phone's automation apps (L6). */
    data class Command(val host: String, val port: Int, val name: String, val text: String)

    /** The commands waiting (L6), taken. */
    fun takeCommands(): List<Command> =
        runCatching {
            val array = org.json.JSONArray(envelope(nativeTakeCommands()).getOrDefault("[]"))
            (0 until array.length()).map { i ->
                val c = array.getJSONObject(i)
                Command(c.getString("host"), c.getInt("port"), c.getString("name"), c.optString("text"))
            }
        }.getOrDefault(emptyList())

    fun listRemoteFiles(address: String, port: Int, remotePath: String, recent: Boolean = false): Result<String> =
        envelope(nativeListRemoteFiles(address, port, remotePath, recent))

    /** Ask the computer for a screen of this phone's shape (T10j): its answer as JSON, see [dev.pocketdesk.android.ui.PhoneScreen]. */
    fun addScreen(address: String, port: Int, width: Int, height: Int): Result<String> =
        envelope(nativeVirtualScreen(address, port, "add", width, height))

    /** Take this phone's screen away again (T10j). */
    fun removeScreen(address: String, port: Int): Result<String> =
        envelope(nativeVirtualScreen(address, port, "remove", 0, 0))

    fun getMonitors(address: String, port: Int): Result<String> =
        envelope(nativeGetMonitors(address, port))

    /** Desktop battery as `{currentCharge, isCharging}` or `{noBattery}` (Tier-2 #11). */
    fun getBattery(address: String, port: Int): Result<String> =
        envelope(nativeGetBattery(address, port))

    /**
     * Desktop privacy mode (Tier-3 #15). [action]: "grab" blocks the desktop's
     * physical keyboard+mouse (and re-arms the auto-release TTL), "release"
     * gives them back, "status" queries. [lock] additionally engages the
     * desktop screen locker. Returns the plugin reply JSON.
     */
    fun desktopPrivacy(
        address: String,
        port: Int,
        action: String,
        lock: Boolean = false,
    ): Result<String> = envelope(nativeDesktopPrivacy(address, port, action, lock))

    /**
     * Desktop audio control (Tier-3 #16). [bodyJson] is the
     * `kdeconnect.pocketdesk.audio` request, e.g. `{"action":"status"}`,
     * `{"action":"setVolume","volume":45}`, `{"action":"setMuted","muted":true}`,
     * `{"action":"sinks"}`, `{"action":"selectSink","name":"..."}`.
     * Returns the plugin reply JSON.
     */
    fun audioControl(
        address: String,
        port: Int,
        bodyJson: String,
    ): Result<String> = envelope(nativeAudioControl(address, port, bodyJson))

    /**
     * Consume the find-my-device siren latch (Tier-2 #11). Returns true once
     * per `kdeconnect.findmydevice` `{ring:true}` pushed by the desktop.
     */
    fun checkSiren(): Boolean =
        envelope(nativeCheckSiren()).getOrNull()?.toBooleanStrictOrNull() == true

    /** Make the remote desktop ring (find-my-device siren, phone → desktop). */
    fun sendFindMyDevice(address: String, port: Int): Result<Unit> =
        envelope(nativeSendFindMyDevice(address, port)).map { }

    /**
     * The Connection Doctor's identity check (T1): who answers at the
     * control port, compared with this phone's pin for the address, as
     * "matches", "changed", "not_pinned", "not_pocketdesk" or "failed". It
     * never saves a pin.
     */
    fun checkIdentity(address: String, port: Int): Result<String> =
        envelope(nativeCheckIdentity(address, port))

    /** O3: [checkIdentity] at [address], judged against the pin held for [pinned]. */
    fun checkIdentityAs(address: String, port: Int, pinned: String): Result<String> =
        envelope(nativeCheckIdentityAs(address, port, pinned))

    /** O3: pin for [to] what is pinned for [from]; whether there was one. */
    fun copyPeerCertificate(from: String, to: String): Result<Boolean> =
        envelope(nativeCopyPeerCertificate(from, to)).map { it.toBoolean() }

    // ---- PIN pairing (Tier-2 #11b) ----

    /** Ask the desktop to display a pairing PIN: "pinSent" (read it off the
     *  desktop) or "pinReady" (a PIN is up from `pocketdesk pair`). */
    fun requestPairPin(address: String, port: Int): Result<String> =
        envelope(nativeRequestPairPin(address, port))

    /** Submit an externally-entered PIN; non-null = the desktop's deviceId once paired. */
    fun pairWithPin(address: String, port: Int, pin: String): Result<String?> =
        envelope(nativePairWithPin(address, port, pin)).map {
            it.takeIf { s -> s.isNotBlank() && s != "null" }
        }

    /**
     * Wait up to [waitSecs] for a pairing decision pushed by the desktop on
     * the control channel. Returns the desktop's deviceId once paired, null
     * while still waiting.
     */
    fun checkPairResult(waitSecs: Long = 0): String? = runCatching {
        val obj = JSONObject(nativeCheckPairResult(waitSecs))
        when (val v = obj.opt("ok")) {
            null, JSONObject.NULL -> null
            else -> v.toString().takeIf { it.isNotBlank() }
        }
    }.getOrNull()

    /**
     * Drain desktop notifications queued by the bridge control reader
     * (Tier-2 #11c). Each has a stable `id` used for reply correlation and
     * dedup; the queue is emptied on return.
     */
    fun takePendingNotifications(): List<DesktopNotification> = notificationsFrom { nativeTakePendingNotifications() }

    /** Drain the alerts from `pocketdesk done` (BF1), held apart from the rest. */
    fun takePendingAlerts(): List<DesktopNotification> = notificationsFrom { nativeTakePendingAlerts() }

    private fun notificationsFrom(take: () -> String): List<DesktopNotification> = runCatching {
        val arr = org.json.JSONArray(envelope(take()).getOrThrow())
        List(arr.length()) { i ->
            val o = arr.getJSONObject(i)
            DesktopNotification(
                id = o.optString("id"),
                app = o.optString("app"),
                title = o.optString("title"),
                text = o.optString("text"),
                source = o.optString("source"),
            )
        }
    }.getOrDefault(emptyList())

    /** Reply to a desktop notification from the phone (Tier-2 #11c). */
    fun sendNotificationReply(
        address: String,
        port: Int,
        id: String,
        text: String,
    ): Result<Unit> = envelope(nativeSendNotificationReply(address, port, id, text)).map { }

    /**
     * Hyprland window list (R3#7 picker). Payload JSON:
     * `[ [ {address,title,class,at:[x,y],local_at:[x,y],size:[w,h],monitor_size:[w,h],monitor,fullscreen,workspace{id,name},active}, … ], activeAddress, screenBox ]`
     * where `screenBox` is the monitor layout `[x,y,w,h]` in desktop coords
     * (or null on older servers). `local_at` is the crop-rect origin in the
     * monitor's own coordinate space; `at` stays global for input remapping.
     * Errors when the server has no Hyprland IPC.
     */
    fun getWindows(address: String, port: Int): Result<String> =
        envelope(nativeGetWindows(address, port))

    /**
     * Restrict the server's capture to one window (single-window streaming):
     * use a window's `local_at` + `size`, and pass its Hyprland `address` so
     * a Hyprland server can capture the window itself (occlusion-correct, no
     * wasted bandwidth) instead of cropping the desktop in software. The
     * rect always travels — it is what other servers use. The video stream
     * is re-encoded at the captured resolution. Zero width/height clears the
     * crop and restores the full desktop. QUIC-only.
     */
    fun sendWindowCrop(
        x: Int,
        y: Int,
        width: Int,
        height: Int,
        address: String = "",
    ): Result<Unit> = envelope(nativeSendWindowCrop(x, y, width, height, address)).map { }

    fun clearWindowCrop(): Result<Unit> = sendWindowCrop(0, 0, 0, 0)

    /**
     * R4 D1 view-only mode: while enabled the **server** drops every input
     * packet from this session (mouse, keyboard, gamepad, text) — video and
     * control-plane packets keep flowing. Server-side enforcement means a
     * forgotten tap can't leak through a stale client queue. Per-session: a
     * reconnect starts interactive again, so callers re-send on reconnect if
     * the toggle is still on. QUIC-only.
     */
    fun setViewOnly(enabled: Boolean): Result<Unit> =
        envelope(nativeSetViewOnly(enabled)).map { }

    /**
     * R4 A3: opt out of the server's relayed-path bitrate floor. While the
     * video link rides an iroh relay the server clamps the encoder bitrate
     * to a bandwidth-friendly cap; enabling this restores the full
     * configured bitrate on the relay (user accepts the congestion risk).
     * Server-enforced latch, per-session; a no-op on LAN/direct paths.
     */
    fun setFullQuality(enabled: Boolean): Result<Unit> =
        envelope(nativeSetFullQuality(enabled)).map { }

    /**
     * R4 E5: choose a named link-profile preset from the HUD. The server
     * folds it together with the A3 relay floor into the live encoder
     * bitrate (a ceiling relative to the session's configured rate, so the
     * native resolution is never dropped — only bandwidth). Use [PRESET_*].
     * Control-plane: survives view-only, never injected. QUIC-only.
     */
    fun sendQualityPreset(preset: Int): Result<Unit> =
        envelope(nativeSendQualityPreset(preset)).map { }

    // Wire ids shared with InputPacket::QualityPreset in the Rust core.
    const val PRESET_AUTO = 0
    const val PRESET_QUALITY = 1
    const val PRESET_BALANCED = 2
    const val PRESET_ECONOMY = 3

    /**
     * R4 E2 reverse audio (phone mic → desktop): open the mic channel — the
     * server creates a "Pocketdesk Mic" PipeWire source apps can select.
     * Then feed encoded frames with [sendMicOpus] (48 kHz mono, 20 ms Opus
     * packets from MediaCodec) and close with [stopMic]. QUIC-only: needs a
     * live streaming session.
     */
    fun startMic(): Result<Unit> = envelope(nativeStartMic()).map { }

    /** Push one encoded Opus frame to the desktop mic relay. */
    fun sendMicOpus(opus: ByteArray): Result<Unit> =
        envelope(nativeSendMicOpus(opus)).map { }

    /** Close the mic channel; the server removes its virtual source. */
    fun stopMic(): Result<Unit> = envelope(nativeStopMic()).map { }

    /** Ask for [action] ("sleep", "hibernate", "shutdown", "restart"): the answer's JSON, `{"silent":true}` for none. */
    fun sendPowerCommand(address: String, port: Int, action: String): Result<String> =
        envelope(nativeSendPowerCommand(address, port, action))

    /**
     * The computer's planned power action: seen with an empty [action], dropped with "cancel", else
     * planned in [inSecs]. The answer's JSON, `{"silent":true}` from a computer that knows no plans.
     */
    fun powerLater(address: String, port: Int, action: String = "", inSecs: Int = 0): Result<String> =
        envelope(nativePowerLater(address, port, action, inSecs))

    /**
     * The programs that use the most of the computer, or with [end] (one's id) the end of that one,
     * by [force] without asking it to close. The answer's JSON, `{"silent":true}` from a computer
     * that does not know of this. Blocks a few seconds.
     */
    fun programs(address: String, port: Int, end: String = "", force: Boolean = false): Result<String> =
        envelope(nativePrograms(address, port, end, force))

    /**
     * The programs of the computer's menu, or [open] the one it calls that: the answer's JSON,
     * `{"silent":true}` from a computer that does not know of this. Blocks a few seconds.
     */
    fun openProgram(address: String, port: Int, open: String = ""): Result<String> =
        envelope(nativeOpenProgram(address, port, open))

    /**
     * The windows open on the computer, or [act] ("show", "minimize" or "close") on the one it calls
     * [id]: the answer's JSON, `{"silent":true}` from a computer that does not know of this. Blocks a
     * few seconds.
     */
    fun openWindows(address: String, port: Int, act: String = "", id: String = ""): Result<String> =
        envelope(nativeOpenWindows(address, port, act, id))

    /**
     * The texts of the computer's clipboard history with [find] in them, the one it calls [get] whole,
     * or the one it calls [put] on its clipboard again: the answer's JSON, `{"silent":true}` from a
     * computer that does not know of this. Blocks a few seconds.
     */
    fun computerCopies(
        address: String,
        port: Int,
        find: String = "",
        get: String = "",
        put: String = "",
    ): Result<String> = envelope(nativeComputerCopies(address, port, find, get, put))

    /**
     * Type [text], a scanned code or one its owner [saved], where the computer's cursor is, and press
     * [then] ("enter", "tab" or empty). A code goes as one line. The answer's JSON, `{"silent":true}` from a computer that does not know of this.
     * Blocks a few seconds.
     */
    fun typeText(address: String, port: Int, text: String, then: String, saved: Boolean = false): Result<String> =
        envelope(nativeTypeText(address, port, text, then, saved))

    /**
     * The files and folders of the computer's home folder with [name] in their names. The answer's
     * JSON, `{"silent":true}` from a computer that does not know of this. Blocks some seconds.
     */
    fun findFiles(address: String, port: Int, name: String): Result<String> =
        envelope(nativeFindFiles(address, port, name))

    /**
     * How bright the computer's screens are, or with [screen] (one's id) a change of that one to
     * [percent]. The answer's JSON, `{"silent":true}` from a computer that does not know of this.
     * Blocks a few seconds.
     */
    fun brightness(address: String, port: Int, screen: String = "", percent: Int = 0): Result<String> =
        envelope(nativeBrightness(address, port, screen, percent))

    /**
     * The computer's printers: the answer's JSON, `{"silent":true}` from a computer that does not know
     * of this. Blocks up to half a minute.
     */
    fun printers(address: String, port: Int): Result<String> = envelope(nativePrinters(address, port))

    /**
     * Print the PDF in [file], which this closes, as [job] (JSON) says; [cancelPrint] with [id] stops it.
     * Blocks until the computer's print system has it.
     */
    fun print(address: String, port: Int, file: android.os.ParcelFileDescriptor, id: String, job: String): Result<Unit> =
        envelope(nativePrint(address, port, file.detachFd(), id, job)).map { }

    fun cancelPrint(id: String) = nativeCancelPrint(id)

    /** Record the session from its next whole picture, with what the phone hears of it when [sound]. */
    fun recordStart(sound: Boolean) = nativeRecordStart(sound)

    /** How the recording goes, as JSON. */
    fun recordState(): String = nativeRecordState()

    /** The file the recording waits for, which it closes. */
    fun recordFile(file: android.os.ParcelFileDescriptor) = nativeRecordFile(file.detachFd())

    /** End the recording. Blocks until its last file is whole; how it went, as JSON. */
    fun recordStop(): String = nativeRecordStop()

    /** Run [command] on the computer: the answer's JSON. Blocks until it ended, a minute at most. */
    fun executeRemoteCommand(address: String, port: Int, command: String): Result<String> =
        envelope(nativeExecuteRemoteCommand(address, port, command))

    /** Open a terminal of this size on the computer, on the link that is up: its id. */
    fun terminalOpen(address: String, port: Int, cols: Int, rows: Int): Result<String> =
        envelope(nativeTerminalOpen(address, port, cols, rows))

    /** Type [text] into a terminal; a [paste] as the program there wants one. */
    fun terminalText(id: String, text: String, paste: Boolean): Result<Unit> =
        envelope(nativeTerminalText(id, text, paste)).map { }

    /** Press the key [name] in a terminal, with 1 Ctrl, 2 Alt, 4 Shift. */
    fun terminalKey(id: String, name: String, modifiers: Int): Result<Unit> =
        envelope(nativeTerminalKey(id, name, modifiers)).map { }

    fun terminalResize(id: String, cols: Int, rows: Int): Result<Unit> =
        envelope(nativeTerminalResize(id, cols, rows)).map { }

    /** Look [lines] further up what a terminal wrote; down, below zero. */
    fun terminalScroll(id: String, lines: Int) = nativeTerminalScroll(id, lines)

    /** A terminal's screen as JSON; empty when it is still as [version] had it. */
    fun terminalScreen(id: String, version: Long): String = nativeTerminalScreen(id, version)

    /** End a terminal. Blocks. */
    fun terminalClose(id: String) = nativeTerminalClose(id)

    /**
     * Wake a computer from this phone (N6): the magic packet for [mac] to
     * each `host:port` in [targets], three times each. Returns how many
     * addresses took it.
     */
    fun wake(mac: String, targets: List<String>): Result<Int> =
        envelope(nativeWake(mac, org.json.JSONArray(targets).toString())).mapCatching { it.toInt() }

    /**
     * Whether another phone drives the computer at [address]:[port] (N7),
     * as it last said; false when it has not said.
     */
    fun anotherPhoneDrives(address: String, port: Int): Boolean =
        nativeControlState(address, port).takeIf { it.isNotBlank() }?.let { json ->
            runCatching { JSONObject(json).optBoolean("other") }.getOrNull()
        } ?: false

    /**
     * How the computer at [address]:[port] said it can be woken
     * (`wake_info` JSON), or null: never another computer's.
     */
    fun wakeInfo(address: String, port: Int): String? = nativeWakeInfo(address, port).takeIf { it.isNotBlank() }

    /**
     * Wake a sleeping desktop through an always-on LAN relay (Tier-2 #12):
     * connect to [address] (the relay peer) and ask it to emit the WoL magic
     * packet for [mac] on its LAN. [broadcast] empty = relay default
     * (255.255.255.255); pass the directed subnet broadcast (e.g.
     * 192.168.1.255) for reliability. Fire-and-forget — the packet leaves,
     * whether the machine powers on is not confirmable.
     */
    fun wakeViaRelay(
        address: String,
        port: Int,
        mac: String,
        broadcast: String = "",
    ): Result<Unit> = envelope(nativeWakeViaRelay(address, port, mac, broadcast)).map { }

    /**
     * Start listening as a wake helper (a spare phone at home); the status
     * JSON `{running, id, relays, sent, refused, dropped}`.
     */
    fun wakeHelperStart(): Result<String> = envelope(nativeWakeHelperStart())

    /** Stop listening as a wake helper. */
    fun wakeHelperStop() {
        runCatching { nativeWakeHelperStop() }
    }

    /** The helper's status JSON, as [wakeHelperStart] says it. */
    fun wakeHelperStatus(): String = envelope(nativeWakeHelperStatus()).getOrDefault("{}")

    /** Set the duties the helper serves (a JSON array of what the computers told it). */
    fun wakeHelperSetDuties(json: String): Result<String> = envelope(nativeWakeHelperSetDuties(json))

    /** Set the broadcast addresses of the networks the phone is on. */
    fun wakeHelperSetNetworks(json: String): Result<String> = envelope(nativeWakeHelperSetNetworks(json))

    /**
     * What computers said about wake helpers since the last call, a JSON
     * array `[{type, host, port, body}]`, taken.
     */
    fun takeWakeHelper(): String = envelope(nativeTakeWakeHelper()).getOrDefault("[]")

    /**
     * Ask a computer's wake helper (the computer's `wake_helper_info` JSON)
     * to wake that computer: `sent`, `slow_down`, `unknown` or `failed`.
     */
    fun wakeViaHelper(infoJson: String): Result<String> = envelope(nativeWakeViaHelper(infoJson))

    // ---- internals ----

    // Modifier encoding understood by the bridge's send_keyboard_event:
    // keyCode + 50000 = modifier press, keyCode + 100000 = modifier release.
    private const val MOD_PRESS_OFFSET = 50_000
    private const val MOD_RELEASE_OFFSET = 100_000

    // Upper bound of the normalized absolute-axis range on the wire.
    private const val NORM_COORD_MAX = 65535

    /** One Annex-B H.264 access unit plus its keyframe flag and sequence number. */
    data class EncodedFrame(
        val data: ByteArray,
        val isKeyframe: Boolean,
        val sequence: Long,
    ) {
        override fun equals(other: Any?): Boolean =
            this === other ||
                (other is EncodedFrame &&
                    isKeyframe == other.isKeyframe &&
                    sequence == other.sequence &&
                    data.contentEquals(other.data))

        override fun hashCode(): Int =
            (data.contentHashCode() * 31 + isKeyframe.hashCode()) * 31 + sequence.hashCode()
    }

    private fun envelope(json: String): Result<String> = runCatching {
        val obj = JSONObject(json)
        when {
            obj.has("error") -> error(obj.getString("error"))
            else -> obj.opt("ok")?.toString() ?: ""
        }
    }

    private fun parseStringArray(json: String): List<String> = runCatching {
        val arr = org.json.JSONArray(json)
        List(arr.length()) { arr.getString(it) }
    }.getOrDefault(emptyList())
}

/** What the desktop's clipboard holds, as its reply says (N4). */
sealed interface RemoteClip {
    data class Text(val content: String) : RemoteClip

    /** An image the phone may fetch: [id] is the hex SHA-256 of its PNG. */
    data class Image(val id: String, val size: Long) : RemoteClip
}

/** One desktop notification pushed over the control channel (Tier-2 #11c). */
data class DesktopNotification(
    val id: String,
    val app: String,
    val title: String,
    val text: String,
    val source: String,
)
