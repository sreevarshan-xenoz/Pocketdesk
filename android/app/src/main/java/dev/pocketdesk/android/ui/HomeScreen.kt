package dev.pocketdesk.android.ui

import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridItemSpanScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.repeatOnLifecycle
import dev.pocketdesk.android.ComputerName
import dev.pocketdesk.android.ForgetComputer
import dev.pocketdesk.android.HostStore
import dev.pocketdesk.android.PeerVersion
import dev.pocketdesk.android.Prefs
import dev.pocketdesk.android.R
import dev.pocketdesk.android.bridge.RustCore
import dev.pocketdesk.android.discovery.FoundComputer
import dev.pocketdesk.android.discovery.FoundComputers
import dev.pocketdesk.android.discovery.rememberFoundComputers
import dev.pocketdesk.android.doctor.BackgroundLimit
import dev.pocketdesk.android.doctor.BackgroundRunning
import dev.pocketdesk.android.doctor.Health
import dev.pocketdesk.android.doctor.HealthCheck
import dev.pocketdesk.android.doctor.HealthProblem
import dev.pocketdesk.android.doctor.HealthReceiver
import dev.pocketdesk.android.pair.IntroduceRule
import dev.pocketdesk.android.scan.CodeScanActivity
import dev.pocketdesk.android.scan.ScanActivity
import dev.pocketdesk.android.service.TransferService
import dev.pocketdesk.android.ui.theme.Space
import dev.pocketdesk.android.wake.Waker
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** How a move of a saved computer to a found address went (O3). */
private enum class MoveOutcome { MOVED, REFUSED, UNREACHED }

/**
 * O3: move [move]'s card when the computer at the new address proves the
 * key its old address was pinned to and the old address no longer answers
 * as it (O3 review: a computer saved by its tailnet or Ethernet address
 * still reached there stays where it is). Blocking.
 */
private fun tryMove(context: android.content.Context, move: FoundComputers.Moved): MoveOutcome {
    val old = move.saved.address
    val new = move.found.address
    when (RustCore.checkIdentityAs(new, move.found.controlPort, old).getOrNull()) {
        "matches" -> {}
        "failed", "closed", null -> return MoveOutcome.UNREACHED
        else -> return MoveOutcome.REFUSED
    }
    if (RustCore.checkIdentity(old, move.saved.controlPort).getOrNull() == "matches") return MoveOutcome.REFUSED
    if (!RustCore.copyPeerCertificate(old, new).getOrDefault(false)) return MoveOutcome.REFUSED
    if (!HostStore.move(context, old, HostStore.Host(new, move.found.streamPort, move.found.controlPort))) {
        // The card went or another took the address meanwhile: the copied pin goes too.
        RustCore.forgetPeerCertificate(new)
        return MoveOutcome.REFUSED
    }
    // Its old pin goes once the card has left it.
    RustCore.forgetPeerCertificate(old)
    return MoveOutcome.MOVED
}

/**
 * T1: whether the computer at [address] now answers as itself on [port] and
 * no longer on [old] (its pinned key is proved; neither port is trusted from
 * the announcement). Blocking.
 */
private fun portMovedAt(address: String, old: Int, port: Int): MoveOutcome {
    when (RustCore.checkIdentity(address, port).getOrNull()) {
        "matches" -> {}
        "failed", "closed", null -> return MoveOutcome.UNREACHED
        else -> return MoveOutcome.REFUSED
    }
    if (RustCore.checkIdentity(address, old).getOrNull() == "matches") return MoveOutcome.REFUSED
    return MoveOutcome.MOVED
}

/**
 * T1: give [change]'s card the control port its computer announces now,
 * once [portMovedAt] says so; then the computer's other cards (saved by a
 * tailnet or Ethernet address mDNS does not announce; T1 review) on the old
 * port, each proved at its own address. Blocking.
 */
private fun tryPorts(change: FoundComputers.Moved, context: android.content.Context): MoveOutcome {
    val old = change.saved.controlPort
    val port = change.found.controlPort
    val outcome = portMovedAt(change.saved.address, old, port)
    if (outcome != MoveOutcome.MOVED) return outcome
    if (!HostStore.setControlPort(context, change.saved.address, port)) return MoveOutcome.REFUSED
    for (other in HostStore.hosts(context)) {
        if (other.address == change.saved.address || other.controlPort != old) continue
        if (HostStore.pairedDesktopId(context, other.address) != change.found.id) continue
        if (portMovedAt(other.address, old, port) == MoveOutcome.MOVED) {
            HostStore.setControlPort(context, other.address, port)
        }
    }
    return MoveOutcome.MOVED
}

/** Where the empty Home sends a phone with no computer yet: the newest release's downloads. */
private const val DESKTOP_APP_URL = "https://github.com/sreevarshan-xenoz/Pocketdesk/releases/latest"

/** The least a card is wide with another beside it: a small phone's whole width. */
private val CARD_WIDTH = 320.dp

/**
 * Landing screen: the saved-desktop card list. Tapping a card connects;
 * each card carries its own wake (when it can be woken), wake settings and
 * remove actions, and "Add computer" opens the ConnectScreen form.
 */
@Composable
fun HomeScreen(
    onConnect: (HostStore.Host) -> Unit,
    onRemote: (HostStore.Host) -> Unit,
    onSound: (HostStore.Host) -> Unit,
    onCast: (HostStore.Host) -> Unit,
    onCamera: (HostStore.Host) -> Unit,
    onPhoneSound: (HostStore.Host) -> Unit,
    onConnectFound: (HostStore.Host) -> Unit,
    onAdd: () -> Unit,
    onScan: () -> Unit,
    onOpenSettings: () -> Unit,
    onFeatures: () -> Unit = {},
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    // The list is re-read on every (re)entry: returning from a session or
    // after add/remove recomposes this screen fresh, and the new last-host
    // ordering must show.
    var hosts by remember { mutableStateOf(HostStore.hosts(context)) }
    val hasCamera = remember(context) {
        context.packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_CAMERA_ANY)
    }
    var autoConnect by remember { mutableStateOf(HostStore.autoConnect(context)) }
    LaunchedEffect(Unit) { Prefs.beginFirstSteps(context, hosts.isNotEmpty()) }
    val sendFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { files ->
        hosts.firstOrNull()?.takeIf { files.isNotEmpty() }?.let {
            TransferService.start(context, it.address, it.controlPort, files)
        }
    }
    var removing by remember { mutableStateOf<HostStore.Host?>(null) }
    // U3: the card being renamed, and a count that redraws names.
    var renaming by remember { mutableStateOf<HostStore.Host?>(null) }
    // D3: the computer whose card opened the clipboard history.
    var historyFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var deckFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var programsFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var windowsFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var textsFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var copiesFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var stateFor by remember { mutableStateOf<HostStore.Host?>(null) }
    // The desk panel comes back after a turn of the phone on its stand.
    var dockFor by rememberSaveable { mutableStateOf<String?>(null) }
    var filesFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var powerFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var commandFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var peekFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var allowedFor by remember { mutableStateOf<HostStore.Host?>(null) }
    var devicesFor by remember { mutableStateOf<HostStore.Host?>(null) }
    // The computer that unpaired this phone, being paired again by PIN.
    var pairingFor by remember { mutableStateOf<HostStore.Host?>(null) }
    // Ecosystem phase 4: the computer whose other computers are offered,
    // and whether it was offered by itself after pairing.
    var introduceFor by remember { mutableStateOf<Pair<HostStore.Host, Boolean>?>(null) }
    // Never over a sheet already open, nor again soon after Not now: such
    // an offer waits, kept, and shows once it may (PR #585 review I2).
    LaunchedEffect(hosts, introduceFor) {
        while (true) {
            val pending = Prefs.peekIntroducePending(context) ?: return@LaunchedEffect
            val step = IntroduceRule.pendingStep(
                offerOn = Prefs.offerMyComputers(context),
                sheetOpen = introduceFor != null,
                quietLeftMs = IntroduceRule.gate.quietLeftMs(pending, System.currentTimeMillis()),
            )
            when (step) {
                IntroduceRule.Pending.Drop -> {
                    Prefs.takeIntroducePending(context)
                    return@LaunchedEffect
                }
                // Started again as the open sheet closes.
                IntroduceRule.Pending.Hold -> return@LaunchedEffect
                is IntroduceRule.Pending.After -> delay(step.ms)
                IntroduceRule.Pending.Now -> {
                    Prefs.takeIntroducePending(context)
                    hosts.firstOrNull { it.address == pending }?.let { introduceFor = it to true }
                    return@LaunchedEffect
                }
            }
        }
    }
    var names by remember { mutableIntStateOf(0) }
    // Item 4: this app's release, to set each computer's beside.
    val mine = remember { PeerVersion.mine(context) }
    // BB3: the computers that said the phone is not paired, read again every
    // few seconds, as that word comes and goes with no change here.
    var refusers by remember { mutableStateOf(emptySet<String>()) }
    // The computer whose link runs over Bluetooth now, read with them.
    var overBluetooth by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(hosts) {
        while (true) {
            refusers = withContext(Dispatchers.IO) {
                hosts.filter { RustCore.unpairedBy(it.address) }.map { it.address }.toSet()
            }
            overBluetooth = withContext(Dispatchers.IO) {
                hosts.firstOrNull { dev.pocketdesk.android.bluetooth.BluetoothRoad.carries(it.address) }?.address
            }
            delay(3_000)
        }
    }
    LaunchedEffect(hosts) {
        // The names the computers gave themselves on this run's connections,
        // and (item 4) the releases they run.
        val named = hosts.count { h -> RustCore.peerName(h.address)?.let { HostStore.saveClaimedName(context, h.address, it) } == true }
        val versioned = hosts.count { h -> HostStore.saveClaimedVersion(context, h.address, RustCore.peerVersion(h.address)) }
        if (named + versioned > 0) {
            names++
        }
    }
    // Wake status is carried as a @StringRes id + arg and resolved during
    // composition (LocalContext.getString in a coroutine is lint-error:
    // stale configuration) — same discipline as the mic/view-only toasts.
    // U2: a wake's result in a snackbar, which is announced and goes by
    // itself (a line at the bottom had stayed, unannounced).
    val snackbar = remember { SnackbarHostState() }
    val resources = LocalResources.current
    var wakeSaid by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(wakeSaid) {
        wakeSaid?.let {
            snackbar.showSnackbar(it)
            wakeSaid = null
        }
    }
    // F6: computers announcing themselves on this network, browsed while
    // this screen is in front.
    val found by rememberFoundComputers()
    val network = FoundComputers.merge(found, hosts)
    // O3: a saved computer announcing itself at a new address follows its
    // card there once it proves, at the new address, the key its old one
    // was pinned to; each candidate is tried once while Home is up.
    val moves = FoundComputers.moved(found, hosts) { HostStore.pairedDesktopId(context, it) }
    val triedMoves = remember { mutableSetOf<Pair<String, String>>() }
    LaunchedEffect(moves) {
        val movedCards = mutableSetOf<String>()
        for (move in moves) {
            if (move.saved.address in movedCards || (move.saved.address to move.found.address) in triedMoves) continue
            // The whole move or none of it (O3 review: a cancel between the
            // card's move and its old pin's forgetting left that pin).
            val outcome = withContext(NonCancellable + Dispatchers.IO) { tryMove(context, move) }
            // Tried again on a later look only after an answer that may change.
            if (outcome != MoveOutcome.UNREACHED) triedMoves.add(move.saved.address to move.found.address)
            if (outcome == MoveOutcome.MOVED) {
                movedCards += move.saved.address
                hosts = HostStore.hosts(context)
                wakeSaid = resources.getString(
                    R.string.home_computer_moved,
                    HostStore.shownName(context, move.found.address),
                    move.found.address,
                )
            }
        }
    }
    // T1: a saved computer announcing itself at its address on another port
    // (another program holds 1716 there) takes its card to that port once it
    // proves its pinned key on it; each candidate is tried once while Home is up.
    val portChanges = FoundComputers.portMoved(found, hosts) { HostStore.pairedDesktopId(context, it) }
    val triedPorts = remember { mutableSetOf<Pair<String, Int>>() }
    LaunchedEffect(portChanges) {
        val changedCards = mutableSetOf<String>()
        for (change in portChanges) {
            val key = change.saved.address to change.found.controlPort
            if (change.saved.address in changedCards || key in triedPorts) continue
            val outcome = withContext(NonCancellable + Dispatchers.IO) { tryPorts(change, context) }
            if (outcome != MoveOutcome.UNREACHED) triedPorts.add(key)
            if (outcome == MoveOutcome.MOVED) {
                changedCards += change.saved.address
                hosts = HostStore.hosts(context)
                wakeSaid = resources.getString(
                    R.string.home_computer_port,
                    HostStore.shownName(context, change.saved.address),
                    change.found.controlPort,
                )
            }
        }
    }
    var confirming by remember { mutableStateOf<FoundComputer?>(null) }
    // N6: a computer being woken, watched until it answers.
    var waking by remember { mutableStateOf<Waking?>(null) }
    var wakingLeft by remember { mutableIntStateOf(0) }
    var wakeSettingsFor by remember { mutableStateOf<String?>(null) }
    // T1: the computer the Connection Doctor is checking.
    var checking by remember { mutableStateOf<HostStore.Host?>(null) }
    // T2: re-read when Home comes back, e.g. from the battery settings.
    Prefs.observedVersion()
    var resumes by remember { mutableIntStateOf(0) }
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) resumes++
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }
    // D1: what is on but cannot work, re-read on each resume and when
    // Settings change, off the main thread (system services). A listener
    // that should run and does not is asked to bind again, and judged only
    // once the rebind has had its time. Null until the first read, so no
    // card flashes and nothing is recorded before then (D1 review).
    val prefsVersion = Prefs.observedVersion()
    val healthProblems by produceState<List<HealthProblem>?>(null, resumes, prefsVersion) {
        val rebinding = withContext(Dispatchers.IO) { HealthCheck.rebindIfStopped(context) }
        value = withContext(Dispatchers.IO) { HealthCheck.problems(context, listenerKnown = !rebinding) }
        if (rebinding) {
            delay(HealthCheck.REBIND_WAIT_MS)
            value = withContext(Dispatchers.IO) { HealthCheck.problems(context) }
        }
    }
    LaunchedEffect(healthProblems) {
        val problems = healthProblems ?: return@LaunchedEffect
        // What an update's check compares with: it tells only of new problems.
        Prefs.setHealthSeen(context, Health.key(problems))
        if (problems.isEmpty()) {
            // Fixed: the notification posted after an update goes too, and
            // "Not now" is forgotten, so the same problem coming back shows.
            HealthReceiver.cancel(context)
            if (Prefs.healthDismissed(context) != null) Prefs.setHealthDismissed(context, null)
        }
    }
    // UX1: the cards' "Used 2 min ago", read once per list and resume
    // (review N3: not from the preferences at every recomposition), and the
    // clock it is told against, a tick a minute while Home shows: only while
    // resumed, so a paused app is not woken each minute (UX2, review N9).
    // Also when a stamp is recorded while Home shows: a camera or cast
    // stopped from its notification leaves Home resumed (device check
    // 2026-10-31).
    val usedStamps = HostStore.usedStamps
    val lastUsed = remember(hosts, resumes, usedStamps) {
        hosts.associate { it.address to HostStore.lastUsed(context, it.address) }
    }
    val minuteNow by produceState(System.currentTimeMillis(), lifecycleOwner) {
        lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                value = System.currentTimeMillis()
                delay(60_000L - value % 60_000L)
            }
        }
    }
    // The Health card's Choose opens the picker itself (E6).
    val chooseFolder = rememberDownloadFolderPicker()
    val showHealth = Prefs.healthAlerts(context) &&
        Health.shows(healthProblems.orEmpty(), Prefs.healthDismissed(context))
    // Read once per resume (system services), not on every recomposition.
    val backgroundLimit = remember(resumes) { BackgroundRunning.limit(context) }
    val backgroundFeatures = remember(resumes) { BackgroundRunning.featuresOn(context) }
    val remindBackground =
        BackgroundRunning.shouldRemind(
            backgroundFeatures,
            backgroundLimit,
            Prefs.backgroundReminder(context),
            // Held until health's first read, so the two do not swap (V2 review).
            healthSaysPaused = healthProblems == null || (showHealth && Health.saysPaused(healthProblems.orEmpty())),
        )
    // A computer whose key changed, to remove and scan again (T1).
    var rescanning by remember { mutableStateOf<HostStore.Host?>(null) }
    // Bumped when wake settings change, so the cards re-read their plans.
    var wakeVersion by remember { mutableIntStateOf(0) }
    // A computer that does not answer Connect, offered "Wake and connect".
    var offeringWake by remember { mutableStateOf<HostStore.Host?>(null) }
    // The card whose tap is still deciding whether its computer is asleep.
    var checkingAddress by remember { mutableStateOf<String?>(null) }

    // The computer is awake once its server answers on the control port
    // (whatever address it is saved under). Away, a LAN address never
    // answers, so the wait is shorter and the connection retries by itself.
    LaunchedEffect(waking) {
        val w = waking ?: return@LaunchedEffect
        val limit = if (w.atHome) WAKE_WAIT_HOME_S else WAKE_WAIT_AWAY_S
        val started = System.currentTimeMillis()
        while (true) {
            val elapsed = ((System.currentTimeMillis() - started) / 1_000).toInt()
            if (elapsed >= limit) break
            wakingLeft = limit - elapsed
            val awake = withContext(Dispatchers.IO) { Waker.answers(w.host.address, w.host.controlPort) }
            if (awake) {
                waking = null
                if (w.connect) {
                    onConnect(w.host)
                } else {
                    wakeSaid = resources.getString(R.string.wake_awake, HostStore.shownName(context, w.host.address))
                }
                return@LaunchedEffect
            }
            delay(2_000)
        }
        waking = null
        if (w.connect) {
            onConnect(w.host)
        } else {
            wakeSaid = resources.getString(
                if (w.atHome) R.string.wake_no_answer else R.string.wake_sent,
                HostStore.shownName(context, w.host.address),
            )
        }
    }

    // Send the wake, then watch for the computer to answer.
    fun startWake(host: HostStore.Host, connect: Boolean) {
        snackbar.currentSnackbarData?.dismiss()
        scope.launch(Dispatchers.IO) {
            val result = Waker.wake(context, host.address)
            val atHome = Waker.atHome(context, host.address)
            withContext(Dispatchers.Main) {
                if (result.isSuccess) {
                    waking = Waking(host, atHome, connect)
                } else {
                    wakeSaid = resources.getString(
                        R.string.wake_failed,
                        context.plainErrorText(result.exceptionOrNull()?.message),
                    )
                }
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(Space.md),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column {
                Text(stringResource(R.string.app_name), style = MaterialTheme.typography.headlineMedium)
                // Not over a Home with nothing saved yet (UX1: it said "Your
                // saved computers" above only a computer found on the network).
                // Its line is kept empty, so the header does not change height
                // as the first computer is saved (PR #575 review N8).
                Spacer(Modifier.height(4.dp))
                Text(
                    if (hosts.isNotEmpty()) stringResource(R.string.home_subtitle) else "",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            IconButton(onClick = onOpenSettings) {
                LlIcon(LlIcons.Settings, stringResource(R.string.settings_title))
            }
        }
        Spacer(Modifier.height(Space.md))

        if (hosts.isEmpty() && network.unsaved.isEmpty()) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    // At a large text the steps are longer than a small screen.
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                IconPlate(LlIcons.Desktop, size = 96.dp)
                Spacer(Modifier.height(16.dp))
                FirstRunExplainer(centered = true, scan = hasCamera)
                Spacer(Modifier.height(16.dp))
                if (hasCamera) {
                    Button(onClick = onScan) {
                        Text(stringResource(R.string.scan_pairing_code))
                    }
                    Spacer(Modifier.height(8.dp))
                    OutlinedButton(onClick = onAdd) {
                        Text(stringResource(R.string.add_computer))
                    }
                } else {
                    // A TV: the computer by its address, or found on the network.
                    Button(onClick = onAdd) {
                        Text(stringResource(R.string.add_computer))
                    }
                }
                Spacer(Modifier.height(8.dp))
                GetDesktopAppButton()
            }
        } else {
            // Cards side by side where there is room (a tablet, a phone on its
            // side, a TV); everything else takes the whole line.
            val line: LazyGridItemSpanScope.() -> GridItemSpan = { GridItemSpan(maxLineSpan) }
            LazyVerticalGrid(
                columns = GridCells.Adaptive(CARD_WIDTH),
                modifier = Modifier.weight(1f),
                horizontalArrangement = Arrangement.spacedBy(Space.sm),
                verticalArrangement = Arrangement.spacedBy(Space.sm),
            ) {
                // The cards and the computers found on the network arrive once
                // their checks finish, after the list is drawn, and a list keeps
                // its first item where it was: they had landed above the top
                // edge (S2, on the OPPO). This empty first item is that anchor
                // while the list is at its start, so they show below it; a list
                // scrolled down keeps its place.
                item(key = "#top", span = line) {}
                // Only with a computer saved: the background features need
                // one to send to (HomeCards).
                // One system card at a time, Health first (UX1).
                val firstSteps = Prefs.firstSteps(context)
                val card = HomeCards.shown(hosts.isNotEmpty(), showHealth, firstSteps != null, remindBackground)
                if (card == HomeCards.Card.HEALTH) {
                    item(key = "#health", span = line) {
                        HealthCard(
                            problems = healthProblems.orEmpty(),
                            onFix = { HealthCheck.openFix(context, it) },
                            onTurnOffControl = { Prefs.setControlFromComputer(context, false) },
                            onTurnOnStayLinked = {
                                Prefs.setStayLinked(context, true)
                                val app = context.applicationContext
                                Thread { runCatching { dev.pocketdesk.android.service.LinkKeeperService.sync(app) } }.start()
                            },
                            onChooseFolder = chooseFolder,
                            onOpenSettings = onOpenSettings,
                            onAllowBackground = if (backgroundLimit != BackgroundLimit.NONE) {
                                { BackgroundRunning.openSettings(context, backgroundLimit) }
                            } else {
                                null
                            },
                            onNotNow = { Prefs.setHealthDismissed(context, Health.key(healthProblems.orEmpty())) },
                        )
                    }
                }
                if (card == HomeCards.Card.FIRST_STEPS) {
                    item(key = "#first-steps", span = line) {
                        val host = hosts.first()
                        FirstStepsCard(
                            computer = names.let { HostStore.name(context, host.address) } ?: host.address,
                            paired = HostStore.pairedDesktopId(context, host.address) != null,
                            done = firstSteps.orEmpty(),
                            onConnect = { onConnect(host) },
                            onSendFile = {
                                // A TV may have nothing to pick a file with:
                                // that step is then not one of its.
                                runCatching { sendFile.launch(arrayOf("*/*")) }
                                    .onFailure { Prefs.didFirstStep(context, FirstSteps.Step.FILE) }
                            },
                            onFeatures = {
                                Prefs.endFirstSteps(context)
                                onFeatures()
                            },
                            onClose = { Prefs.endFirstSteps(context) },
                        )
                    }
                }
                if (card == HomeCards.Card.BACKGROUND) {
                    item(key = "#background", span = line) {
                        BackgroundCard(
                            limit = backgroundLimit,
                            onAllow = { BackgroundRunning.openSettings(context, backgroundLimit) },
                            onDismiss = { Prefs.setBackgroundReminder(context, false) },
                        )
                    }
                }
                // UX1: a computer found on the network had hidden the first-run
                // explainer, and with it where the computer's half comes from.
                if (hosts.isEmpty()) {
                    item(key = "#first-run", span = line) {
                        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
                            FirstRunExplainer(centered = false, scan = hasCamera)
                            GetDesktopAppButton()
                        }
                    }
                }
                if (network.unsaved.isNotEmpty()) {
                    item(span = line) { SectionLabel(stringResource(R.string.found_on_network)) }
                    items(network.unsaved, key = { "found:${it.address}" }) { computer ->
                        FoundCard(computer, onConnect = { confirming = computer })
                    }
                    if (hosts.isNotEmpty()) {
                        item(span = line) { SectionLabel(stringResource(R.string.saved_computers)) }
                    }
                }
                items(hosts, key = { it.address }) { host ->
                    HostCard(
                        host = host,
                        name = names.let { HostStore.name(context, host.address) },
                        version = names.let {
                            PeerVersion.line(HostStore.claimedVersion(context, host.address), mine, Prefs.versionHints(context))
                        },
                        checking = checkingAddress == host.address,
                        online = host.address in network.savedOnline,
                        bluetooth = host.address == overBluetooth,
                        isAuto = autoConnect && host == hosts.first(),
                        paired = HostStore.pairedDesktopId(context, host.address) != null,
                        unpairedByIt = host.address in refusers,
                        hasWake = wakeVersion.let { Waker.canWake(Waker.planFor(context, host.address)) },
                        lastUsed = lastUsed[host.address],
                        now = minuteNow,
                        onRemote = { onRemote(host) },
                        onSound = { onSound(host) },
                        onCast = { onCast(host) },
                        onCamera = { onCamera(host) },
                        onScan = { context.startActivity(ScanActivity.intent(context, host.address, host.controlPort)) },
                        onCodes = { context.startActivity(CodeScanActivity.intent(context, host.address, host.controlPort)) },
                        onPhoneSound = { onPhoneSound(host) },
                        onConnect = {
                            if (!Prefs.offerWake(context)) {
                                onConnect(host)
                            } else if (checkingAddress == null) {
                                // A computer that can be woken and does not
                                // answer may be asleep: offer to wake it. The
                                // check can take seconds, so the card says so
                                // and takes no second tap meanwhile (U2).
                                checkingAddress = host.address
                                scope.launch {
                                    val asleep = try {
                                        withContext(Dispatchers.IO) {
                                            Waker.canWake(Waker.planFor(context, host.address)) &&
                                                !Waker.answersSoon(host.address, host.controlPort)
                                        } && !answersOverInternetWithin(scope, context, host)
                                    } finally {
                                        checkingAddress = null
                                    }
                                    if (asleep) offeringWake = host else onConnect(host)
                                }
                            }
                        },
                        onWake = { startWake(host, Prefs.connectAfterWake(context)) },
                        onWakeSettings = { wakeSettingsFor = host.address },
                        onCheck = { checking = host },
                        onRemove = { removing = host },
                        onRename = { renaming = host },
                        onHistory = { historyFor = host },
                        onDeck = { deckFor = host },
                        onPrograms = { programsFor = host },
                        onWindows = { windowsFor = host },
                        onTexts = { textsFor = host },
                        onCopies = { copiesFor = host },
                        onFiles = { filesFor = host },
                        onState = { stateFor = host },
                        onPower = { powerFor = host },
                        onCommand = { commandFor = host },
                        onPeek = { peekFor = host },
                        onAllowed = { allowedFor = host },
                        onDevices = { devicesFor = host },
                        onIntroduce = { if (introduceFor == null) introduceFor = host to false },
                        onPairAgain = { pairingFor = host },
                    )
                }
                item(span = line) {
                    // Wraps: a long label (Tamil's) takes a line of its own
                    // rather than breaking a word per line (U6).
                    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                        if (hasCamera) {
                            TextButton(onClick = onScan) {
                                Text(stringResource(R.string.scan_pairing_code))
                            }
                        }
                        TextButton(onClick = onAdd) {
                            Text(stringResource(R.string.add_computer))
                        }
                    }
                }
            }
            waking?.let { w ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        stringResource(R.string.wake_waking, HostStore.shownName(context, w.host.address), wakingLeft),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(onClick = { waking = null }) { Text(stringResource(R.string.cancel)) }
                }
            }
            SnackbarHost(snackbar)
        }
    }

    // Anyone on the network can announce any name: before the PIN goes to
    // an address, say so, and point at the QR code, which pins the computer.
    confirming?.let { computer ->
        AlertDialog(
            onDismissRequest = { confirming = null },
            title = { Text(stringResource(R.string.found_confirm_title)) },
            text = {
                Text(stringResource(R.string.found_confirm_message, computer.name, computer.address))
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirming = null
                        onConnectFound(computer.toHost())
                    },
                ) { Text(stringResource(R.string.found_confirm_connect)) }
            },
            dismissButton = {
                TextButton(
                    onClick = {
                        confirming = null
                        onScan()
                    },
                ) { Text(stringResource(R.string.scan_pairing_code)) }
            },
        )
    }

    offeringWake?.let { host ->
        AlertDialog(
            onDismissRequest = { offeringWake = null },
            title = { Text(stringResource(R.string.wake_offer_title, HostStore.shownName(context, host.address))) },
            text = { Text(stringResource(R.string.wake_offer_message)) },
            confirmButton = {
                TextButton(
                    onClick = {
                        offeringWake = null
                        startWake(host, connect = true)
                    },
                ) { Text(stringResource(R.string.wake_and_connect)) }
            },
            dismissButton = {
                TextButton(
                    onClick = {
                        offeringWake = null
                        onConnect(host)
                    },
                ) { Text(stringResource(R.string.connect_anyway)) }
            },
        )
    }

    checking?.let { host ->
        ConnectionDoctorSheet(
            address = host.address,
            streamPort = host.port,
            controlPort = host.controlPort,
            canWake = Waker.canWake(Waker.planFor(context, host.address)),
            onWake = {
                checking = null
                startWake(host, Prefs.connectAfterWake(context))
            },
            onPairAgain = {
                checking = null
                rescanning = host
            },
            onDismiss = { checking = null },
        )
    }

    rescanning?.let { host ->
        AlertDialog(
            onDismissRequest = { rescanning = null },
            title = { Text(stringResource(R.string.doctor_scan_again_title)) },
            text = { Text(stringResource(R.string.doctor_scan_again_text)) },
            confirmButton = {
                TextButton(onClick = {
                    rescanning = null
                    // All that Remove forgets (BC1), its key last, so the
                    // code's key can be trusted for this address; then scan.
                    val forgetting = ForgetComputer.forget(context, scope, host.address)
                    hosts = HostStore.hosts(context)
                    scope.launch {
                        forgetting.join()
                        onScan()
                    }
                }) { Text(stringResource(R.string.doctor_action_pair)) }
            },
            dismissButton = {
                TextButton(onClick = { rescanning = null }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }

    pairingFor?.let { host ->
        PairingSheet(
            address = host.address,
            controlPort = host.controlPort,
            message = null,
            onDismiss = { pairingFor = null },
            onPaired = {
                // The sheet saved the computer's id; Home reads its word
                // again now rather than at the next 3 s pass.
                scope.launch {
                    refusers = withContext(Dispatchers.IO) {
                        hosts.filter { RustCore.unpairedBy(it.address) }.map { it.address }.toSet()
                    }
                }
            },
        )
    }

    wakeSettingsFor?.let { address ->
        WakeSettingsDialog(address) {
            wakeSettingsFor = null
            wakeVersion++
        }
    }

    // F2: how the computer is doing.
    stateFor?.let { host ->
        StateSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            onDismiss = { stateFor = null },
        )
    }

    // The phone as a panel beside the computer.
    hosts.firstOrNull { it.address == dockFor }?.let { host ->
        DockScreen(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            onDismiss = { dockFor = null },
        )
    }

    // BF2: one still of its screen, with no session.
    peekFor?.let { host ->
        PeekSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            onDismiss = { peekFor = null },
        )
    }

    // M2a: what the computer allows this phone.
    allowedFor?.let { host ->
        AllowedSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            onDismiss = { allowedFor = null },
        )
    }

    // Remote revoke: the devices paired with the computer, each with Remove.
    devicesFor?.let { host ->
        DevicesThereSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            onDismiss = { devicesFor = null },
        )
    }

    // Ecosystem phase 4: "Also pair with <computer>?" for each of the
    // owner's other computers this one can introduce the phone to.
    introduceFor?.let { (host, auto) ->
        IntroduceSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            auto = auto,
            onDismiss = {
                introduceFor = null
                hosts = HostStore.hosts(context)
            },
        )
    }

    // F1: the computer's deck, outside a session.
    deckFor?.let { host ->
        DeckSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            onDock = {
                deckFor = null
                dockFor = host.address
            },
            onDismiss = { deckFor = null },
        )
    }

    // The programs of its menu, with no session.
    programsFor?.let { host ->
        OpenProgramsSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            inSession = false,
            onDismiss = { programsFor = null },
        )
    }

    // The windows open there, with no session.
    windowsFor?.let { host ->
        OpenWindowsSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            inSession = false,
            onDismiss = { windowsFor = null },
        )
    }

    // This phone's saved texts, typed there with no session.
    textsFor?.let { host ->
        SavedTextsSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            inSession = false,
            onDismiss = { textsFor = null },
        )
    }

    // What was copied there, with no session.
    copiesFor?.let { host ->
        ComputerCopiesSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            onDismiss = { copiesFor = null },
        )
    }

    // The computer's files, with no session.
    filesFor?.let { host ->
        RemoteFilesSheet(
            address = host.address,
            controlPort = host.controlPort,
            inSession = false,
            onDismiss = { filesFor = null },
        )
    }

    powerFor?.let { host ->
        PowerDialog(
            name = HostStore.shownName(context, host.address),
            address = host.address,
            controlPort = host.controlPort,
            onDismiss = { powerFor = null },
            onAsk = { ask -> scope.launch { wakeSaid = withContext(Dispatchers.IO) { ask() } } },
        )
    }

    commandFor?.let { host ->
        CommandSheet(
            address = host.address,
            controlPort = host.controlPort,
            computer = HostStore.shownName(context, host.address),
            onDismiss = { commandFor = null },
        )
    }

    // D3: the phone's clipboard history, outside a session: a picked copy
    // goes to that computer's clipboard.
    historyFor?.let { host ->
        val shown = HostStore.shownName(context, host.address)
        ClipboardHistorySheet(
            sendTo = shown,
            onDismiss = { historyFor = null },
            onPick = { text ->
                historyFor = null
                scope.launch {
                    // Over the internet road too, as the tile (D3 review).
                    val sent = withContext(Dispatchers.IO) {
                        dev.pocketdesk.android.clip.ClipboardSend.toComputer(context, host, text)
                    }
                    wakeSaid = resources.getString(
                        if (sent) R.string.send_clipboard_sent else R.string.send_clipboard_failed,
                        shown,
                    )
                }
            },
        )
    }

    renaming?.let { host ->
        RenameDialog(
            shown = HostStore.shownName(context, host.address),
            chosen = HostStore.chosenName(context, host.address),
            own = HostStore.claimedName(context, host.address),
            onSave = { typed ->
                HostStore.rename(context, host.address, typed)
                names++
                renaming = null
            },
            onDismiss = { renaming = null },
        )
    }

    removing?.let { host ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text(stringResource(R.string.remove_host)) },
            text = { Text(stringResource(R.string.remove_host_message, HostStore.shownName(context, host.address))) },
            confirmButton = {
                TextButton(
                    onClick = {
                        ForgetComputer.forget(context, scope, host.address)
                        hosts = HostStore.hosts(context)
                        removing = null
                    },
                ) { Text(stringResource(R.string.remove_host)) }
            },
            dismissButton = {
                TextButton(onClick = { removing = null }) {
                    Text(stringResource(R.string.cancel))
                }
            },
        )
    }
}

/**
 * Rename a computer (U3): the owner's name, kept on this phone; blank goes
 * back to the name it gives itself.
 */
@Composable
private fun RenameDialog(
    shown: String,
    chosen: String?,
    own: String?,
    onSave: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var typed by remember { mutableStateOf(chosen.orEmpty()) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.rename_title, shown)) },
        text = {
            OutlinedTextField(
                value = typed,
                onValueChange = { typed = it.take(ComputerName.MAX_CHARS * 2) },
                label = { Text(stringResource(R.string.rename_label)) },
                placeholder = own?.let { { Text(it) } },
                supportingText = { Text(stringResource(R.string.rename_hint)) },
                singleLine = true,
            )
        },
        confirmButton = {
            TextButton(onClick = { onSave(typed) }) { Text(stringResource(R.string.save)) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}

@Composable
private fun SectionLabel(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(top = 4.dp),
    )
}

/**
 * A computer found on this network but not saved. Its name is only what it
 * calls itself (mDNS is unauthenticated); a tap connects, and an unpaired
 * computer asks for its PIN.
 */
@Composable
private fun FoundCard(computer: FoundComputer, onConnect: () -> Unit) {
    Card(onClick = onConnect, modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                LlIcon(LlIcons.Desktop, null, size = 22.dp, tint = MaterialTheme.colorScheme.primary)
                Spacer(Modifier.width(Space.sm))
                Text(computer.name, style = MaterialTheme.typography.titleMedium)
            }
            Text(
                stringResource(R.string.found_subtitle, computer.address),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** What Home says before any computer is saved: the way to the first one. */
@Composable
private fun FirstRunExplainer(centered: Boolean, scan: Boolean) {
    Text(
        stringResource(R.string.no_computers),
        style = MaterialTheme.typography.titleLarge,
        textAlign = if (centered) TextAlign.Center else TextAlign.Start,
        modifier = Modifier.fillMaxWidth(),
    )
    Spacer(Modifier.height(Space.md))
    Column(
        Modifier.widthIn(max = 420.dp).fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        NumberedStep(1, stringResource(R.string.home_step_install))
        NumberedStep(2, stringResource(R.string.home_step_open))
        NumberedStep(3, stringResource(if (scan) R.string.home_step_scan else R.string.home_step_add))
    }
}

/** A first-time user may have only the phone app: where the computer's half comes from. */
@Composable
private fun GetDesktopAppButton() {
    val context = LocalContext.current
    TextButton(onClick = {
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, DESKTOP_APP_URL.toUri())) }
    }) {
        Text(stringResource(R.string.home_get_desktop_app))
    }
}

/**
 * A saved computer (U4): its name with how it is reached under it, a wide
 * Connect, a row of icons for what people open most, and the rest in a
 * menu, Remove last. The whole card still connects, and says so to TalkBack.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HostCard(
    host: HostStore.Host,
    name: String?,
    version: PeerVersion.Line?,
    checking: Boolean,
    online: Boolean,
    bluetooth: Boolean,
    isAuto: Boolean,
    paired: Boolean,
    unpairedByIt: Boolean,
    hasWake: Boolean,
    lastUsed: Long?,
    now: Long,
    onConnect: () -> Unit,
    onRemote: () -> Unit,
    onSound: () -> Unit,
    onCast: () -> Unit,
    onCamera: () -> Unit,
    onScan: () -> Unit,
    onCodes: () -> Unit,
    onPhoneSound: () -> Unit,
    onWake: () -> Unit,
    onWakeSettings: () -> Unit,
    onCheck: () -> Unit,
    onRemove: () -> Unit,
    onRename: () -> Unit,
    onHistory: () -> Unit,
    onDeck: () -> Unit,
    onPrograms: () -> Unit,
    onWindows: () -> Unit,
    onTexts: () -> Unit,
    onCopies: () -> Unit,
    onFiles: () -> Unit,
    onState: () -> Unit,
    onPower: () -> Unit,
    onCommand: () -> Unit,
    onPeek: () -> Unit,
    onAllowed: () -> Unit,
    onDevices: () -> Unit,
    onIntroduce: () -> Unit,
    /** The PIN sheet for this address, once the computer unpaired the phone. */
    onPairAgain: () -> Unit,
) {
    val context = LocalContext.current
    val title = name ?: host.address
    val connectLabel = stringResource(R.string.connect)
    var menu by remember { mutableStateOf(false) }
    var manageOpen by remember { mutableStateOf(false) }
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .clip(CardDefaults.shape)
            .clickable(onClickLabel = connectLabel, onClick = onConnect),
    ) {
        Column(modifier = Modifier.padding(start = 16.dp, end = 4.dp, top = 8.dp, bottom = 12.dp)) {
            val parts = HostStatus.parts(host, name != null, online, paired, isAuto, unpairedByIt, lastUsed, bluetooth)
            val reach = HostStatus.reach(parts)
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconPlate(LlIcons.Desktop, size = 44.dp)
                Spacer(Modifier.width(12.dp))
                Column(modifier = Modifier.weight(1f).padding(vertical = 4.dp)) {
                    Text(title, style = MaterialTheme.typography.titleMedium)
                    ReachLine(reach)
                    Text(
                        statusLine(parts - listOfNotNull(reach).toSet(), now),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    // Item 4: the release it runs, and which to update: a
                    // hint, never an error.
                    version?.let { line ->
                        Text(
                            stringResource(line.words, line.version),
                            style = MaterialTheme.typography.bodySmall,
                            color = if (line.update) MaterialTheme.colorScheme.tertiary else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                Box {
                    IconButton(onClick = { menu = true }) {
                        LlIcon(LlIcons.MoreVert, stringResource(R.string.card_more, title))
                    }
                    DropdownMenu(
                        expanded = menu,
                        onDismissRequest = {
                            menu = false
                            manageOpen = false
                        },
                    ) {
                        // UX2: headed sections, its upkeep folded under
                        // Manage (it was 13 items in one flat list).
                        val sections = CardMenu.sections(
                            peek = Prefs.peek(context),
                            phoneSound = dev.pocketdesk.android.cast.CastSoundRule.offeredAlone(android.os.Build.VERSION.SDK_INT),
                            hasWake = hasWake,
                            scan = ScanActivity.offered(context),
                            codes = CodeScanActivity.offered(context),
                        )
                        fun run(action: CardMenu.Action) {
                            menu = false
                            manageOpen = false
                            when (action) {
                                CardMenu.Action.WAKE -> onWake()
                                CardMenu.Action.PEEK -> onPeek()
                                CardMenu.Action.PROGRAMS -> onPrograms()
                                CardMenu.Action.WINDOWS -> onWindows()
                                CardMenu.Action.COPIES -> onCopies()
                                CardMenu.Action.SOUND -> onSound()
                                CardMenu.Action.STATE -> onState()
                                CardMenu.Action.COMMAND -> onCommand()
                                CardMenu.Action.CAST -> onCast()
                                CardMenu.Action.CAMERA -> onCamera()
                                CardMenu.Action.SCAN -> onScan()
                                CardMenu.Action.CODES -> onCodes()
                                CardMenu.Action.TEXTS -> onTexts()
                                CardMenu.Action.PHONE_SOUND -> onPhoneSound()
                                CardMenu.Action.EARLIER_COPY -> onHistory()
                                CardMenu.Action.CHECK -> onCheck()
                                CardMenu.Action.WAKE_SETTINGS -> onWakeSettings()
                                CardMenu.Action.ALLOWED -> onAllowed()
                                CardMenu.Action.DEVICES -> onDevices()
                                CardMenu.Action.INTRODUCE -> onIntroduce()
                                CardMenu.Action.RENAME -> onRename()
                                CardMenu.Action.REMOVE -> onRemove()
                            }
                        }
                        sections.forEachIndexed { i, section ->
                            if (i > 0) HorizontalDivider()
                            if (section.folded) {
                                val manageLabel = stringResource(R.string.card_menu_manage)
                                DropdownMenuItem(
                                    text = { Text(manageLabel) },
                                    trailingIcon = {
                                        LlIcon(
                                            LlIcons.ChevronRight,
                                            null,
                                            modifier = Modifier.rotate(if (manageOpen) 270f else 90f),
                                        )
                                    },
                                    onClick = { manageOpen = !manageOpen },
                                    modifier = Modifier.semantics {
                                        // A button TalkBack calls expanded or
                                        // collapsed in its own words (PR #580
                                        // review N4).
                                        role = Role.Button
                                        if (manageOpen) {
                                            collapse {
                                                manageOpen = false
                                                true
                                            }
                                        } else {
                                            expand {
                                                manageOpen = true
                                                true
                                            }
                                        }
                                    },
                                )
                                if (!manageOpen) return@forEachIndexed
                            } else {
                                CardMenuHeading(stringResource(cardMenuHeading(section.kind)))
                            }
                            section.actions.forEach { action ->
                                val remove = action == CardMenu.Action.REMOVE
                                // Kept apart from Rename above it (PR #580 review N3).
                                if (remove) HorizontalDivider(modifier = Modifier.padding(start = 24.dp))
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            stringResource(cardMenuLabel(action)),
                                            color = if (remove) MaterialTheme.colorScheme.error else Color.Unspecified,
                                        )
                                    },
                                    leadingIcon = {
                                        LlIcon(
                                            cardMenuIcon(action),
                                            null,
                                            tint = if (remove) MaterialTheme.colorScheme.error else Color.Unspecified,
                                        )
                                    },
                                    onClick = { run(action) },
                                    // Room above and below the label, so an
                                    // item that wraps (Tamil or Spanish at a
                                    // large font) does not run into the next;
                                    // a one-line item keeps its 48 dp.
                                    contentPadding = if (section.folded) {
                                        PaddingValues(start = 24.dp, end = 12.dp, top = 8.dp, bottom = 8.dp)
                                    } else {
                                        PaddingValues(horizontal = 12.dp, vertical = 8.dp)
                                    },
                                )
                            }
                        }
                    }
                }
            }
            if (checking) {
                Text(
                    stringResource(R.string.card_checking),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.padding(top = 4.dp, end = 12.dp),
                )
                androidx.compose.material3.LinearProgressIndicator(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 4.dp, end = 12.dp),
                )
            }
            val (wide, others) = HostStatus.buttons(paired, unpairedByIt).partition {
                it == HostStatus.Button.CONNECT || it == HostStatus.Button.PAIR_AGAIN || it == HostStatus.Button.REMOVE
            }
            wide.forEachIndexed { i, button ->
                val full = Modifier.fillMaxWidth().padding(top = if (i == 0) 12.dp else 0.dp, end = 12.dp)
                when (button) {
                    HostStatus.Button.REMOVE ->
                        OutlinedButton(onClick = onRemove, modifier = full) { Text(stringResource(R.string.remove_host)) }
                    // The computer unpaired this phone: its next steps on the card.
                    HostStatus.Button.PAIR_AGAIN ->
                        Button(onClick = onPairAgain, modifier = full) { Text(stringResource(R.string.repair_pairing)) }
                    else -> Button(onClick = onConnect, modifier = full) { Text(connectLabel) }
                }
            }
            if (others.isNotEmpty()) {
                val shortcuts = others.map { button ->
                    val (icon, label, run) = when (button) {
                        // The phone as a remote (T10i): trackpad and keys, no picture.
                        HostStatus.Button.REMOTE -> Triple(LlIcons.Mouse, R.string.remote_button, onRemote)
                        HostStatus.Button.DECK -> Triple(LlIcons.Grid, R.string.card_deck, onDeck)
                        HostStatus.Button.FILES -> Triple(LlIcons.Folder, R.string.card_files, onFiles)
                        else -> Triple(LlIcons.Power, R.string.power_menu, onPower)
                    }
                    Triple(icon, stringResource(label), run)
                }
                val measurer = rememberTextMeasurer()
                val face = MaterialTheme.typography.labelMedium
                val density = LocalDensity.current
                BoxWithConstraints(modifier = Modifier.fillMaxWidth().padding(top = 8.dp, end = 12.dp)) {
                    // In two rows where a word would break in one (Tamil at a large text).
                    val words = shortcuts.flatMap { ChoiceFit.words(it.second) }
                        .map { measurer.measure(it, face).size.width.toFloat() }
                    val across = with(density) {
                        ChoiceFit.perRow(shortcuts.size, maxWidth.toPx(), (SHORTCUT_SIDE * 2).toPx(), words)
                    }
                    Column {
                        shortcuts.chunked(across).forEach { row ->
                            Row {
                                row.forEach { (icon, label, run) -> CardShortcut(icon, label, run, Modifier.weight(1f)) }
                                repeat(across - row.size) { Spacer(Modifier.weight(1f)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** How the computer is reached now, with a dot; without one, that it is not seen on this network. */
@Composable
private fun ReachLine(reach: HostStatus.Part?) {
    val color = if (reach == null) MaterialTheme.colorScheme.outline else MaterialTheme.colorScheme.primary
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).background(color, CircleShape))
        Spacer(Modifier.width(6.dp))
        Text(
            stringResource(
                when (reach) {
                    HostStatus.Part.OnThisNetwork -> R.string.found_on_network
                    HostStatus.Part.OverBluetooth -> R.string.status_bluetooth
                    else -> R.string.status_not_seen
                },
            ),
            style = MaterialTheme.typography.bodyMedium,
            color = if (reach == null) MaterialTheme.colorScheme.onSurfaceVariant else color,
        )
    }
}

/** A shortcut's own room at each side of its name. */
private val SHORTCUT_SIDE = 2.dp

/** What people open most on a computer: an icon over its name, one button for TalkBack. */
@Composable
private fun CardShortcut(icon: LlGlyph, label: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .clip(MaterialTheme.shapes.medium)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = SHORTCUT_SIDE, vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        LlIcon(icon, null, tint = MaterialTheme.colorScheme.primary)
        Spacer(Modifier.height(4.dp))
        // More lines at a large text: the shortcuts share the width evenly.
        Text(label, style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center, maxLines = 3)
    }
}

/** A card menu section's heading (UX2): small, in the accent colour, read as a heading. */
@Composable
private fun CardMenuHeading(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier
            .padding(start = 12.dp, end = 12.dp, top = 8.dp, bottom = 2.dp)
            .semantics { heading() },
    )
}

private fun cardMenuHeading(kind: CardMenu.Kind): Int = when (kind) {
    CardMenu.Kind.COMPUTER -> R.string.card_menu_on_computer
    CardMenu.Kind.PHONE -> R.string.card_menu_from_phone
    CardMenu.Kind.MANAGE -> R.string.card_menu_manage
}

private fun cardMenuLabel(action: CardMenu.Action): Int = when (action) {
    CardMenu.Action.WAKE -> R.string.wake
    CardMenu.Action.PEEK -> R.string.card_peek
    CardMenu.Action.PROGRAMS -> R.string.open_program
    CardMenu.Action.WINDOWS -> R.string.open_windows
    CardMenu.Action.COPIES -> R.string.computer_copies
    CardMenu.Action.SOUND -> R.string.sound_button
    CardMenu.Action.STATE -> R.string.card_state
    CardMenu.Action.COMMAND -> R.string.command_menu
    CardMenu.Action.CAST -> R.string.cast_button
    CardMenu.Action.CAMERA -> R.string.card_show_camera
    CardMenu.Action.SCAN -> R.string.card_scan
    CardMenu.Action.CODES -> R.string.code_scan
    CardMenu.Action.TEXTS -> R.string.saved_texts
    CardMenu.Action.PHONE_SOUND -> R.string.card_phone_sound
    CardMenu.Action.EARLIER_COPY -> R.string.card_send_earlier_copy
    CardMenu.Action.CHECK -> R.string.doctor_title
    CardMenu.Action.WAKE_SETTINGS -> R.string.wake_settings
    CardMenu.Action.ALLOWED -> R.string.card_allowed
    CardMenu.Action.DEVICES -> R.string.card_devices_there
    CardMenu.Action.INTRODUCE -> R.string.card_introduce
    CardMenu.Action.RENAME -> R.string.card_rename
    CardMenu.Action.REMOVE -> R.string.remove_host
}

private fun cardMenuIcon(action: CardMenu.Action): LlGlyph = when (action) {
    CardMenu.Action.WAKE -> LlIcons.Sun
    CardMenu.Action.PEEK -> LlIcons.Eye
    CardMenu.Action.PROGRAMS -> LlIcons.Play
    CardMenu.Action.WINDOWS -> LlIcons.Desktop
    CardMenu.Action.COPIES -> LlIcons.History
    CardMenu.Action.SOUND -> LlIcons.Volume
    CardMenu.Action.STATE -> LlIcons.Info
    CardMenu.Action.COMMAND -> LlIcons.Terminal
    CardMenu.Action.CAST -> LlIcons.Phone
    CardMenu.Action.CAMERA -> LlIcons.Camera
    CardMenu.Action.SCAN -> LlIcons.File
    CardMenu.Action.CODES -> LlIcons.Barcode
    CardMenu.Action.TEXTS -> LlIcons.Keyboard
    CardMenu.Action.PHONE_SOUND -> LlIcons.Music
    CardMenu.Action.EARLIER_COPY -> LlIcons.Clipboard
    CardMenu.Action.CHECK -> LlIcons.Wifi
    CardMenu.Action.WAKE_SETTINGS -> LlIcons.Bolt
    CardMenu.Action.ALLOWED -> LlIcons.Lock
    CardMenu.Action.DEVICES -> LlIcons.Desktop
    CardMenu.Action.INTRODUCE -> LlIcons.Add
    CardMenu.Action.RENAME -> LlIcons.Pen
    CardMenu.Action.REMOVE -> LlIcons.Delete
}

/** The card's small line: [HostStatus]'s parts in words, but for how it is reached ([ReachLine]). */
@Composable
private fun statusLine(parts: List<HostStatus.Part>, now: Long): AnnotatedString {
    val error = MaterialTheme.colorScheme.error
    val words = parts.map { part ->
        when (part) {
            is HostStatus.Part.Address -> part.address
            HostStatus.Part.OnThisNetwork -> stringResource(R.string.found_on_network)
            HostStatus.Part.OverBluetooth -> stringResource(R.string.status_bluetooth)
            HostStatus.Part.Paired -> stringResource(R.string.status_paired)
            HostStatus.Part.NotPaired -> stringResource(R.string.status_not_paired)
            HostStatus.Part.UnpairedByIt -> stringResource(R.string.status_unpaired_by_it)
            HostStatus.Part.OpensAtLaunch -> stringResource(R.string.status_auto)
            is HostStatus.Part.Ports -> stringResource(R.string.host_ports, part.stream, part.control)
            is HostStatus.Part.LastUsed -> when (val ago = HostStatus.ago(part.at, now)) {
                HostStatus.Ago.JustNow -> stringResource(R.string.status_used_just_now)
                is HostStatus.Ago.Minutes -> pluralStringResource(R.plurals.status_used_minutes, ago.n, ago.n)
                is HostStatus.Ago.Hours -> pluralStringResource(R.plurals.status_used_hours, ago.n, ago.n)
                is HostStatus.Ago.Days -> pluralStringResource(R.plurals.status_used_days, ago.n, ago.n)
                HostStatus.Ago.LongAgo -> stringResource(R.string.status_used_long_ago)
            }
        }
    }
    return buildAnnotatedString {
        parts.forEachIndexed { i, part ->
            if (i > 0) append(" · ")
            if (part == HostStatus.Part.UnpairedByIt) {
                withStyle(SpanStyle(color = error)) { append(words[i]) }
            } else {
                append(words[i])
            }
        }
    }
}

/** A computer being woken: whether the phone is on its network, and whether to connect once it answers. */
private data class Waking(val host: HostStore.Host, val atHome: Boolean, val connect: Boolean)

/** How long the phone watches for a woken computer at home, in seconds. */
private const val WAKE_WAIT_HOME_S = 90

/** How long it waits before connecting from outside, where nothing can be seen, in seconds. */
private const val WAKE_WAIT_AWAY_S = 30

/** D1: what is on in Pocketdesk but cannot work, each with its fix. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HealthCard(
    problems: List<HealthProblem>,
    onFix: (HealthProblem) -> Unit,
    onTurnOffControl: () -> Unit,
    /** M1: turn "Stay linked with the screen off" on. */
    onTurnOnStayLinked: () -> Unit,
    /** Pocketdesk's Settings: the download folder, screenshots. */
    onChooseFolder: () -> Unit,
    onOpenSettings: () -> Unit,
    /**
     * V2: Android's battery setting, while it limits Pocketdesk: the
     * reminder card that had it steps aside for a pause said here.
     */
    onAllowBackground: (() -> Unit)?,
    onNotNow: () -> Unit,
) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer),
    ) {
        Column(modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
            Text(
                stringResource(R.string.health_title),
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.onErrorContainer,
            )
            // On the card's own colour: the theme's primary on red read
            // faintly in the dark (AJ2).
            val onCard = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onErrorContainer)
            problems.forEachIndexed { index, problem ->
                // The sentence takes the card's width and its button goes
                // under it: beside it, a long button left the sentence a
                // column a word wide (S2, on the OPPO).
                Text(
                    stringResource(healthText(problem)),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onErrorContainer,
                    modifier = Modifier.fillMaxWidth().padding(top = Space.sm),
                )
                FlowRow(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    // Not now with the last problem's buttons, one row where
                    // they fit, dismissing first (AJ2: on a row of its own it
                    // left the card two rows of single buttons).
                    if (index == problems.lastIndex) {
                        TextButton(onClick = onNotNow, colors = onCard) { Text(stringResource(R.string.health_not_now)) }
                    }
                    val paused = problem == HealthProblem.PAUSED_ANYWAY || problem == HealthProblem.PAUSED_STAY_LINKED_OFF
                    if (paused && onAllowBackground != null) {
                        TextButton(onClick = onAllowBackground, colors = onCard) { Text(stringResource(R.string.bg_allow)) }
                    }
                    when (problem) {
                        HealthProblem.CONTROL_BLOCKED ->
                            TextButton(onClick = onTurnOffControl, colors = onCard) { Text(stringResource(R.string.health_turn_off)) }
                        HealthProblem.DOWNLOAD_FOLDER ->
                            TextButton(onClick = onChooseFolder, colors = onCard) { Text(stringResource(R.string.health_choose)) }
                        HealthProblem.SCREENSHOTS_STOPPED, HealthProblem.CAMERA_STOPPED ->
                            TextButton(onClick = onOpenSettings, colors = onCard) { Text(stringResource(R.string.health_settings)) }
                        HealthProblem.PAUSED_STAY_LINKED_OFF ->
                            TextButton(onClick = onTurnOnStayLinked, colors = onCard) { Text(stringResource(R.string.health_turn_on)) }
                        HealthProblem.PAUSED_ANYWAY ->
                            TextButton(onClick = { onFix(problem) }, colors = onCard) { Text(stringResource(R.string.bg_maker_guide)) }
                        else -> TextButton(onClick = { onFix(problem) }, colors = onCard) { Text(stringResource(R.string.health_fix)) }
                    }
                }
            }
        }
    }
}

private fun healthText(problem: HealthProblem): Int = when (problem) {
    HealthProblem.NOTIFICATION_ACCESS -> R.string.health_notification_access
    HealthProblem.LISTENER_STOPPED -> R.string.health_listener_stopped
    HealthProblem.TEXTS_RECEIVE -> R.string.health_texts_receive
    HealthProblem.TEXTS_SEND -> R.string.health_texts_send
    HealthProblem.CONTACTS -> R.string.health_contacts
    HealthProblem.PHOTOS -> R.string.health_photos
    HealthProblem.SCREENSHOTS_STOPPED -> R.string.health_screenshots_stopped
    HealthProblem.CAMERA_STOPPED -> R.string.health_camera_stopped
    HealthProblem.APP_NOTIFICATIONS -> R.string.health_app_notifications
    HealthProblem.CONTROL_SERVICE -> R.string.health_control_service
    HealthProblem.CONTROL_BLOCKED -> R.string.health_control_blocked
    HealthProblem.DOWNLOAD_FOLDER -> R.string.health_download_folder
    HealthProblem.PAUSED_STAY_LINKED_OFF -> R.string.health_paused_stay_linked_off
    HealthProblem.PAUSED_ANYWAY -> R.string.health_paused_anyway
}

/** T2: Android may stop the features that work in the background. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun BackgroundCard(limit: BackgroundLimit, onAllow: () -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val guide = remember { BackgroundRunning.makerGuide(android.os.Build.MANUFACTURER) }
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
            Text(
                stringResource(
                    if (limit == BackgroundLimit.RESTRICTED) R.string.bg_restricted else R.string.bg_optimized,
                ),
                style = MaterialTheme.typography.titleSmall,
            )
            // UX2: the phone maker's own setting is a link at the end of the
            // sentence, and the card's two answers have the row under it (a
            // link button on a row of its own left a tall empty band beside
            // it; AJ2: on the answers' row, three buttons wrapped).
            val why = stringResource(R.string.bg_why)
            val guideLabel = stringResource(R.string.bg_maker_guide)
            val linkStyle = TextLinkStyles(
                SpanStyle(
                    color = MaterialTheme.colorScheme.primary,
                    fontWeight = FontWeight.Medium,
                    textDecoration = TextDecoration.Underline,
                ),
            )
            Text(
                buildAnnotatedString {
                    append(why)
                    if (guide != null) {
                        append(" ")
                        val open = LinkAnnotation.Clickable("maker-guide", linkStyle) {
                            if (!BackgroundRunning.openGuide(context, guide)) {
                                android.widget.Toast.makeText(context, guide, android.widget.Toast.LENGTH_LONG).show()
                            }
                        }
                        withLink(open) { append(guideLabel) }
                    }
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 2.dp),
            )
            FlowRow(modifier = Modifier.fillMaxWidth().padding(top = 4.dp), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.bg_dont_remind)) }
                TextButton(onClick = onAllow) { Text(stringResource(R.string.bg_allow)) }
            }
        }
    }
}

/** How long the asleep check waits on the internet road (U2: a dial there
 * could take about 30 s, the card waiting all that time). */
private const val INTERNET_CHECK_MS = 10_000L

/**
 * [answersOverInternet], waited on for at most [INTERNET_CHECK_MS]: the dial
 * is a blocking call that cannot be cut short, so it goes on in `scope`, and
 * a link it makes later is kept; the check takes "no answer" meanwhile.
 */
private suspend fun answersOverInternetWithin(
    scope: kotlinx.coroutines.CoroutineScope,
    context: android.content.Context,
    host: HostStore.Host,
): Boolean {
    val dial = scope.async(Dispatchers.IO) { answersOverInternet(context, host) }
    return kotlinx.coroutines.withTimeoutOrNull(INTERNET_CHECK_MS) { dial.await() } ?: false
}

/**
 * Away from home a computer's control port does not answer, though it is
 * awake: with its WAN identity known, try the control link over the
 * internet (T10a) before taking it for asleep. A link that comes up is the
 * session's.
 */
private fun answersOverInternet(context: android.content.Context, host: HostStore.Host): Boolean {
    val wan = HostStore.wanIdentity(context, host.address) ?: return false
    // Asked for now: not held back by failures from before (BB5 review).
    RustCore.retryInternetNow(host.address)
    RustCore.connectToPeer(host.address, host.controlPort, wan)
    return RustCore.controlPeer()?.first == host.address
}
