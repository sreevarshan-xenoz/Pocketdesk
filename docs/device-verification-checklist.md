# Device Verification Checklist

The ordered battery to run against a real phone (arm64, Android 8.0+/API 26, debug APK with the bridge
`.so`) and a real desktop. Work top-to-bottom: later sections assume earlier ones pass. Record failures as
`FAIL: <symptom>` next to the box; each item maps to the commit/feature noted so fixes land in the right
place.

The open items, by where they can run (here, Linux, a SIM, a second phone, away from home, or never on
the owner's box), are in `docs/owed-checks.md`, generated from this file by `scripts/owed_checks.py`: run it
after ticking items, or CI fails.

Several sections are now ticked from real runs (OPPO CPH2359 over LAN and tailnet, 2026-09-22 onward).
What is *not* ticked is not verified, however confident the code looks — and §22 is the standing register
of exactly that, including the one fix that merged without its confirming observation.

## 0. Prerequisites

- Desktop: `cargo run -p pocketdesk-server` (or installed server) on the
      Hyprland machine; FFmpeg + PipeWire + xdg-desktop-portal present.
- Phone: `adb install -r android/app/build/outputs/apk/debug/app-debug.apk`
      (build it first: `cargo ndk` for the bridge `.so`, then `assembleDebug`).
- Both on the same Wi-Fi LAN; phone can reach desktop port 1716 (TCP)
      and the QUIC streaming port (default 50000-range per config).
- Grant the app POST_NOTIFICATIONS when prompted (connect screen).
- Desktop: user in `input` group (uinput + `/dev/input/event*` read for
      privacy mode) — `groups $USER` should show `input`.
- Note which items are Hyprland-specific (window picker, workspace HUD,
      monitor geometry) — retest on a plain session if that's a target.

## 1. Connect + pairing gate (Tier 1 #5, Tier-2 #11b)

- [ ] Enter desktop IP + streaming port + control port → "Connect" opens a session.
- [x] First connection to an unpaired computer: the session's card says it was turned down and offers Pair again, which opens the pairing sheet (the sheet no longer opens by itself). Seen 2026-10-23 on the OPPO (S1).
- [x] "Show PIN on desktop" → desktop pops a notify-send PIN → phone confirms "Paired ✓", button flips to "Paired ✓". (seen 2026-10-23 on the OPPO against a throwaway server (S2): "Show a PIN on the computer" put a Windows toast with the PIN, and that PIN paired the phone.)
- [x] Second connect to same host: no pairing prompt (persisted both sides). (seen 2026-10-23 on the OPPO against a throwaway server (S1): after pairing, Connect opened a session with no prompt.)
- [x] Manual flow: `pocketdesk pair` on desktop → type 6-digit PIN on phone → paired. (2026-10-23 (S1): `pocketdesk pair 482913` on a throwaway server, the PIN typed on the OPPO, paired.)
- [x] Wrong/expired PIN → clear error, retry works. (seen 2026-10-23 on the OPPO against a throwaway server (S2): "Wrong or expired PIN.", then the computer's PIN paired.)
- [ ] With an *unpaired* second phone: control features (clipboard, monitors) must stay locked out.
- [x] QUIC gate (v2 + video): before pairing completes, video must not flow — desktop log shows (2026-10-23 (S1): an unpaired OPPO's session refused, the log saying "session refused: the device is not paired"; after pairing it was taken.)
      "Streaming session rejected: device not paired" (or "Unpaired device … on v2 QUIC") and the
      phone's status chip goes Down; after pairing, video works with no app restart beyond Retry.
- [x] QUIC gate over WAN (iroh): unpaired dial is rejected the same way (desktop log + no frames). (2026-10-25, the runner's `al2-unpaired-road`: the OPPO taken out of a throwaway's paired list, its keys kept, dialing by the internet road: refused at its control link in the server's log ("Refused …'s control connection over the internet"), never linked, no session with frames. An earlier try that reached a session straight was refused at the session's gate, its record `rejected`.)
- [x] A phone unpaired while linked has its connection closed, and links again once paired (BA2). (2026-10-26, the runner's `ba2-unpaired-link-closes` on the OPPO against a throwaway server: the connection closed 2 s after the phone left the trust store, and it linked again once put back; main's server never closed it.)
- [x] A phone unpaired while linked is told it is not paired, and let in again once paired (BB1). (2026-10-26, the runner's `bb1-told-not-paired` on the OPPO against a throwaway server: told 61 s after it left the trust store; put back, let in again and linked; main's build was never told.)
- [x] A computer that told the phone it is not paired gets nothing from it, and the next one goes once it lets the phone in (BB2). (2026-10-26, the runner's `bb2-unpaired-gets-nothing` on the OPPO against a throwaway server: told, a fixture notification never reached the computer and the phone kept the send; put back, the phone looked again within five minutes and the next notification reached the computer.)
- [x] Home says a computer that told the phone it is not paired no longer pairs with it, and Paired once it lets the phone in again (BB3). (2026-10-26, the runner's `bb3-home-says-unpaired` on the OPPO against a throwaway server: told, the card said "No longer paired with this phone"; put back and let in again, it said Paired.)
- [x] A pairing link with no fingerprint that does not pair, or a session to a found computer that ends unpaired, leaves no pin on the phone, so another computer at that address can be paired (BC3). (2026-10-26, the runner's `bc3-unsaved-pin-forgotten` on the OPPO against a throwaway, main's build: a pairing link with no fingerprint and a wrong PIN for the throwaway as localhost connected and was refused, and localhost was not pinned after. The session path is unit-tested.)

## 2. Session shell + video (Tier 1 #5, R2#2, R2#5)

- [x] With "Show connection details" on, the HUD shows fps/kbps/rtt/delay/lost, plus the caption naming what
      the rates and the link figure were measured over (§2d). (Seen 2026-10-23 on the OPPO against a throwaway server (S1): `fps 12`, `kbps 950`, `rtt 23 ms`,
      `delay 18 ms`, `lost 0`, "rates over 2.5 s · rtt median of 8", "WAN · direct".)
- [ ] Video appears within ~1 s of Connect on a LAN session. (where: owner) A throwaway server's LAN port needs
      a firewall rule on this box; through `adb reverse` the phone waits out the LAN dial first, and its
      first picture came 11–14 s after Connect by the internet road.
- [ ] The session's notification (titled "Pocketdesk", with Disconnect) survives Home and a swipe; its Disconnect
      action ends the session. (2026-10-23, S1: posted with its Disconnect action; ColorOS's shade does not show it to
      uiautomator and screenshots are blocked during a session, so the tap is by hand.) (where: by hand)
- [x] Screen off for a minute, then wake: the stream stops with the screen (its surface goes, as it has since the first
      decoder) and comes back by itself. (Seen 2026-10-23 on the OPPO against a throwaway server (S1): a new session 10.9 s after waking, the picture at 16.8 s.)
- [ ] Drop phone far from AP / saturate link → frames stall, then recover; the HUD's `lost` rises but no permanent freeze (gap-driven keyframe request, R2#5). (where: by hand)
      "Drops" means **frames the phone never received** — the holes in the server's per-frame sequence
      numbers, counted where only the client can count them. So a saturated link must move it (the
      desktop's transport task trims its backlog before a stall clears), while a frame that arrives late
      and intact must not: the number can come back down when an out-of-order frame lands, and that is
      correct, not a bug. A decoder that cannot keep up is a different failure and shows as fps below the
      desktop's `src` rate, not here.
- [x] Status chip: kill the server → "Down: <reason>" chip + Retry rebuilds after restarting the server. Seen: "The computer took too long to answer. Make sure it is awake and reachable." with Retry about 45 s after the server stopped; once it was back the session came back by itself, no Retry needed (2026-10-19, A71, throwaway server, by script).
- [x] R4 B1 screencopy backend (desktop-observable): starting a stream on (where: linux)
      Hyprland must NOT raise the portal screen-share grant dialog; server log shows
      "Capture started via backend Screencopy". If instead it shows "Capture backend
      Screencopy unavailable (…); trying next" followed by "Capture started via backend
      Portal", the reason is in the line — that's the fallback working, but note it as a
      finding. `POCKETDESK_SCREENCOPY=0` forces the portal path.
      (2026-10-30, the Linux laptop (Hyprland 0.56, Intel iGPU + NVIDIA dGPU), no phone: the real `StreamingServer` capturing its desktop over loopback QUIC to the real client (`slow_link_session`, 40 s each): four sessions each logged "Screencopy capture: output at (0,0), no portal grant" and "Capture started via backend Screencopy", and no portal or share-picker window appeared in `hyprctl clients` while they ran.)
- [ ] R4 B3 capture_backend config override: set `capture_backend = "portal"` in (where: linux)
      config.toml, restart, start a stream → log shows "Capture started via backend Portal"
      and NO screencopy attempt line (pipeline pinned). With `capture_backend = "screencopy"`
      on a NON-wlroots/portal-only Wayland, the server must fail the session with a
      "Capture backend Screencopy unavailable" error rather than silently falling back to the
      portal (explicit intent surfaces). Omitting the key (or `"auto"`) restores the
      screencopy→portal fallback above. An unknown value (e.g. `"v4l2"`) makes the server
      refuse to start with a TOML parse error.
      (The unknown value seen 2026-10-30 on the Linux laptop with a throwaway server: `capture_backend = "v4l2"` stopped it at start, exit 1, "TOML parse error at line 7, column 19 ... unknown variant `v4l2`, expected one of `auto`, `screencopy`, `portal`, `x11`, `wgc`, `dxgi`". The portal pin and the non-wlroots case not run: the pin raises the share dialog at the laptop's desk.)
- [ ] R4 B1 idle pacing + freshness: keep the desktop static → `src` fps drops to ≤10 (where: linux)
      (damage-driven VFR); move a window → back to target fps within a frame or two, no tearing
      or upside-down frames (YInvert handling).
      (The static half seen 2026-10-30 on the Linux laptop, no phone: with its screen still, the screencopy backend logged "screen static, repeating the last frame each second" and the client received 1.7 to 2.0 fps in every 10 s window of four 40 s sessions. Moving a window, and the picture itself, not checked.)
- [ ] R4 B1 multi-monitor: pick monitor N in the picker → log line "Screencopy capture: output at (where: linux)
      (x,y)" shows that monitor's wl_output origin and frames are its size.
- [x] R4 C1 codec negotiation, default off: connect normally → server log shows
      "Client codec caps negotiated" with `codec=H.264` even on a HEVC-capable phone
      (allow_hevc defaults false); video unaffected.
      (2026-10-24, the OPPO, which announces HEVC, over the internet road against a throwaway server:
      `codec=H.264` by default; the runner's `x3-codec`.)
- [ ] R4 C1 forced HEVC round-trip: `allow_hevc = true` in config.toml, restart server,
      reconnect → log shows `codec=H.265 (HEVC)`; phone decodes (sniffed `video/hevc`)
      with video within ~1 s and input still mapped. A pre-C1 phone build (no caps
      stream) must still get H.264.
      (The log part seen 2026-10-24 by `x3-codec`, the session up 8 s later; the decode not checked.)
- [x] R4 C1 HEVC + window crop: pick a window during a HEVC session → encoder rebuild at (2026-10-25, the OPPO by the internet road against a throwaway server with `allow_hevc`, the runner's `ae1-crop-hevc`, the window picked by position from the phone's picker: cropped to 1395x786, rebuilt at 1395x786 H.265 (HEVC), the session up; back to the whole desktop, 2560x1440 H.265 (HEVC), the session up. Twice.)
      window size keeps HEVC and the phone reconfigures on size change without codec change.
- [x] R4 C2 startup ladder (desktop-observable): on a box where hardware encoding is broken
      (e.g. force `hardware_encoder = "nvenc"` here — this box's NVIDIA driver predates FFmpeg 9
      NVENC, so the sidecar dies), start a session → server log shows "Hardware encoder unavailable
      (…); falling back to software (C2)" and video still appears within ~2 s on x264.
      (2026-10-30, the Linux laptop (Hyprland 0.56, Intel iGPU + NVIDIA dGPU), no phone: the real `StreamingServer` capturing its desktop over loopback QUIC to the real client (`slow_link_session`, 40 s each). NVENC is no longer picked there ("NVENC compiled into FFmpeg but driver rejects it"), so the broken rung was VAAPI, twice: pointed at the NVIDIA node (`POCKETDESK_VAAPI_DEVICE`), the in-process encoder failed ("No usable encoding profile found"), the sidecar died at startup, and "VAAPI ladder exhausted (FFmpeg encoder closed stdout during startup); falling back to software (C2)" came 0.3 s after the probe, then "Video encoder: in-process FFmpeg (software)"; and with `POCKETDESK_FAIL_ENCODERS=nvenc,vaapi,qsv,amf,mf` the same fallback 3 ms after the probe. Frames reached the client in the first 10 s window both times and the 40 s session held.)
- [ ] R4 C2 mid-session encoder kill (HEVC session): during a live `codec=H.265` session,
      `pkill -f 'ffmpeg .*vaapi'` (or kill the encoder child seen in `pstree` of the server) →
      log shows "Rebuilt encoder on software rung (C2)", video resuming within ~2 s and the phone
      toasts "Desktop switched encoder — now H.264" (MediaCodec swap re-sniffed from the first
      software IDR).
- [x] R4 C2 mid-session stall, same-codec: force the supervisor on an H.264 session (kill its
      sidecar child) → video recovers on software x264 with NO phone toast (identical bitstream —
      the server log line is the only signal; that is expected). (seen 2026-10-23 on the OPPO against a throwaway server (S2): the throwaway server's NVENC sidecar killed mid-session, "Rebuilt encoder on software rung (C2) reason=\"repeated encode failures\"", the picture back.)
- [x] R4 C2 bottom rung exhausted: with software already live, keep killing encoders until the
      log shows "Encoder bottom rung exhausted; ending session" → stream goes Down cleanly
      (status chip + Retry works), never a silent infinite stall. (seen 2026-10-23 on the OPPO against a throwaway server (S2): the software sidecar killed too, "Encoder unrecoverable after 90 failures; ending session" (today's words), and Retry opened a new session on NVENC; on a still screen the phone's 10 s stall watch ends it first and reconnects by itself.)
- [x] R4 C2 crop stability: during a software-fallback session, pick/clear a window crop →
      encoder rebuild must NOT re-log the hardware fallback (sticky `encoder_preferred` — a
      rebuild must not re-probe the dead hardware).
      (2026-10-25, the runner's `am1-sticky-software` on the OPPO: a throwaway whose hardware rungs all fail as they open (`POCKETDESK_FAIL_ENCODERS`, a test seam) fell back to software at the session's start, once; a crop to a 1395x786 window and back rebuilt the encoder with no hardware rung tried again, the session up, its record's encoder the software sidecar.)
- [ ] R4 C3 NVENC power pin (**NVIDIA hardware only — skip on non-NVIDIA boxes**): start an NVENC session (server log "Video encoder sidecar" on `h264_nvenc`/`hevc_nvenc`) → server log "pinned NVENC GPU 0 graphics clock to N MHz"; `nvidia-smi -q -d CLOCK -i 0` shows the graphics clock held at its max. End the session → log "restored NVENC GPU 0 to default clock management" and `nvidia-smi -q -d CLOCK` shows clocks back under adaptive management. On an unprivileged desktop the pin self-declines (log "clock lock refused ... running unpinned") and no reset is issued. (where: linux)
      (Not runnable on the Linux laptop as of 2026-10-30: its NVIDIA card is on nouveau, so there is no NVENC and no `nvidia-smi`.)

## 2c. In-process VAAPI encode (R4 C4) — desktop/box-observable, no device needed

Note: there is **no `hardware_encoder` key in config.toml yet** — the streaming server constructs
`StreamingConfig` with `HardwareEncoder::Auto` (`streamer.rs`), which `VideoEncoder::new` resolves via
`resolve_encoder(Auto, probe_encoders())`. So on a live session the exact rung is whatever Auto picks;
the deterministic C4 proof on the host is the unit test below, and the desktop-observable checks are the
backend log line + the `POCKETDESK_VAAPI_DEVICE` override (honoured by both the in-process and sidecar
paths regardless of the config knob). Forcing a *specific* encoder end-to-end is a known future knob,
not part of C4.

- [x] R4 C4 host proof (no phone): `cargo test -p pocketdesk-core --lib encoder_vaapi` →  (where: linux)
      `test_vaapi_encode_roundtrip` encodes 40 real frames through `h264_vaapi` on this box's Intel
      iHD node and asserts Annex-B packets + ≥1 keyframe (self-skips green where no VA node exists).
      (2026-10-30 on the Linux laptop, release build: 5 passed, `test_vaapi_encode_roundtrip` among them, with no "skipping" line, so it encoded.)
- [x] R4 C4 device-node selection: on the hybrid Intel+NVIDIA box the probe must land on the (where: linux)
      VA-capable node, NOT the hardcoded NVIDIA `renderD128` — `POCKETDESK_VAAPI_DEVICE=/dev/dri/renderD129`
      starts a session → server log "Video encoder: in-process VAAPI (h264_vaapi) on /dev/dri/renderD129"
      and **no `ffmpeg` sidecar child** is spawned for the vaapi path (`pstree` of the server). Point the
      override at a VA-less node (e.g. `/dev/dri/renderD128`) → it degrades to sidecar-then-software (C2),
      never hangs.
      (2026-10-30, the Linux laptop (Hyprland 0.56, Intel iGPU + NVIDIA dGPU), no phone: the real `StreamingServer` capturing its desktop over loopback QUIC to the real client (`slow_link_session`, 40 s each). The node numbers had swapped: there `renderD128` is the Intel card (i915) and `renderD129` the NVIDIA one (nouveau). With no override the probe opened `renderD128` and logged "Video encoder: in-process VAAPI (h264_vaapi) on /dev/dri/renderD128", as it did with the override set to it, and no "FFmpeg encoder process spawned" line followed; set to the NVIDIA node it went in-process, then sidecar, then software within 0.3 s and the session ran its 40 s. So the probe follows the VA-capable node whatever its number.)
- [ ] R4 C4 quality (needs a phone): a VAAPI-encoded session decodes with correct color (no NV12 chroma (where: linux)
      shift) and the GOP (fps×2) keyframe lets first-frame render land within ~2 s.

## 2a. Desktop-side session visibility + kick (R4 D2)

- [x] Consent notice: first phone connect → desktop shows a "Pocketdesk: a device is
      streaming this desktop" notification with device id + LAN/WAN + peer (headless: the same
      line appears in the server log instead). (seen 2026-10-23 on the OPPO against a throwaway server (S1): a Windows toast for each session, the reconnect after waking included, read back from Windows' notification store.)
- [x] `pocketdesk status` during the session → tailscale output plus a "Streaming sessions
      (live):" line (short device id, transport, peer, up-seconds). With no session: "none live".
      Found: on a computer without Tailscale it stopped at "tailscale status failed" and listed
      nothing; fixed, it now says "Tailscale: not running (it is optional)" and lists the session (2026-10-19, A71, throwaway server, by script).
- [x] `pocketdesk kick <id-prefix>` (≥6 chars, or full id, or peer IP) → phone shows the Down
      status chip within ~2 s and the status line disappears; other sessions are untouched.
      By an 8-character prefix: gone in 2 s, the phone saying "The connection to the computer
      dropped…" with Retry, which opened a new session (2026-10-19, A71, throwaway server, by script) (one phone, so "other sessions" untried).
- [x] `pocketdesk kick all` ends every live session at once (2026-10-19, A71, throwaway server, by script).
- [x] kick with no running server → "no running Pocketdesk server to kick through", nothing
      written; a bogus target logs "kick: no live session matched" and the live session survives.
      Now worded "no running Pocketdesk server to end sessions through"; nothing in `kicks/` (2026-10-19, A71, throwaway server, by script).
- [x] Stale request safety: with no daemon running, hand-write `$XDG_STATE_HOME/pocketdesk/kick`
      (`all\n<unix-secs older than 60s>`), start the daemon, connect a phone → the session must
      NOT be killed (the expired request is dropped with a warn on first tick). Done with a request
      file in `kicks/` (since N7, one file each) two minutes old: taken, and the session held (2026-10-19, A71, throwaway server, by script).
- [x] Phone disconnect (normal Exit) → status line goes away within ~2 s; no leftover session in
      `live_sessions.json` (registry deregisters on pipeline exit) (2026-10-19, A71, throwaway server, by script).

## 2b. Compositor-true latency read (R4 E3)

- [ ] Sanity: on-LAN idle desktop → HUD `delay` (the e2e estimate) should sit in the low tens of ms and track the
      `rtt` chip sensibly (e2e ≈ capture age + rtt/2); heavy desktop motion → `delay` rises
      (encoder/queue age grows), never reads 0 once video is flowing.
      (2026-10-26, the runner's `au2-hud-delay` on the OPPO by the internet road, an idle desktop: delay
      16 to 19 ms against an rtt of 6 to 7 ms in four runs, never equal to it. On an idle desktop the
      frames are the capture's repeats, so this is their encode and queue, not the compositor's age. The
      LAN and heavy motion still owed: no LAN session runs through adb, and motion would need input on
      this computer.)
- [ ] The old bug-shape check: `delay` must NOT equal `rtt` while frames are under load (it used
      to be a literal RTT proxy).
- [ ] Cross-check (eyes, optional): point the phone camera at the desktop with an on-screen
      clock/stopwatch — the phone's rendered image lags the physical panel by roughly the HUD
      `delay` figure (± the phone's own present latency, which the probe can't see).
- [ ] WAN session: `delay` should ≈ rtt/2 higher than a LAN session on the same desktop motion
      (the network-leg term is RTT/2 by construction).

## 2d. Rate and link basis (roadmap 2056)

The HUD's fps/kbps are now diffs over the newest 3 s of received video and its `rtt` is the median of
the session's last ≤8 one-second polls; a caption under the numbers names both, and a figure whose basis
is still filling in is dimmed. What to confirm on a real phone:

- [ ] Right after connect: the caption starts at something like `rates over 0.5 s · rtt not measured yet` and
      reaches `rates over 3.0 s · rtt median of 8` within ~8 s; fps/kbps are dim until the caption says
      ~2.5 s or more, and `rtt` is dim until its first poll (~1 s). A number that arrives already bright
      means the basis is not being reported.
      (2026-10-24, the OPPO over the internet road, the caption only: `rates over 1.0 s · rtt not measured
      yet` at 3.5 s, `rates over 2.6 s · rtt median of 6` at 18.5 s. The first poll came ~14 s in, as the
      connect itself took that long by the internet road; the 8 s and the dimming still owed on the LAN.)
- [ ] The stall check this replaces: freeze the desktop's output (sleep the display, or `SIGSTOP` the (where: linux)
      server) → HUD `fps` and `kbps` must reach 0 within ~3 s and stay there, with the caption still
      naming a real span. Under the old lifetime average this was the bug: a dead link read healthy for
      minutes. Resume → the rates recover within ~3 s, not within a session's worth of averaging.
- [x] Basis reset: end the session and reconnect to the same (or a different) desktop → the caption must
      come back up from a small span and `rtt median of 1`, never showing a figure or a sample count
      carried over from the session that just died.
      (2026-10-24, the OPPO over the internet road against a throwaway server, read from UI dumps: it
      failed first, the new session's caption reading `rtt median of 8` for its first ~10 s while the
      connect went home then by the internet road (V7); with the fix it started at `rates over 1.0 s ·
      rtt not measured yet` and counted up from the new session's own polls.)
- [x] Portrait legibility: the caption is one line of 10 sp monospace; in portrait on a narrow phone it
      must not wrap into a single-character column the way the six metric chips did before they became a
      `FlowRow`, and must not be clipped by the HUD panel's padding.
      (2026-10-24, the OPPO in portrait over the internet road: the caption one line, 48 px tall by 664 wide, read from a UI dump.)
- [ ] Optional cross-check: while the caption reads `rates over 3.0 s`, `pocketdesk sessions` for the same
      session should report a mean kbps within the same order of magnitude — the session record averages
      over the whole session, the HUD does not, and a large disagreement is a measurement bug in one of
      them.

## 3. Input paths (R2#4, Tier 1 #2)

- [x] Direct-touch: tap lands at the touched point. **Verified 2026-09-22 on OPPO CPH2359 → Hyprland:** taps map pixel-exact through the letterbox (phone (540,1230) → cursor (768,432) = desktop center). Under Wayland the injector uses uinput (enigo/XTEST is inert on Hyprland): motion rides the "Pocketdesk Virtual Abs Pointer" device (ABS_X/ABS_Y + BTN_LEFT, created eagerly at startup so the first tap is not lost); keyboard/relative ride "Pocketdesk Virtual Input".
- [ ] ...and a tap is actually a **click** (roadmap 2061, re-verify 2026-09-24). The 2026-09-22 note above (where: linux)
      claimed "click (BTN_LEFT) lands", but the code that ran sent absolute motion plus a left *release* and
      never a press — so that half was either an inference or a window reacting to something else. A tap
      must now put `BTN_LEFT` down (value 1) and up (value 0) at the touched point: check with `evtest` on
      the abs-pointer device rather than by whether a window happened to react.
- [ ] Drag (roadmap 2061, shipped 2026-09-24, device-unverified): start a slow drag-select across desktop text — `evtest` should show the pointer warp to the touched point, `BTN_LEFT 1`, moving `ABS_X/ABS_Y` while held, `BTN_LEFT 0` on lift, and the selection must follow the finger (before this change a drag was motion-with-button-up: nothing began, and the release landed on a button that was never pressed). Then the leak check: begin a one-finger drag and add a second finger mid-drag (pinch) — the button must still come up, and the desktop must not be left dragging. Note there is no server-side safety net for a lost release packet yet (roadmap 2272): a session that dies mid-drag leaves `BTN_LEFT` held on the uinput device until the next release. (where: linux)
- [ ] Trackpad mode: pointer moves without jumping to touch point; tap = click; two-finger = scroll. (where: owner)
- [ ] Mode toggle switches behavior live, no session restart. (where: owner)
- [ ] Keyboard: type letters/digits/modifiers via on-screen shortcuts + remote input — check against `evtest`: Super, Alt+Tab, Ctrl+Alt+Del, PrtSc, Esc, Super+1..9 work (ShortcutBar). (Esc tap verified 2026-09-22; this box binds workspace cycling to Super+Tab, so the bar's Alt+Tab is config-dependent, not a pipeline failure.) (where: linux)
- [ ] The same keyboard list **run twice, once per injection backend** (roadmap 2057-2060). Under (where: linux)
      Wayland the server prefers uinput and emits the evdev code the phone sent, so nothing is
      translated; the enigo/X11 rung is the one that has to name every key, and it is the rung a
      machine without `/dev/uinput` access lands on. Read which one is live from the server log
      ("using uinput" vs "using enigo"), then re-run the list with the other by starting the server
      as a user who cannot open `/dev/uinput`. Symbols matter most here: `- = [ ] ; ' \` , . /` and
      the dialpad `*`/`+` were refused outright on that rung before the table was completed.
- [ ] holdKey/repeat (e.g. hold an arrow key) behaves. (where: owner)
- [ ] R4 D1 view-only: with the "View-only" switch on in the session menu, EVERY remote input goes dead on the
      desktop (taps, shortcuts, workspace chips) while video, the HUD, clipboard sync and the screen and window
      pickers keep working; switched off, input is restored without a reconnect; on across a screen switch, input
      stays blocked through the rebuild. (where: owner)
- [x] The view-only switch logs "View-only mode changed" (enabled=true, then false), and a screen switch's new session
      logs it again while it is on. (Seen 2026-10-23 on the OPPO against a throwaway server (S1).)

## 4. Zoom + display mapping (Tier 1 #6, R3#7)

- [ ] Pinch-zoom in direct-touch mode pans/clamps correctly; taps still land on the visible desktop point while zoomed. (where: owner)
- [ ] Trackpad mode: two-finger still scrolls remotely (no zoom capture). (where: owner)
- [ ] Letterbox: on a phone/desktop aspect mismatch, taps map through the letterbox offset (no systematic tap drift). (where: owner)

## 5. Window + monitor streaming (R3#7, Tier-2 #10)

- [ ] Window picker lists Hyprland windows with title/class/workspace/size + "focused" marker. (where: linux)
- [ ] Picking a window: video re-encodes at window size (encoder rebuild), crop tracks the window, taps map to desktop coords via the screen box. (where: linux)
- [ ] Moving the window mid-session: crop follows only after re-pick (known limitation — crop is static rect). (where: linux)
- [ ] "Whole desktop" clears the crop. (where: linux)
- [ ] R4 B2 (Hyprland): pick a window → server log shows "Streaming compositor-cropped window frames"; partly-occluded window streams correctly (occluder NOT in the video), and only the window's pixels are encoded. (where: linux)
- [ ] R4 B2: close the streamed window mid-session → stream keeps running on full-output frames with software crop (warn log "did not stage"; no session drop). (where: linux)
- [x] R4 B2 (non-Hyprland wlroots, no export global): window pick still works via software crop exactly as pre-B2. (2026-12-27, a throwaway headless Sway 1.9 and a stand-in phone: the crop alone in the picture at its size, the stream going on after the window closed, the whole screen back when cleared.)
- [ ] Monitor picker lists monitors via xcap; selecting index N streams that monitor's region; reconnect persists the choice per host.
- [x] Mid-session monitor switch tears down + rebuilds cleanly (no zombie session — bridge "already active" path). (seen 2026-10-23 on the OPPO against a throwaway server (S1): switching between two screens ended the old session and started one at the new screen's size each time, its picture back.)

## 6. Workspace HUD + battery (R3#8, Tier-2 #11a)

- [ ] Workspace chips appear under StatsHud; open/close/focus a window on desktop → HUD updates within ~4 s. (where: linux)
- [ ] Tap a chip ≤9 → Super+N injected → workspace switches. (where: linux)
- [ ] R4 E1: a row of window chips (title/class) shows under the workspace chips on a Hyprland session; tap one → video re-encodes cropped to that window (same as the picker), the tapped chip goes solid/highlighted. (where: linux)
- [ ] R4 E1: re-tap the highlighted window chip → crop clears back to whole-desktop (monitor) view; a *different* window chip tap switches the crop directly. (where: linux)
- [ ] Roadmap 2066 (needs a second output or a hotplug-capable desktop): with the HUD open, unplug/replug a monitor → server log shows `Hyprland output changed, refreshing compositor state` within a second of the event (not up to 4 s) → HUD chips and window-crop geometry re-layout immediately. Never observed here: this box has one built-in output and Hyprland's socket1 write dispatchers are broken upstream, so no fake hotplug exists. (where: linux)
- [ ] Battery chip shows desktop percentage + charging state; matches `upower`.

## 7. Clipboard + files (Tier 1 #4)

- [x] Copy on phone → desktop clipboard updated within ~4 s; copy on desktop → phone receives. (seen 2026-10-23 on the OPPO against a throwaway server (S1), with the fix in #280: the computer's copy pasted on the phone during a session; the phone's copy on the computer 2.5 s after the app came back. Before the fix the throwaway server answered from this computer's real clipboard.)
- [x] No echo loop (toggle sync off/on, paste both ways repeatedly). (2026-10-24, one way: the runner's `z1-echo` in a session over the internet road, a copy made on the throwaway's stand-in clipboard was sent to the OPPO once (the server's new "Clipboard sent to" line) and not sent back in the next 20 s, the computer's copy kept; with AA1's line the phone also said it took it.)
- [ ] The same from the phone's side, and with the sync turned off and on: it needs the phone's Copies by themselves (Pocketdesk control).
- [x] History sheet: 20 entries survive app restart; pick restores local + pushes. (seen 2026-10-23 on the OPPO against a throwaway server (S1): 20 entries kept across a force-stop and a reboot; a pick put the entry on the computer at once.)
- [x] Share text to the app from any Android app → lands in desktop clipboard, toast "Sent to clipboard." (seen 2026-10-23 on the OPPO against a throwaway server (S1): a text shared into the app on the computer in 2.5 s; the toast is not visible to uiautomator.)
- [x] Share a file (EXTRA_STREAM) → appears in the desktop's Downloads folder. The desktop connects to the phone and presents the one-time key from the request; the phone serves the bytes only then. Verified on 2026-10-13 against the Windows host over LAN: 300,000 and 1,500,000 bytes with matching MD5, a second share of the same name saved as `name (1).ext`, the Mark of the Web on the received file, no `.part` left behind. Before this the phone and the server both listened and neither connected, so no file share had ever completed. It needs the TCP control channel on a LAN address; not over `adb reverse` (the desktop would dial itself), and not over the v2 channel or WAN.
- [x] Reboot phone → history + saved hosts survive. (seen 2026-10-23 on the OPPO against a throwaway server (S1): after a reboot the 20 entries and the saved computer were there.)

- [x] "Note to computer" in the phone's share sheet adds the text, with the time, to the notes file picked on the computer; with none picked, or the phone's "Add to my notes" off, the phone says why (BF4). (2026-10-27, the runner's `bf4-note-to-computer` on the OPPO against a throwaway, BF4's build: refused at once with the permission off, asked to pick a file with none, and with the throwaway's own file the line was added under its date and time.)

## 8. Notifications + find-my-device (R3#11c, Tier-2 #11)

- [ ] `notify-send -a Test "Hi" "body"` on desktop → phone notification appears (channel "Desktop notifications"). Tried on the Azure VM (Xvfb, `dunst` as the daemon, 2026-10-24): the server's monitor started (dbus-monitor) and `notify-send` succeeded, but the phone showed nothing: outside a session, as it should (the phone shows the computer's notifications only in a session's screen), and the session tried with it did not start, so the item stays open.
- [ ] Inline reply from the shade → desktop `replies.log` records it, text on desktop clipboard, confirmation popup; originating notification disappears. (where: linux)
- [ ] "Ring PC" → desktop plays sound 30 s (pw-play/paplay path; silent no-op is FAIL here since desktop has audio). (where: by hand)
- [x] Desktop pushes findmydevice ring → phone alarm loops at max volume 30 s (phone in alarm-volume >0; check DoNotDisturb doesn't block USAGE_ALARM). (2026-10-23 (P11, Q1's `p11-ring`): `pocketdesk ring` rang the OPPO 30 s at its alarm volume (no longer the maximum since N4), with the alarm vibration and the torch.)
- [x] `pocketdesk done -- <command>` tells the phone when the command ends, with no session open: a notification with how it ended, how long it took and its last lines, under "Alerts from the computer" (BF1). (2026-10-27, the runner's `bf1-done-tells-the-phone` on the OPPO against a throwaway, BF1's build: a command that exited 3 kept its code, and the phone showed "Failed (3)" with the title given and the command's last line. It found the computer's notifications were dropped by the phone outside a session and refused on Android 14; both fixed in BF1.)
- [x] `pocketdesk ask` puts a question to the phone with no session open, and waits on its answer: No at a tap, Yes only behind the phone's lock (BF3). (2026-10-27, the runner's `bf3-ask` on the OPPO against a throwaway, BF3's build, the phone's Ask permission turned on for it: the question came as a notification, Yes was refused for want of a screen lock and said why, and No ended the command with exit 1 and `no`.)
- [ ] Yes to `pocketdesk ask` behind a real fingerprint or screen lock ends the command with 0 and `yes`; a cancelled prompt sends nothing; a question turned on its side mid-prompt keeps its Yes (BF3). (where: by hand)

## 8a. Control-channel versioning (R4 D4)

- [ ] Reply still works end-to-end after the `kdeconnect.notification-reply` → (where: linux)
      `kdeconnect.pocketdesk.notification_reply` rename (desktop-side check): reply from the phone
      shade → `replies.log` records it + confirmation popup (the server only matches the new type
      now, so an old client build's reply would silently no-op — both ends must be from this build).
- [ ] `llVersion` tag is present on our extension packets only: capture the control-channel line
      (e.g. `journalctl`/strace the JSON, or a debug log of `to_wire` output) — a
      `kdeconnect.pocketdesk.privacy`/`.audio`/`.state` packet carries `"llVersion":1`; a native
      `kdeconnect.identity`/`kdeconnect.pair`/`kdeconnect.clipboard` packet does NOT.
- [ ] Forward-compat: hand-inject a `kdeconnect.pocketdesk.privacy` line with an extra unknown
      top-level field and an unknown body key → server still parses and acts (unknown fields ignored).

## 9. Privacy mode + lock (Tier-3 #15, R4 E4)

- [ ] "Privacy: on" → physical keyboard/mouse on desktop stop responding (`evtest`: grabs held), while phone input still flows. (where: linux)
- [ ] Compositor shield (R4 E4, Hyprland/wlroots): the same "Privacy: on" also paints a full-perimeter red frame on every monitor within ~1 s; the desktop centre stays visible and interactive from the phone (the ring is `KeyboardInteractivity::None`, click-through). Desktop log shows "privacy: layer-shell privacy shield engaged". (where: linux)
- [ ] Leave session with privacy on → release happens (phone app exit); also verify 10-min TTL auto-release by force-killing the phone app mid-grab. (where: linux)
- [ ] Shield tears down with the grab: "Privacy: off" → the red frame disappears immediately; force-killing the phone app mid-grab → frame gone after the TTL auto-release. (where: linux)
- [ ] Non-wlroots desktop (GNOME/KDE/X11, or `POCKETDESK_SCREENCOPY=0` headless): no shield is attempted — grab still works, no crash, no "shield engaged" log line. (where: linux)
- [ ] "Lock PC" / session-notification "Lock desktop" → screen locks (loginctl path).
- [ ] Without `input` group: clean error, no crash. (where: linux)
      (2026-12-28, only where there is no `/dev/input` at all, a container: the phone was told "no grabbable input devices (check /dev/input permissions)", and the server went on. Devices that are there and may not be opened are owed.)

## 10. Audio control (Tier-3 #16)

- [ ] Audio sheet opens with volume %, mute state, sink list (matches `wpctl status`).
- [ ] Slider → desktop volume changes on release; mute switch works; selecting a sink routes default output (verify with `wpctl inspect` + real playback).

## 10a. Phone mic share (R4 E2)

- [x] "Mic: off" tap → RECORD_AUDIO permission dialog; denying it toasts "Microphone permission denied" and the toggle stays off. (2026-10-25, the runner's `af3-mic-refused`, once: Phone mic share asked, Don't allow left the switch off and the permission not granted. The toast cannot be read by uiautomator. The OPPO's permission now carries that one refusal (USER_SET; the shell may not clear it): it still asks next time, and the check SKIPs.)
- [ ] Granting it → button reads "Mic: on" (amber) and the desktop gains a source: `pactl list short sources | grep pocketdesk_mic` (or pavucontrol → Recording). (where: linux) Half checked 2026-12-27 (a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: the source is listed and two programs record its tone at once; the button is left).
- [x] Speaking moves the pavucontrol input meter for "Pocketdesk Mic"; `pw-record --target pocketdesk_mic /tmp/mic.wav` captures audible speech (play it back). (where: linux) (2026-12-27, PipeWire 1.0.5: a stand-in phone's 660 Hz tone was recorded as 660 Hz, by two programs at once. Before that day it was always silent.)
- [ ] "Mic: on" tap → source disappears immediately, and is back at the next "Mic: off" tap, however often. (where: linux) Half checked 2026-12-27 (a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: off and on again, twice, and back within 5 s of a PipeWire restart; the button is left).
- [ ] View-only latched → mic keeps flowing (it is session media, not injected input); input is still dropped. (where: linux)
- [ ] Exit the session while mic is on → source disappears (release-on-dispose); force-killing the phone app → source gone within the QUIC idle timeout (~45 s). (where: linux) Half checked 2026-12-27 (a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: gone as the session ends; the killed app is left).
- [ ] Screen off / PiP while mic is on (Android 14+): audio keeps flowing — the FGS carries the microphone type (logcat: no SecurityException, no silent AudioRecord). (where: linux)
- [ ] WAN (relayed or direct) session: the same checks pass over the iroh path. (where: linux)

## 11. WAN over iroh (R1)

- [ ] On same LAN: identity cached (logcat), status shows LAN. (where: owner)
- [ ] Phone on LTE (Wi-Fi off): dial from cached identity succeeds → badge shows "WAN · punching…" then settles to "WAN · direct" or "WAN · relayed — trying direct…", video + input + keyframe-on-gap all work through relays (R4 A1). (where: sim)
- [ ] Desktop reconnects (restart server) → identity re-announced within 30 s, phone re-dials.
- [ ] Hole punching through a real NAT (relay-free if possible): check `directAddrs` paths get used. (where: away)
- [ ] After both a LAN and a WAN session: `pocketdesk sessions` shows one line per session with distinct `outcome=` (`lan_direct` vs `wan_punched`/`wan_relayed`), plausible `rtt_ms`/`kbps`, and `dev=` = the paired deviceId. (where: owner)
- [x] Tail latency (roadmap 2141-2146): the same lines carry `enc_n`/`enc_p50`/`enc_p90`/`enc_p95`/`enc_p99`/`enc_max` and the matching `rtt_*` set. `enc_n` counts frames the encoder actually produced a packet for, so it must be non-zero and of the same order as fps × session duration — a large shortfall is its own finding (frames dropped upstream, or a path that never samples). `enc_p50` must sit near the typical frame time for the encoder rung in use (the log line names the backend at session start), and a deliberate stall — crop to a window, or unplug/replug Wi-Fi mid-session — has to move `enc_max` or `rtt_max` above `enc_p50`/`rtt_p50`. **A line with no `enc_*` at all means the sampling was never wired to the live pipeline: that is a bug, not a healthy session.** (seen 2026-10-23 on the OPPO against a throwaway server (S1) on a punched WAN session: `enc_n` 89 for 8 s at about 12 fps, `enc_p50` 8 ms on the NVENC sidecar, the `rtt_*` set present; the stall's effect is its own line below.)
- [x] A deliberate stall (crop to a window, or Wi-Fi off and on mid-session) moves `enc_max` or `rtt_max` above their p50. (2026-10-25: not by the session's record. Its encode tail times `encode_frame` alone, so a crop's rebuild never reaches `enc_*`, and `rtt_*` is sampled every 5 s apart from the crops; `max` sits above `p50` with no crop at all. Owed by another reading, such as the HUD's during the crop.) *Then (AH2, 2026-10-25): the record now times the encoder's rebuilds apart from its frames (`rebuild_*`), and twelve crops showed there: 19 rebuilds, p50 about 400 ms, max 413–573 ms, against an encode p50 of 10 ms. The stall is seen there, not in `enc_*` or `rtt_*`, by design.*
- [x] Device-reported tails (roadmap 2143-2146, the phone's half of the chain): the same lines must carry `dec_*`, `rnd_*` and `e2e_*` plus `phone_rtt`/`phone_lost`. `dec_n` counts frames the decoder actually rendered, so it has to track `enc_n` within the loss the link imposed (a `dec_n` far below `enc_n` is dropped-or-stalled frames, not a telemetry bug), `dec_p50` must be single-digit ms on a hardware rung and grow when the desktop is cropped to a bigger window, and `e2e_p50` must sit near the HUD's e2e figure for the same session. `rnd_p50` is the rendered-frame interval, so it should be near 1000/fps ms and must jump when the bitrate clamp or a preset slows the link. On a session that never delivered video (rejected, or killed before the first frame) `dec_*`/`rnd_*` are legitimately absent — that is the "nobody measured" case, and `key=0` in their place would be a bug. **The server side of this path is already proven without a phone: `cargo test -p pocketdesk-server --test session_record -- --ignored --nocapture` drives a real capture→encode→send→receive session over loopback and asserts the record carries all of these tails; what remains device-only is that `H264Decoder.kt` feeds `dec_*`/`rnd_*` with real MediaCodec timings rather than the numbers the test injects.** (seen 2026-10-23 on the OPPO against a throwaway server (S1): `dec_p50` 4 ms on NVENC, `rnd_p50` 81 ms at about 12 fps, `e2e_p50` 20 ms against the HUD's 18-19 ms, `phone_rtt`/`phone_lost` present; a 5 s session that sent video carried `e2e_*` but no `dec_*` (shorter than the phone's batch); the crop and preset effects are their own line below.)
- [ ] `dec_*` grows when the desktop is cropped to a bigger window, and `rnd_p50` jumps when the bitrate clamp or a preset slows the link.
- [x] Transport exposure (roadmap 2151-2158): every line from a session that lasted longer than the 5 s sampler must carry `lost_pk`/`lost_b`/`dgrams`/`tx_b`/`path_chg`/`relayed_s`, and `cong_ev`/`cwnd_pk`/`mtu`/`black` **on either transport**: quinn exposes them on the connection, and the iroh arm reads them off the *selected* path (`Connection::paths()`), so a WAN session riding a punched direct path reports the same set. A WAN line missing them is no longer the expected shape — the earlier "iroh drops the per-path values" claim was read off its connection-level aggregate, which really does discard them — and the only legitimate reason for a gap now is a snapshot taken with no selected path, which is why the field is `Option` and never a `0` pretending to be a measurement. `mtu` must be ≥ 1200 (quinn's `INITIAL_MTU`) and may climb as PLPMTUD probes pay off; `cwnd_pk` must be non-zero on any session that sent video. Walk between Wi-Fi bands, or kick the phone onto cellular mid-session, and `path_chg` has to count it; start a relayed WAN session and `relayed_s` must be non-zero with `outcome=wan_punched` if punching eventually won. (seen 2026-10-23 on the OPPO against a throwaway server (S1) on a punched WAN session: `lost_pk`, `dgrams`, `tx_b`, `path_chg`, `relayed_s`, `cong_ev`, `cwnd_pk`, `mtu` 1452 and `black` all present; moving paths is its own line below.)
- [ ] `path_chg` counts a walk between Wi-Fi bands or a switch to cellular, and `relayed_s` a relayed session. (where: by hand)
- [ ] Relayed → direct upgrade while streaming: badge flips to "WAN · direct" on its own (iroh keeps punching) and the bridge logs "upgraded from relay to direct path" (logcat). Relayed session must stay usable the whole time, not stall on the transition. (where: away)
- [ ] Relayed session (R4 A3): within ~2 s of the badge reading "relayed", the desktop log shows "Encoder bitrate target changed" (relay_cap engaged) at effective ≤ 2 Mbit/s followed by "Encoder rebuilt for new bitrate", and picture is visibly softer than LAN/direct. (where: away)
- [ ] Full-quality override (R4 A3): while relaying, the badge area offers "Full quality: off" — tap → log shows "Relay quality override changed" then a fresh "Encoder bitrate target changed" back to configured (`pocketdesk sessions` kbps over the next session line). Tap again to re-clamp; toggle survives a stream retry (re-arms). (where: away)
- [ ] Clamp release on punch-through: start relayed (override off), wait for the direct upgrade → within ~2 s the log shows "Encoder bitrate target changed" back to configured without touching anything. (where: away)
- [ ] LAN session (R4 A3): the relay clamp never engages (`stats().relayed` is always false on quinn → relay_cap is unbounded); the arbiter task still runs but emits no bitrate-change line until a preset is chosen below or the link starts losing packets. (where: owner)
- [ ] Loss response (roadmap 2053): degrade the link — `tc qdisc add dev <iface> root netem loss 5%` on the desktop, or walk the phone toward the far edge of the Wi-Fi mid-session — and within a few 2 s ticks the desktop log shows "Encoder bitrate target changed" carrying a `loss_cap=` field with effective below configured, then "Encoder rebuilt for new bitrate" and a visibly softer picture. The cut is 20 % per congested tick down to a 1 Mbit/s floor (a configured rate below the floor is never raised to it). Restore the link → the same line reappears **without** `loss_cap=` as the rate climbs back ~10 % per tick to configured, then stops being a term at all. (where: linux)
- [x] Loss response must not fire on a quiet desktop: hold the screen still (no window movement, no video) for a minute and the log must show no bitrate-change line. Below 100 datagrams in a tick the controller treats the sample as no information, which is the only thing distinguishing "the link is lossy" from "there was nothing to lose" — a bitrate cut on an idle LAN session is a bug, not a measurement. (2026-10-24, the OPPO over the internet road against a throwaway server, the runner's `w2-quiet`: a session held a minute with this computer's screen still, no "Encoder bitrate target changed" or "Adaptive bitrate" line.)
- [x] V8: a session started while the control link is by the internet road gives home 2 s, not 10: the OPPO against a throwaway server (no `adb reverse`), connected 3.0 s after the tap, where it had waited out the home dial's 10 s first (2026-10-24).
- [ ] V8: back home with the link still by the internet road, the session's home dial answers within its 2 s and the session is a LAN one. (where: away)

## 11b. HUD link-profile presets (R4 E5)

- [x] Quality is four choices in the session menu (Auto, Max, Balanced, Economy), Auto by default. (Seen 2026-10-23 on the OPPO against a throwaway server (S1).)
- [x] On LAN, pick "economy": desktop log shows "Link-profile preset changed" then "Encoder bitrate target changed" with effective ≤ 1.5 Mbit/s and "Encoder rebuilt for new bitrate"; the HUD bitrate/`pocketdesk sessions` kbps drop and the picture softens. Native resolution is NOT reduced (only bitrate) — verify the HUD reports the same width×height. (seen 2026-10-23 on the OPPO against a throwaway server (S1): Economy logged "Link-profile preset changed preset=3" and "Encoder bitrate target changed effective_bps=1500000", the encoder rebuilt at 1.5 Mbit/s (by the internet road; the LAN wording stands for any road).)
- [x] Pick "balanced": effective ≤ 5 Mbit/s. A configured rate below a band (low-res monitor) is never raised above it (the band is a ceiling, not a floor). (seen 2026-10-23 on the OPPO against a throwaway server (S1): Balanced gave 5 Mbit/s with 5 configured; Max changed nothing at the configured rate; the low-resolution case not tried.)
- [x] Preset survives a stream retry / monitor switch: choose "economy", trigger Retry — the new pipeline re-arms the preset (stays ≤ 1.5 Mbit/s without re-tapping). Server latches are per-session, so a full reconnect to a fresh `StreamingServer` resets to Auto (phone must re-pick) — expected. (seen 2026-10-23 on the OPPO against a throwaway server (S1): with Economy chosen, a screen switch's new session logged "preset=3" and rebuilt at 1.5 Mbit/s.)
- [ ] View-only interaction: while a preset is active, toggling View-only still drops injected input but the bitrate preset keeps applying (both are control-plane).
- [ ] A preset change mid-action is seamless: no freeze longer than one keyframe; the post-rebuild IDR reseeds the decoder cleanly (no green/garbled persist). (2026-10-25, the freeze half: the runner's `an1-presets` on the OPPO changed the preset four times mid-session, Economy, Max, Balanced and Auto, each logged by the server, the session up with no redial and its longest rebuild 460 ms. The picture after each is by eye: a screenshot would hold this computer's desktop.)
- [x] Auto is a no-op on (re)connect: with "Quality: auto" and a LAN session, tapping Retry sends no preset packet and logs no "Encoder bitrate target changed" (only the relay floor would fire, and not on quinn). (seen 2026-10-23 on the OPPO against a throwaway server (S1): with Auto chosen, a screen switch's new session logged no preset line.)


## 12. Roaming (Tier-3 #13 remainder)

- [ ] Mid-stream, toggle Wi-Fi off → phone falls to LTE → within a few seconds status chip shows connecting and a fresh WAN/LAN session comes up (reconnect-on-new-radio, not live migration). (where: away)
- [ ] Wi-Fi↔LTE ping-pong with 3 s cooldown: flapping radio must not thrash a healthy stream. (where: away)
- [ ] In PiP: network change must NOT tear the float session (pip guard). (where: away)

## 13. PiP + multitask (Tier-3 #14, DeX)

- [x] "PiP" button → chrome hidden, video-only float with correct aspect (matches decoded frame size after first SPS); input goes to system. (seen 2026-10-23 on the OPPO against a throwaway server (S1): Picture-in-picture from the session menu, the window pinned at 589×333 for a 2560×1440 screen, no chrome, the session kept.)
- [x] Expand back → chrome returns, session uninterrupted. (seen 2026-10-23 on the OPPO against a throwaway server (S1): opened again from the launcher (ColorOS's PiP window offers uiautomator no expand control), the chrome back and the session kept.)
- [ ] DeX/docked or split-screen: session is resizeable, letterboxing recomputes, taps still map correctly. (where: other hardware)

## 14. Blackout / pocket mode (Tier-3 #15 remainder)

- [x] "Blackout" → black screen, "double-tap to unlock" hint, screen dimmed; stream continues (watch desktop from another device or check fps in logcat). (seen 2026-10-23 on the OPPO against a throwaway server (S1): "Blackout — double-tap to unlock" over the session, a brightness override of the window, the session kept on the computer.)
- [x] Screenshot during blackout → blocked (FLAG_SECURE): the window flagged secure and a screencap all black; the flag gone after Back (2026-10-19, A71, throwaway server, by script).
- [ ] Recents thumbnail blank during blackout. (where: by hand)
- [x] System Back unlocks and does not exit the session (2026-10-19, A71, throwaway server, by script).
- [x] Double-tap unlocks. (seen 2026-10-23 on the OPPO against a throwaway server (S1): a double-tap lifted it and its brightness override.)
- [x] PiP is entered only from the session menu (Home does not enter it), and a blackout covers that menu, so PiP
      cannot be entered while blacked out; entering PiP clears a blackout in code (`RemoteScreen.kt`, `inPictureInPicture`).
      (2026-10-23, S1: Home during a blackout left the app with the blackout kept, as it should.)
- [ ] Pocket test: with overlay on, phone in pocket should not send spurious input (touch consumed by overlay). (where: by hand)

## 15. Language / i18n (Tier-3 #17 remainder)

- [x] Settings has a Language row on Android 13+ (absent on 12), opening Android's per-app language picker. (Seen 2026-10-23 on the OPPO against a throwaway server (S1).)
- [x] Switch system per-app language to Español / தமிழ் → all screens, sheets, FGS notification text localize (telemetry units, key labels, window titles stay as-is by policy). (seen 2026-10-23 on the OPPO against a throwaway server (S1) with `cmd locale set-app-locales`: the session's chrome and menu in Spanish and in Tamil; the notification's words not read.)
- [x] Mid-session language change (if the OS applies live) → no crash; format strings (`%1$s`) render correctly in both locales. (seen 2026-10-23 on the OPPO against a throwaway server (S1): Spanish then Tamil during a session, no crash and no raw placeholders; Android recreates the activity, so the session reconnects.)

## 16. Long-run / hygiene

- [x] 1 h continuous session: memory stable, the session up at the end (2026-10-24, the OPPO over the internet road against a throwaway server, the runner's `w1-hour`: the app's memory 161.0 → 161.4 MB over 60 minutes, at most 164.2, the session up at the end.)
- [ ] The same across resolution changes (no decoder leak), fps steady, no watchdog kills. (2026-10-25, the runner's `ae2-crops`: twelve changes of size in one session (1395x786 and 2560x1440, six rounds) with no redial, the app's memory level 175.9 → 186.3 MB, at most 186.7; three runs. The frame rate was not read: the HUD's numbers need Show connection details on the phone.)
- [x] A crop never ends the session. One run of `ae2-crops` in six (2026-10-25) saw the session close right after a crop's first rebuild (1394 wide; the second, at 1395, never came) and the phone redial; the phone's log had rotated past it, so the cause is unknown. Each crop also rebuilds the encoder twice (1394, then 1395 wide), about 0.4 s each. *Fixed (AI3, #374): the capture dropped a window's first frame for coming within a frame period of the monitor's last, and a still window sent no other, so the phone heard nothing for 10 s; now an early frame waits its turn. With it, 6 runs of 6 passed. One rebuild per crop since AI1, #373; the same drop fixed in the DXGI backend, AI4, #375.*
- [x] Force-stop app mid-stream: desktop auto-releases privacy within TTL, encoder sessions stop (no server-side zombie capture), siren/WoL relays unaffected. (seen 2026-10-23 on the OPPO against a throwaway server (S1): the session ended on the computer 30.9 s after a force-stop (the 30 s unheard rule), no live session and no ffmpeg left; privacy was not on.)
- [x] Airplane-mode mid-session then back: clean Down chip + retry, no ANR. (seen 2026-10-23 on the OPPO against a throwaway server (S1): "Connecting…" during 20 s of airplane mode, a new session 4.1 s after it went off, the picture at 9.8 s, no ANR or crash.)

## 17. Foldable / tablet dual-pane (R4 E6)

- [ ] On a foldable folded to half-open (vertical hinge): session auto-splits — desktop video on one pane, trackpad + shortcut dock on the other; tapping/dragging the dock moves the desktop cursor and the finger never covers the video.
- [ ] Rotate to a horizontal hinge → split flips to top/bottom (stream top, dock bottom) and vice-versa.
- [ ] Tablet / unfolded (≥600 dp, no hinge): dual-pane auto-engages with a left|right split.
- [ ] "Pane: auto/dual/single" button cycles the override; forcing Single on a foldable restores the old full-screen layout; forcing Dual on a phone splits it.
- [ ] Toggling panes mid-session does NOT drop the stream (the decode session survives the fold — check fps continuity / no re-Keyframe gap).
- [ ] Direct-touch taps on the video pane still hit the right desktop point (letterbox/aspect-fit recompute for the half-width pane). (where: owner)
- [ ] Shortcut bar appears once — in the dock while dual, under the stream while single.
- [ ] Blackout still covers BOTH panes (whole window), not just the stream.
- [ ] es/ta: "Pane:" and trackpad hint localize.

## 18. Login autostart + tailnet access (server-side)

- [ ] Reboot the desktop → after reaching the Hyprland session, `systemctl --user status pocketdesk` is active without any manual start (WantedBy=graphical-session.target). (where: linux)
- [ ] Phone reconnects to the auto-started server WITHOUT re-pairing (QUIC identity persisted in `~/.local/state/pocketdesk/certs/`; a regenerated cert would trip the TOFU pin). (where: linux)
- [ ] Log out / session end → service stops with the session (PartOf), never orphaned. (where: linux)
- [ ] `install.sh` run → unit lands in `~/.config/systemd/user/`, ExecStart points at the real prefix path, prompt enables it; `--status` reports the user unit; `--uninstall` removes it and any legacy `/etc/systemd/system` unit. (where: linux)
- [x] Phone on the tailnet (not on the LAN): connect to the laptop's 100.x Tailscale IP → pairing + video + taps work end to end. **(verified 2026-09-22: oppo-reno8-5g <phone tailnet IP> → <laptop tailnet IP>)**
- [x] Re-verified 2026-09-22 with the new home screen over tailnet (both ends on the same Wi-Fi, Tailscale direct path): auto-connect + card tap → session Up (26 fps, 1.4 Mbit/s, rtt ~55 ms, drops 0), server log shows the peer as <phone tailnet IP>, and a direct-touch tap moved the desktop cursor (1142,37 → 768,390). Note: Alt+Tab and PrtSc shortcut buttons are no-ops on THIS desktop (no Hyprland binding for either) — not transport failures.
- [ ] Phone on cellular (Wi-Fi off): same connect via tailnet IP works (Tailscale traverses NAT). Then iroh WAN fallback (`## 11`) with the two machines on genuinely different networks — still pending (phone cellular was OUT_OF_SERVICE at test time). (where: away)

## 19. Session chrome refresh (action disc + quick-settings sheet + fading HUD)

Verified on OPPO CPH2359 over the tailnet, 2026-09-22:

- [x] Bottom bar is just the mode chip + floating disc over the ShortcutBar; the disc opens the grouped "Session settings" sheet (Input / Streaming / Desktop).
- [x] Toggle rows act live (clipboard sync, view-only flipped in place; pairing row reads "Paired").
- [x] Value rows cycle (input mode chip + sheet row stay in sync: Direct touch ↔ Trackpad).
- [x] Rows that lead elsewhere dismiss the sheet first (pairing sheet opened over a closed quick sheet).
- [x] Stats/workspace HUD fades to a ghost ~6 s after the link is Up; tapping it restores full alpha and re-arms the timer.
- [x] Exit pill + WAN badge untouched at the top; PiP still hides all chrome.
- [x] es/ta strings shipped with the new keys (31 each, locales in sync).

## 20. Saved-computers home screen (multi-host store + add-computer form)

Verified on OPPO CPH2359 over the tailnet, 2026-09-22:

- [x] Legacy single-host prefs migrate into a card list — "Your saved computers" shows the
      saved desktop with Auto badge, Paired ✓ label, and "stream 4716 · control 1716" subtitle.
- [x] Tapping the card connects straight into a live session (pairing reused, no re-prompt); Exit returns to home.
- [x] "Add computer" opens the form: address field, collapsed "Advanced (ports, wake-on-LAN)" expander
      (auto-expanded when editing a known host), auto-connect switch, disabled Connect until address is valid, Cancel back to home.
- [x] Advanced expander reveals streaming/control port fields (pre-filled defaults) + WoL MAC field with a Send button gated on a valid MAC.
- [x] Remove shows a confirm dialog naming the address and warning that pairing + cached settings go with it; Cancel dismisses without deleting.
- [x] Wake row + wake status appear only for hosts the phone knows how to wake (since N6: what the computer announced, or a typed MAC; see §42). (2026-10-26, the runner's `av1-wake-row` on the OPPO: a computer added at 192.0.2.10 with no MAC offered no Wake, added again with a documentation MAC it did, and the throwaway's card, which announced how to wake it, did; nothing woken. Found there first: a typed MAC was dropped unless auto-connect was on, AV3.)
- [x] Multi-host scenarios (second card ordering, remove-then-readd). (2026-10-25, the runner's `aq2-second-card` on the OPPO, three saved computers with it: a computer added through Home's form at 192.0.2.10, where nothing answers, came first as the last one asked for; removed through its menu, asked first, the saved computers and every record kept with them were exactly as they were, auto-connect too, twice in a run, five runs. Found there first: with the phone linked to another computer, the new card took that computer's name and WAN identity and its session streamed from it, fixed by AQ3.)
- [x] es/ta strings for the new keys. (2026-10-26, AS2 on the OPPO: Home's form, a card's menu and Remove's question in Spanish and Tamil, nothing clipped or left in English; Tamil's word for the phone made one, AS4.)
- [x] Peek in a computer's menu shows one still of its screen with no session, and says why when the computer refuses (BF2). (2026-10-27, the runner's `bf2-peek` on the OPPO against a throwaway, BF2's build: with the phone's Peek permission on, the sheet showed the throwaway's stand-in still and when it was seen, and the throwaway logged it sent; with the permission off, Look again said this phone may not peek. No still was left in the app's cache. The real screen capture (xcap) is unit-tested only for its shrink and JPEG; a still of a real Windows or Linux screen is owed.)
- [ ] A real screen's still through Peek (BF2): on Windows, on X11, and on GNOME or KDE under Wayland (their screenshot service may ask at the screen; past 8 s the phone hears it could not take one). (where: by hand)
- [ ] The doctor's "Scan code again" for a computer whose key changed forgets all that Remove does: its link, its deck widget list and its "also send to" pick (BC1). Needs a computer whose key changed at a saved address (a second throwaway with fresh certificates on the same port).

## 21. UI polish pass C1–C9 (design system, immersive session, error UX, settings)

First device run (OPPO CPH2359, tailnet) found the icon layer broken on-device —
the runtime-Canvas glyph set drew as a corner dot — so `ui/Icons.kt` now wraps
`res/drawable/ic_ll_*.xml` VectorDrawables tinted through `painterResource`.
`StatsHud` is a `FlowRow`, session chrome is inset-aware and self-describing, and
any touch on the stream summons faded chrome (`PointerEventPass.Initial`, so the
tap still reaches the desktop). The app also gained an adaptive launcher icon.
Items below are re-scored against that build.

- [ ] Theme follows the system light/dark; toggling the mode in Settings restyles every screen immediately (no restart), and the window background matches on cold start (no white flash in dark mode or vice-versa). *Partly verified: the Dark radio restyles Settings immediately; cold-start window colour not yet checked.* *2026-10-25: the system's dark mode turned on and off restyled Home at once, the app's process running throughout (the runner's `ag3-theme`, Home's background 251 light, 20 dark). The cold-start window colour is still to see.*
- [ ] Material You: on Android 12+ the palette follows the wallpaper when "Dynamic color" is on; turning it off falls back to the brand palette.
- [ ] Edge-to-edge on all screens: content draws behind the status/nav bars and no control is unreachable under them.
- [x] Session goes immersive: system bars hidden on entry, transient reveal on swipe, restored on Exit/PiP/blackout. After a reveal, video keeps rendering and taps stay pixel-exact (decoder-stability spot check — if OPPO shows black bars, see plan C2 fallback). *Bars stay hidden through a full session and the decoder is stable across reveal + exit; the black-bars fallback never had to be used.*
- [x] Chrome auto-hide: HUD, mode chip, action disc, WAN badge and shortcut bar fade out together ~6 s after link-up; **any tap on the stream** reveals them (the old invisible 30 dp edge strips are gone — they made the menu unreachable); the timer is suspended while any sheet is open; dual-pane keeps chrome forced-visible.
- [x] Error UX: a disconnect shows a centered card with a humanized reason (never a raw Rust string), Retry reconnects, "Re-pair" opens the pairing sheet when the error suggests it; session messages arrive as snackbars, not toasts. *Verified by `pocketdesk kick all` mid-session: warning-glyph card, "The video link dropped…" copy, and Retry rebuilt the QUIC session end to end (server log + live HUD). The re-pair branch and the snackbar paths were not exercised by this run.*
- [x] Silent-link detection: a desktop-side teardown (kick, sleep, Wi-Fi loss) reaches the error card within ~10 s instead of leaving the last frame frozen under normal-looking chrome — the bridge never reports the drop, so the decoder's frame gap is the liveness signal. *Verified on-device: card appeared 10 s after the kick and a healthy session ran 25 s+ past the threshold without a false positive.*
- [x] Monitor/window/audio pickers: selected row shows the radio + primary-colored headline (the old "· current" suffix is gone); quick-settings rows have leading icons and chevron/switch affordances. *Session-settings sheet confirmed on-device with real vector glyphs, chevrons and switches; the window picker opens and renders its empty state (list contents need a desktop with windows on the streamed workspace).*
- [ ] Pairing sheet: progress bar while waiting, PIN field auto-focused, eye toggle honors the reveal-PIN pref, animated check on success then auto-dismiss.
  - 2026-10-26, the runner's `av2-pin-sheet` on the OPPO, a card for the throwaway by another name (localhost) with a PIN up from `pocketdesk pair`: after Show a PIN on the computer said one is showing, the PIN field had focus (it is focused then, not when the sheet opens), the PIN was masked as "reveal the PIN" (off) says, and the PIN typed paired it and the sheet went by itself, twice. The progress bar while waiting not read.
- [x] Settings screen: every pref persists across an app restart; Language opens the system per-app language picker; About shows version + core version; Home gear opens it, back arrow returns with a slide/fade transition between routes. *Gear + back arrow verified on-device; the Dark radio survived an app relaunch.*
- [ ] Home empty state (no saved computers) shows the desktop glyph + explainer.
- [x] Siren: a desktop-pushed `kdeconnect.findmydevice {ring:true}` rings the alarm AND shows the full-screen dialog; Silence stops both; the 30 s auto-stop still works if the dialog is ignored. (2026-10-25, the runner's `aq1-siren` on the OPPO in a session, the phone's input off, against a throwaway server: the dialog with the alarm playing; Silence stopped both within 2.7 to 3.3 s as read, the session still up; a second ring a minute later, left alone, stopped both 34 and 35 s after it was asked (the ring's 30 s, from when the phone took it), in two runs, and the alarm's volume was read back at its 6. The alarm plays from SystemUI's process, not the app's.)
- [x] Clipboard sheet: Clear asks for confirmation first (Cancel keeps history): its dialog asked, and after Cancel the 7 rows stayed (`y3-history-sheet`, the OPPO, 2026-10-24).
- [x] Clipboard sheet: the empty state has the clipboard icon. (2026-10-25, the runner's `al3-empty-history` on the OPPO: seven entries cleared through the sheet's Clear, confirmed; then the empty words, no Clear, and the clipboard icon above them, read from a screenshot and seen once by eye.)
- [ ] Haptics: tick on the action disc, mode toggle, picker picks and shortcut chips; heavier buzz on Exit; the Settings haptics switch mutes all of them live. (2026-10-25: not readable on the OPPO. Android's vibrator record showed the session's menu tap as Pocketdesk's CLICK at strength 0 and nothing for the mode toggle or Exit: the phone is on silent, which mutes touch vibrations. By hand, with the ringer on.)
- [x] Session notification: real Pocketdesk status-bar icon (not the stock eye), Disconnect + Lock-desktop actions carry icons, channel shows its description in system settings. *`dumpsys notification` shows the custom `ic_stat_pocketdesk` resource and both actions; the shade renders the monitor glyph plus power/lock action icons, and the session channel carries its description.*
- [x] Shortcut bar: System | Workspaces groups with divider and localized captions; chips are ≥32 dp touch targets; key caps stay literal in es/ta. *Now a dark floating pill, legible over video; scrolls horizontally past PrtSc.*
- [x] es/ta: every Phase-C string shipped (locales in sync at 161 each).
- [x] Launcher icon: the adaptive icon renders on ColorOS (phone-into-monitor mark on the brand pine plate) instead of the default Android blob. Needed filled paths in a scaled group — stroke-only adaptive foregrounds are not rasterized there.

## 22. Owed verification register

**This was the gate for Phase 0, item 5 — nothing
in Phase 1 starts while it is open.** Every line here is a claim the repo already makes that no human has
checked on hardware, or a fix that shipped without its one confirming observation.

### 22.1 One shared control connection (`90d92df`) — the check that was promised

The reconnect storm fix is merged but its own success criterion needs the phone attached:

```bash
adb devices -l                                   # confirm the phone is really there
journalctl --user -u pocketdesk.service -f > /tmp/ll-journal.log &
# then, on the phone: connect, open the quick-settings sheet, the monitor picker,
# the window picker, the clipboard sheet, watch the battery row for 60 s, exit.
kill %1
```

- [x] **PASS condition:** zero `Incoming v1 TCP connection from` lines (`server/src/service.rs:330`) after
      the single session-establishing connection, while every sheet and picker above is used. (seen 2026-10-23 on the OPPO against a throwaway server (S1): none while the session menu, the quality choices, the screen switches, the clipboard history and the view-only switch were used; the six in the log came at the server's start (the background links) and after a force-stop.)
- [x] **PASS condition:** zero `Broken pipe (os error 32)` WARN lines from any plugin. (seen 2026-10-23 on the OPPO against a throwaway server (S1): none.)
- [x] **PASS condition:** zero `Kicked 1 stale session(s) due to reconnect storm` from the server. (seen 2026-10-23 on the OPPO against a throwaway server (S1): none.)
- [x] Battery/clipboard/monitors/window rows still show *current* values — the shared connection must not
      trade churn for staleness. (seen 2026-10-23 on the OPPO against a throwaway server (S1): the computer's battery read 59 % on AC on the chip and in Windows; the clipboard rows current.)
- [ ] The no-session fallback still works: a query issued with **no** live control session must take the
      `oneshot_request` branch (`android/bridge/src/api.rs`, reached from `control_request` when
      `CONTROL_WRITER` is `None`) and still get an answer — that is the path that runs before you connect,
      and it is the one the rewrite could plausibly have broken. Same for `push_packet`'s dedicated socket.

### 22.2 Phase-C items §21 never re-scored on the current build

Eight boxes in §21 are still open and cannot be closed by reading code (they are visual, timing or OEM
behaviour): theme-follows-system + cold-start window colour (358), Material You on/off (359), edge-to-edge
with nothing unreachable (360), the pairing sheet's progress/focus/eye/animated-check flow (366), the Home
empty state (368), the siren full-screen dialog plus its 30 s auto-stop (369), clipboard Clear confirmation
(370), and the haptics matrix with the Settings mute (371).

### 22.3 §20 host-management gaps

Wake row only appearing for a host with a saved WoL MAC (345), and multi-host ordering + remove-then-readd
with es/ta strings (346).

### 22.4 The only genuinely-blocking device test: WAN over cellular (§11)

The iroh path has never been exercised across a real network boundary — the phone's cellular radio was
OUT_OF_SERVICE during the tailnet run, so §1.1 LAN and §18 tailnet results do **not** stand in for it.
Requires: SIM with data, Wi-Fi off, and an external relay or a second network.

### 22.5 Claims that must not be tested because the feature is absent

Recording these here so a tester does not file them as regressions:

- Desktop audio audible on the phone — there is no client-side Opus player (`receiveAudio` has no caller);
  see the old backlog's **2791-2800** (in git history), and §10's "audio" results are about *control* (routing/volume), not playout.
- The file browser — the server plugin answers, `listRemoteFiles` has zero call sites (**2874**).
- Notification per-app channels, grouping, icons, privacy modes (**2898-2905**).
- Every K (virtual display) and L (macro/automation) behaviour — neither subsystem exists.

## 23. Windows host (W1: core remote desktop)

Built on `feat/windows-host`. Box-verified
already (ignored live tests, run on the dev PC): WGC and DXGI capture of a real frame, NVENC/AMF/MF
encodes, SendInput pointer + key, clipboard round-trip, toast accepted.

**Run 1, 2026-10-12 — Galaxy A71 (Android 16), USB.** Control rode `adb reverse tcp:1716`; video
fell back to iroh with a punched direct path, because `adb reverse` carries no UDP. The PC has an
RTX 3060 + Radeon iGPU, a 2560x1080 primary, and a 2048x1152 screen to its right, 91 px higher.
Defects found here are fixed on the branch:
- black video (sidecar NAL framing; the bridge dropping the last frame of every batch);
- frame-number gaps after a decoder reconfigure;
- taps landing on the wrong monitor;
- four encoder rebuilds at every session start;
- HUD window titles lost to connection eviction;
- silent bridge logs.

Video ran at 11–16 fps (damage-driven) with e2e 13–19 ms and rtt ~10 ms. Ticked items below were seen
on this run; the rest are still open.

Setup, once, from the build output or the release zip:

```powershell
pocketdesk.exe install          # logon task + firewall rules (one UAC prompt)
pocketdesk.exe pair             # prints the PIN (also shown as a toast)
Get-Content "$env:LOCALAPPDATA\pocketdesk\logs\pocketdesk.*.log" -Wait
```

- [ ] `install` registers the "Pocketdesk" task (Task Scheduler → Task Scheduler Library), removes a
      "Pocketdesk" task an older version left, starts the server with no console window, and the log
      file appears under `%LOCALAPPDATA%\pocketdesk\logs`. (where: owner) (it registers a logon task and firewall rules on this computer.)
- [x] A toast "Pocketdesk pairing PIN: …" appears when the phone asks for a PIN ("Show a PIN on the computer"); `pocketdesk pair` prints its PIN instead. (Seen 2026-10-23 on the OPPO against a throwaway server (S2), read back from Windows' notification store.)
- [ ] The phone discovers the PC on the LAN (mDNS) and over the tailnet, pairs with the PIN, and the
      log shows `Auto-detect: selecting NVENC` (or AMF/MF on other GPUs) and `WGC capture started`.
      *Run 1: PIN pairing, NVENC and WGC confirmed over USB; LAN discovery and the tailnet not tried.*
- [ ] Video is live and correct-sized on a 100 % and on a scaled (125/150 %) display; a still desktop
      keeps the HUD alive (the 1 s heartbeat) instead of tripping the 10 s dead-link card.
      *Run 1: live, correct-sized and kept alive on a still desktop at 100 %; no scaled display tried.*
- [ ] Taps land on the pixel tapped, on a single monitor and on a secondary monitor left of/above the
      primary (negative origin); drag selects text.
      *Run 1: taps on the primary land within 5 px with a second screen present, after the monitor →
      layout remap fix. Not tried: streaming the secondary, a monitor left of the primary, drag.*
- [ ] Phone keyboard: letters, digits, shifted capitals, arrows, F11/F12, Esc, Super (Start menu),
      right Alt, the app key; pasted text with capitals, accents and an emoji arrives intact.
      *Run 1: not testable — the app has no in-session keyboard (only the shortcut bar); Android
      Share sends text to the PC clipboard, not as typing.*
- [ ] Focusing an elevated window (e.g. an admin terminal) makes input stop with one `Windows refused
      injected input` log line, and input resumes on returning to a normal window.
- [x] Clipboard: phone → PC paste and PC → phone fetch, including non-ASCII. *Run 1: `äö` and `✓`
      both ways; the PC → phone direction is the app's 4 s poll.*
- [ ] Window crop: picking a window streams just that window; closing it returns to the monitor. (where: owner) (closing a window on this computer's desktop.)
- [ ] A UAC prompt or Win+L mid-session: the stream recovers after it is dismissed (WGC keeps running; on
      the DXGI fallback, access-lost rebuilds the duplication).
- [ ] `pocketdesk stop` from a second terminal stops the server cleanly (the log ends with
      `Shutdown requested (pocketdesk stop)`) — run this yourself; it is deliberately not automated.
- [ ] `uninstall` removes the task and the firewall rules (`wf.msc`), including the "Pocketdesk" ones an
      older version created.

## 24. Desktop app and QR pairing

Built on `feat/pocketdesk`.

Checked on the Windows dev box on 2026-10-12, with a Galaxy A71 over USB:
- every tab against the live server;
- close-to-tray, and re-show by relaunch;
- the on-screen QR decodes to the expected `pocketdesk://pair` URI;
- that URI opened on the phone, with the address swapped to `127.0.0.1` for `adb reverse`: it confirms, pins, pairs and streams;
- a forged link with a different fingerprint is refused;
- the scanner screen opens, with camera preview and analysis running.

- [ ] Scan the desktop app's code with the phone camera (the USB-tethered phone could not see the screen).
- [ ] Pair over the LAN address in the code, not `adb reverse` (needs the firewall rules `install` adds).
- [ ] Tray: Open, Pair a phone… and Quit from the tray menu itself.
- [ ] Start / Restart server from the app, on Windows (logon task) and Linux (systemd user unit). This is not run on the developer box by rule.
- [ ] Linux: the app builds and opens on X11 and on Wayland (Hyprland), closing it quits (no tray on Linux yet), and the single-instance socket works.
      (Partly seen 2026-10-30 on the Linux laptop with throwaway folders: the release build opened a "Pocketdesk" window on Hyprland, and a second launch exited at once (exit 0) with the first still running and one app process. X11 and closing the window not run.)
- [ ] Linux tray: build one on a GTK thread (or tray-icon's ksni backend) and verify it with a StatusNotifier host, e.g. waybar's tray.
- [ ] Settings → Save on a real `config.toml` keeps comments; the server picks the change up after Restart. (where: by hand)
- [ ] One code, one phone: after a phone pairs, the Pair tab shows "Paired ✓" and no code, `pairing.pin` is gone, and "Pair another phone" shows a new code. Five wrong PINs typed on a phone make the tab say the code no longer works, and no new code appears until it is clicked. Leaving the tab, closing the window to the tray, and Quit each delete `pairing.pin`.
- [ ] Leaving the scanner (after a scan, and with Back) turns the camera off: the privacy indicator goes out at once, not when the app closes.
- [x] Open a `pocketdesk://pair` link, finish or dismiss it, then switch dark mode or reopen the app from Recents: the pairing is not offered again. Switching theme while the confirmation is showing keeps it. (seen 2026-10-23 on the OPPO against a throwaway server (S2): a link dismissed with Cancel was not offered again after dark mode, light mode or reopening the app; finishing one not tried.)

## 25. Desktop sound on the phone

Built on `feat/phone-audio`. First device run 2026-10-12 (Galaxy A71, USB + WAN direct, Windows desktop): the player starts with the session, a 48 kHz stereo low-latency AudioTrack reaches `state:started` and keeps serving frames, and the playout thread averages about 4.5 % of a core. Not yet checked by ear: how it sounds, latency, the switch, focus with calls or other apps, PiP.

- [ ] Play a video on the desktop during a session: the phone plays its sound, and the lag behind the picture is small (≤ ~150 ms by ear).
- [ ] Quick Settings → "Desktop sound on this phone" off: silent at once; on again: sound returns within a second. The setting survives an app restart. (where: by hand)
- [ ] Pause the desktop's audio for 10 s, then resume: it comes back cleanly, without a crackle burst. (where: by hand)
- [ ] Connecting to a silent desktop does not pause music already playing on the phone; the first desktop sound takes over. "Silent" means no app holds an audio stream open: Windows loopback sends packets of silence while any app has one (seen on the A71 with a browser open: focus was taken 1.3 s after connect), and focus follows packets, not loudness. (where: by hand)
- [ ] A phone call silences it, and it resumes after the call. Another app starting music takes over for good: switching "Desktop sound on this phone" off and on brings it back. (where: sim)
- [ ] In PiP the sound continues; Exit stops it. (where: by hand)
- [ ] With sound on, the HUD's fps and delay match a session with it off, and taps on a still desktop feel immediate (the bridge lock fixes).
- [x] `adb logcat -s DesktopAudio`: "desktop sound started", and on exit "stopped (N underruns)" with N small (C6, A71 → Windows: 1 underrun in 34 s).

## 26. In-session keyboard

Built on `feat/in-session-keyboard`.

Checked on 2026-10-12 with the Galaxy A71 against the Windows host, typing into Notepad and reading it back through UI Automation:
- the keyboard chip opens Gboard on the sink view, the bar docks above it, and the stream sits above both;
- "hello world" typed letter by letter;
- autocorrect "teh" → "the";
- `adb shell input text` (the hardware-key path);
- Ctrl latched + a, then Ctrl latched + c (the Windows clipboard held the text);
- Backspace, then Home, Del and End from the bar;
- Back closes the keyboard and the bar.

- [ ] Swipe typing a word, and voice dictation.
- [ ] Double-tap locks a modifier (ringed cap); typing with Shift locked; Super latched + a key on the desktop.
- [ ] F-keys, Ins, PgUp/PgDn and Ctrl+Alt+Del from the bar.
- [ ] A Bluetooth or USB keyboard on the phone: letters, Ctrl shortcuts, arrows, F-keys.
- [ ] Landscape: the stream stays visible above the keyboard, and zoom survives opening and closing it. (where: by hand)
- [ ] Linux host: ASCII typing over uinput. Non-ASCII and capitals in pasted text wait for roadmap F4 (2666).
- [ ] Tamil and Spanish keyboards: composing text arrives whole and correct.

## 27. Trackpad gestures

Built on `feat/trackpad-gestures`; roadmap F3.

Checked on 2026-10-12 with the Galaxy A71 against Windows:
- a tap, then a touch-and-drag within 300 ms, selected a Notepad line (read back through UI Automation);
- the Trackpad speed slider renders and its value survives an app restart.

- [ ] Two-finger tap opens a context menu; three-finger tap middle-clicks (e.g. opens a link in a new tab). adb cannot make multi-finger touches.
- [ ] Two fingers resting without moving do not right-click, and a two-finger tap does not scroll the page first.
- [ ] Two-finger scroll is natural (content follows the fingers, like the phone itself) at about one wheel notch per 24 dp, in both axes. Unverified: adb cannot make two-finger touches. (where: by hand)
- [ ] Tap, then drag a window by its title bar: it moves without maximising (no double click), and a tap left alone clicks about 0.3 s later.
- [ ] A drag survives a second finger landing mid-drag and releases on lift.
- [ ] Speed 0.5× and 3× feel right; slow movements still move the cursor.
- [ ] The foldable dock's trackpad behaves the same.

## 28. Permissions and session approval

Built on `feat/approvals-permissions`.

Checked on 2026-10-13 with the Galaxy A71 against the Windows host, over WAN. The answers were written to the answer file directly, as the app does; nobody clicked the prompt.
- with "ask first" on, the session is held, the request appears in `pending_approvals.json`, and the phone shows "waiting for the picture" with the approval hint;
- Allow once: the server logs `AllowOnce`, the list empties, and video plays;
- Deny: the server logs `Deny` and `session refused`, and the phone shows the refusal card about 2 s later.

- [ ] The desktop app's prompt: it comes to the front (also from the tray) and its three buttons work; Always allow turns the switch off.
- [x] No answer: the phone shows the refusal about 30 s after connecting. (seen 2026-10-23 on the OPPO against a throwaway server (S2): held for the owner 9.5 s after Connect, the phone's refusal some 30 s later.)
- [x] Clipboard off: the phone's clipboard actions are dropped (`Denied … clipboard` in the log); turn it on again and they work at once. Four denied in a session's first 15 s, none in the 15 s after it was turned on (2026-10-19, A71, throwaway server, by script).
- [x] Running commands: the phone app has no way left to send a raw command (named tasks replaced it, ecosystem 1c; `executeRemoteCommand` has no caller), and the computer's Exec permission stays off by default. (Checked in the code 2026-10-23, S2.)
- [x] Control off: the session is view-only and the phone cannot lift it. Sound off: no desktop sound. Microphone off: the mic does not reach the desktop. (seen 2026-10-23 on the OPPO against a throwaway server (S2): with Sound and Microphone off the gate logged `allow_audio=false allow_mic=false` and no audio task started; control off is how these checks run (`force_view_only=true`).)
- [x] Turning sound off during a session ends it (within 1 s: "This computer's owner changed what this phone may do…"); Retry starts one with the change (2026-10-19, A71, throwaway server, by script). Found there: on a phone held upright the card was squeezed into the stream's quarter of the screen, its text over the chrome and Retry under the mode chip; fixed, the card now has the whole screen while the session is not up.
- [x] Turning control or the microphone off during a session ends that session. Removing a connected phone ends its session. (seen 2026-10-23 on the OPPO against a throwaway server (S2): the microphone off ended the session in 1.0 s, the sound in 0.5 s, an unpair in 1.1 s; the phone's words for the unpair fixed in #282.)
- [ ] LAN session: the prompt shows the phone's address. (where: owner) (a throwaway server's LAN port needs a firewall rule.)

## 29. Computers on this network

Built on `feat/lan-discovery`.

Checked on 2026-10-13 with the Galaxy A71 and the Windows host on the same Wi-Fi:
- the host was found in about 0.2 s at its LAN address (not its link-local or Tailscale address), and the saved card, saved as 127.0.0.1 and matched by its paired id, showed "On this network";
- a second computer announced from the PC (a test announcer) appeared under "On this network" with its name, and disappeared live when it withdrew;
- with `lan_discovery = false` the server logs that it is not announced;
- a server killed without a goodbye left a cached record, which the phone did not list ("announced but does not answer").

- the confirmation dialog shows on tapping a found computer; Connect opened a session at the found address with the PIN sheet (an address not paired before), and nothing was saved;
- an announcement that lists an unreachable address first is listed at its reachable one.

- [ ] Pair from a found computer: after the PIN it appears under Saved. (where: owner) (a throwaway server's LAN port needs a firewall rule.)
- [ ] Android 17: the local-network permission prompt at first launch; LAN sessions and discovery work after Allow, and time out after Deny.
- [ ] Two computers on the network, both listed.
- [ ] Android 13 or older (the resolveService path).
- [ ] The Linux host is found (Avahi may also be announcing on the same host).
- [ ] "Visible on this network" in the desktop app, then a server restart: the computer no longer appears. (where: owner) (a throwaway server's LAN port needs a firewall rule.)

## 30. Sending files to the desktop

Built on `feat/file-transfer`.

Checked on 2026-10-13 with the Galaxy A71 against the Windows host over LAN. Three shares 1.5 s apart (2, 4 and 6 MB) queued on the phone and were sent one after another with matching MD5s. All three appear in `received.json`, and the final notification read "Sent 3 files to …".

- [ ] Share several photos at once from the gallery (`SEND_MULTIPLE`): "Sending 2 of 3" with a moving progress bar. (where: by hand) (`am` takes no list of URIs, so only the gallery sends one.)
- [ ] The desktop shows a notification per file; the app's Files tab lists them, and Show in folder selects each in Explorer. (where: by hand)
- [ ] A file from a provider without a size (e.g. some cloud apps) still arrives (copied first). (where: by hand)
- [x] A share with the desktop off or unreachable ends in "Not sent: 1 of 1" with the reason. (seen 2026-10-23 on the OPPO against a throwaway server (S2): "Sending 1 of 1", then after its retries (123 s) "Not sent: 1 of 1" and "Nothing answered on that address. Is Pocketdesk running on the computer?".)
- [x] A non-English file name arrives with its name. (seen 2026-10-23 on the OPPO against a throwaway server (S2) by the internet road: `s2-தமிழ்-ñ.jpg` arrived under that name.)

## 31. Files both ways and the remote browser

Built on `feat/file-transfer-b`.

Checked on 2026-10-13 with the Galaxy A71 against the Windows host over LAN:
- Files on this computer opened at the home folder, a sub-folder, and Up.
- A 3 MB download landed in Downloads/Pocketdesk with a matching MD5, and the notification read "Saved 1 file to Downloads".
- A 5 MB file sent from the desktop was fetched within a second, with a matching MD5, and `sent.json` read `sent`.
- A phone-to-desktop share waited for the desktop's save and read "Sent 1 file to …", with a matching MD5.
- The desktop app's Files tab and "Choose file…" worked: the file arrived as `name (1).bin` beside the earlier copy, with a matching MD5.
- A send to a phone that had left its session read "failed: phone not connected".

- [x] Browse the home folder from a session; folders open, Up returns, hidden files are left out.
- [x] Download a file; MD5 matches; it is in Downloads/Pocketdesk.
- [x] Send from the desktop app with "Choose file…"; the phone saves it; the Sent list says so.
- [x] A phone-to-desktop share reports sent only after the desktop saved it.
- [ ] A download refused by the desktop (an offer used twice) fails at once with its reason, not after 30 s.
- [x] Send a file while a large share from the phone is running; the offer still arrives. (2026-10-24, the OPPO by the internet road against a throwaway server, the runner's `ac3-send-during-share`, with the phone's Files from the computer in the background on: the phone moves one file at a time, so 1 MiB sent at 10 % of a 1 GiB share waited behind it and arrived after it, 103 s, both MD5s matching. Behind a 7.5 GiB share, 10.6 minutes, the offer lapsed first, "the phone did not take it in time": fixed by AC7, #347, a busy phone's offers waiting while it moves a file; the same run then passed.)
- [ ] A phone that has no room declines an offer; the desktop's Sent list says "the phone declined it: …". (where: other hardware) (a full phone.)
- [ ] Drag a file onto the desktop app's window; it is sent to the chosen phone (Windows, and X11 Linux).
- [ ] Tap "Saved … to Downloads"; the file opens. (where: by hand) (ColorOS's shade shows uiautomator no notification of the app.)
- [ ] Download into a phone without enough space: "Not enough space for …", nothing left in Downloads. (where: other hardware) (a full phone.)
- [x] A file over 1 GB to the phone, in a session by the internet road: 1,074,790,400 bytes in 130 s (7.9 MiB/s), the MD5 the same on the phone (the runner's `w3-big-send`, the OPPO, 2026-10-24).
- [x] A send to the phone cut at 30 % (the server stopped, as a dropped network would): no file published under its name, only its partial (`w3-cut-send`, the OPPO, 2026-10-24).
- [x] A file over 1 GB from the phone to the computer by the internet road: 1,074,790,400 bytes, the same MD5, 114 s on the wire (`x1-share-big`, shared by the fixture app, the OPPO, 2026-10-24; a first run's share never reached the computer and was not explained, the next passed).
- [ ] A download from the phone cut halfway (Wi-Fi off).
- [ ] Android 8 or 9: the file lands in the app's own Downloads/Pocketdesk.
- [ ] The Linux host: browse `/home/<user>`, a download, and a send from the app's path field.
- [x] A share under way stops when its phone is unpaired (BA1). (2026-10-26, the runner's `ba1-unpair-stops-transfer` on the OPPO against a throwaway server: 1 GB shared by the internet road, the phone taken out of the trust store once bytes moved; the transfer's row went 0.5 s later, the server said why, and the file never landed whole; main's server let it run on.)

## 32. Switching screens

Built on `fix/monitor-switch`. Checked on 2026-10-13 with the Galaxy A71 against the Windows host (two monitors, 2560×1080 and 2560×1440):
- Quick Settings → Monitor switched both ways six times over LAN, with no crash.
- Three switches made while a WAN connect was still in flight all landed on the last pick. The old build crashed here with "Invalid to call at Released state".
- The chrome's chips 1 and 2 switched the stream each way with one tap.

- [x] Switch screens from the chips and from Quick Settings → Monitor; the picture follows, and the app stays up.
- [x] Switch while the stream is still connecting (WAN); no crash, and the last pick wins.
- [ ] Unplug the monitor being streamed; the session falls back to the primary screen. (where: owner)
- [ ] Three or more monitors: a chip each, in the desktop's order. (where: other hardware)
- [ ] The Linux host (portal or screencopy capture per monitor).

## 33. Shortcuts outside the app (F11)

Built on `feat/shortcuts`. Checked on 2026-10-13 with the Galaxy A71 against the Windows host:
- The launcher lists "Connect to …" for each saved computer, most recent first.
- Firing the "Connect to <desktop LAN IP>" shortcut opened a LAN session.
- A connect request for an address that is not saved opened nothing.
- The Quick Settings tile, added and clicked with `cmd statusbar`, connected to the last computer.
- The widget's provider is registered.

- [x] Long-press the app icon: a "Connect to …" shortcut per saved computer (up to four), opening its session.
- [x] A request for a computer that is not saved opens nothing.
- [x] The Quick Settings tile connects to the last computer; with none saved, it is unavailable.
- [ ] Place the widget on the home screen: it names the last computer and connects on a tap; with none saved it opens the app. (where: by hand)
- [x] A Wake shortcut appears for a computer the phone can wake (§42), and sends the packet. (seen 2026-10-23 on the OPPO against a throwaway server (S2): "Wake Test Desk" among the launcher shortcuts; fired, it sent 12 magic packets, caught by a listener on this computer (the result is a toast uiautomator cannot read).)
- [ ] Pin a shortcut to the home screen; it survives the computer being reconnected, and stops working once the computer is removed. (where: by hand)
- [x] A shortcut made for a paired computer opens that computer alone, and the app's own names it by its paired id (AZ1). (2026-10-26, the runner's `az1-shortcut-paired-id` on the OPPO against a throwaway server: a Connect shortcut's intent for 127.0.0.1 made for another paired id opened no session, one made for the throwaway's opened its session, and the app's Connect shortcut for it named its paired id and address; the app before AZ1 opened a session for the other id.)
- [ ] Android 13 or older: the tile opens the session (the older collapse path).

## 34. Desktop diagnostics (F10)

Built on `feat/diagnostics`. On the Windows box, an ignored test (`cargo test -p pocketdesk-desktop the_checks_run -- --ignored --nocapture`) printed the report: right after a start the port checks wait; once running all six were ok.

- [x] Windows: the six checks against a running server; the "starting" window.
- [ ] Open the Diagnostics tab in the app and click Run checks; Copy debug report pastes the same text.
- [ ] A network Windows files as Public, with only `install`'s rules: the firewall check says no rule lets phones in. (where: owner)
- [ ] A Block rule for pocketdesk: the firewall check reports it. (where: owner)
- [ ] Linux: the checks with the systemd user service (no firewall line).

## 35. Reaching the desktop from outside (N1)

Built on `feat/wan-insight`. On the Windows box, the server recorded UDP working, a NAT that allows direct connections, and no public IPv6, and Diagnostics showed both lines.

- [x] Diagnostics shows "From outside" and "IPv6" from the server's own measurement.
- [ ] **Cellular:** the phone on mobile data, the desktop at home. A session connects, and the HUD says direct or relayed. (Owed: the test phone has no mobile service.)
- [ ] A strict-NAT network (or a hotspot behind carrier NAT): "From outside" warns, and the session rides the relay.
- [ ] A network with public IPv6: the IPv6 line is ok. (where: away)

## 36. Your own relay (N2)

Built on `feat/own-relay`. On the Windows box, a phone WAN session ran through `pocketdesk relay --allow-paired` with `relay_urls` pointing at it, and the record said `wan_relayed`.

- [x] The desktop announces its own relay, and a phone session rides it.
- [x] Diagnostics says "ready through your relay", and "From outside" says "not measured".
- [x] The phone's own home relay is the user's relay too (logcat: `home is now relay http://…:3340/`), and its log names no n0 relay.
- [ ] **From outside:** the phone on mobile data, the relay on the desktop with port 3340 forwarded. A session connects through it.
- [ ] HTTPS mode on a cloud VM with a real name: the certificate is issued, and a session connects with `--allow` ids from `relay-ids`. (where: away)
- [ ] A phone that is not paired (or an id not listed) is refused by the relay. (where: away)

## 37. Found by id on the Mainline DHT (N3)

Built on `feat/dht-lookup`. On the Windows box (n0's relays, `dht_publish` at its default), the server published its record within 4 s of start and read it back a minute later. The A71's cached identity was then made stale on purpose (run-as on its prefs): a closed stream port so LAN fails, an n0 relay the desktop is not on, and no direct addresses. Input was off for the phone throughout.

- [x] Diagnostics' "Found by id" says "published on the Mainline DHT and read back (relay address only)".
- [x] The phone caches the identity with `"dht": true` after a LAN session.
- [x] Control: with `"dht": false`, the stale identity's WAN dial times out (`DHT lookup: false`).
- [x] With `"dht": true`, the same dial finds the record on the DHT in about 4 s, connects through the relay it names, and upgrades to a direct path (logcat: `discovered endpoint info`, `WAN session upgraded from relay to direct path`).
- [x] After the review fixes, again: the server's DHT joined in the background on a random port, published within 4 s and read back a minute later; the stale-identity dial found the record in about 3 s and went direct.
- [ ] **From outside:** the phone on mobile data after the desktop's home relay or public IP changed. A session connects, found by the DHT.
- [ ] `dht_publish = "addresses"` on a network with public IPv6: the record holds the IPv6 address, and a phone with relays unreachable connects directly. (where: away)
- [ ] A network that blocks outgoing UDP: "Found by id" warns that it was not read back. (where: away)
- [ ] The Linux host: the same checks.

## 38. Image clipboard (N4)

Built on `feat/image-clipboard`. On the Windows box, a 320x200 image put on the clipboard as a bitmap only (no PNG format, so the DIB path ran) reached the A71 during a LAN session as a 1196-byte PNG whose SHA-256 matched its id. It was sent once and never sent back. Input was off for the phone throughout.

- [x] Desktop → phone: a bitmap copied on Windows lands in the phone's clipboard cache as PNG, once.
- [x] After the review fixes: the same image copied again after some text in between moves again, and the text reaches the phone; only the newest image stays in the cache.
- [x] The Windows clipboard holds a PNG as both "PNG" and `CF_DIB`, and reads it back byte for byte (live ignored test).
- [ ] Desktop → phone: paste it into a chat app on the phone. (The A71 has no app that pastes images.) (where: by hand)
- [ ] Phone → desktop: copy a photo on the phone and paste it into Paint. (The A71 has no app that copies an image: no browser.) (where: by hand)
- [ ] With the phone's Clipboard permission off, neither direction moves. (2026-10-25, the computer-to-phone half: the runner's `ad1-image-copy` with the permission off on a throwaway server: the image not told to the OPPO, not fetched. The phone-to-computer half is owed: the OPPO cannot copy an image by script.)
- [ ] A 4K screenshot (over 10 MB): it moves, and the phone's memory holds.
- [ ] The Linux host (`wl-copy` / `wl-paste` with `image/png`).

## 39. The phone's notifications on the computer (N5a)

Built on `feat/phone-notifications`. On the A71, with no session open: the app's switch opened Android's access page, access was granted, and shell notifications (`cmd notification post`) were posted. Afterwards the switch was turned off and access revoked again.

- [x] Turning the switch on opens Android's notification-access page; after the grant, Settings shows the normal summary.
- [x] A notification reaches the Windows desktop as a toast. The shell's is private, so it showed only "New notification".
- [x] 31 within a minute: 20 shown, the drop logged once.
- [x] An app switched off in Settings sends nothing (no connection is made).
- [x] After the review fixes, apps are opt-in: Shell, listed but off, sent nothing; switched on, its notification arrived.
- [x] With the phone's Notifications permission off on the desktop, the server logs "Denied kdeconnect.notification" and shows nothing.
- [ ] A real app's public notification (a chat message) shows its title and text.
- [ ] A messaging app that hides its content on the lock screen shows only "New notification". (where: by hand)
- [ ] With no computer reachable, the phone's battery and the queue stay calm over an hour. (where: by hand)
- [ ] The Linux host (`notify-send`).

## 40. Closed on the phone, closed on the computer (N5c, part 1)

Built on `feat/notification-dismissal`. On the A71 with sharing on for Shell: a notification was posted, its toast found in the Windows Action Center by its tag, and the notification swiped away on the phone. The phone sent one cancel, and the toast left the Action Center. Afterwards sharing was turned off and access revoked.

- [x] A notification swiped away on the phone leaves the Windows Action Center.
- [x] A live ignored test shows a tagged toast and takes it back.
- [x] Only a notification the computer was shown is mentioned (one cancel for a group of 35, of which one had been sent).
- [ ] The Linux host: a notification closed on the phone closes in the notification server (D-Bus `CloseNotification`).
- [ ] A chat app that clears its notification when read on the phone. (where: by hand)

## 41. Texts (SMS) on the computer, and replies (N5b)

Built on `feat/sms`. The A71 has no SIM, so receiving is unverified. The reply path was run end to end:
- with "Reply from my computer" on, SEND_SMS granted and notification access allowed, the listener connected to the computer by itself;
- the server handed it a queued reply;
- the phone tried to send it;
- the radio answered "no SIM chosen for texts" (error 32), and the desktop recorded the reply as not sent, with that reason.

Afterwards everything was turned off again.

- [x] A reply reaches the phone with no session open, and its real result comes back (failure without a SIM).
- [x] A reply handed over before is not handed over again (fixed after the run showed duplicates).
- [x] After the review fixes: a reply is handed over once, and comes back failed with "the phone has no SIM chosen for texts".
- [x] A reply the phone never confirms is handed over at most 3 times, then fails with "the phone did not confirm it".
- [ ] A request from a computer that is not the phone's own is ignored.
- [x] An unpaired phone's texts leave the Messages page, and its notifications and live cards the Notifications page (AY5). (2026-10-26, the runner's `ay5-unpaired-pages` against a throwaway server on this Windows box: two guests on grants for ids no phone has, one of 20 seconds and one running on, each with a note, a live card and a text written for it; as the short grant ended, AY5's server dropped that guest's three and kept the other's; a server without AY5 kept them all. The store and the files were put back.)
- [ ] A sixth reply within a minute fails with "the phone sends at most 5 replies a minute".
- [ ] **With a SIM:** a text that arrives while the computer is off reaches Messages once it is back.
- [ ] Take the computer off the network with the phone connected: within about a minute of it coming back, the phone has dialed again (keepalive).
- [ ] **With a SIM:** an incoming text appears in Messages and as a notification.
- [ ] **With a SIM:** a reply from Messages arrives on the other phone, and the tab says sent.
- [ ] A long reply (over 160 characters) arrives whole.
- [ ] "New text" to a new number.
- [ ] The phone's Texts permission off on the desktop: texts are not kept, and replies fail with the reason.
- [ ] The Linux host.

## 42. Wake from the phone (N6)

Built on `feat/wake`. Sleeping this computer is off limits, so the run checked what the phone sends, with a UDP listener on this box. Whether a sleeping computer wakes is the user's to check.

- [x] A session tells the phone how to wake the computer: it saved the computer's MAC, its subnet broadcast (192.168.1.255) and "wired" under that computer's address (the session was forced view-only).
- [x] Wake on the card sends 9 magic packets for this computer's MAC: three rounds of the subnet broadcast, 255.255.255.255 (port 9), and the outside address at the outside port. Then "192.168.1.101 is awake." (the control port answered).
- [x] Wake settings shows what the computer said and the saved method, outside address and port.
- [x] Connect on a computer that can be woken but does not answer offers "Wake and connect" / "Connect anyway". "Wake and connect" sent the wake (a typed MAC, nothing learned: the 255.255.255.255 broadcast only) and counted down 30 s with Cancel.
- [x] Diagnostics on this box: "Ethernet (wired) allows waking by magic packet" (read through the NDIS keyword; this Realtek driver fails the power-management query).
- [ ] **Sleep, then wake from the phone at home** (Ethernet): the computer wakes, and the card connects once it answers.
- [ ] **From outside:** forward a UDP port on the router to the computer, set it as "Outside wake port", sleep the computer, and wake it from a phone on mobile data. Note how long after sleep the router still delivers it.
- [ ] Hibernate and shutdown (Windows fast startup off), and Wi-Fi only.
- [ ] "Through another computer": an always-on computer relays the wake.
- [ ] Away from home (another Wi-Fi): no broadcast is sent, only the outside packet; with no outside port, Wake says the phone is away and nothing is set up.
- [ ] A computer saved by its tailnet address counts as awake once its server answers. (where: away)
- [x] Turn "Wake from the phone" off on the desktop: after the next connection the phone forgets the MAC, and Wake disappears. (seen 2026-10-23 on the OPPO against a throwaway server (S2): with `wake_announce = false` and a restart, the next connection left the phone's wake info for that computer empty, so Wake has nothing to send.)
- [ ] The Linux host (ethtool's Wake-on, and the adapter chosen).

## 43. Several phones at once (N7)

Built on `feat/multi-phone`. Only one phone (the A71) is at hand.

- [ ] Two phones in sessions: the first to send input drives, and the other's taps do nothing while its session says "Another phone is driving".
- [ ] After 10 s without input from the driver (or its session ending), the other phone can take control. (where: second phone)
- [ ] Sessions tab: the driver is marked "Driving"; Give control hands it over within a second. (where: second phone)
- [ ] Settings "Several phones": every phone drives; the hand-back time. (where: second phone)
- [ ] Two quick Ends in the Sessions tab both end their sessions. (where: second phone)

## 44. Phase R1: end-to-end on Linux, across networks

The Linux host is a throwaway Azure VM (Ubuntu 24.04, B2ats v2, Southeast Asia) running the release workflow's Linux build under a headless Sway desktop, with PipeWire. The phone (A71, home Wi-Fi in another country) reaches it over the internet, which is also a real cross-network check. Results of 2026-10-14:

| Workflow | Result |
|---|---|
| Server start on Linux (screencopy capture, software encoder, PipeWire audio, mDNS, iroh WAN, DHT) | works |
| Add computer by address, then PIN pairing over the internet (control channel in TLS) | works |
| First contact: certificate pinned on first use, an unpaired phone refused cleanly ("session refused") | works (one earlier attempt stalled 10 s; not reproduced) |
| Direct QUIC session over the internet | works: 75–100 ms RTT, 45–55 ms e2e, no drops |
| iroh WAN with direct QUIC blocked | works: relayed for about a second, then a direct hole-punched path |
| Clipboard, phone → Linux and Linux → phone | works |
| A still Linux (wlroots) screen | **was broken**: one frame, then the phone gave up after 10 s. Fixed (a 1 s heartbeat) and re-verified for over a minute |
| Pairing from the refusal card | **was broken**: the stream did not come back. Fixed (the stream view is rebuilt) and re-verified |
| Retry after a dropped link | **was broken**: it stayed on "Connecting…". Fixed and re-verified |
| A dead link | **was kept open** behind the error card, so the desktop held the session. Fixed: closed at once, and the desktop ended it within a second |
| Input with `/dev/uinput` unavailable at start | **was gone** until a restart. Fixed: "Input injector ready" on the first input after access was given |
| The computer's name | **was "pocketdesk-host"** for a server started by a script. Fixed: the kernel's hostname |
| `pocketdesk unpair` during a session | **the session kept streaming**. Fixed (the server ends sessions of unpaired phones each second) and re-verified: ended within a second |
| Tailscale missing | a warning every few seconds; now one info line (re-verified) |
| Connect right after the phone wakes from doze | offered "Wake and connect" for a computer that was up; the probe now tries twice |

Still owed on Linux:
- [ ] Input reaching a real desktop (a headless Sway has no input devices; uinput was created but nothing consumed it).
- [ ] Files both ways, phone notifications and texts on Linux, desktop audio heard on the phone.
- [ ] Hyprland and GNOME/KDE (portal) hosts, and a GPU encoder.
- [ ] A WAN session's peer shows as `0.0.0.0:0` in the live-session list (cosmetic).

## 45. Phase R3 and R4: hostile connections, and idle cost

R3 is tested in code (see its status-history entry). On a device:
- [x] A LAN session still connects with the stream port's QUIC Retry (A71 → Windows, 2026-10-14; view-only held).
- [x] Three shares back to back (0.8, 1.6, 2.4 MB): all three saved with matching MD5s, about 0.3 s apart, none refused (A71 → Windows, 2026-10-14). A single SEND_MULTIPLE of three is still owed: `am` cannot build one.
- [x] A folder of 15 000 files: the sheet says at the top that only the first items are shown, and lists them (A71 → Windows, 2026-10-14).
- [ ] Turning off a phone's Power permission while it holds privacy mode (limit 6 in SECURITY.md): the grab ends at its 10 minute expiry.

R4, the desktop's idle cost. With the server running and no phone connected, in PowerShell:

```powershell
$p = Get-Process pocketdesk; $c1 = $p.TotalProcessorTime.TotalSeconds; Start-Sleep 120
$p = Get-Process -Id $p.Id; "{0:N2}% of one core, {1:N1} MB" -f (100 * ($p.TotalProcessorTime.TotalSeconds - $c1) / 120), ($p.WorkingSet64 / 1MB)
```

- [x] Windows, release build, WAN and the DHT on (2026-10-14): 0.68 % of one core, 33 MB working set (8.7 MB private), 26 threads.
- [ ] Linux.
- [ ] The phone's battery over an hour with the app in the background, and while a session is open. (where: by hand)
- [ ] Network traffic while idle (both ends). (where: by hand)

## 46. Phase R2: long sessions and recovery

On the A71 against this Windows box (LAN, release build, input off), 2026-10-14. The sampler logs, once a minute, the server's CPU, memory, threads and handles, and the phone app's memory, battery and temperature (`dumpsys meminfo`, `dumpsys battery`).

- [x] 35 minutes streaming: server 10–24 % of one core, private memory 84 → 96 MB, handles 674 → 705; the phone flat.
- [x] Wi-Fi off for 30 s: the stream came back by itself 12 s after the Wi-Fi did. **The control connection did not** (fixed; re-run: one reconnect, then steady).
- [x] The desktop's server stopped for 20 s: **the phone waited for Retry** (fixed; re-run: back 4 s after the server listened again, with no tap).
- [x] 30 minutes after the fixes: private memory 85 → 89 MB, handles flat at about 680, CPU 10–13 %.
- [x] Session start: one control connection that stays, plus two one-off queries.
- [x] An hour (2026-10-14): steady for 30 minutes (82 → 87 MB), then a reconnect left the old session running on the desktop, at up to 177 MB and double CPU. **Fixed:** the phone closes a stopped stream on the wire, and the desktop ends a session unheard from for 30 s. Re-run: a monitor switch leaves one live session.
- [x] An hour with one session from start to end, to confirm the memory levels off (2026-10-24, the OPPO over the internet road against a throwaway server, the runner's `w1-hour`: the app's memory 161.0 → 161.4 MB over 60 minutes, at most 164.2, the session up at the end.)
- [ ] The computer sleeping and waking (the user's to run), and the phone switching between Wi-Fi and mobile data (needs a SIM).
- [ ] The same on the Linux host.
- [x] A send to the phone cut by a drop continues where it stopped when sent again: 1 GiB cut at 30 % (the server stopped), the same file sent again continued from 31 % on the phone, and ended with the same MD5 (the runner's `x2-resume`, the OPPO over the internet road, 2026-10-24).
- [x] The same from the phone to the computer. (2026-10-24, the runner's `ac1-share-resume`: 1 GiB shared from the OPPO by the internet road, the throwaway stopped at 30 %, the phone's own retry continued from 30 % ("Continued … from …" in the server's log), the same MD5.)

## 47. Check connection (T1)

On the A71 against this Windows box, 2026-10-14:
- [x] From Home, with the server running, every check passes: Wi-Fi, same network, answers, the security key matches (now with the handshake signature checked), the video port answers (the UDP probe gets a real Version Negotiation reply). No battery warning without a background feature on.
- [x] With the server stopped, the computer "doesn't answer" (Windows' firewall turns a stopped server into a timeout, not a refusal), and the key and video port say "not checked".
- [x] From the session's error card, "Check connection" opens the same check.
- [ ] A changed security key (pin a wrong one), and "Scan code again" from the finding: the computer and its key removed, the scanner opened, and the new code trusted.
- [ ] A VPN that captures home traffic, and Tailscale off for a tailnet address. (where: away)
- [ ] Guest Wi-Fi with AP isolation, and another subnet. (where: away)
- [ ] A UDP-only block (the computer's firewall dropping the stream port). (where: owner)
- [ ] Android 17's local network permission denied.
- [x] Copy report on a device: no address or id in the text. (seen 2026-10-23 on the OPPO against a throwaway server (S2): the report pasted into a field, 173 characters starting "Pocketdesk connection check", with no address, id, MAC or the computer's name.)
- [ ] The Linux host (a stopped server there should be "nothing is listening").

## 48. Staying connected in the background (T2)

On the A71, 2026-10-14:
- [x] With phone notifications on and battery optimization on, Home shows "Android may stop Pocketdesk in the background", with "This phone's own setting" (Samsung's dontkillmyapp.com page).
- [x] "Allow" opens Android's battery optimization page, and Back returns to the app.
- [x] Settings, Background shows the status; "Remind me on Home" off hides the card, and on brings it back.
- [x] After allowing it in the battery settings, the card is gone on return. (seen 2026-10-23 on the OPPO against a throwaway server (S2): with the app on Android's idle allowlist (`cmd deviceidle whitelist`) the card was gone; its buttons ran off the card, fixed in #283.)
- [ ] Battery use set to Restricted: the card says so, and "Allow" opens the app's page. (where: by hand) (ColorOS keeps no restriction set from the shell.)
- [ ] With the app allowed, phone notifications and texts keep arriving overnight with the screen off (the reason for all this).
- [ ] Other makers (Xiaomi, OPPO): the guide link and their own battery managers. (where: other hardware)
- [x] V2: with the health card saying Android paused Pocketdesk, this card is not shown too: one card on Home, "This phone's own setting" once (the OPPO, 2026-10-24).
- [x] V2: the health card's "Allow" beside that pause opens what this card's does (on ColorOS the app's page, where battery use is set), Back returns to the app, and "Not now" on the health card brings this card back (the OPPO, 2026-10-24).

## 49. Protocol audit (what Pocketdesk sends, and to whom)

`docs/protocol.md` is the map. On the A71 and this box, 2026-10-14:
- [x] A WAN dial (stream port closed to force it) resolves n0's relay through the network's DNS: no `android context was not initialized` panic and no `failed to read system DNS configuration, using fallback` in logcat (the build before logged both).

Owed:
- [x] Linux: after `pocketdesk start`, the state folder is `700` and the first start said "owner-only" once (the Azure VM, Ubuntu 24.04, 2026-10-24).
- [x] Linux: a `POCKETDESK_STATE_DIR` the user cannot chmod logs a warning and the server still starts. (where: linux)
      (2026-10-30 on the Linux laptop: a throwaway server whose state folder was root's, mode 777, logged "Could not make … owner-only, so other local users may read it: Operation not permitted (os error 1)", then its control listener came up and `pocketdesk status` answered; the folder stayed root's, 777.)
- [ ] Wake through a relay computer with Power off for the phone: the phone says the relay did not answer and asks about Power, not "Wake sent". With a target off the relay's networks: "The relay computer refused: not on this computer's network".
- [ ] The desktop app's Devices tab reads "Lock, sleep, privacy and wake others".
- [x] Android backup: `adb shell bmgr backupnow dev.pocketdesk.android` backs up nothing ("Backup is not allowed", 2026-10-23 on the OPPO against a throwaway server (S2)).
- [ ] A device-to-device move (Smart Switch) leaves the app unpaired. (where: other hardware)
- [ ] Windows: after `pocketdesk install`, the firewall has TCP 1716-1725, UDP 4716 and TCP 1739-1764 rules only, and a phone on a fresh machine still lists the computer by mDNS (no UDP 5353 rule is made).
- [ ] A Wi-Fi with Tailscale up: a phone browsing mDNS sees the LAN address and no 100.x or fd7a: address. (where: away)
- [ ] Transfers both ways still end "saved" over many runs (the clean close after the status byte), and a desktop share to a full disk fails at once instead of after 10 s.

## 50. Resumable transfers (T6a)

On the A71 against Windows, 2026-10-15:
- [x] An offer of 150 MB with the phone's Wi-Fi off 2 s in: the retry continued ("The phone had 16580608 of 157286400 bytes"), one file in Downloads/Pocketdesk, MD5 matches.
- [x] A share of 120 MB the same way: the retry replaced the stale attempt and continued from 12.6 MB, MD5 matches, nothing left in `<state>/partials`.

Owed:
- [x] A file from the remote browser broken and continued. (2026-10-25, the OPPO by the internet road against a throwaway server, the runner's `af1-browse-resume`: 1 GiB from the remote browser cut at 30 %, the phone's own retry continued from 30-31 %, the same MD5; three runs.)
- [x] "Retry failed files" off: a broken file fails at once, and no part is kept. Tried 2026-10-19: the phone's Wi-Fi off for 200 s in a 900 MB download did not break it; QUIC carried it on when Wi-Fi came back and the whole file arrived ("sent"), so a real failure is still owed. (2026-10-25, the runner's `af2-retry-off`: a 1 GiB send cut at 30 % with the server left down; the phone's transfer ended 29 and 32 s after the cut (about the time it takes to call the link dead; retries would add 65 s and more), nothing of it kept.)
- [x] "Unfinished files: not kept" on the desktop: a retry starts over. (2026-10-24, the runner's `ac1-not-kept`: `transfer_keep_hours = 0`, a share cut at 30 % was started over by the phone's retry, no "Continued", the same MD5.)
- [x] A file that changes between attempts starts over (the prefix hash). (2026-10-24, the runner's `ac2-changed`: a send to the OPPO cut at 30 %, the file's first MiB rewritten with its size and date kept, sent again: "changed since the last attempt", started over, no "continued", the new file's MD5 on the phone.)
- [x] The app killed mid-download, then the offer fetched again within its 10 minutes. (seen 2026-10-23 on the OPPO against a throwaway server (S2) with #285: force-stopped at 42 MB of 150 MB, relaunched, the computer offered it again and the phone continued from 42 MB, MD5 matching; before #285 nothing fetched it again.)
- [ ] Android 8–9 (the legacy download file), and the Linux host.

## 51. Folders (T6b)

On the A71 against Windows, 2026-10-15:
- [x] Phone → computer: "Send a folder to this computer", a folder of three files in three levels: the same tree in Downloads, MD5s matching, `.hidden` left out.
- [x] Computer → phone: a folder queued for the phone during a session: the same tree in Download/Pocketdesk, MD5s matching, the hidden file left out, the Files tab's row "sent".
- [x] Sending the same folder again lands in "Name (1)".
- [x] After the review fixes: a request as the desktop app writes it (hyphenated id), 20 files in three levels: every file in its folder on the phone, MD5s matching; the dot-file and a zero-width-space name left out, and the Files tab's row says "1 left out".
- [x] The same folder from the phone: one received row for the folder (20 files, 8 MB), MD5s matching.

Owed:
- [ ] A folder from the phone shows one "folder arriving" toast, not one per file. (where: by hand) (the phone's folder picker.)
- [ ] The phone shows "Not all of … was sent" when it leaves names out, and "Stopped sending …" when the computer goes away mid-folder. (where: by hand) (the phone's folder picker.)
- [ ] A folder broken by Wi-Fi mid-way, continued. (where: by hand) (the phone's folder picker.)
- [ ] A folder over the limits (10 000 files, 32 levels) says what was left out. (where: by hand) (the phone's folder picker.)
- [ ] The desktop app's "Choose folder…" and dropping a folder on the window. (where: by hand)
- [ ] Names Windows refuses on the phone (`a:b`) left out and counted. (where: by hand) (the phone's folder picker.)
- [ ] Android 8–9, and the Linux host.

## 52. Download a folder from the remote browser

On the A71 against Windows, 2026-10-15 (`2026-10-15-download-folder-design.md`):
- [x] Home shows no "Download this folder"; a folder below it does.
- [x] An 8-file folder in three levels, with a dot-file and a file Windows marks hidden: all 8 at their places in Download/Pocketdesk, MD5s matching, the hidden two left out; the desktop's Files tab row "sent".

Owed:
- [x] A refusal's reason: with Files turned off after browsing, "The computer refused the folder: Files is turned off for this phone on t…", cut at the toast's two lines (2026-10-19, A71, throwaway server, by script).
- [ ] The toast "Asked the computer for …" (the folder arrived, the toast was not caught on screen), and a third folder while two are on the way.
- [ ] Closing the sheet before the answer, and the toast still showing. (where: by hand) (a toast uiautomator cannot read.)
- [x] A folder of thousands of files: the answer arrives, and other queries keep working while the offers come. (2026-10-25, the OPPO against a throwaway server whose browser shows its own folder, the runner's `ad2-big-folder`: 2000 files asked for whole, another folder listed 26 s later with 135 of them in, all 2000 on the phone by name in 422 s.)
- [ ] The Linux host.

## 53. The local API (T7)

On this box with the A71, 2026-10-15 (`docs/local-api.md`):
- [x] `status --json` with the server stopped (running false), and with the phone in a LAN session.
- [x] `devices --json`: three paired phones, the connected one marked, Input off as set.
- [x] `send <prefix> <file> --wait 120 --json`: "sent", exit 0, MD5 matching on the phone; with no phone connected, refused at once; with no server, exit 3; a usage error as JSON, exit 2.
- Seen on the way: the desktop's "sent" can come a moment before the phone's download is published (the MediaStore entry is still pending for a few milliseconds). Not new to this change.

Owed:
- [x] The Linux host: `status`, `devices`, `send --wait` (a folder to another computer) (the Azure VM, Ubuntu 24.04, 2026-10-24).
- [x] `send` of a folder with `--wait`, and a phone that leaves mid-send (exit 1). Five files and one in a sub-folder "sent" in 4 s, MD5s matching; the app force-stopped 2 s into six 40 MB files: "offered" (exit 4) while the offer's 10 minutes run, then exit 1 at 637 s, "6 of 6 files not sent: the phone did not take it in time" (2026-10-19, A71, throwaway server, by script).
- [x] A broken config.toml with `--json` (exit 1, JSON): `status --json` gave `api` 1 and the TOML error (2026-10-19, A71, throwaway server, by script).

## 54. Automation apps on the phone (T7b)

On the A71 against Windows, 2026-10-15 (`docs/phone-automation.md`):
- [x] A text share naming a computer that is not saved reached no computer: no clipboard packet at the desktop, its clipboard unchanged.

Owed:
- [ ] Tasker itself: the clipboard recipe, a file with "Grant read permission", Connect and Wake from a task.
- [ ] A share naming one of two saved computers goes to that one (the A71 has one saved). (where: owner) (the other saved computer is the owner's own.)
- [ ] From the background, with and without "Display over other apps". (where: by hand) (Tasker.)

Seen on the way: sessions ending every ~10 s, and slow transfers. First taken for this computer's display being asleep; it was the link (§55).

## 55. A slow or lossy link (fix/slow-link-watchdog)

On the A71 against Windows, 2026-10-15, over Wi-Fi that lost about a third of its packets (strong signal, but large packets dropping; ~36 KB/s on the wire, pings 40-60 ms):
- [x] Before: every session ended after 10-15 s ("video feed silent"). The desktop wrote ~2.5 MB of frames per session into the connection while ~0.5 MB reached the wire; the phone waited on one starved frame stream. Downloads during that churn ran at ~26 KB/s, and one file was published ~16 s after the desktop said it was saved (the same starved link).
- [x] After (the phone counts video bytes, and the desktop keeps at most 8 frames on the wire): one session held 135 s until ended by hand, at 36 % loss.
- [x] After the review (the window sized to a round trip, any delivery making room): a session held 90 s with no drop on the same link, pings averaging 77 ms.
- [x] Loopback (`server/tests/session_record.rs`, a real capture and encode): with and without the bound, two runs each, frames encoded (168-196), rate (1.6-2.4 Mbit/s) and e2e p50 (16-21 ms) alike. Its e2e p99 of ~3 s is the same without the bound: older than this change, from the session's start.

Owed:
- [ ] A healthy LAN: frame rate and e2e unchanged (the in-flight bound must not throttle it). (where: owner) (a throwaway server's LAN port needs a firewall rule.)
- [ ] WAN, direct and relayed: frame rate at a 150-300 ms round trip. (where: away)
- [ ] The picture's delay on the lossy link (how stale it runs), and a keyframe after a long stall. (where: away)

## 56. Links both ways (T8a)

On the A71 against Windows, 2026-10-15, LAN, input off for the phone:
- [x] `pocketdesk link <phone> https://example.org/...` printed `queued` (exit 0); the phone showed "A link from <address>" on its own channel, "Links from the computer"; tapping it opened the link in the phone's browser.
- [x] `pocketdesk link` with `javascript:alert(1)`: exit 2, "not a web link".
- [x] "Open on computer" with "A page https://example.org/..." opened the link in this computer's browser ("Opening a link from …" in the log); a share with only a `file:` link sent nothing.
- [x] With the phone's Links permission off: a share from the phone was not opened, and a queued link was not sent ("links are off for this phone"). (Since then `pocketdesk link` and the app refuse such a link up front.)
- [x] After the review fixes: "Read (https://example.org/…)." opened on the computer (from its own thread); "See http://localhost:8080/admin." was refused on the phone, and `pocketdesk link <phone> http://127.1/` with "a link to the machine's own address".

Owed:
- [ ] Chrome's and Firefox's share sheets ("Open on computer" listed, the title and link they share). (where: by hand)
- [ ] The desktop app's Send link, and its refusal for a phone with Links off. (where: by hand)
- [x] `open_links = false`: links shown as notifications, none opened (2026-10-15, six links from "Open on computer").
- [x] Six links within a minute: the sixth refused ("more than 5 a minute").
- [x] The phone's "Links from the computer" off: a link dropped (no notification; on again, it showed). The computer says "sent to the phone" either way, since the phone does not answer (2026-10-19, A71, throwaway server, by script).
- [x] Linux (2026-10-15, the release dry run's build on an Azure VM under a headless Sway, the A71 over the internet): "Open on computer" reached `xdg-open` with the link (the sentence's full stop left out), and no zombie process was left; `pocketdesk link` from the Linux CLI gave the phone its notification.

## 57. The phone's battery on the computer (T8b)

On the A71 against Windows, 2026-10-15, LAN, input off for the phone:
- [x] At the session's start `phone_status.json` held the phone's battery, 100 % and charging over USB, matching `dumpsys battery`.
- [x] `dumpsys battery unplug` and `set level 12`: one notification on the computer, "Phone <id>: battery low (12 %)"; `set level 10` gave none more; `pocketdesk devices --json` showed 10 %, not charging.

Owed:
- [ ] The Devices tab's text, and its age after the session ends. (where: by hand)
- [x] After the review fixes: the report written at the session's start, and no control connection in the next 70 s beyond the two the session opened (the old loop dialed one per 15 s without a link).
- [ ] Catching up after a Wi-Fi drop. (where: by hand) (the phone's battery reads the hardware, so a report changes only with a real one.)
- [x] Unpairing the phone: its report gone from the file within 5 s (2026-10-19, A71, throwaway server, by script).
- [x] The phone's "Share battery with the computer" off: no report in 30 s of a background link; on again, the report within a minute (2026-10-19, A71, throwaway server, by script).
- [ ] The desktop's "Phones' batteries" off: no notification. (where: by hand) (the phone reads its battery from BatteryManager, which `dumpsys battery set` does not move.)
- [x] Linux: a faked 11 % was recorded and warned about in the log, but **no notification was shown**: every Linux notification failed (`notify-send --expire` is not an option). Fixed (`--expire-time`); owed: see it shown on Linux.
- [ ] A real discharge to 15 %, and Android's own low flag. (where: by hand)

## 58. The computer's media from the phone (T8c)

On the A71 against Windows, 2026-10-15, LAN, input off for the phone. A silent track played through WinRT's `MediaPlayer` from a PowerShell process stood in for a player (it reports to the system media controls with no title):
- [x] The Sound sheet's "Now playing on the computer" showed "powershell" with Pause, and the volume and output list beside it read correctly (no reply taken by another call).
- [x] Pause on the phone paused it (the computer's session read `is_playing: false`) and the card offered Play; Play resumed it.
- [x] With the phone's Audio permission off, the card said "Audio is turned off for this phone on the computer".

Owed:
- [ ] A real player with a title: a browser video, Spotify; Next and Previous.
- [x] Nothing playing: "Nothing is playing" (2026-10-19: something was playing on this box, so not reached). (seen 2026-10-23 on the OPPO against a throwaway server (S2) with the media seam: "Nothing is playing", then the song, then "Nothing is playing" again.)
- [x] The Sound sheet's output devices by name alone (2026-10-19, A71, throwaway server). Found there: each had its Windows endpoint id under its name; fixed, the id shows only for two devices with one name.
- [x] The card cleared to the error alone with Audio off (fixed after the run). (seen 2026-10-23 on the OPPO against a throwaway server (S2): with a song playing on the computer (the media seam) and Audio off, the card said only "Audio is turned off for this phone on the computer".)
- [x] Linux: with `mpv` and its MPRIS plugin playing, the card showed "VM Test Tone" by "Pocketdesk · mpv", and Pause on the phone paused it (`playerctl status`: Paused).
- [ ] Linux: `playerctl` missing.

## 59. The phone's media from the computer (T8d)

On the A71 against Windows, 2026-10-15, LAN, input off for the phone. The A71 (LineageOS) has no music player, so a throwaway instrumented test held a "playing" media session in Pocketdesk's own process; notification access was granted for the run and revoked after, and "My media on the computer" set and restored:
- [x] The phone's report reached the computer: `phone_media.json` held "Probe Song" by "Probe Artist", playing, all three buttons.
- [x] A next press and a play/pause press, written as the desktop app writes them, reached the session ("press: next", "press: pause"), and the report followed to paused.

Owed:
- [ ] The Sessions tab itself, and its buttons. (where: by hand)
- [ ] A real player (Spotify, a podcast app): its title, and the app's name (Android 11+ package visibility may give the package name).
- [x] After the review fixes (2026-10-15, the probe again): the song gone within seconds when Media was turned off and when the session ended; reported again 9 s after a server restart mid-session.
- [x] Found on that run: with Media turned back on the song did not return until it changed; fixed (the phone says it again each minute). Owed: re-check that it returns within a minute.
- [ ] The phone's setting turned off clearing the song; a press sent while the app was in the background not acting later. (where: by hand) (a real player on the phone.)
- [ ] Turning the setting on opening the notification access page. (where: by hand) (notification access already granted here.)

## 60. Pinch-zoom in trackpad mode (T9a)

adb cannot make multi-finger gestures; the engine has 21 JVM tests. Owed, by hand on the A71:
- [ ] In trackpad mode, two fingers spreading zoom the view, pinching zooms out, back to 1x. (where: by hand) (adb cannot pinch.)
- [ ] Two fingers moving together still scroll the desktop, and a scroll that drifts apart does not start a zoom. (where: by hand) (adb cannot pinch.)
- [ ] While pinching, moving the fingers pans the view; one finger lifting and landing again does not jump the zoom. (where: by hand) (adb cannot pinch.)
- [ ] A two-finger tap is still a right click, a three-finger tap a middle click.
- [ ] Zoomed in, the cursor's travel matches the finger's on-screen distance, and scrolling is not slowed by the zoom.

## 61. Portrait sessions (T9b)

On the A71 against Windows, 2026-10-15, portrait, input off for the phone:
- [x] The session split: the 21:9 desktop in the top quarter, the trackpad dock and shortcut bar below (before, a letterboxed strip and black).
- [x] After the review fixes: the chrome faded after a few seconds, leaving the whole desktop visible.

Owed:
- [x] The on-screen keyboard opening in portrait: the layout stayed split, the desktop kept its full top pane, and the key bar and keyboard sat over the dock (2026-10-15).
- [x] Turning the phone: on its side the A71 keeps one pane, the stream full screen (C5 changed this: it had split side by side, the stream on half the screen).
- [ ] A 16:9 desktop's pane, a monitor switch between shapes, picture-in-picture, and Pane: Single and Dual. (where: by hand)

After the owner tried it (2026-10-19: the chrome over the picture, a trackpad three quarters of the screen, and a trackpad in Direct touch), on the A71 against a throwaway server, input off:
- [x] Direct touch, held upright: one pane, the desktop centred with the link and window chips above it and the mode chip, keyboard and menu below, none over the picture.
- [x] Trackpad, held upright: the desktop in a pane with room above and below it for the same chrome, none over the picture, the trackpad and shortcut bar about 40 % of the screen.
- [x] Switching between Direct touch and Trackpad mid-session: the pane changes without a new decoder (three switches, the session held, no decoder surface change in logcat; 2026-10-19).
- [x] The chrome stays on screen when held upright (12 s untouched in both modes), and the menu opens with one tap (2026-10-19).
- [x] Turned on its side the chrome fades over the full-screen picture as before; turned upright again it comes back by itself (2026-10-19).
- [ ] Pinch-zoomed upright: the zoomed picture stays inside its area, not under the chrome (adb cannot pinch). (where: by hand) (adb cannot pinch.)
- [ ] Pane: two panes with Direct touch: taps land on the point under the finger in the smaller picture.
- [x] "Show connection details" on, held upright: the details, the link and the window chips sit above the picture in both modes (the bands follow the chrome's measured height).

## 62. A mouse on the phone (T9c)

No mouse was at hand; with none connected, a session on the A71 started and Back ended it as before. Owed, with a USB OTG or Bluetooth mouse:
- [ ] Motion, all five buttons and the wheel (both ways) reach the desktop, and a fast mouse keeps its travel. (where: other hardware) (a mouse.)
- [ ] The phone's pointer is hidden during the session and back over Home after Exit.
- [ ] Opening and closing the in-session keyboard: the mouse keeps working. (where: other hardware) (a mouse.)
- [ ] The mouse's Back button goes to the desktop and does not end the session. (where: other hardware) (a mouse.)
- [ ] Settings off: the phone's own pointer, no capture.

## 63. Contact names in texts (T8e)

On the A71, 2026-10-15 (no SIM, so no text could arrive):
- [x] Settings' Texts section shows "Names from my contacts", off; turning it on asked for contacts access, and denying left it off.

Owed (a SIM):
- [ ] A text from a contact shows "Ann (number)" in the notification and in Messages; a stranger shows the number only; a sender ID with letters gets no name.
- [ ] A text queued while the computer is away, then names turned off: it goes without a name.
- [ ] Desktop "keep the contact names" off: new texts carry none, and after a server restart the kept names are gone.

## 64. The control channel over the internet (T10a)

On the A71 against this box, 2026-10-16: the saved computer's control port was pointed at a closed port, so TCP failed as it does away from home:
- [x] The phone logged "No control link at home; trying the internet road", then connected; the desktop logged a control connection over the internet and admitted it (the phone's iroh key was registered).
- [x] Clipboard both ways, the battery and the 4 s clipboard polls ran on it.
- [x] After the review fixes: `pocketdesk link` to the phone reached it over this link and showed as a notification (a desktop push).

Owed:
- [ ] From outside the home network (mobile data, or another Wi-Fi), with Tailscale off: notifications, texts, battery and the phone's media reach the computer with the app in the background, and Send link reaches the phone.
- [ ] A phone with no iroh key registered (paired, never streamed on the LAN) is refused, with one log line, and works again after one session at home. (where: owner) (a session at home needs the throwaway's LAN port open.)
- [x] Unpairing on the desktop ends the internet link's packets at once: the phone's background link over the internet road gone within 5 s of `pocketdesk unpair` (2026-10-19, A71, throwaway server, by script).
- [x] A file offer to a phone on the internet link rides that link (2c; S2's 150 MB offer, #285), and with files over the internet off a send is refused at once with the reason (#288). (Seen 2026-10-24 on the OPPO against a throwaway server (S3).)
- [ ] The phone's battery over an hour with the link up in the background (iroh's 5 s heartbeat).
- [ ] A session riding a relay (no direct path) with the control link up at the same time. Founded: two endpoints with one key cannot share a relay (`server/tests/one_key_two_endpoints.rs`); since 2b both ride one endpoint. Owed on the VM, relayed (checklist §85).

## 65. The clipboard outside a session (T10b)

On the A71 against this box, 2026-10-16:
- [x] With "Computer's clipboard in the background" on and notification access, and the app in the background, text copied on the computer reached the phone's clipboard within one tick.
- [x] The "Send clipboard" tile sent the phone's clipboard text to the computer's clipboard.

Owed:
- [ ] Away from home (the internet link): both directions.
- [x] Desktop "Clipboard to phones" off: nothing pushed (C6: the phone linked, nothing in 40 s; on, it arrived in 5 s).
- [x] With it off, a session still gets the clipboard on request. (seen 2026-10-24 on the OPPO against a throwaway server (S3): with `clipboard_push = false`, a copy changed on the computer mid-session reached the phone by the session's poll.)
- [x] A phone with Clipboard off on the desktop gets no pushes (C6: linked, nothing in 40 s).
- [x] Linux (the Azure VM, headless Sway, this branch's release build): text copied with `wl-copy` reached the A71 in the background. The VM had no `wl-clipboard` at first; without it the computer's clipboard is never read (`wl-paste` is a runtime need on Wayland).
- [ ] Linux with an image on the clipboard, and a copy offering `x-kde-passwordManagerHint` (KeePassXC).
- [ ] Android 10–12: the tile's window reads the clipboard.

## 66. Answering the phone's notifications from the computer (T10c)

On the A71 against this box, 2026-10-16, with a throwaway chat app that posts a notification with Reply and "Mark as read" (not committed):
- [x] The computer showed it in full and kept it with its button and its reply.
- [x] A reply written as the desktop app writes it reached the app through its `RemoteInput`; "Mark as read" ran; a button it did not offer was refused by the server.
- [x] Found and fixed on the way: nearly every notification arrived as "New notification" (an app's default private was always hidden), and answers were dropped while the phone had no live link.
- [x] After the review fixes: a button that requires unlocking (`Approve`) was not offered, and a press of it was refused; reply and "Mark as read" ran again.
- [ ] "Hide sensitive content" on the lock screen turned on: the probe's notification arrives as "New notification" and offers nothing. (where: by hand)

Owed:
- [ ] The desktop app's Notifications tab itself (its buttons and reply box), and a real chat app (WhatsApp, Signal, Messages).
- [x] The switch off: nothing offered, an answer not run. On the OPPO with the fixture app's chat notification and a throwaway server, no session: with "Let the computer answer notifications" on, the computer kept it with "Mark as read" and a reply; with it turned off, an answer to that note came back `not_sent` ("answering is off on the phone") and the app ran nothing, and a new note offered nothing (2026-10-24).
- [ ] From away from home (the internet link).
- [ ] An action that opens an activity on Android 14+ (background launches may be blocked). (where: by hand)

## 67. Files from the computer without a session (T10d)

On the A71 against this box, 2026-10-16:
- [x] With "Files from the computer in the background" on and notification access, the app in the background and no session, the mirror listed the phone as linked with files, and `pocketdesk send … --wait` ended "saved on the phone", MD5s matching. Android 16 let the listener start the download at once.

Owed:
- [ ] A phone that refuses background starts: the "The computer sends a file" notification, and Save downloading it. (where: by hand)
- [x] A folder sent this way (C6: a folder with a sub-folder, no session, checksums matching).
- [ ] The desktop app's Files tab listing a linked phone with no session. (where: by hand)
- [ ] Away from home: `pocketdesk send` refused at once as not reachable.

## 68. Typing any character on Linux (F4)

On the Azure VM (headless Sway, this branch's release build) from the A71, 2026-10-16:
- [x] "Type phone clipboard" with `Héllo Wörld € 😀 தமிழ் ABC!` reached `wev` character by character through the virtual keyboard (the server logged "Text is typed through the compositor's virtual keyboard").
- [x] Found: with `/dev/uinput` not writable by the server's user, there is no injector at all, so not even text is typed, though the virtual keyboard needs no uinput.

Owed:
- [ ] Hyprland; a desktop with a non-US layout (`fr`), where text must still arrive as sent.
- [ ] GNOME or KDE (no virtual keyboard): capitals and `!@#` arrive through uinput with Shift.
- [ ] The in-session keyboard (IME text) as well as "Type phone clipboard".

## 69. "Send to phone" in the file manager (T10e)

On this box with the A71, 2026-10-16:
- [x] `send-menu` made the Send To shortcut (the server, `send-to-phone`, minimized), and `send-menu --remove` removed it.
- [x] `send-to-phone` with two files, with the phone linked in the background: both were saved, MD5s matching, and the desktop notification said what was sent.

Owed:
- [ ] Send To in Explorer itself, with several files and a folder. (where: by hand)
- [ ] Nautilus, Nemo and Dolphin on Linux.
- [ ] The desktop app's Settings switch, and `install` / `uninstall` adding and removing the entry. (where: owner) (`install` changes this computer.)
- [x] No phone connected: the notification says so. (seen 2026-10-24 on the OPPO against a throwaway server (S3): `pocketdesk send-to-phone` exited 1 and a toast said no phone is connected, read back from Windows' notification store.)

## 70. The phone's folders on the computer (T10g)

On the A71 against this box, 2026-10-16:
- [x] Settings "Folders the computer may open" → Add folder → Android's picker (Download/Pocketdesk) → Allow: listed with Remove; Remove emptied it.
- [x] With the app in the background, a list request (written as the Phone tab writes it) showed the folder and a sub-folder; a fetch saved the file in Downloads, MD5s matching.
- [x] Again after the review fixes: a hidden file neither listed nor sent when named; a fetch of a file deleted on the phone answered "gone.bin is not on the phone any more" with its folder; a list of a removed root answered "That folder is no longer shared"; a fetch with MD5s matching.

Owed:
- [ ] The desktop app's Phone tab itself (roots, folders, Up, Download). (where: by hand)
- [x] A folder of more than 2000 entries: of 2100, the first 2000 listed and marked as cut (`truncated`, the Phone files page's "Showing the first 2000 entries"); a file renamed between list and fetch: the fetch said "f1.txt is not on the phone any more" and nothing arrived (the runner's `y1-big-folder`, `y1-renamed`, the OPPO, 2026-10-24).
- [ ] A second computer asking: nothing answered.

## 71. Input on wlroots without uinput (T10f)

On the Azure VM (headless Sway, `/dev/uinput` root-only) from the A71 over the internet, 2026-10-16:
- [x] The server log: "Input injector: using the compositor's virtual pointer and keyboard".
- [x] Trackpad motion and a tap reached `wev` as pointer motion and a left press and release.
- [x] "Hi PD!" typed (capitals and `!`, through F4's per-character keyboard), and Enter and Esc from the shortcut bar (through the new keys keyboard).

Owed:
- [ ] Hyprland, river, labwc and Wayfire.
- [ ] Direct touch (absolute moves), scrolling, right and middle clicks, and a two-output layout.
- [x] After the review fixes: Ctrl+C and Shift+Left arrived with their modifiers (`wev`: depressed Control, then Shift; before the fix there was no modifiers event, so Ctrl+C was a plain "c").
- [x] Sway restarted under the running server: the next input reopened the virtual devices ("are back") and moved the pointer.
- [ ] Super+N, and the text fallback typed as keys.
- [ ] Privacy mode where `/dev/input` is root-only too: the local keyboard is likely not blocked.

## 72. New phone screenshots on the computer (T10h)

On the A71 against this box, 2026-10-16:
- [x] Settings "Send new screenshots" asked for photo access and turned on.
- [x] A screenshot (`input keyevent 120`, the app in the background) landed on the computer's clipboard (1080x2400) and in Downloads, MD5s matching.
- [x] An image added under `DCIM/Camera` was not sent; with the switch off, a new screenshot was not sent.
- [x] After the review fixes: a screenshot taken with the server stopped waited, and arrived about 20 s after it started (MD5s matching); revoking photo access turned the switch off.

Owed:
- [ ] A screenshot with the side keys, and a JPEG screenshot (One UI's other format). (where: by hand)
- [ ] Android 14+'s "selected photos only" answer, and Android 12 and older.
- [ ] Away from home (the internet road), and the Linux host.

## 73. The phone as a remote (T10i)

On the A71 against this box, 2026-10-16:
- [x] With Input off, Remote was refused: "The remote stopped: input not allowed" (server: "Input-only session refused").
- [x] With Input on, Retry reached the computer (found and fixed: Retry had reused the refused session), the controls showed once admitted, `status --json` said `control_only: true`, and the server log had no capture, encoder or audio for it.
- [x] A trackpad drag moved the computer's pointer; Exit ended the session on the computer.
- [x] Against a computer without T10i (the VM's older build): the remote did not hang once its session ended (found and fixed: the server never closed a finished session's connection; the phone now also gives up after 45 s).

On the Azure VM (headless Sway, uinput root-only) from the A71 over the internet, after the review fixes:
- [x] Admitted with no capture; into `wev`: Page Down, Right, F5, B, Play/Pause and Volume Up from the rows, "Hi PD" from the keyboard, trackpad motion and a tap as a left click.

Owed:
- [x] "Ask before each session" holds a remote before it is ready: held 10 s after Remote, the phone saying "Waiting for the computer to allow it…", turned down some 30 s later with no answer. (Seen 2026-10-24 on the OPPO against a throwaway server (S3).)
- [ ] The desktop app's prompt for a remote, clicked. (where: by hand)
- [ ] Over the internet road, and a phone driving while another has a picture session (driving rules). (where: owner) (a remote needs the Input permission.)
- [ ] I1: the computer's server restarted under a remote: "Reconnecting in N s…" on its card, then the remote back by itself, the talk timer still counting; Kick from the computer: not retried; Settings "Reconnect by itself" off: Retry only; after ten minutes, "Stopped trying" and the session's notification gone. (where: owner) (a remote needs the Input permission.)
  - Checked 2026-10-20 on the OPPO (CPH2359, Android 14) against the throwaway server: the server killed under a remote with a talk timer; first noticed only at 47 s (the transport's idle timeout), then, with I1b, at 14 s, "the computer stopped answering" and its countdown, and the remote ready again by itself 14 s after the server returned, the timer counting through.

## 74. The phone's battery without a session

On the A71 against this box, 2026-10-16, with "Computer's clipboard in the background" keeping a link and no session:
- [x] `dumpsys battery set level 12` (unplugged): `phone_status.json` said 12, and the computer warned "battery low (12 %)".
- [x] With no session listed at all, level 9 reached `phone_status.json`.
- [x] After the review fix (the live link only): with no session listed, 13 % reached `phone_status.json` and was warned about.

Owed:
- [ ] With only folders, answers or files keeping the link; with none on, nothing sent and no connection made; the link dropping just before a report (nothing dialed).
- [x] Over the internet road. (seen 2026-10-24 on the OPPO against a throwaway server (S3): with `adb reverse` removed the control link came by iroh and a battery report arrived as it came up.)

## 75. A second screen at the phone's shape (T10j)

On the Azure VM (headless Sway, no XWayland) from the A71 over the internet, 2026-10-16:
- [x] "Add a screen for this phone" in the picker: Sway made HEADLESS-3 at 1080x2400 right of the desktop, the session switched to index 1 and encoded 1080x2400, and a window moved onto it.
- [x] Found and fixed: Sway moved the desktop's own output (x 0 to 2360) when the screen was added; each output is now pinned first. Re-checked: the desktop's output stayed at x 0, the new screen right of it, streamed at 1080x2400.
- [x] After the phone left, the server removed the screen and its record; the window went back to the desktop's output.

Owed:
- [ ] "Phones may add a screen" off: refused with its reason; on Windows, GNOME or KDE: "only Sway and Hyprland can for now" (Hyprland: §245).

## 76. Hotspot and tethering in Check connection

JVM-tested only (the A71's build cannot start its hotspot from adb, and a computer joining it would mean changing this box's network). Owed:
- [ ] A computer joined to the phone's hotspot, saved under that address: "on this phone's hotspot or tethering".
- [ ] The same computer saved under its home address: the network finding, with "This phone is sharing its connection" beside it. (where: other hardware) (the phone's hotspot.)
- [ ] USB tethering (`rndis0`/`ncm0`), and the interface names on other makers' phones (Pixel's hotspot may be `wlan1`, not read).

## 77. This phone's screen on the computer (T10k)

A71 (Android 16) → this Windows box, LAN, debug builds, 2026-10-16:
- [x] "Show screen" on the saved computer; Android's consent ("Share entire screen"); the server admitted the cast, the relay handed it to the desktop app, and a window at the phone's shape (864x1920 encoded) showed the phone live: Home, then Settings, sharp once settled.
- [x] Found: the A71's encoder refuses the Baseline profile; the fallback to its default profile works (and now logs one line).
- [x] Turned to landscape: a new 1920x864 encoder, the window turned to landscape; turned back, back to portrait.
- [x] A Home press reached the window within about a second (sampled every 260 ms; not a stopwatch measurement). ffmpeg used about 6 % of one core and 115 MB on a mostly still screen.
- [x] "Stop sharing" from the status bar's chip: the session, the relay's cast, `cast.json` and ffmpeg all ended, and the window closed.
- [x] "Show its screen here" off for the phone: refused, and the phone's notification said "it does not allow this phone to show its screen".
- [x] Closing the window mid-cast: it stayed closed, ffmpeg stopped, and the cast went on.
- [x] `pocketdesk kick all`: the phone's cast service and its projection ended.
- [x] After the review fixes (cast-only state and stop, frames on the wire bounded): a cast shown again; then the computer's card tapped mid-cast opened a screen session, the cast ended quietly (no failure notification, `cast.json` gone), and the new session stayed live.

Owed:
- [ ] The latency against a stopwatch, and over the internet road (WAN, relayed and direct).
- [ ] The notification's Stop (the A71 showed only the redacted notification in the shade while locked), and Sessions' "Show screen" after the window was closed. (where: by hand)
- [ ] "Share one app" instead of the entire screen; a phone call or a secure screen (banking apps black out); a long cast's heat and battery. (where: by hand)
- [ ] The Linux desktop app (Wayland and X11), and a computer without `ffmpeg` (the window says so).

## 78. Events and hooks (ecosystem 1a)

A71 → this Windows box, LAN, debug server, 2026-10-16, with `pocketdesk events --json` following the log and a `session_started` hook copying its stdin to a file:
- [x] `session_started` (mode `screen`, transport `lan`) and `phone_linked` as the app opened a session; `phone_unlinked` when the app was force-stopped; `session_ended` once the server noticed the silence (about 30 s later, as designed).
- [x] The hook ran, with the event's JSON on its stdin.
- [x] A battery faked at 13 % and unplugged: `phone_battery` (13, not charging) and `phone_battery_low`.
- [x] Nothing about content at the default detail.
- [x] After the review fixes: a hook starting with a quoted program (`"C:\Windows\System32\cmd.exe" /C more > "…"`) ran through the queue with the event on stdin, exit code 0.

Owed:
- [x] `notification` and `link_received` from a phone at both detail levels: metadata gave the app and the host only, "Details in events" added title, text and URL. (Seen 2026-10-24 on the OPPO against a throwaway server (S3).)
- [x] `file_received` at both detail levels: a share from the phone by the internet road gave the size alone with `events_detail = "metadata"`, and the size and the file's name with `"full"` (the runner's `x1-file-received`, the OPPO, 2026-10-24).
- [ ] `text_received` at both detail levels. (where: sim)
- [x] "Event log" off (`events = false`): a notification and a link wrote no line. (Seen 2026-10-24 on the OPPO against a throwaway server (S3).)
- [ ] The desktop Settings hooks box saving a hook the server then runs. (where: by hand)
- [x] A hook killed at 30 s on a real server: a `ping -n 60` hook on `notification` gave `hook_ran` 32 s later with `timed_out: true` and no code. (Seen 2026-10-24 on the OPPO against a throwaway server (S3).)
- [ ] The 33rd waiting hook skipped, on a real server: 37 events of a kind within 30 s (a phone sends at most 20 notifications a minute, so another source).
- [x] Linux: a `file_received` hook using shell syntax ran through `sh -c`, the event on stdin and in `POCKETDESK_EVENT`; `events.jsonl` is `600` (the Azure VM, Ubuntu 24.04, 2026-10-24).

## 79. The Activity Center (ecosystem 1b)

A71 → this Windows box, LAN, debug server, 2026-10-16:
- [x] A screen session, then "Remote" with the phone's Input off: the log held `session_started`, `phone_linked`, `session_ended`, `session_refused`, the `hook_ran` of a `session_refused` hook (exit 0) and `phone_unlinked`.

Owed:
- [ ] The Activity tab itself on screen (its rows, filters, Show in folder): a click posted to the window did not reach egui, and real input into this box's desktop is not used for tests.
- [ ] Pairing and unpairing a phone showing as rows; a folder's Show in folder after it finished arriving. (where: by hand)
- [x] A guest grant's end logged as `phone_unpaired` though nothing writes the trust store (AY4). (2026-10-26, the runner's `ay4-grant-end` against a throwaway server on this Windows box: a 20-second grant written into its trust store, for an id no phone has, was logged as `phone_paired` at once and as `phone_unpaired` as it ended, 0 s late; main's server logged no `phone_unpaired` within 15 s of the end. The store was put back byte for byte.)

## 80. Named tasks (ecosystem 1c)

A71 → this Windows box, LAN, debug server, 2026-10-16, three tasks in config.toml:
- [x] Quick Settings, "Tasks on this computer": the three names, "Asked" marked as asking first; no command line on the phone.
- [x] "Say hello": "done (exit 0)" with its output on the phone; `task_started` / `task_finished` in the event log.
- [x] "Asked": "waiting for the computer's owner to allow it…", held in `task_requests.json`; allowed through `task_answers/` as the desktop app writes it; then "done (exit 0)" with its output.
- [x] "Slow" (`deadline_secs = 3`): "stopped at its deadline"; `task_finished` with `timed_out`.
- [x] After the review fixes: "Say hello" again over the live link, and "Slow" stopped at its deadline with what it wrote before it (its first lines) kept and shown on the phone.

Owed:
- [ ] The desktop app's Allow / Deny prompt itself (clicked, not written), Deny on the phone, and the Settings task editor. (where: by hand)
- [x] "Start my tasks" off: the phone gives up with "no answer" after 20 s. Found there: it showed the bridge's "The desktop did not answer over the control connection"; fixed, the computer answers at once and the sheet says 'Could not ask the computer: "Start my tasks" is turned off for this phone on the computer' (2026-10-19, A71, throwaway server).
- [ ] Linux (`sh -c`), a long output's end on the phone, and two phones at once.

## 81. Send from the browser (ecosystem 1d)

This Windows box and the A71, debug builds, 2026-10-16:
- [x] `pocketdesk browser-host --install`: registered with Chrome, Chromium, Edge, Brave, Vivaldi and Firefox (HKCU keys naming the manifests; the Chromium manifest allows only `chrome-extension://abojofjjnpcmejhdonndlegfaolfkcif/`); `--remove` took the keys and files away.
- [x] The host driven as a browser drives it (`pocketdesk.exe chrome-extension://…/` and framed JSON), with a session on the A71: a link answered "Sent to your phone" and showed in the phone's notification; an image (an SVG behind a redirect) arrived in `Download/Pocketdesk`, its MD5 matching the site's; `localhost` and an unknown request refused.
- [x] Found and fixed: images kept in the state folder were never sent (the server does not send its own folder's files); they wait in a folder of the user's own now.
- [x] After the review fixes, again through the host with a session on the A71: a PNG from Wikimedia arrived in `Download/Pocketdesk`, MD5 matching (it had answered 403 until the download named itself with a User-Agent); an SVG refused as not a picture Pocketdesk sends; a redirect to `127.0.0.1` refused with why; a link sent.

Owed:
- [ ] The extension itself loaded in Brave or Chrome and in Firefox (unpacked), and its menus and notifications. (where: by hand)
- [ ] Linux registration (`~/.config/<browser>/NativeMessagingHosts`, `~/.mozilla/native-messaging-hosts`), images waiting in `~/.cache/pocketdesk-browser`, and the desktop Settings switch.

## 82. Home Assistant over MQTT (ecosystem 1e)

This Windows box and the A71, debug server, 2026-10-16, a local broker (amqtt 0.12 on 127.0.0.1) and a subscriber on `homeassistant/#` and `pocketdesk/#`:
- [x] On connect: `availability` `online`, then the discovery configs (the server, sessions, cast, Activity, each paired phone's connection, the A71's battery and charging from its last report, a button per task) and the states; `home_assistant.json` says connected.
- [x] The A71 connecting: its `connected` and `sessions` went to `ON` and `1` within 2 s, with `session_started` and `phone_linked` on the event topic (kind and phone only).
- [x] A task button (`ask = false`): ran, `task_started` / `task_finished` logged with the device `home-assistant`; an ask-first one held in `task_requests.json` for the owner; a button for no task did nothing.
- [x] The switch off in config.toml: `offline` published within 2 s and the status file removed; on again, connected again.
- [x] The broker stopped: the status said why within a second; started again, the bridge was back within 5 s.
- [x] Found and fixed: a `live_sessions.json` left by an earlier run was published as live sessions for 2 s.
- [x] After the review fixes, the same broker reached as `localhost`: connected after 2.1 s (a connect the old 2 s tick would have cut short); a planted retained config and state for a phone that is not paired were cleared on connect; a planted retained `PRESS` started nothing, a live one started the task once, and an empty retained message (clearing it) started nothing.

Owed:
- [ ] Home Assistant itself (its Mosquitto add-on): the entities on its device page, the Activity entity's history, a button press from its UI.
- [ ] The desktop Settings section on screen (the switch, the fields, the status line), a broker with a password, and Linux.

## 83. What the phone tells other apps (ecosystem 1f)

A71 → this Windows box, debug builds, 2026-10-16, "Tell other apps what happens" on (set in the app's preferences through `run-as`):
- [x] A screen session: `session_started` (`MODE=screen`); Back out of it: `session_ended` (`REASON=left`).
- [x] `pocketdesk link` to the phone: `link_received`, with no link in it.
- [x] `pocketdesk send --wait`: saved, and `file_received` with `MIME=text/plain`, `SIZE=16`, no file name.
- [x] The switch off: a whole session told nothing.
- [x] After the review fixes: `session_started` once the picture came, `session_ended` (`left`) on Back.

Owed:
- [ ] Tasker or MacroDroid receiving them (no automation app on the A71), a remote's events, a send's `FILES_SENT`, a task's `TASK_FINISHED`, a link lost (`REASON=lost`), and the Settings row on screen.

## 84. The reliability pass before ecosystem phase 2 (R6)

The A71 against this Windows box, LAN, the release build of `main` at 0461632, input off, 2026-10-16. The samplers log the server's CPU, memory, threads and handles each minute, and the phone app's memory and temperature (`dumpsys meminfo`, `dumpsys battery`); the phone was on USB power.

- [x] Idle, no phone: 1.35 % of one core over 570 s (0.68 % on 2026-10-14), private 9–10 MB.
- [x] An hour with one session from start to end: 5.3 % of one core on average, private 82 → 87 MB with two one-minute spikes, handles flat; the phone flat.
- [x] Wi-Fi off 30 s, 11 times: back by itself 7–15 s after the Wi-Fi each time.
- [x] **Once, the server crashed** (exit 139) as a reconnected session started; not again in 11 more. A crash now leaves `crash.log` (PR #93).
- [x] The server stopped for 20 s: back 10 s after it listened, no tap.
- [x] **The control link lagged the stream** (18 s, over 50 s), so a file sent then failed "phone not connected". Fixed (PR #94): the link 4 s after the stream, a 1 MB file sent and saved, MD5 matching.
- [x] Seen: two streams opened on a Wi-Fi return (both encoded for about 4 s).
- [x] Seen: a 1 Mbit/s Wi-Fi link (after many toggles) made the session reconnect every 30–60 s and a 150 MB download fail. In a test (R6e, `server/tests/slow_link_session.rs`), 1 Mbit/s held 5 minutes but at 5–12 fps; with R6f's delivery ceiling and frame-rate steps it settled at 30 fps and about 480 kbit/s.

- [x] A 150 MB transfer broken by a 15 s Wi-Fi drop on a healthy link: stopped at 109 MB when the phone's Wi-Fi took about 60 s to rejoin and its retries ran out; sent again, it continued from there, MD5 matching.
- [x] One stream on a Wi-Fi return after PR #96.
- [x] The Linux host (Azure VM, over the internet): a 19-minute session at 1.33 % of one core, 3 Wi-Fi drops back in 10–13 s, a server restart back in about 12 s, idle 0.25 %. Found there: the example config stopped the server, VAAPI chosen with no GPU (PR #95), and files to a phone on the internet road never arrive (phase 2).

- [x] What doubled the idle cost on Windows (R6b): the folder pollers and the mirror's rewrite each second led the harness's ranking. After R6c's watcher the whole idle server is at 0.53 % of one core (35 MB), 570 s after a 30 s settle (1.35 % in R6).
- [x] A crash (exit 139) stopping the server 35 s into a session: about one round in 7 to 10, inside an unloaded GraphicsCapture.dll. With the library pinned, 30 rounds and no crash, then 10 on the reviewed build. Owed: whether the crashes after a reconnected session's setup were the same.
- [x] R6g: overlapping sessions against the real capture and sound on this box (`server/tests/overlapping_sessions.rs`), a release build: 200 rounds, 400 sessions, each captured and with the sound open, no error, none died early, the server ending both after every round, no crash. Owed: a control run without the capture library pinned, and a toast per session.

Owed:
- [ ] The A71's reconnects on a slow link, reproduced: the VM with `tc qdisc add dev eth0 root tbf rate 1mbit burst 32kbit latency 400ms`, 10 minutes with no reconnect, then climbing back once it is removed (R6f).
- [ ] A download that waits for the network (next phase, R6i).
- [ ] The idle cost on Linux after R6c (the VM), and with R6d's clipboard watch.
- [ ] R6d on the VM (Sway) with a phone linked: `pgrep -c wl-paste` stays at 1 over a minute, `wl-copy` text reaches the phone within 2 s, and the watcher ends when the phone unlinks.

## 85. iroh 1.3, one endpoint per computer, files over the internet road (2a–2d)

The A71 against this Windows box, 2026-10-17, debug builds of the branches, input off. "The internet road" here: the phone's saved control and stream ports pointed at closed ones (the §64 method), so only iroh reaches the computer (a direct path on this LAN).

- [x] 2a, iroh 1.3: a WAN session and an internet control link came up ("Handling a control connection over the internet", the session's transport `wan`), 60 s.
- [x] 2b, red test: two relay-only endpoints with one key on one relay: the first never connects (30 of 30 pings lost), the second does; two with their own keys both answer every ping. The shared endpoint is unit-tested (one endpoint for a session and a control dial with one key, closed with the last).
- [ ] 2b on a relayed path: A71 → the VM with direct UDP from home dropped, session and control link both up 10 minutes ("WAN · relayed").
- [x] 2c/2d, computer → phone: a 50 MB file over the internet link, saved, MD5 matching.
- [x] 2c/2d, phone → computer: a 50 MB share, in Downloads in 11 s, MD5 matching.
- [x] A 150 MB offer broken by 15 s without Wi-Fi: the phone's retries continued it ("The phone had 27869840 of 157286400 bytes; sent the rest"), MD5 matching; the iroh control connection itself survived the drop.
- [x] The remote file browser's download and a folder fetch over the internet road. (2026-10-25, the OPPO in a session by the internet road against a throwaway server: the runner's `ad3-dates` downloaded a file and a folder from the remote browser, and `ad2-big-folder` a folder of 2000 files, all arriving.)
- [ ] 2e: a screenshot copied on the computer lands on the phone's clipboard over the internet link (and phone → computer, when an app on the phone can copy an image). (where: by hand)
- [ ] A real WAN (the VM): 500 MB resumed with TCP 1716 unreachable.
- [ ] The too-old message against a computer from before 2c. (where: other hardware) (a computer running a release from before 2c.)
- [x] Both Settings switches off: a send refused at once, with the reason. (seen 2026-10-24 on the OPPO against a throwaway server (S3) by the internet road with `internet_files = false`: refused at once; its words fixed in #288 to name the setting.)

## 86. Two computers: pairing, the link, the clipboard and files (2f–2h)

Two real servers on this box passed `server/tests/two_computers.rs` (2026-10-17): a forged certificate and a wrong PIN paired nothing, the code paired, B listed A as a computer with the narrow profile and held A's iroh key, the link came up over iroh, a copy crossed each way (stand-in clipboards), a 3 MB file each way byte for byte, Forget dropped the link. With BK3 it passed again (2026-10-29) with an image each way on stand-in image clipboards (2 MB from A, offered on the link; 600 KB from B, told and fetched), neither sent back. Owed on two real computers (Windows, the R6a throwaway instance for A so the installed server is untouched, and the Azure VM for B):

- [x] Pairing by B's pairing link (asked through `computers_out/`, as Settings does) across the internet: "paired", then "linked"; B's trust store gives A Clipboard, Files and Links only, and ask first (the Azure VM, Ubuntu 24.04, and this box's throwaway server, 2026-10-24).
- [ ] The same from the desktop app: the link pasted in Settings → Other computers, the outcome shown, B's Devices tab. (where: second computer)
- [x] The link came back after both servers restarted (the Azure VM, Ubuntu 24.04, and this box's throwaway server, 2026-10-24).
- [ ] The link comes back after the network drops ("linked" again within a minute). (where: second computer)
- [x] The clipboard both ways with "Clipboard with my computers" on on both, within a few seconds across the internet (this box's stand-in file, the VM's X11 clipboard) (the Azure VM, Ubuntu 24.04, and this box's throwaway server, 2026-10-24).
- [ ] Off on one, nothing crosses either way; a password manager's copy stays. (where: second computer)
- [ ] An image both ways with "Clipboard with my computers" on on both (BK3): a screenshot copied on one is on the other's clipboard within a few seconds, pastes there as a picture, and does not come back; with "Files over the internet" off on either, it stays where it was copied. (where: second computer)
- [ ] A 500 MB file each way from the Files tab, broken (the network off for 15 s) and continued, MD5 matching; `pocketdesk send <name> <file> --wait`. (where: second computer)
- [x] A folder from A to B (a subfolder kept, the empty file left out and said) and from B to A, each under one new folder, MD5s matching, across the internet (the Azure VM, Ubuntu 24.04, and this box's throwaway server, 2026-10-24).
- [ ] Unpair on A (Settings → Other computers): the link goes, and B's Devices page still lists A until unpaired there; after that, a pairing again works. (where: second computer)

## 87. KDE Connect devices (3a–3c)

The A71 with KDE Connect 1.36.0 (F-Droid) against a throwaway server on this box (port 1720), 2026-10-17:

- [x] "Find" in the desktop app (the request file, as the app writes it): the phone dialed in, the v8 handshake completed over TLS, and the phone listed this computer under Available devices; one link, held.
- [x] Found on the way: a broadcast every 2 s while looking made KDE Connect dial again at each one and drop its link; now once per Find.
- [x] 3b, pairing from here: the phone showed the same code (260B880B) and Accept paired it; from the phone ("Request pairing"): the same code (EA788244) here, and Allow (the request file) paired it. Unpairing from the phone removed the pin here; it reconnected paired only with its certificate.
- [x] 3b, ping: from here the phone showed "Ping!"; from the phone ("Send ping") the server took it.
- [x] Found on the way: a null body (a ping's) made KDE Connect drop the link; a new link from one device was dropped from the list by its old one going.
- [ ] The desktop app's Find button, list, Allow/Deny and Pair on screen.
- [x] Find again after the 3a review: the device connected (paired) and held for the minute, one link, no churn.
- [x] After the 3b review: Pair from here (the request file), the phone showed the same code, Accept there held it here as accepted with nothing pinned, then Confirm (Allow with the code) pinned it. A request left past 30 s lapsed and the phone's prompt went with it.
- [ ] Cancel after the device's Accept unpairs it on the phone; a second request from the phone while one waits shows nothing new. (where: other hardware) (KDE Connect's app.)
- [x] 3c, battery: the A71's KDE Connect sent it as the link came up (100 %, charging), kept in `phone_status.json`.
- [x] 3c, the clipboard from here (the clipboard stand-in file): pasted on the phone. Found: the watcher rested while only a KDE device was connected, so nothing went; fixed.
- [x] 3c, the clipboard from the phone ("Send clipboard" in KDE Connect): the computer's set.
- [x] 3c, files: with Files off, a 3 MB file from KDE Connect's "Send files" was refused and nothing written; with Files on (the permissions request), it arrived in Downloads (the stand-in folder), MD5 matching, marked as downloaded (ZoneId=3), listed in `received.json`.
- [x] After the 3c review: Ring (now `kdeconnect.findmyphone.request`) rang the A71, whose find-my-phone plugin turned on for this computer; stopped with FOUND IT.
- [x] Unpaired here while away (the pins edited with the server stopped), the A71 came back thinking itself paired and was told it is not: KDE Connect moved this computer to Available devices.
- [x] Found and fixed: the battery the A71 sent as it accepted was dropped while the owner confirmed; now held and kept at pairing (none before Confirm, 100 % right after).
- [x] Files again after the review's intake changes: Files turned on with the one-switch request, a 3 MB file kept as `pd-kde-3c (1).bin` beside the first, MD5 matching, nothing left in `kdeconnect_parts/`.
- [ ] 3c, a text or link share refused with its notice, the low-battery warning from a KDE device, and the switches, battery and Ring on screen.
- [ ] A device that broadcasts first (this computer dialing it): not built (the receive half waits). (where: other hardware) (KDE Connect's app.)
- [ ] Linux, with `kdeconnectd` holding UDP 1716.

## 88. The desktop app's shell (U1)

On this box, the app's own window captured (no input into it):

- [x] The navigation down the left in its groups; Settings at 720×480 scrolling, its heading and purpose shown.
- [x] File names in Hindi, Korean, Thai, Arabic, Chinese and Tamil drawn (they were boxes).
- [x] Windows UI Automation reads the navigation, the group titles, the page's heading and its text.
- [x] A second run opened on the page the first had shown.
- [x] Settings' Save bar after an edit, Undo taking it away and Save writing the file and saying "Saved." (C4's harness).
- [ ] A notice clearing after 6 s, "Copied.", and the two settings' switches while their change runs. (where: by hand)
- [ ] Narrator reading the app; the Linux build (Orca, the Noto fonts through fc-list).
- [ ] A line mixing Arabic or Hebrew with Latin (egui has no bidirectional layout), read by someone who reads it. (where: by hand)

## 89. The phone's navigation and feedback (U2)

On the A71, against this box and a throwaway server reached through `adb reverse` (phone-only taps; the throwaway's Input off for the phone):

- [x] Back from Settings, Add computer and the scanner to Home; from the pairing confirmation, cancelling it; from the remote, ending it.
- [x] A tapped computer that does not answer says "Checking whether it is awake…", and the internet try ends in about 16 s (31 s before).
- [x] A remote that could not connect says why in plain words.
- [x] Lock's question from the session's sheet and from the notification's "Lock desktop"; Cancel both times, and the server logged no privacy request.
- [x] The pairing sheet: the PIN field, Pair, "Show a PIN on the computer", Cancel; the eye says Show PIN and Hide PIN; paired with a PIN.
- [x] A wake's result as a snackbar that goes by itself; the scanner's Cancel and its hint.
- [ ] Lock confirmed, and refused with Power off (the server's answer is unit-tested): never against this box, so on the VM or a spare computer.
- [ ] Ring's snackbar (it rings the computer), and a shortcut key's failure message on a dropped link. (where: owner) (it sounds a siren on this computer.)
- [ ] TalkBack reading the snackbars and the checking card.

## 90. Names on both sides (U3)

On the A71, against a throwaway server named "Test Desk" (`COMPUTERNAME`) reached through `adb reverse`, and the desktop app's own window:

- [x] A computer's card shows its name after a connection, with its address and ports under it; Rename to "Lab box", and clearing it, back to its own.
- [x] The computer keeps the phone's name at pairing (Android's device name), and a name set in the phone's Settings, changed mid-run too (the link reopens), and the device name again once cleared.
- [x] `pocketdesk devices --json` gives `name`; the desktop app's Devices page shows the name over the id.
- [ ] Rename on the desktop's Devices page, and the approval prompt's "(calls itself)" (they need clicks).
- [ ] A computer's name from a scanned pairing code, the session notification and launcher shortcuts by name, and "Lock <name>?". (where: by hand)
- [ ] The Linux host (its kernel host name), and a phone whose Android name holds a person's name.

## 91. Ring the phone from the computer (N1)

On the A71, against a throwaway server reached through `adb reverse`; each ring kept to seconds:

- [x] "Ring from the computer" on, the app in the background and the screen off: `pocketdesk ring` rang it on the alarm stream within about 4 s.
- [x] It went by itself after 30 s; Stop from the shade silenced the next one at 8 s; the alarm volume was back as it was.
- [x] With the switch off, the computer sent the ring and the phone dropped it ("not rung"); the switch shows its change at once (it had not, with eight others).
- [x] After the review: with the remote open (and the background link up), a ring sounded through the remote's own watcher with its Silence dialog, the alarm stream at 7 of 7 while it rang and back at 6 after Silence, the notification gone.
- [ ] The desktop's Ring button on screen (it needs a click), Ring off in Devices refusing it, and once a minute from the button.
- [ ] Do Not Disturb with alarms allowed and not; a phone with a secure lock screen (the full-screen ring and Stop); a phone where the full-screen permission is not granted. (where: by hand)
- [ ] The Linux host.

## 92. Phone → computer text in one tap (N2)

On the A71, against a throwaway server with a stand-in clipboard (`POCKETDESK_CLIPBOARD_FILE`):

- [x] Android lists "To computer" among the apps that take selected text, and its intent put the text on the computer's clipboard.
- [x] The connect shortcuts carry the share category (long-lived); a share through a computer's shortcut id reached that computer, and one through an unknown id went nowhere.
- [x] After the review: the connect shortcuts' ids carry the token; a share through the real id reached the computer, one through the old `connect:<address>` form (as another app would forge it) went nowhere, and the selection menu's text still arrived.
- [ ] "To computer" in a real app's selection menu, on screen; the Sharesheet's Direct Share row showing the computers (adb opens only the app chooser).
- [ ] A copy marked sensitive (a password manager's) asking first through the tile. (where: by hand)

## 93. The phone's Home card, Add form, Settings and session menu (U4)

On the A71, against a throwaway server (`adb reverse`, input off for the phone):

- [x] Home's card: the name with its status line, Connect, Remote and Show screen on one row, the ⋮ menu with Remove last in red.
- [x] The Add form: the top bar's arrow goes back, the example address shows, the URI keyboard with Go, and the label toggles the switch.
- [x] Settings scrolled through in its groups; an ⓘ shows a summary in full without toggling its switch; Ring from the computer still off.
- [x] A session: no dot while connecting, "Good connection" once streaming over the internet road; a refused session shows none.
- [x] The session menu: the groups, segmented choices (Trackpad chosen, the chip followed), no chevron on Ring, Lock, Blackout and picture-in-picture.
- [ ] TalkBack on a card ("Connect"), a Settings row (one stop) and a heading.
- [x] "Show connection details" on, during a session: the numbers and the computer's battery (fps, kbps, rtt, delay, lost, "computer 55%⚡" and the caption) (2026-10-19, A71, throwaway server, by script).
- [x] A row's "Allow notification access" with a feature on and access off. (seen 2026-10-24 on the OPPO against a throwaway server (S3): access revoked with `cmd notification disallow_listener`, Settings offered the row, which opened Android's notification access page.)
- [x] Spanish and Tamil (the app's own language set by `cmd locale`): the card's buttons fit (Tamil wraps Show screen to a second row), and the four quality choices fit after the review.
- [ ] Landscape: the bottom chrome with 48 dp chips. (where: by hand)

## 94. The desktop's Settings and words (U5)

On this box through the app's own window (screenshots only), with a throwaway config and state:

- [x] Settings in sections, Connection and Phones open, each heading with what it holds; rows with their notes under them.
- [x] Devices: "Unpair…" and a battery's age as "9 min ago"; Files with nothing to send to says which phones and computers can take a file.
- [ ] Opening and closing sections; a change shown as applying now or after a restart in the save bar, and the restart notice naming it. (where: by hand)
- [ ] A narrow window wrapping every row; a section with a problem held open. (where: by hand)
- [x] Unpair's question for a phone, Cancel keeping it and Unpair removing it (C4's harness, `desktop/src/ui_tests.rs`).
- [ ] Unpair's question for a computer. (where: by hand)
- [x] Pair a phone and Overview buttons on the empty pages (C4's harness: Devices, Sessions and Files).

## 95. The phone app in Spanish and Tamil (U6)

On the A71 with the app's language set by `cmd locale set-app-locales` (reset after), against a throwaway server:

- [x] Tamil: Home's bottom row wraps to two lines; a session's chip says நேரடித் தொடுதல் as its menu does; the connection details in Tamil, clear of Exit after the fix.
- [x] Spanish: the details (retardo, perdidos, equipo, "tasas en 1,5 s"), the chip "Toque directo", and the shortcut bar's Ctrl+Alt+Supr and Impr Pant.
- [x] The keyboard bar's keys in Spanish: Ctrl, Alt, Mayús, Super, Esc, Tab, Inicio, Fin, Re Pág, Av Pág, Supr, Insert. (Seen 2026-10-24 on the OPPO against a throwaway server (S3).)
- [ ] The remote's presenter keys in Spanish. (where: owner) (A remote needs the Input permission.)
- [ ] Every screen in Spanish and Tamil for text that runs out of its box. (where: by hand)

## 96. Answer a phone notification in the toast itself (N3)

On this box with the A71 and a throwaway chat app (not committed) posting Reply and "Mark as read":

- [x] The phone's notification reached the computer as a toast whose delivered XML (read from the notification history) holds the reply box, Send and "Mark as read"; the server kept it answerable; clearing it on the phone took the toast back.
- [ ] Typing a reply in the toast and pressing Send: the phone's app gets it (its RemoteInput), at most 10 a minute. (where: by hand)
- [ ] Pressing "Mark as read" in the toast, and from the Action Center after the banner has gone. (where: by hand)
- [ ] Settings "Answer in the notification" off: the toast is plain. (where: by hand)
- [ ] Linux: a notification server with actions (mako's `makoctl invoke`, dunst's menu) and KDE's inline reply.

## 97. The phone as the computer's speaker and mic (N5)

On the A71 against this box (a throwaway server, the internet road):

- [x] "Sound" in the saved computer's menu opens a sound session: admitted, "sound only" in `pocketdesk status --json`.
- [x] The computer's sound decoded and playing on the phone (its `AudioTrack` started, not muted), going on with the phone's screen off.
- [x] The phone's mic share started and its frames reached the computer's mic relay (this box has no virtual cable: the relay said so).
- [x] With Audio and Mic off for the phone: refused, the phone naming the switches to turn on.
- [x] Disconnect in the notification ends it on both ends.
- [x] After the review fixes: with Mic off, the mic switch greyed with its reason; the computer's notification says "a phone is this computer's speaker and mic"; the server stopped and started again, the session counted down and came back with the sound playing; Lock desktop from the notification asks (cancelled); a change of permissions ends it with that reason, no retry, the service released.
- [x] Ten minutes without the computer: it stops trying and releases the service. (2026-10-25, the runner's `af4-sound-gives-up`, the media volume at 0: a sound session admitted, the computer stopped, the service released 10.9 and 10.8 min later.)
- [ ] By ear: the computer's sound on the phone (lag, quality, across the room).
- [ ] Windows with VB-CABLE: the phone's mic heard in a recording or a call on the computer.
- [ ] Linux: the computer's sound through PipeWire and the phone's mic as "Pocketdesk Mic".
- [ ] An hour with the screen off: the session holds, and what it costs the phone's battery. (where: by hand)

## 98. An Android 17 pass (N4)

Owed, on an Android 17 device or the API 37 emulator (the emulator here stalled under both software and host rendering, so none of this has run; the owner will check it):

- [ ] The app starts, asks for local network access, and a session works once it is granted. (where: other hardware) (Android 17.)
- [ ] Ring from the computer with the app in the background and `adb shell cmd audio set-enable-hardening enable`: the notification sounds at the alarm volume, the volume is not raised, and no `AudioHardening` entry names the app. (where: other hardware) (Android 17.)
- [x] On Android 16 and older (the A71): the ring still raises the alarm volume and puts it back. (seen 2026-10-24 on the OPPO against a throwaway server (S3) on Android 14 with #284: two rings raised it 6 to 16 and put it back to 6.)
- [ ] Settings shows the Android 17 notes beside "Ring from the computer" and "Show texts on my computer".
- [ ] A touchpad connected to the phone drives the computer's pointer and scrolls during a session: a tap and a press of a clickpad click, two-finger scroll goes the right way at a sensible step, and a game controller's touchpad does nothing unwanted.
- [ ] A text with a code: does it reach the computer at all after the three hours, and with its own time? (where: sim)
- [ ] A ring that raised the volume on Android 16, cut short, then the phone on 17: the volume is put back when the app is opened. (where: other hardware) (Android 17.)
- [ ] A screen, remote and sound session with the screen off: the computer's sound keeps playing (the session's foreground service holds while-in-use). (where: by hand) (by ear.)
- [ ] A tablet-size window: the session lays out, rotates and resizes (orientation limits are ignored there).

## 99. The phone panel and a Linux tray (N6)

- [x] Overview on this box with the A71 (a throwaway server): in a session, then linked with its last session; Send link… opens its box, Cancel closes it; Send file… opens Files with the phone chosen.
- [x] Linux tray in WSL on a private D-Bus session with a stand-in watcher: registered with its title, category and icon; the menu's three entries; a click on the icon, Pair and Quit reach the app; no watcher, no tray.
- [ ] Send link… sends a typed link from the Overview, and Ring rings from there.
- [ ] The tray in a real panel: KDE Plasma, waybar or swaybar, GNOME with the AppIndicator extension. Closing hides the window to it, Open brings it back, Pair opens Pair, Quit quits.
- [ ] A panel restarted while the window is hidden: the item comes back, and starting the app again raises the window.
- [ ] Wayland (Sway, Hyprland, KDE's Wayland session): closing the window quits; the tray's entries work while it runs.

## 100. GNOME and KDE hosts that work unattended (N8)

Owed, on a GNOME VM (Ubuntu 24.04, a GNOME session) and KDE where one allows. KDE Plasma 6.8.2 ran headless on 2026-10-31 (`kwin_wayland --virtual` in a throwaway container on the laptop, the portal capture driven by `core/tests/portal_live.rs` rather than a phone; status-history has the details). GNOME 51.1 ran headless on 2026-11-01 the same way (`gnome-shell --headless --virtual-monitor 1280x720` over a booted container, xdg-desktop-portal-gnome 51.0, the same probe; status-history has the details):

- [x] KDE, headless: the portal's screen arrives (about 58 fps of an animated window, once the capture offered its formats; before that fix no frame ever came), at the size the compositor settled on.
- [x] KDE, headless: "Remember the screen-sharing grant" on, the ScreenCast dialog answered once (its screen ticked, then Enter); the next session started in 0.1 s with no dialog. A RemoteDesktop grant's token restored too, with the pre-authorization below taken back.
- [x] KDE, headless: allowed ahead (`kde-authorized`, `remote-desktop`, the guide's "KDE Plasma: no dialog at all"), a RemoteDesktop session started with no dialog at all, by the name `dev.pocketdesk.Pocketdesk` once the server registers it; taken back (`no`), the dialog came again. Unanswered, the dialog ends the session after one minute, not two.
- [x] KDE, headless: input through the RemoteDesktop portal reached a `wev` window: pointer moves, a left click, the `a` key, and `é` by keysym.
- [x] KDE, headless: the wheel through the portal. Before, one notch arrived as a 1-pixel scroll (`axis` 1.0, three notches 3.0, no `value120`: KDE's backend hands `NotifyPointerAxisDiscrete`'s steps to KWin as pixels), so it barely scrolled. Since 2026-10-31 the server tells KDE a notch as `NotifyPointerAxis` at 15 (a mouse notch's axis value, as uinput and the wlroots path give): a `wev` window got 15.0 a notch down, -15.0 up, 45.0 for three, and 15.0 and -15.0 across; still no `value120`, which KDE's fake input cannot carry. GNOME keeps the discrete steps (mutter makes each a real wheel click): checked below.
- [x] GNOME, headless: the portal's screen arrived as BGRx at 1280x720 (the virtual monitor's size, a variable rate; the probe's 1920x1080 at 60 fps was only its ask): 105 to 132 frames in 3 s of an animated window (the capture is damage driven, so a still screen sent 1 to 4), the same in a screen-only session and one with input.
- [x] GNOME, headless: one combined "Remote Desktop" dialog (a ScreenCast-only session got "Share Screen"), "Remember This Selection" ticked already, the virtual monitor already selected, and "Allow Remote Interaction" OFF. Answered by script (the switch, then Share): the session started, its restore token was kept (`remote=true`, a ScreenCast-only session keeps the screen's), and the next session, named and unnamed alike, started in 0.1 s with no dialog. With the switch left off the session still starts and shows the screen, but every input call fails ("Session is not allowed to call NotifyPointer methods"): the server says so once in its log and nothing else.
- [x] GNOME, headless: input through the portal reached a `wev` window: a click at 0.27, 0.2 of the screen landed at (25.3, 7.8) in a window whose corner was at (320, 136), `a`, `b` and Escape by evdev code and by keysym. Not there: `é` by keysym sent no key event at all (mutter's virtual keyboard takes only keysyms the active layout has; the container's was US, which has no `é`), so accents on GNOME without uinput depend on the layout. A first key right after a click showed only its release in `wev` (its press came inside `wl_keyboard.enter`'s array, which `wev` does not print).
- [x] GNOME, headless: the wheel. `scroll:1`, `scroll:-1`, `scroll:3` and `hscroll:1` each step reached `wev` as one `axis_value120` of 120 (-120 up) with `axis` 10.0, the right axis; four fine turns of 30 (`fscroll`) made one notch at the fourth; no kinetic or pixel scroll.
- [x] GNOME, headless: naming (`NAMED`): the portal said "App info not found for 'dev.pocketdesk.Pocketdesk'" until the desktop file's `Exec` program existed (GLib drops a desktop file whose Exec is missing, so a container with only the file, and not `/usr/bin/pocketdesk-app`, stays unnamed); with both it named the server and the grant kept under that name restored. GNOME's dialog says "An app wants to share your screen" either way.
- [x] GNOME, headless: the dialog cannot be passed with no input device at the display: only a click at the virtual monitor answered it (Enter did nothing, though the dialog may not have had the keyboard; the click on Share did). Mutter's own `org.gnome.Mutter.RemoteDesktop` and `ScreenCast` took a click, a key and a frame from a throwaway script of the same user with no dialog at all, as any program of that user can; that script only answered the dialog and snapshotted the screen, and the server has no such path.
- [ ] "Remember the screen-sharing grant" on: a session from the phone asks once at the desk; a second session and a reconnect start with no dialog. (KDE and GNOME headless above, by the probe; a phone session at a real desk owed.)
- [ ] Without uinput access: the phone's taps, typing (accents, emoji), keys and the wheel (its direction, one click a notch) reach GNOME through the RemoteDesktop portal; a remote without the screen is told it gets no input there. (Headless 2026-11-01: taps, keys, ASCII typing and the wheel arrived, accents not on a US layout, and a grant with "Allow Remote Interaction" off gave no input and no word to the phone; owed: a phone, a layout with accents, emoji.)
- [ ] Two phones at once, then one leaving: the other's picture and input go on.
- [ ] Revoking in GNOME's settings brings the dialog back; Forget the grant and turning the setting off make the next session ask.
- [ ] No RemoteDesktop portal (or refused): the screen alone.
- [ ] The server started as a systemd user service: does the portal keep its restore data with no desktop app id? (Unnamed, KDE kept and restored both tokens under the empty id; the server now names itself `dev.pocketdesk.Pocketdesk` where the package's desktop file is installed. The unit itself is still owed on a live desk. Answered 2026-11-01 from the unit and systemd's rules: a user unit gets only the user manager's environment, never the session's, and Plasma's `startplasma-wayland` sets `XDG_CURRENT_DESKTOP`, `KDE_FULL_SESSION` and `KDE_SESSION_VERSION` itself and carries KDE's `KUpdateLaunchEnvironmentJob`, the job that pushes them to the user manager and D-Bus activation (read from the 6.8.2 binary's strings, not run), while `plasma-workspace.target` is `Before=graphical-session.target`, which the unit starts after; the same rig showed the converse on GNOME, where the manager had no `XDG_CURRENT_DESKTOP` until the session set it, and the portal then offered no ScreenCast. Still to see on a real Plasma desk: `systemctl --user show-environment | grep -E 'XDG_CURRENT_DESKTOP|KDE_FULL_SESSION'`.)

## 101. KDE Connect, next steps (N9)

On the A71 with KDE Connect 1.36 (F-Droid), paired with a throwaway server on this box, notification sync on:

- [x] A notification posted on the phone shows here as a toast (its app, title and text); closing it there takes the toast away.
- [x] Notifications already on the phone when it connects (marked silent) are not shown.
- [x] With the device's "Show its notifications here" off, nothing shows.
- [ ] A chat app's notification, an update to one (replacing the toast), and a flood held to the limit. (where: other hardware) (KDE Connect's app.)
- [ ] Linux: the notification over D-Bus, and closed by its id.

## 102. The phone's background cost (N7)

On the A71 against a throwaway server, with the clipboard, files and ringing on in the background, the screen off for an hour, USB in, the battery logically unplugged:

- [x] Before the cuts: 21.0 s of CPU in the hour (0.58 % of one core), no wake locks, no alarms, deep idle all hour.
- [x] After the cuts: 15.9 s (0.44 %), the same otherwise.
- [ ] The same hour on battery, without USB: the battery's drop, and the CPU while the phone really sleeps. (where: by hand)
- [ ] Over Wi-Fi rather than `adb reverse`: the radio's wakes and bytes for the link's keepalives. (where: by hand)
- [ ] A release build (R8): the CPU again. (where: by hand)

## 103. Transfers you can watch and stop (C1)

On the A71 against a throwaway server on this box, a 1.5 GB file over the internet road (the computer's ports out of the phone's reach), the phone in the background with files on:

- [x] A large file sent to the phone: "Under way" on the Files page with its bar and speed ("32 % · 10.2 MB/s"), and the phone's notification with the speed ("9.4 MB/s") and Cancel.
- [x] Cancel on the computer (the app's button, through UI Automation): the phone's retry was refused and it stopped ("cancelled on the computer"), and the Sent list says "cancelled on this computer".
- [x] Cancel on the phone (the notification's button): the computer's row went, the Sent list says "the phone declined it: cancelled on the phone", and the phone's transfer service stopped.
- [x] Sending the same file again continued from what arrived (615 MB), its speed starting from 0 rather than counting the jump, and was saved whole.
- [x] A folder cancelled on the computer: one Cancel stops all of it ("4 of 4 files not sent"), nothing more arrives, and no part is left on the phone (C6 fixed the part kept after the computer's Cancel; the phone's own Cancel keeps it, so a resend continues).
- [ ] A folder cancelled on the phone: the app's notifications sit folded under "Silent" in the shade, so its Cancel was not reached by script (a single 1.5 GB file's was, in C1). (where: by hand)
- [x] A share from the phone cancelled on the computer, then shared again. (seen 2026-10-24 on the OPPO against a throwaway server (S3) by the internet road: 150 MB cancelled through `transfer_cancels/` at 20 MB, the phone said "Not sent: 1 of 1" and "The computer refused the file: cancelled on the computer", nothing kept; shared again, whole in 16 s, MD5 matching.)

## 104. Control the phone from the computer (C8)

On the A71 against a throwaway server, the cast over the internet road through a relay, control sent by a test client that speaks the window's relay messages:

- [x] Home, Recents, Back and the shade.
- [x] A tap into Settings' search, text typed into its field, and Backspace and Enter; quick typing then Backspace.
- [x] A drag scrolled a list, the wheel scrolled it both ways, and a long press opened an icon's menu.
- [x] The service turned off: the phone said control is off within a second, and its notification changed.
- [x] Latency: 40 to 75 ms from a click to the first changed frame from a still screen; 85 to 200 ms to a transition's first large frame.
- [ ] The window by hand: a click, a drag, the wheel, the right and middle buttons, typing, the bar's buttons, Watch only, and a drag that leaves the window.
- [ ] The phone locked with a PIN: taps and typing refused, Back and Home taken. (where: by hand)
- [ ] A password field. (where: by hand)
- [ ] Over the home network (not the relay): latency again. (where: owner)
- [ ] Rotation: taps land right after the phone turns.
- [ ] Android 13+ sideloaded: the restricted-settings step.
- [ ] Advanced Protection (Android 17): the service refused.
- [ ] Linux.

## 105. Choose where received files land (C2)

On the A71 against a throwaway server, the phone in the background with files on:

- [x] A folder picked in the phone's Settings; a file from the computer saved there (checksum matching), the same again as `name (1)`, and a folder with a sub-folder arriving whole.
- [x] The picked folder deleted: the next file in Downloads/Pocketdesk, and the notification says why.
- [ ] The computer's chosen folder with a phone's share, a KDE device's file and another computer's; a folder that is gone; Settings' Choose folder… and Use Downloads.
- [ ] The phone's grant taken back in Android's settings, then a file. (where: by hand)
- [ ] A download broken and continued in a picked folder. (where: by hand)
- [ ] A picked folder on an SD card or a cloud provider.
- [ ] Linux.

## 106. Notifications that wait and go later (C3)

On the A71 against a throwaway server:

- [x] The computer stopped, a notification posted 2 s later, the computer back 65 s after: it arrives within 10 s, "Sent 1 min late", `late_secs` in its event.
- [x] A notification closed on the phone closes its toast at once.
- [x] An hour in forced deep idle (USB in): all 12 arrive within a second.
- [ ] Doze on battery without USB, where the phone suspends; a notification waiting through it and arriving marked late. (where: by hand)
- [x] Settings "When the computer is out of reach" chosen on screen (A71, by taps on the phone, 2026-10-19): Don't wait dropped a notification posted while the computer was away; Wait up to an hour kept one and sent it once the computer was back, its event saying 127 s late.
- [ ] "Wait up to 10 minutes" on screen, and one posted more than 10 minutes before the computer comes back.
- [ ] A computer from before C3: notifications arrive once each, as before. (where: other hardware) (a computer running a release from before C3.)
- [x] The computer's Notifications permission off: nothing waits on the phone. A notification posted then was refused (logged once) and did not arrive in the minute after the permission was turned on again (2026-10-19, A71, throwaway server, by script).
- [ ] Linux: the late line in a D-Bus notification.

## 107. The desktop app's headless harness (C4)

`desktop/src/ui_tests.rs` drives the app through AccessKit with `egui_kittest`, over throwaway state and config folders (`cargo test -p pocketdesk-desktop`):

- [x] Every page opens from the left, with its purpose (Pair in a test of its own).
- [x] Devices with nothing paired says how, and its button opens Pair; Sessions without a server sends the owner to Overview; Files with nothing to send to offers to pair.
- [x] Unpair… asks by name; Cancel keeps the phone, Unpair removes it from the trust store.
- [x] The Overview shows a paired phone with its battery, Ring, Send file… and Send link….
- [x] A change in Settings brings the save bar; Undo takes it away; Save writes `config.toml` and says "Saved.".
- [x] A one-off look: the Overview, Devices and Settings in both themes drawn on this box's GPU with the `snapshots` feature, then deleted (CI's are the ones kept).
- [x] The committed pictures drawn by CI's software Vulkan, and the comparison passing there (PR #131).
- [ ] Clicks through the app's own window that a harness cannot stand in for: the tray, drag and drop, the cast window.

## 108. The phone with large fonts, landscape and TalkBack (C5)

On the A71 (1080×2400 at 420 dpi):

- [x] Every clickable node on Home, the Add form, Settings, a session and its menu labelled and at least 48 dp each way (uiautomator's tree, which TalkBack reads; rows cut by a scroll edge aside).
- [x] Font scale 1.3: Home, Settings, a session and its menu fit.
- [x] Font scale 2.0: Home and Settings fit; the session menu's choices are radio buttons, one per line; no nodes overlap between the chrome's groups (uiautomator's bounds, at 1.0, 1.3 and 2.0).
- [x] On its side: Home fits, and a session's stream fills the screen with no trackpad dock.
- [x] The choice row at 1.0 and 2.0, with four options and with three, in a Compose instrumented test (`ChoiceRowTest`).
- [ ] A TalkBack walk by hand: Home, the Add form, Settings, the session menu (TalkBack's tutorial takes the screen when it is turned on from adb, and adb cannot read which node it reads).
- [ ] Split screen: Home and a session in half a screen. (where: by hand)
- [ ] Landscape with the keyboard open (§26). (where: by hand)
- [ ] Spanish and Tamil at 1.0, 1.3 and 2.0 (a long word such as "Individual" may already make a list at 1.0). (where: by hand)

## 109. The owed checks by where they run (C6)

- [x] `docs/owed-checks.md`, generated by `scripts/owed_checks.py`, held to the checklist by CI.
- [x] The batch run here on 2026-10-18 (each ticked in its own section): sound underruns (§25), the background clipboard's two switches (§65), a folder with no session (§67), a folder cancelled on the computer (§103). Found and fixed: a download cancelled on the computer kept its part on the phone.
- [ ] The rest of "here": what the S cycle (S1 to S5, 2026-10-23 and 24) did not reach, mostly long transfer and battery runs.

## 110. Recent photos on the computer (C7)

On the A71 against a throwaway server:

- [x] Three JPEGs pushed into DCIM/Camera: listed newest first with thumbnails; one fetched into the received files, checksums matching.
- [x] The grid with each photo's Save, Copy and Open (a picture only), in the desktop's headless harness.
- [ ] The Phone page by hand: Refresh, Save, Open and Copy. (where: by hand)
- [x] The phone's switch off: the computer keeps its reason, "Recent photos are turned off in Pocketdesk's Settings on the phone", with no photos (2026-10-19, A71, by script).
- [ ] Photo access denied: the same with its reason; and the page showing either (by eye).
- [x] A phone with a thousand camera photos: the newest 24 answered in 3 to 4 s (2026-10-19, A71, twice; the photos made for the test and removed after).
- [ ] HEIC photos: thumbnails shown, Copy saying it cannot. (where: other hardware) (a phone that saves HEIC.)
- [ ] Android 8 or 9: the legacy thumbnail path.

## 111. Health after updates (D1)

On the A71 (Android 16), no server needed:

- [x] An app update with nothing broken posts nothing. One with only what Home already showed posts nothing. One with something new (contact names without contacts access) posts one notification.
- [x] Screenshots on without photo access, and notification access off: both on Home's card. Fix opens Android's notification access page.
- [x] Access granted: the listener runs, and the screenshots switch turning itself off is said as such (found here: it had vanished without a word).
- [x] Not now hides the set, across a reopen. A new problem (control on, its service off) brings the card back.
- [x] After a force-stop and reopen, the listener is live again and nothing is called stopped.
- [x] Everything fixed: the card and the notification go.
- [ ] A real system update (the fingerprint path), and a listener that stays unbound after one.
- [ ] Advanced Protection on, with control on (needs the owner's Google account). (where: owner)
- [ ] A low-RAM phone on Android 10 or older: no "stopped" card.
- [ ] The card in Spanish and Tamil, and with TalkBack.

## 112. Quiet hours kept in step (D2)

On the A71 (Android 16) against a throwaway server, phone notifications shown nowhere (`phone_notifications = false`; arrivals read from its events):

- [x] With Do Not Disturb off, a notification reaches the computer. With it on, one it silences does not, and the computer sees the phone quiet, then not.
- [x] "Mute for 2 minutes" from `pocketdesk quiet`: the phone goes quiet, the computer sees it muted from here, and it ends by itself at its time.
- [x] The owner's own Do Not Disturb (set to alarms) during a mute stands, and an end then leaves it as the owner's.
- [x] Unmute ends a mute from here.
- [x] A mute asked while the owner's own Do Not Disturb is on leaves it the owner's: the phone stays quiet, not muted from here.
- [x] With "Let the computer mute this phone" off, nothing changes and the phone answers with a refusal.
- [x] Found here and fixed: the state never reached the computer (and paused the phone's notifications), Android 15's own mode outlived the mute, and a filter read too soon forgot every mute.
- [ ] The Overview's Mute and Unmute by hand, and the refusal's words. (where: by hand)
- [x] Android 14 and older (one filter for all, no app mode). (seen 2026-10-24 on the OPPO against a throwaway server (S4) on Android 14: `pocketdesk quiet` set `zen_mode` 1, the computer kept it as quiet by the computer with its end, `--off` put it back to 0; with the phone's switch off the mute was refused.)
- [ ] A Do Not Disturb that silences but still lists notifications. (where: by hand)
- [ ] A phone with a bedtime mode switching on during a mute. (where: by hand)

## 113. Clipboard history and Resend (D3)

On the A71 against a throwaway server with a stand-in clipboard (`scratchpad/d3_device.sh`, in the evening's batch):

- [x] An earlier copy sent from Home's card menu reaches the computer's clipboard, and the history keeps it as the phone's.
- [x] The computer's copy pushed to the phone is kept as this computer's.
- [x] `pocketdesk clipboard` lists both, newest first; `--send 2 --to` puts the older on the phone.
- [x] The history turned off in `config.toml` by hand is emptied at the next text and listed as none.

**Run 2026-10-19 (A71, throwaway server, the build of main with D3–D9):** all four above passed by script.
- [ ] The Clipboard page by hand: Copy, Send to…, Clear and its confirm, a cut entry's Send greyed. (where: by hand)
- [ ] A KDE Connect device's text, and another computer's, in the history.
- [ ] Linux (`wl-paste`).

## 114. Continue reading on phone (D6)

- [ ] Chrome (Windows): "Continue reading on phone" on a long article mid-way; the phone's notification opens it in Chrome scrolled to that paragraph. (where: by hand)
- [ ] Firefox: the same, the extension loaded from `about:debugging`.
- [ ] A page with a `#section` link: the fragment replaced, the page still scrolled there. (where: by hand)
- [ ] The browser's own page (`chrome://extensions`): sent at its top, no error. (where: by hand)

## 115. Conversations (D4)

- [ ] A real chat app on the A71: the thread on the Notifications page, oldest first, the owner's own lines set apart, a reply going through.
- [x] A second message with the same text: the thread grows.
- [x] A group chat: each sender named.
- [x] A one-time code arriving in a chat: no thread sent.
- [x] "Let the computer answer notifications" off: no messages sent.

**Run 2026-10-19 (A71, throwaway server, a throwaway chat app posting MessagingStyle threads):**
- The thread was kept with its notification, oldest first, the owner's own lines marked.
- A repeated message grew it.
- A group named each sender. Android titles a group's notification after the last sender, so the page heads it with that name.
- With a code in the thread, the phone sent the notification without its content, and the computer forgot the earlier note: the code reached the computer nowhere (notes, log, events).
- Answering off kept no note.
- Owed: a real chat app, the page by hand, a reply.

## 116. The tray you act from (D5)

- [ ] Windows, the A71 linked: its submenu titled with its battery, which changes in the menu when the battery does. (where: by hand)
- [ ] Ring, Mute for an hour and then Unmute, from the tray with the window hidden: the phone answers, the window stays hidden.
- [ ] Send clipboard: the computer's copy on the phone; a password manager's private copy not sent. (where: by hand) (the tray.)
- [ ] Send file…: the window opens on Files with the phone chosen. (where: by hand)
- [ ] The A71 away: its items greyed out. (where: by hand)
- [ ] A phone named with `&` (Windows) or `_` (Linux): the name as written.
- [ ] Linux: the same menu in a real panel.
- [ ] Send clipboard with an empty clipboard, and with over 256 KiB of text: a notification says it was not sent. (where: by hand) (the tray.)
- [ ] A tray pick with the server stopped, and with a server from before D5: nothing sent, and the notice says only that it asked.

## 117. The phone's folders as a drive (D8)

- [x] With the A71 sharing a folder: `curl -X PROPFIND -H "Depth: 1"` on the address lists the phone, its folders and their files.

**Run 2026-10-19 (A71, throwaway server):**
- A folder shared through Android's picker was listed through the drive: the phone, its folder, a sub-folder and the files with their sizes. The first listing took 1.7 s.
- A 3 MB file came in 1.0 s, its MD5 matching the phone's. Read again, it came in 0.1 s from the kept copy.
- A byte range answered 206, and a HEAD gave the size without fetching.
- A wrong token answered 404.
- Nothing landed in Downloads; the fetched files waited in `drive_cache/`.
- Owed: Explorer, which opens a window on the owner's screen, and everything below.
- [ ] File Explorer at the Windows address: browse, open a photo, copy one out. (where: by hand)
- [x] A file over 50 MB with curl: 60 MB in 10 s through the drive from the A71, its MD5 matching the phone's, nothing in Downloads (2026-10-19).
- [ ] A file over 50 MB in Explorer (refused by Windows' limit). (where: by hand)
- [ ] Explorer's repeated looks (`desktop.ini`, thumbnails) answered without a new listing each time (the phone's log).
- [ ] A phone from before D8: the file lands in Downloads, the drive answers 504 after the wait. (where: other hardware) (a phone on a release from before D8.)
- [x] The setting off: `drive.json` gone and the port closed within seconds, without a restart (2026-10-19, curl).
- [ ] The setting off: the address gone from the Phone page (by eye).
- [ ] Linux: Files or Dolphin at the `dav://` address.

## 118. Lock when the phone leaves (D9)

- [x] The A71 with the switch on, a throwaway server with `POCKETDESK_LOCK_FILE` set on this box: Wi-Fi off on the phone, a line in the file after the set time, and the `away_locked` event.
- [x] The same while typing on the computer: no line until the keyboard has been quiet that long.

**Run 2026-10-19 (A71, throwaway server, the seam checked before anything left; this box never locked):**
- The phone's link was dropped 35–45 s after its Wi-Fi went off.
- The computer was in use during the run. The first departure locked nothing within six minutes, the idle check holding it.
- The second wrote one line when the keyboard and mouse had been quiet for the set 2 minutes, 4 min 9 s after the drop.
- Once per departure: still to see with the computer untouched throughout.
- [x] The phone back, and gone again: a second line, 2 min after it left; staying gone 150 s more: no more (the OPPO, a throwaway server with the seam, 2026-10-24: home through `adb reverse`, away by the internet road alone).
- [x] The server takes the switch and the time without a restart: the switch turned off in the trust store while running, no line; the time set from 5 to 1 minute while running, a line at 2 minutes (the floor: the time is held to 2..60, as Settings offers) (the OPPO, a throwaway server with the seam, 2026-10-24: home through `adb reverse`, away by the internet road alone).
- [ ] The same set from the desktop app's Devices page and Settings. (where: by hand)
- [ ] A real lock, on a computer where locking is allowed (not this box), Windows; on Linux under GNOME, KDE and X11 (R3), and that it never locks on Sway or Hyprland.
- [x] A failed lock (the seam's file not writable): tried again a minute later, and `away_locked` with `failed`. (2026-10-25, the OPPO against a throwaway server whose lock is its own file, the runner's `ag1-failed-lock`, this computer never locked: the file read-only, the phone gone (home, then the internet road alone), the lock tried 1.3 min later and failed, `away_locked` with `failed`, tried again 60 s later; the file writable again, a line written. Twice.)
- [x] V1: a phone linked only by the internet road counts as gone: the OPPO linked through `adb reverse`, then (the reverse removed, the app restarted) only by the internet road; a line 121 s later, at the set 2 minutes (throwaway server with the seam, 2026-10-24).
- [ ] V1: a phone that walks off on mobile data, on a computer where locking is allowed: locked at the set time. (where: by hand)
- [x] A failed lock (the seam's path a folder): `away_locked` with `failed`, and tried again 65 s later, `failed` again (the OPPO, a throwaway server with the seam, 2026-10-24: home through `adb reverse`, away by the internet road alone).

## 119. Memory at rest (D7)

- [x] Windows: `scripts/memory_at_rest.ps1`, server and app at rest (2026-10-19: server 9.7 MB private, app 77–85 MB; the reliability spec's D7 section).
- [x] Linux: the same by hand (`/proc/<pid>/status` VmRSS and RssAnon), the app in a Wayland session.
      (2026-10-30 on the Linux laptop, Hyprland, release build, a throwaway server and the app with nothing paired, after 90 s and again at 2.5 min: server VmRSS 69.6 MB, RssAnon 17.2 MB; app VmRSS 90.4 MB, RssAnon 19.8 MB; unchanged between the two reads.)
- [ ] The app with a phone linked and a session running, then at rest again: back to its number. (where: by hand)

## 120. Answers that say how they went (E1)

- [x] With the throwaway chat app: a reply from the computer (an answer request as the Notifications page writes it) is kept as "handed", and the chat app logged the reply (2026-10-19, A71, by script).
- [x] The notification gone (the reply cleared it) and answered again: not sent; the computer had already dropped it and said "the notification no longer offers that answer" (2026-10-19). The phone's own "gone from the phone", for an answer that overtakes the phone's word, is not reached this way.
- [ ] A desktop notification for such a failure.
- [x] Answering off on the phone (its Settings switch, the app running on): "answering is off on the phone" (2026-10-19).
- [ ] The phone away for more than a minute, its notification still kept: "the phone did not connect within a minute". (Run 2026-10-19 with the listener off: the phone never sent the notification, so the answer was refused at once as no longer offered, before any wait.)
- [ ] A phone from before E1: "sent, but no word from the phone" after a minute. Seen in passing 2026-10-19: an answer sent into a link the phone had just dropped (the app force-stopped) stays "sent", which the page shows as no word back. (where: other hardware) (a phone on a release from before E1.)
- [ ] From a toast (N3), the window hidden: a failure's desktop notification. (where: by hand)

## 121. The tray on its own (E2)

- [x] Windows: `scripts/memory_at_rest.ps1 -Tray`, the tray program at rest beside the server (2026-10-19: 2.1 MB private, 13 MB working set; the reliability spec's D7 section).
- [ ] Windows: starting `pocketdesk-app` starts `pocketdesk-tray` once (a second window launch starts no second tray); closing the window leaves the tray.
- [ ] Each item from the tray program: Ring, Mute and Unmute, Send clipboard; Open, Pair a phone… and Send file… with the window closed (it starts on that page, Files with the phone chosen) and with it open (it comes to the front on that page).
- [ ] With the window closed: a phone that must ask, an ask-first task, and a phone's "Show screen" each start the window (once each), with the prompt or the screen. (where: by hand)
- [ ] Quit from the tray program closes the window too; with no window open, an app started just after Quit stays open.
- [ ] An install without `pocketdesk-tray`: the app's own tray, as before.
- [x] Linux: the tray program on a StatusNotifierItem host (or the WSL stand-in).
      (Failed 2026-10-30 in a build of the server and the app together, where zbus carries `tokio`: `pocketdesk-tray` panicked in ksni's thread, "there is no reactor running", and ran without an icon. Fixed by starting ksni inside a Tokio runtime of its own; seen 2026-10-31 on the Linux laptop, Hyprland with waybar's tray, a throwaway server, the same kind of build: `pocketdesk-tray` registered with the StatusNotifierWatcher (its item listed beside the others, title "Pocketdesk"), no panic in its log, and the item's `Activate` over D-Bus, what a click on the icon sends, opened the app's "Pocketdesk" window. On a bus with no tray host (`dbus-run-session`) it says it has no icon, with the watcher's error, and does not panic.)
- [ ] Linux: on a desktop with no tray host, the window quits on close.

## 122. The phone as a pen (E3)

- [x] Windows: the server's synthetic pen (its ignored test, `a_synthetic_pen_draws_a_stroke`) into a scratch window over every monitor that reads pointer messages (2026-10-19: type pen, enter, down at the expected pixel with pressure 313 rising to 938 of 1024, up, leave).
- [ ] Windows: a pen session from the A71 into that window: pressure following the touch, Down and Up once per stroke. (where: owner) (pen input on this computer.)
- [ ] A drawing app with pressure (Krita or Paint) on Windows: strokes thin and thick with the touch. (where: owner) (pen input on this computer.)
- [ ] A stylus (the A71 has none): hover moves the cursor without drawing, tilt and the side button reach the app.
- [ ] Pen pressure Soft, Even and Firm change the ink for one touch. (where: owner) (pen input on this computer.)
- [ ] A pinch while in Pen lifts the pen and zooms the view, and the stroke does not go on after it. (where: owner) (pen input on this computer.)
- [ ] Pen is not offered on a computer from before E3, and a session that meets one again goes back to Direct touch. (where: other hardware) (a computer on a release from before E3.)
- [ ] Control moving to another phone mid-stroke lifts the pen.
- [ ] Linux: the uinput tablet (Krita, or `libinput debug-events` showing a tablet tool), and the mouse fallback without uinput.

## 123. A gamepad on the phone (E4)

- [ ] The on-screen gamepad from the A71 into a scratch window that logs keys: each button's key down and up once, the D-pad's arrows, the left stick moving the pointer, the right stick scrolling.
- [ ] Closing it (× or Back) with a button held lets the button go. (where: owner) (game pad input on this computer.)
- [ ] A game (one that takes Enter, the arrows and Space) by hand. (where: owner)
- [ ] A real controller connected to the phone (none here): buttons, D-pad or hat, both sticks; Settings off leaves it to Android. (where: other hardware) (a game controller.)
- [ ] Two buttons at once, and a stick held while pressing a button. (where: owner) (game pad input on this computer.)
- [ ] Linux.

## 124. The desktop app's design pass (E5)

- [ ] Each page at the 640 px minimum width, in both themes: no row runs off the page (Devices, KDE Connect, Activity, Notifications, Phone files, Sessions). (where: by hand)
- [ ] The Phone page with a long folder: the photos below are in reach, and every photo row shows. (where: by hand)
- [ ] The cast window's bar in the light theme: its buttons readable. (where: by hand)
- [ ] KDE Connect's Unpair… asks by name; Cancel keeps it. (where: by hand)
- [ ] Devices: a paired computer has no Ring, Mute, cast or lock switches; the lock's note shows while it is on. (where: by hand)
- [ ] Notices: "Asked the phone…" on the Phone page goes in seconds; an error shows in red. (where: by hand)
- [ ] A screen reader (Narrator) names each photo's Save, Open and Copy, the pairing code and the phone's screen.
- [ ] The tray: a phone's title says Do Not Disturb or the mute's minutes left; Send the clipboard and Pair a phone.

## 125. The phone app's design pass (E6)

- [x] `ChoiceRowTest` on the A71: four choices and three at 1.0 and 2.0, and three that even crowded do not fit (2026-10-19, all five pass).
- [x] Home's ⋮ menu: Sound, Send from clipboard history, Wake, then Wake settings, Check connection, Rename, then Remove (2026-10-19).
- [x] Settings' Input group, Pen pressure as a row saving its choice, at font scale 1.0 and 2.0 (2026-10-19).
- [ ] The session menu with Pen offered: three segments at 1.0; at 2.0 crowded. (where: owner) (Pen is offered only where the computer takes pen input.)
- [ ] The gamepad in portrait and landscape on the A71 and a 360 dp phone; at font scale 2.0.
- [x] The history sheet from Home says a tap sends ("Tap one to send it to Test Desk") (2026-10-19, A71, throwaway server, by script).
- [x] The history sheet's entries 48 dp: 7 rows, each 144 px on the OPPO's 3x screen (the runner's `y3-history-sheet`, 2026-10-24).
- [x] No Clear when the history is empty. (2026-10-25, the runner's `al3-empty-history` on the OPPO: seven entries cleared through the sheet's Clear, confirmed; then the empty words, no Clear, and the clipboard icon above them, read from a screenshot and seen once by eye.)
- [ ] The Health card's Choose opens the folder picker. (2026-10-25: it shows only when a chosen downloads folder has lost its grant; the OPPO has none chosen, and choosing one is the folder picker, by hand. The card's Fix for Pocketdesk control did open Android's Accessibility settings.)
- [ ] TalkBack on the new rows (the mode chip's action, the gamepad's keys, the folders' Remove).
- [ ] Spanish and Tamil on the changed screens. (where: by hand)

## 126. The deck (F1)

Built 2026-10-20 on the owner's night of features; nothing here ran on a device yet.
- [x] Buttons of four kinds (keys, media, link, text) in `[[deck]]`, listed on the OPPO's Deck from Home and from the session menu by their labels; a media button named `play_pause` (not `playPause`) is left out. (Seen 2026-10-24 on the OPPO against a throwaway server (S4); none pressed, since input is off; the icons not read.)
- [ ] A task button, the deck set up in the desktop app's Settings, and the icons by eye. (where: by hand)
- [ ] Keys (`ctrl+shift+m`, `alt+tab`) into a scratch window here: pressed in order, all let go (input reaches this box: with the owner).
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server with a keys button of `ctrl+a` into a scratch window that logs each key: Ctrl down, A down, A up, Ctrl up, the text selected, nothing left held. `ctrl+shift+m` and `alt+tab` themselves not pressed.
- [x] Text typed into a scratch window; a task that asks first, the owner's Allow here; media Play/Pause and Next; a link opening in the browser.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: "hello" typed into the scratch window; the ask-first task held and run after Allow; Play/Pause and Next moved the computer's player; the link opened in the browser; with nothing playing, the media button's refusal said so.
- [ ] Each refusal on the button: Input, Tasks, Audio or Links off for the phone; "Deck" off; another phone driving.
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: Input off refused on the button. The other switches, "Deck" off and another phone driving not run.
- [x] A button edited after the phone listed it: "the computer's deck has changed".
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server.
- [ ] 2, 3 and 4 a row; a long label; Spanish and Tamil; TalkBack reads each button's label.
- [x] The Activity page (H1): a press reads "A deck button pressed (a media key)", or by its label with "Details in events" on, under "Tasks, deck and hooks".
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server, read through the app's accessibility tree.

## 127. How the computer is doing (F2)

Built 2026-10-20 on the owner's night of features; the computer's half read this box live in a test (memory and uptime), nothing on a device yet.
- [x] "How it is doing" on the OPPO against this computer: CPU 61 %, memory 17.3 of 29.9 GB, disks C:, D: and E:, the battery 59 % charging, uptime. (Seen 2026-10-24 on the OPPO against a throwaway server (S4); the CPU moving under load not watched.)
  - Checked 2026-10-20 by script on the A71 against the throwaway server (built from main): memory 25.9 of 29.9 GB, the four fixed disks (C:, D:, E:, G:), the battery 55 % charging and uptime 21 h 42 min, each matching Windows' own; the CPU shown (56 %), its movement under load not watched.
- [ ] The same against Linux: `df`'s disks once each (btrfs subvolumes, bind mounts), the battery.
- [x] "This computer's state" off in desktop Settings: the sheet says so, without a restart. (seen 2026-10-24 on the OPPO against a throwaway server (S4): "This computer does not share how it is doing. Its Pocketdesk app, Settings, This computer's state, turns it on.".)
- [ ] The sheet's asking stops when it closes; Spanish and Tamil; font scale 2.0. (where: by hand)

## 128. Take a photo with the phone (F3)

Built 2026-10-20 on the owner's night of features; nothing on a device yet.
- [x] "Take a photo with the phone" on the Phone page: the A71's notification "<computer> asks for a photo" with the app in the background.
  - Checked 2026-10-20 by script (the request written as the Phone page writes it): "Test Desk asks for a photo" within 2 s of the ask; a first ask sent before the phone linked was dropped by the computer ("the phone is not connected"), as designed.
- [ ] Its tap: the camera permission prompt the first time, then the camera; the photo in the received files and on the computer's clipboard.
  - 2026-10-20: the tap opened the camera (Aperture), the camera key took the photo, Confirm sent it; the computer refused both the file and the image with "will not connect back to 127.0.0.1", because `adb reverse` put the phone on loopback. The arrival is owed on the LAN road.
- [ ] "Also onto its clipboard" off: the file only; "Photos the computer asks for" off (the default): no notification, and the Phone page's button disabled while the phone is not linked.
- [ ] The camera left with Back: nothing sent; the activity killed while the camera runs (Don't keep activities): the photo still sent.
- [ ] Spanish and Tamil.

## 129. An air mouse (F4)

Built 2026-10-20 on the owner's night of features; nothing on a device yet (the pointer is this box's input: with the owner).
- [ ] Remote's "Air mouse" on the A71: held flat, turning moves the pointer across and tilting moves it up and down, a still hand moving nothing; the last choice kept.
- [ ] A tap clicks without moving the pointer; a press and turn moves without clicking; nothing moves after letting go.
- [ ] "Air mouse speed" at 0.5 and 3; a slow link (moves add up, no replay). (where: owner) (pointer input on this computer.)
- [ ] A phone without a gyroscope keeps the trackpad. (where: other hardware) (a phone without a gyroscope.)

## 130. Ringing calls on the computer (F5)

Built 2026-10-20 on the owner's night of features; needs a phone with a SIM.
- [ ] A call ringing on the phone: "Call from <name> (<number>)" on the computer within a second or two, in the toast and on the Notifications page; gone when it stops ringing (answered on the phone, declined, missed). (where: sim)
- [ ] Silence from the toast: the ring stops (or the refusal, said); the ringer's volume back after the call. (where: sim)
- [ ] Decline (with "Let the computer decline calls"): the call ends; with a call waiting, which one ends. (where: sim)
- [ ] The permission granted while notification access was already on: the next call shows (no restart). (where: sim)
- [ ] Two calls one after another; a call ending while its note is on its way. (where: sim)

## 131. The phone's camera on the computer (F6, part 1)

Built 2026-10-20 on the owner's night of features; nothing on a device yet.
- [ ] "Show camera" on the A71: the camera permission asked once, then the back camera in the computer's cast window, landscape, live; the notification's Stop ends it and the camera's indicator goes.
  - Checked 2026-10-20 by script (the permission granted with `pm grant`): camera 0 opened and streamed (CameraService), the computer took a cast session (mode 2, "the phone's screen is shown here"), "Showing the camera on Test Desk" in the shade; its Stop disconnected the camera, the computer shut the pipeline down and the notification went. The cast window itself not looked at (the throwaway server's relay has no viewer).
- [ ] "Show its screen or camera here" off for the phone: refused, with its reason.
- [ ] Stop pressed while the camera is still opening: the camera's indicator goes.
- [ ] Another app taking the camera: "The camera stopped", the cast ended.

## 132. The computer's state on the home screen (G1)

Built 2026-10-20 on the owner's night of features; nothing on a device yet.
- [x] Place "Pocketdesk: how it is doing" on the A71's home screen: "Asking the computer…", then the last computer's name, `CPU · Mem · Disk · Bat` and "Updated <time>".
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: "Test Desk", CPU, memory, disk and battery, "Updated 9:43 AM".
- [x] A tap with the server stopped: "Not answering · from <time>", the numbers kept; a tap with it back: updated.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server.
- [x] `share_state` off on the computer: the widget says it does not share.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: "This computer does not share how it is doing" at the next tap, with no restart; on again, the numbers back.
- [ ] Connect to another computer, then go Home: the widget follows it, asked once.
- [ ] "State widget refreshes by itself" off: no ask in the logcat at the next period; on mobile data with it on: none either.

## 133. Take a photo from the tray and the Overview (G2)

Built 2026-10-20 on the owner's night of features; nothing by hand yet.
- [ ] With the A71 linked and "Photos the computer asks for" on: the tray's Take a photo under it, then the phone's notification, the camera, and the photo in the received files; the same from the Overview's button, with its notice.
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: the Overview's Take a photo, once the phone linked (5 s after the switch went on), brought "Test Desk asks for a photo" within 4 s, and its notice. The tray's menu (in the hidden-icons overflow) and the photo's arrival (refused on `adb reverse`'s loopback, §128) not run. Found first: a phone in a remote alone, with no control link, was offered Take a photo and Send file, and the ask dropped while the page said asked; fixed in `fix/files-reach-needs-link`.
- [ ] The phone away, or Files off for it: Take a photo greyed in the tray and on the Overview, its hover saying why.
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: greyed on the Overview with the phone away. Its hover, Files off and the tray not run.

## 134. The deck on the home screen (G3)

Built 2026-10-20 on the owner's night of features; nothing on a device yet. Presses that type or press keys reach the computer: with the owner's OK.
- [x] Place "Pocketdesk: deck": its first six buttons, as the deck sheet shows them; ↻ asks again.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: the six buttons in the config's order; ↻ asked again and cleared an old line.
- [x] With the app swiped away: a media or link button pressed from the widget runs on the computer, the line saying "<label>: Done" (the bridge started by the tap).
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server, the process killed with `am kill`: "Open example: Done", the link opened. (`am force-stop` cancels the widget's buttons until it is drawn again: a test artifact.)
- [ ] The server stopped: "No answer from the computer yet" after 8 s, never a stuck "Asking…". (where: by hand) (a widget on the home screen.)
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: on `adb reverse` a stopped server closes the tunnel during the handshake, which read "Security credentials no longer match. Pair again" (fixed in `fix/handshake-eof`: it reads as nothing answering). The 8 s wait owed on the LAN road.
- [ ] Connect to another computer, then press a button still drawn for the first: nothing is sent, the widget redrawn for the new one.

## 135. A laser pointer for the air mouse (G4)

Built 2026-10-20 on the owner's night of features; nothing on a device yet. The dot is drawn on this box's screen: with the owner there.
- [ ] Remote on the A71 with the air mouse on: "Laser pointer" under the pad; on, a press shows a red dot in the middle of the pointer's screen, turning moves it, the pointer stays put.
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: the switch under the pad; a press showed the dot window (26 px) at the centre of the pointer's screen, the pointer where it was. Turning not run (it needs the phone in a hand).
- [x] Held still for 5 s: the dot stays; let go: it hides. Pressed again quickly: the dot is not hidden mid-gesture.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server, the window's visibility polled every 50 ms: shown at the press, still after 4 s held still, hidden at the release; two presses back to back kept it shown through both.
- [ ] Two screens: the dot crosses where they meet and stops at an edge, never between them; larger on a 4K screen.
- [x] Desktop Settings "Laser pointer from phones" off, after a restart: the switch is not offered.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server (`laser_pointer = false`, the server restarted, Retry): no switch, the pad's plain hint.
- [ ] A slide show (PowerPoint or a browser's): a tap with the laser on still advances or clicks at the pointer.

## 136. The computer's music on the home screen (G5)

Built 2026-10-20 on the owner's night of features; nothing on a device yet.
- [ ] Place "Pocketdesk: playing" with music playing on the computer: its title and artist, Previous, Pause and Next as the player offers them, "Read at <time>". (where: by hand)
- [ ] Pause from the widget: the music stops, and the button turns to Play; Next: the next track shown. (where: by hand)
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: Pause stopped the player and the button turned to ▶ Play. Next not run (one track).
- [ ] Nothing playing: "Nothing is playing", no buttons; Audio off for the phone on the computer: the refusal, no old track.
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: Audio off gave the refusal with no old track. Nothing playing not run.
- [ ] The server stopped: "No answer from the computer yet" after 8 s, never a stuck "Asking…". (where: by hand) (a widget on the home screen.)

## 137. The computer's music from Quick Settings (G6)

Built 2026-10-20 on the owner's night of features; nothing on a device yet.
- [ ] Add "Computer's music" to the A71's Quick Settings; with music on the computer, a tap pauses it, the shade still open showing "Asking the computer…", then the track, the tile off; a tap again plays, the tile on. (where: by hand)
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server, read through `dumpsys activity service SystemUIService`: the track as the subtitle, and a tap turned the tile from on (2) to off (1).
- [ ] On the lock screen: a tap asks to unlock first. (where: by hand)
- [x] Audio off for the phone on the computer: the refusal as the subtitle.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server.
- [ ] Opened after an hour: "Tap to play or pause", not the old track. (where: by hand)

## 138. Wake the computer from Quick Settings (G7)

Built 2026-10-20 on the owner's night of features; nothing on a device yet. Waking is a magic packet, never a power action on this box; a computer really asleep is owed elsewhere.
- [ ] Add "Wake computer" to the A71's Quick Settings: its subtitle names the last computer; with its MAC not known yet, "Connect once while it is awake". (where: by hand)
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: the subtitle "Test Desk". The unknown MAC not run.
- [ ] A tap with the computer awake: "Sending the wake…", "Sent, waiting for it to answer…", then "It is awake"; a tap again at once is ignored. (where: by hand)
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server, with the shade open and read through `dumpsys`: "It is awake". The steps between and a second tap not seen.
  - 2026-10-20 by script: a tap sent the wake ("Sent the wake to 2 of 2 targets", twice). Its words are not seen: Android 16 draws the tile compact, with no subtitle; at its large size by hand.
- [ ] On the lock screen: a tap asks to unlock first. With no computer saved: a tap opens the app. (where: by hand)
- [ ] A computer asleep (not this box): woken, "It is awake" within a minute. (where: second computer)

## 139. A talk timer in Remote (H2)

Built 2026-10-20 on the owner's night of features; nothing on a device yet.
- [x] Remote on the A71: "Timer", 5 minutes: the count down, a buzz at one minute (twice) and three at the end, then "+0:05" in red; a tap stops it.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: the count down, the buzzes asked for at one minute left and at the end (alarm usage, `dumpsys vibrator_manager`), "+0:25" in the error red, a tap stopping it. Felt: no, the A71 has vibration off (`vibrateOn = false`, ringer silent), so Android drops every app's buzz.
- [ ] The screen off, the phone in a pocket: the buzzes still come on time (the session's foreground service). (where: by hand)
- [x] The link dropped and back mid-talk: the timer still counting; rotated: the same.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: the server restarted under a 10-minute timer, Retry, and a turn to landscape and back; it counted on. Found: a remote does not reconnect by itself after a drop (it waits for Retry), unlike a screen or sound session.
- [ ] Do Not Disturb on: the buzzes still come; Settings "Talk timer buzzes" off: none. (where: by hand)
- [x] Landscape and font scale 2.0: all seven lengths reachable; the header not crowded.
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: the list scrolls to 60 minutes; the header holds Trackpad, Keyboard, Exit and Timer. (Changing the font scale restarted the remote.)

## 140. Send the clipboard to the phone with a key (H3)

Built 2026-10-20 on the owner's night of features; nothing by hand yet. It registers a global key on this box: with the owner there.
- [ ] Settings "Send the clipboard with a key" = `win+shift+c`, Save: "Registered." under it; with the A71 linked, copy a text on the computer and press it: the text on the phone. (where: owner) (a key pressed on this computer.)
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: another program on this box holds Win+Shift+C (`RegisterHotKey` fails with 1409); `ctrl+alt+shift+p` registered within 5 s. A press while the A71 was only in a remote found no phone, as it should. The text arriving not run.
- [ ] A combination another app holds: "Another app holds this combination"; freed, registered within 30 s. (where: owner)
  - 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: the tray program's status said taken for Win+Shift+C. The words in Settings not seen: the app keeps the field it loaded, and a key typed into it from outside did not land.
- [x] No phone in reach: a press says "the last press found no phone".
  - Checked 2026-10-20, with the owner's OK, by script on the A71 against the throwaway server: "Registered. The last press found no phone the clipboard reaches."
- [ ] A password manager's copy: not sent (the server's notification says why). (where: owner) (a key pressed on this computer.)
- [ ] The tray's menu (H4): the phone it sends to shows "Send the clipboard (Win+Shift+C)"; with the key cleared, the plain label again.
- [ ] Linux (R4): the key and the typing key through the GlobalShortcuts portal on KDE Plasma 6 and GNOME 48 (the desktop's question once, then a press sending), and Settings saying "no global shortcuts portal" on Sway.

## 141. The home-screen widgets, a design pass (I2)

Built 2026-10-20 on the owner's word; checked on the A71 as it was built (against the throwaway server, stopped for the last checks):
- [x] The four widgets in dark mode with the system's colours, and in light mode: text, tiles and the warning readable in both; the warning's colour following a switch from light to dark.
- [x] The state widget at two cells: four bars with their percents and "Not answering · from <time>" in the warning colour; the bars' track seen in both modes.
- [x] The music widget refused: its warning icon and the reason in its middle; before its first draw it reads "Asking the computer…".
- [x] The deck's buttons with their kinds' icons, centred with their labels; before its first draw it reads as asking.
- [x] The picker's previews on Android 16 for all four, at four cells wide (two tall for the state, three for the music and deck).
- [ ] The music widget with a track: title, artist, the buttons at 56 dp and "Read at <time>" in its header; nothing playing. (where: by hand)
- [ ] The state widget made one cell tall: the line, no "%" left alone; on its side at two cells: the line where bars do not fit. (where: by hand)
- [ ] The four widgets at their smallest and with the phone's text at its largest: no line cut through; the deck's labels stay whole while it says how a press went, and take two lines once the widget is taller; with no computer saved each says "Open Pocketdesk". (where: by hand)
- [ ] Android 11 or older: the pine theme in both modes, no previews, the state widget's layout by its height.
- [ ] Spanish and Tamil (the bar labels at 68 dp); font scale 2.0. (where: by hand)

## 142. The desktop app, upgrades and UI tweaks (I3)

Built 2026-10-20 on the owner's word; tested through the harness and units, nothing by hand yet.
- [ ] Messages: half-type a reply to one conversation, open another, then New text: each its own draft; Enter sends, Shift+Enter a new line. (where: by hand)
- [ ] Settings: change a key by hand in `config.toml` with the app open, then change another in the form and Save: the hand edit stays. Ctrl+S saves.
- [ ] The notice at the foot of the window, the page not moving; a long one readable; Restart's spinner. (where: by hand)
- [ ] The page list: a count on Sessions in a session, on Files while a file moves, a warning dot on Settings while it has changes; readable selected and hovered, light and dark. (where: by hand)
- [ ] Files: Send again on a failed send (and disabled with the phone away); Open on a received picture and PDF, none on a program; the rows wrapping at the minimum width. (where: by hand)
- [ ] Overview: a phone's battery bar, in the warning colour at 15 % or under not charging; with pairing off, the warning and Open Settings. (where: by hand)
- [ ] Diagnostics: the checks running as it opens, the chips in both themes. (where: by hand)
- [ ] Pair: "For 15 minutes" makes a new code; a phone paired with it shows its time left on Devices and goes when it runs out. (where: by hand)
- [ ] Phone files: the spinner while a folder is asked for. (where: by hand)
- [ ] Keys: Esc on Unpair, Restart and Clear; Ctrl+Page Up and Down; Enter in the Files and Notifications boxes.

## 143. The Logs page (J1)

Built 2026-10-20; tested through the harness and units, nothing by hand yet.
- [ ] A debug-level log of several megabytes open on the page: no hitch while it grows, the newest lines at the foot. (where: by hand)
- [ ] The filter and "Warnings and errors only", each alone and together, and the count beside them. (where: by hand)
- [ ] Copy pastes the lines shown; Open log folder opens the folder at the file (Windows, then Linux).
- [ ] Just after midnight, today's log still empty: the page shows the controls and "0 of the last 0 lines". (where: by hand)

## 144. Find a setting on the desktop (J2)

Built 2026-10-20; tested through the harness and units, nothing by hand yet.
- [ ] Ctrl+F with Settings scrolled down: the box in view with the cursor in it. Esc empties it, and a Restart question open at the same time stays open.
- [ ] Searches for "browser", "file manager", "computers" and "kde": each extra shown alone in its section. (where: by hand)
- [ ] A setting with a problem, then a search that does not find it: its section still there, whole. (where: by hand)
- [ ] The page at the minimum width, light and dark. (where: by hand)

## 145. The Sessions page in blocks, with the recent ones (J3)

Built 2026-10-20; tested through the harness and units, nothing by hand yet.
- [ ] A live screen session: its block with the phone, "on this network" and "screen" chips (the address on hover), how long, End. (where: by hand)
- [ ] Two phones: "driving" on one, Give control on the other. A cast with its window closed: Show screen. Music on the phone: Previous, Play/Pause, Next inside its block.
- [ ] The page at the minimum width: the chips wrap whole, not as tall slivers. (where: by hand)
- [ ] After a session ends: it heads "Recent sessions" with its length, its road and "capture to arrival"; a refused phone reads "A device claiming to be …", its retries one line. (where: by hand)

## 146. Search on Activity and Clipboard (J4)

Built 2026-10-20; tested through the harness and units, nothing by hand yet.
- [ ] Activity with a few hundred events: Search by a phone's name, a file's name and a link's host; with a kind chip; nothing found, then Clear search. (where: by hand)
- [ ] Clipboard: Search by a text and by "From …"; with Clear's question open, Esc in the box empties it and leaves the question. (where: by hand)
- [ ] Ctrl+F on each page, scrolled down; both boxes at the minimum width, light and dark.

## 147. Dropped files ask where they go (J5)

Built 2026-10-20; tested through the harness and units, nothing by hand yet.
- [ ] One phone linked: a dropped file goes to it at once, one notice. (where: by hand)
- [ ] Two (a phone and another computer, or two phones): "Send 3 files to:" with a button each; each button sends all three, one notice; Cancel and Esc send nothing.
- [ ] A second drop while it asks joins the files; a folder reads as a folder. (where: by hand)
- [ ] Leaving Files, or hiding the window, while it asks: "Not sent". The phone leaving while it asks: one button, or "Not sent" with none left. (where: by hand)

## 148. A sound session notices a computer gone quiet (J6)

Built and checked 2026-10-20 on the OPPO against the throwaway server.
- [x] A sound session held a minute over the LAN.
- [x] The server stopped: "the computer stopped answering" in 14 s, then reconnecting.
- [x] Back by itself 13 s after the server returned, with the phone's screen off.
- [ ] Nothing playing, the screen off, an hour: never ends on its own. (where: by hand)
- [ ] Over a relayed internet path: the same 14 s; a Wi-Fi roam over 12 s reconnects. (where: away)

## 149. Files keep their dates (K1)

Built and checked 2026-10-20 on the OPPO against a throwaway server built from the branch.
- [x] A file dated June here, sent to the phone: dated June there, by `stat` and in MediaStore.
- [x] The same file shared from the phone: dated June here.
- [ ] A file downloaded from the remote file browser, and a folder each way. (2026-10-25, to the phone: the runner's `ad3-dates`, a file and a folder's file dated 2020 kept their dates on the OPPO. A folder to the computer is owed: its picker is by hand.)
- [ ] A folder picked under "Files from computers go to": the file keeps its arrival date; Settings says so. (where: by hand) (the phone's folder picker.)
- [x] "Keep files' dates" on the computer: a file dated 2020 sent to the phone kept 2020; with `keep_file_dates = false` it was dated as it arrived. (Seen 2026-10-24 on the OPPO against a throwaway server (S4).)
- [x] "Keep files' dates" off on the phone: a share to the computer dated as it arrives. (2026-10-24, the runner's `ac4-dates`, the fixture's file dated 2020: with the phone's switch on, kept with the computer's on and dated as it arrived with the computer's off; with the phone's off, dated as it arrived either way.)
- [ ] Android 10, and a KDE Connect device's share.

## 150. Not from this app (K2b)

Built 2026-10-20; tested through units and the harness, nothing by hand yet.
- [ ] A phone notification's toast on Windows: "Not from this app" last among its buttons; pressed, a notification says the app is muted, and the app's next notification shows no toast but is on Activity, "muted here". (where: by hand)
- [ ] An answerable notification from a muted app: still on the Notifications page. (where: by hand)
- [ ] Settings → Notifications and texts → Muted apps: Unmute, and the app's toasts again.
- [ ] Linux: GNOME and KDE show the action; a server without actions shows none.

## 151. The phone's volume keys for the computer (K4)

Built 2026-10-20; tested by JVM tests, nothing on a phone yet. Each press sets this computer's volume, so run it with the owner.
- [ ] Remote open: the volume keys and the panel's slider move the computer's volume, one step a press; a held key stops when let go. (where: owner) (it sets this computer's volume.)
- [ ] The Sound sheet moves the volume, then a key press: one step from there, no jump. (where: owner) (it sets this computer's volume.)
- [ ] The screen off: the keys still the computer's. A call: the keys are the call's. (where: owner) (it sets this computer's volume.)
- [ ] A sound session: the keys stay the phone's. The setting off: the keys stay the phone's. (where: owner)
- [ ] `dumpsys media_session`: the session remote, and which session takes the keys on the OPPO and the A71. (where: owner) (a remote needs the Input permission.)

## 152. Pause the phones on the computer (K2a)

Built 2026-10-20; tested through units and the harness, nothing by hand yet.
- [ ] The tray's Pause notifications → For an hour: the menu says "Paused, 60 min left" with Resume, and the Overview says what is held.
- [x] While paused: a phone's chat notification showed no toast (one did before the pause) and was kept to answer. (Seen 2026-10-24 on the OPPO against a throwaway server (S4), read from Windows' notification store.)
- [ ] While paused: a text on Messages without a toast. (where: sim)
- [ ] While paused: a link not opened, and a phone ringing this computer silent. (where: owner)
- [x] A session and a file send still work while paused. (seen 2026-10-24 on the OPPO against a throwaway server (S4): paused, a session opened and a file sent to the phone in it arrived ("sent").)
- [ ] Resume from the tray and from the Overview; `pocketdesk pause --for 1` ends by itself in a minute.
- [ ] Linux: the pause in the StatusNotifierItem menu.

## 153. Notifications with their app's icon, and pictures (K3)

Built 2026-10-20; tested through units and the harness, nothing on a device yet.
- [ ] A phone notification's toast on Windows shows the app's icon as its logo (on screen, not only in the XML).
- [ ] With "Pictures in notifications" on in the phone's Settings: a notification with a picture (BigPicture, or a contact's photo) shows it in the toast; one the lock screen hides shows none. (where: by hand)
- [ ] The Notifications page shows each answerable notification's app icon. (where: by hand)
- [ ] Closing the notification on the phone removes its picture from `notification_icons/pictures/`. (where: by hand) (a notification with a picture.)
- [ ] Desktop Settings "Apps' icons and pictures" off: plain toasts. (where: by hand)
- [ ] Linux: GNOME and KDE show the icon; a server with body images shows the picture.

## 154. The phone's music in the computer's media controls (K7)

Built 2026-10-20; the media controls read back on this Windows box by a live test, nothing with a phone yet.
- [ ] Settings "The phone's music in this computer's media controls" on; a phone in a session plays music: the volume flyout shows its song as Pocketdesk, with its buttons. (where: by hand)
- [ ] Play/Pause, Next and Previous from the flyout reach the phone; the flyout shows the new state at once. (where: by hand)
- [ ] The keyboard's media keys (input on this box: with the owner). (where: owner)
- [ ] The session ends: the song leaves the flyout within a few seconds. Paused five minutes: it leaves. (where: by hand)
- [ ] The setting off: it leaves at once. (where: by hand)

## 155. The phone's sound with its screen (K5)

Built 2026-10-20; tested through units, a loopback cast and the WAV seam, nothing on a device yet.
- [ ] Phone Settings "The phone's sound with its screen" asks for the microphone permission; desktop Devices "Play its sound here" on. (where: by hand)
- [ ] "Show screen" with a throwaway app playing a 1 kHz tone: a throwaway server with `POCKETDESK_PHONE_AUDIO_FILE` writes it; its pitch and level match. (where: by hand) (a tone app on the phone.)
- [ ] By ear: a video on the phone plays on the computer's speakers, behind the picture by how much.
- [ ] With another app in front on the phone (the use case): the sound still comes. (where: by hand) (by ear.)
- [ ] "Play its sound here" off mid-cast: the cast ends. Without it: the phone does not capture. (where: by hand)
- [ ] Linux: the phone's sound is heard.

## 156. Cleared on the computer, cleared on the phone (L1)

Built 2026-10-20; tested through units, the harness and the server's mapping, nothing on a device yet.
- [x] The throwaway chat app posts a notification; a clear as the Notifications page writes it (`notification_clears/`): gone from the phone's `dumpsys notification`. (Seen 2026-10-24 on the OPPO against a throwaway server (S4). A clear arriving after the listener restarted is refused as not sent: the phone keeps what it sent in memory.)
- [ ] The toast's ✕ on its banner, and inside the Action Center: cleared on the phone (by hand). (where: by hand)
- [x] An ongoing notification (the fixture's progress) not cleared: the phone logged `NotClearable`. (Seen 2026-10-24 on the OPPO against a throwaway server (S4).)
- [ ] A ringing call not cleared. (where: sim)
- [x] Phone Settings "Let the computer clear my notifications" off: not cleared, the phone logged `Off`. (Seen 2026-10-24 on the OPPO against a throwaway server (S4).)
- [x] Desktop "Clearing here clears it on the phone" off: not cleared. On the OPPO with the fixture app's notification and a throwaway server: with `clear_on_phone = false`, a clear written as the Notifications page writes it was taken and dropped, and the notification stayed on the phone; turned on again while the server ran, the next clear removed it (2026-10-24).
- [ ] Linux (GNOME): closing a notification clears it; pressing its button does not.
- [x] 2026-10-21, on the OPPO (CPH2359) against a throwaway server: a shell notification sent to the computer, then cleared there through `notification_clears/` as the Notifications page writes it, was gone from the phone within 8 s.

## 157. Drop files and paste into the phone's window (L2)

Built 2026-10-21; tested through units, nothing on a device yet.
- [ ] With "Files from the computer in the background" on: a 3 MB file dropped on the phone's window; its MD5 on the phone matches. Without it: the window says why. (where: by hand)
- [ ] With control on: Ctrl+V into a scratch field, read back with `uiautomator dump`; a long paste says it was cut.

## 158. A phone charged to a level (L3)

Built 2026-10-21; tested through units, nothing on a device yet.
- [ ] Desktop Settings "Tell me when a phone has charged to" 80 %; with Share battery on, `adb shell dumpsys battery set ac 1`, `set level 79`, then `set level 80`: one notification, "charged to 80 %"; `set level 81`: none. (where: by hand) (the phone reads its battery from the hardware, which `dumpsys battery set` does not move.)
- [ ] `dumpsys battery unplug`, then `set ac 1` again at 80: one more. (where: by hand) (a real charge.)
- [ ] `adb shell dumpsys battery reset` after. (where: by hand)
- [x] 2026-10-21, on the OPPO in a session: with `charged_alert = 80`, a charge seen at 70 % then 85 % raised "charged to 85 %" once (the level faked with `dumpsys battery set`). In the background the report stayed stale until the BatteryManager fix (see §162).

## 159. Call a number from the computer (L4)

Built 2026-10-21; tested through units and the harness, nothing on a device yet.
- [x] Phone Settings "Calls from the computer" on; in a session, `pocketdesk call` with +1 555 0100: the dialer opened in front with the number, no call placed (no SIM). (Seen 2026-10-24 on the OPPO against a throwaway server (S4); the Messages page's Call by hand.)
- [ ] With the app behind another, or outside a session with a background link: the notification, its tap opening the dialer.
- [x] A number with `*` or `#`: `pocketdesk call … *#06#` refused on the computer, "not a phone number: digits, with a + only at the start". (Seen 2026-10-24 on the OPPO against a throwaway server (S4).)
- [ ] A real call (a SIM): the owner presses Call.
- [x] 2026-10-21, on the OPPO with only a background link: `pocketdesk call` offered "Call 5550102?" in the phone's notification, no call made. One of three test numbers sent during a link's reconnect never showed.
- Seen on the OPPO (ColorOS 14): with the screen off, ColorOS froze the app's background threads even with Android's battery optimization lifted, so numbers and commands waited until the screen woke, then arrived at once. ColorOS's own "Allow background activity" is what the Home card's dontkillmyapp link covers.

## 160. Screenshot and record the phone's window (L5)

Built 2026-10-21; tested through units and a real ffmpeg recording, nothing on a device yet.
- [ ] Screenshot: a PNG in Pictures\Pocketdesk at the cast's size, and on the clipboard. (where: by hand)
- [ ] Record for about 30 s, then Stop: an MKV in Videos\Pocketdesk; `ffprobe` gives h264 at the cast's size and a duration within 10 % of the wall clock; it plays. (where: by hand)
- [ ] Recording while the phone turns: the file so far kept, the bar says why it stopped. (where: by hand)
- [ ] The cast ends during a recording: the bar names the file and stops counting. (where: by hand)

## 161. Commands to the phone's automation apps (L6)

Built 2026-10-21; tested through units, nothing on a device yet.
- [ ] A throwaway receiver in Tasker's package logs `dev.pocketdesk.android.event.COMMAND` with NAME, TEXT and ADDRESS after `pocketdesk phone-command`.
- [ ] With "Only to" set to another installed app: nothing reaches the receiver. (where: by hand) (a second automation app.)
- [ ] With no automation app installed: nothing is sent, and Settings says so. (where: by hand)
- [ ] Tasker itself.
- [x] 2026-10-21, on the OPPO with no automation app installed: `pocketdesk phone-command` reached the phone, which sent it nowhere ("no automation app").

## 162. The phone's state on the computer (L9)

Built 2026-10-21; tested through units, nothing on a device yet.
- [ ] The Overview's line matches the phone's Settings: free and total storage, Wi-Fi with its bars. (where: by hand)
- [x] The ringer turned on the phone shows within a tick in the background: vibrate reached the computer's `phone_status.json` in 2 to 7 s, four times (the OPPO, a throwaway server, no session, 2026-10-25; the runner's `ap1-ringer`, the ringer turned through the fixture app and put back).
- [x] The same within 15 s in a session: silent reached the computer in 2.1 to 5.1 s, four times (the OPPO, a throwaway server, the phone's input off, 2026-10-25, with AP3). Found there first: silent took 13.6 to 16.7 s over four runs, as the session's reporter read the phone's state on a 15 s tick and sent after it; AP3 checks at once when the ringer changes.
- [ ] Behind Tailscale on the phone: Wi-Fi with its bars, not nothing. (where: away)
- [ ] Mobile data with its bars, on a phone with a SIM (two SIMs: the data SIM's).
- [x] "Share the phone's state" off: nothing sent for 330 s, past the 5-minute resend; on again, the state arrived 8 s after the app started (the OPPO, a throwaway server, no session, 2026-10-24).
- [ ] The phone away: the line is gone.
- [x] 2026-10-21, on the OPPO (CPH2359) against a throwaway server: the computer kept 90.3 GB free of 128 GB, Wi-Fi with 4 bars and the ringer on silent, as the phone's own settings said.
- Found there: in the background the battery broadcast stayed stale on ColorOS (72 % kept while the phone was at 79 %); the level is now read from BatteryManager (`BatteryRule.fresh`), and the background report then followed the phone's real level.

## 163. Features on both sides (L7)

Built 2026-10-21; tested through units and the desktop harness, nothing on a device yet.
- [x] A switch turned off in the phone's Settings ("Links from the computer") reached the computer's `phone_switches.json` in 1 s, and on again in 24 s, with no session (the OPPO, a throwaway server, no session, 2026-10-24).
- [ ] The same within 15 s in a session, and on the computer's Devices page. (where: by hand)
- [ ] Notification access revoked on the phone: the features the listener runs say "Android allows: no", with the advice.
- [ ] Settings "Phone notifications" off on the computer: the notifications rows name it. (where: by hand)
- [x] A phone unpaired: its report gone from `phone_switches.json` within seconds. `pocketdesk unpair` took the OPPO out of `phone_switches.json` and `phone_status.json` in 2 to 5 s, four times (a throwaway server, its trust store put back after, 2026-10-25; the runner's `ap2-unpaired-reports`).
- [x] 2026-10-21, on the OPPO (CPH2359) against a throwaway server: the switches arrived with the battery's tick, matching the phone (control on with its Accessibility service off, so "Android allows: no"; photos without photo access). Found there first: the bridge let only listed packets out, and the report was not on the list (fixed).

## 164. Notifications to every computer of mine (L8)

Built 2026-10-21; tested through units, nothing on a device yet.
- [ ] Two throwaway servers, both paired, the second picked: a notification reaches both, and its cancel closes it on both. (where: second computer)
- [ ] The own server stopped: the second still gets each notification at once. (where: second computer)
- [ ] The second server stopped: the own one still gets every notification on time. (where: second computer)
- [ ] The second server shows no answer buttons, and no texts.
- [ ] The same chat posting, being cleared and posting again: the second is cleared on both. (where: second computer)
- [ ] The computer in use swapped (a session with the second): the picks still mean the same computers. (where: second computer)
- [x] 2026-10-21, on the OPPO with two throwaway servers (the second on other ports, reached as `localhost`): a notification reached both, the copy a second after the own computer's; with the own server stopped, the second still got the next at once; the copied cancel reached the second server. Found there first: copied cancels went as a plain packet, which the bridge refuses for notifications (fixed).

## 165. The other computers answer and clear (L8 part 2)

Built 2026-10-21; tested through units, nothing on a device yet.
- [ ] Two throwaway servers, both paired, the second picked, answering on: the second's toast offers the buttons, and pressing one runs it on the phone. (where: second computer)
- [ ] A toast closed on the second computer is cleared on the phone.
- [ ] The second computer's Overview does not show the phone as linked by that link, and its Send file says it cannot reach the phone.
- [ ] One computer saved at two addresses and picked: no link to itself, no doubled toasts. (where: second computer)
- [ ] The second server stopped: its link is tried again a minute later, and copies fall back to one-offs. (where: second computer)

## 166. Linked with the screen off (M1)

Built 2026-10-21. Checked on the OPPO by adb: the service started from the background, Pocketdesk unfrozen for 5 minutes with the screen off, and frozen with the switch off, the pause logged once the screen woke.
- [ ] The Health card on screen: "Turn on" with the switch off, and this phone's own setting after a pause with it on; Not now.
- [ ] After a reboot, the "Keeps the link" notification is back without opening the app.
- [ ] On battery without USB, on Wi-Fi, for an hour (N7's script): a ring from a throwaway server arriving with the screen off, CPU use and battery drain. (where: by hand)
- [ ] A Samsung, a Xiaomi and a Pixel: the service keeps the app linked with the screen off. (where: other hardware)
- [ ] Renaming the computer changes the notification's words. (where: by hand)

## 167. Both sides' switches, part 2 (M2)

Built 2026-10-21; tested through units and the desktop harness, nothing on a device yet.
- [x] The OPPO paired to a throwaway server, with Links off for this phone in its trust store and "Clipboard to phones" off in its Settings: "What this computer allows" said "The computer: off for this phone" on the Links row and "off in its Settings" on the clipboard's (2026-10-24).
- [ ] The same beside the desktop app's Devices page, by eye. (where: by hand)
- [ ] The sheet for a computer that is not the phone's own: every row "with its own computer only", the notifications too unless picked under "Other computers of mine". (where: second computer)
- [ ] A computer from before M2: the sheet says it cannot tell. (where: other hardware) (a computer on a release from before M2.)
- [ ] Paired as "Someone else's": a file sent from the phone lands; the remote browser and Download this folder are refused; a session waits for Allow; a clipboard push is refused. (where: by hand) (the Pair page.)
- [ ] Paired from the phone's "Show PIN on desktop" while the Pair page says "Someone else's": the same narrow permissions. (where: by hand) (the Pair page.)
- [x] A phone paired as mine, paired again as someone else's: what was off stays off. (2026-10-26, the runner's `at1-someone-else` on the OPPO against a throwaway, paired from a link opened on the phone: Links off before, files only after, sessions asking first; five runs.)
- [x] `pocketdesk pair --someone-else` and `--grant 15m`: the same narrow permissions. (2026-10-26, the same check: files and links only, sessions asking first, the grant's trust ending in 15 minutes; the trust store put back after. Found there: a phone linked by the internet road is refused pairing from a code even on the same network, AT2.)
- [x] With the phone linked by the internet road and the computer's home address in reach, pairing from a code goes by a one-off home connection, the road link left up (2026-10-26, the runner's `at2-pair-from-road` on the OPPO, AT2; main's app was refused).

## 168. Image copies without a session (M3)

Built 2026-10-21; tested through units, nothing on a device yet.
- [x] A PNG in `POCKETDESK_CLIPBOARD_IMAGE_FILE` on a throwaway server, its "Images to phones' clipboards" on; the OPPO with "Computer's clipboard in the background" and "Computer's copied images in the background" on, on Wi-Fi: the image reaches the phone's clipboard, read back by its SHA-256 through a throwaway app. (2026-10-25, the runner's `ad1-image-copy`, by the internet road: told and fetched, three runs. By adb reverse the server rightly refused to dial the phone back at 127.0.0.1.)
- [ ] Either switch off, or the phone on mobile data: nothing fetched; back on Wi-Fi, it is fetched then. (2026-10-25, the images switch off: the image told to the OPPO and not fetched. Mobile data needs a SIM.)
- [ ] A screenshot copied on Windows (Win+Shift+S) with a phone linked: it goes once, even while the Snipping Tool holds the clipboard. (where: owner) (keys pressed on this computer.)
- [ ] A copy marked private on Windows (a password manager): neither pushed nor answered to a session's poll. (where: owner)
- [ ] The tile with an image copied on the phone: the seam file holds it; away from home with no link, it opens one and sends.
- [x] GNOME (no `wl-paste --watch`): an image on the clipboard is read at most every 30 s. (2026-12-27: no longer so, its changes are heard on its X11 side; an image is read once a copy.)

## 169. Photos keep where they were taken (M5)

Built 2026-10-21; tested through units, nothing on a device yet.
- [ ] Photo access revoked first, then the switch turned on: Android asks for photo access, and the switch stays on. (where: by hand)
- [ ] A JPEG with GPS tags pushed to `DCIM/Camera` by adb, shared from the gallery to a throwaway server with the switch on: the tags arrive (an EXIF reader); with it off, they are gone.
- [ ] The same photo fetched through recent photos (C7), and in a folder send: the tags kept. (where: by hand) (photos with GPS tags.)
- [ ] Android 14's "selected photos only": the row says access is needed, and photos go as before. (where: by hand)
- [ ] A share from the Files app (`com.android.providers.media.documents`), and one from Google Photos. (where: by hand)

## 170. No toast while the phone is in hand (M6)

Built 2026-10-21; tested through units, nothing on a device yet.
- [x] The throwaway chat app's notification with the OPPO unlocked and its screen on, the switch on: no toast on the computer; the Activity page says "not shown: the phone was in use". 2026-10-21, on the OPPO against a throwaway server, with a shell notification standing in for the chat app: the computer's event carried `phone_in_use`, so no toast. The Activity page's words were not looked at.
- [x] The same with the screen off, the phone locked, or the switch off: a toast. 2026-10-21: with the phone asleep and locked, the next one came without `phone_in_use` (shown), 12 s after it was posted, the screen off.
- [ ] With Pocketdesk's Remote open on the phone: a toast. (where: owner) (a remote needs the Input permission.)
- [x] A notification that comes as the screen is off and wakes it: a toast. (seen 2026-10-24 on the OPPO against a throwaway server (S5): posted with the screen off, its toast in Windows' notification store.)

## 171. Type on the phone from the computer's keyboard (M4)

Built 2026-10-21; tested through units, nothing on a device yet.
- [x] The OPPO with "Typing from the computer's keyboard" and the Accessibility service on, a scratch field in a throwaway app focused: text, a Backspace right after typing, Enter, and Tamil arrive, read back by `uiautomator dump`; the notification shows with Stop. 2026-10-21, against a throwaway server, a batch written to `typing_out/` as the window writes it, into the Google app's search field: `Héllo தமிழ்`, a Backspace (it took the Tamil vowel sign) and `!` read back as `Héllo தமிழ!`; the typing notice showed while typing. Enter was not sent.
- [ ] Back, Home and Recents from the window, in turn with text typed before them. (where: by hand) (Pocketdesk control's Accessibility service, turned on by hand.)
- [ ] A password field: nothing typed, and the notification says so. (where: by hand) (Pocketdesk control's Accessibility service.)
- [x] The phone locked: nothing typed. 2026-10-21: a batch sent while the OPPO slept locked typed nothing; the field was unchanged after unlocking.
- [ ] Stop: nothing typed for 10 minutes. (where: by hand) (Pocketdesk control's Accessibility service.)
- [ ] The switch off, or the app's notifications off: nothing typed. (where: by hand) (Pocketdesk control's Accessibility service.)
- [ ] Japanese through Windows' input method: the committed text arrives. (where: owner)
- [ ] The phone unlinked while the window is open: the window says why and sends nothing. (where: by hand)

## 172. The phone's sound without its screen (M7)

Built 2026-10-21; tested through units and a loopback session, nothing on a device yet.
- [ ] The OPPO with the throwaway tone app against a throwaway server with the WAV seam (`POCKETDESK_PHONE_AUDIO_FILE`): the tone's frequency and level; no cast window (the relay's log says nothing); the Sessions page says "its sound here". (where: by hand) (a tone app on the phone.)
- [ ] "Play its sound here" off for the phone: refused, the phone saying why; turned off mid-session: it ends. (where: by hand) (the casting consent.)
- [ ] Stop from the phone's notification, and End on the Sessions page. (where: by hand)
- [ ] The microphone not granted on Android 13+: its request shows.
- [ ] Started while the screen is shown: refused before Android's consent, saying why. (where: by hand)
- [ ] An hour with the screen off: the battery. (where: by hand)
- [ ] By ear, and a real music app (the owner).

## 173. tel: links and Call back (M8)

Built 2026-10-21; tested through units, the harness and the registry read back here, nothing on a device yet.
- [x] `pocketdesk tel tel:+1-555-0100` to the OPPO through a throwaway server: the dialer opens with the number (`dumpsys activity activities`); the desktop notification says so. 2026-10-21, against a throwaway server with two paired phones, only the OPPO linked: it was chosen ("Calling +15550100: Press Call on OPPO Reno8 5G.") and the dial reached it, which declined with its "Calls from the computer" off (L4's rule). The dialer opening is owed with that switch on. (seen 2026-10-24 on the OPPO against a throwaway server (S5): the dialer in front with the number, nothing placed.)
- [ ] Two phones that may dial, neither linked: the Overview asks; a choice dials; Cancel, and two minutes, drop it.
- [ ] Settings' switch on Windows: Default apps offers Pocketdesk for TEL; a link clicked in a browser opens the dialer with no console window. (where: owner) (it registers a handler on this computer.)
- [ ] Off again: the keys are gone and Windows asks for another app. (where: owner)
- [ ] Linux: the desktop file and `xdg-open tel:5550100`; removed, `mimeapps.list` no longer names it.
- [ ] Call back from a ringing call's note, and from one whose call ended (a SIM).

## 174. Home Assistant buttons for phone commands (M9)

Built 2026-10-21; tested through units, nothing against a broker or a device yet.
- [ ] A local broker as in 1e: the buttons announced under the phone's device; a press published with `mosquitto_pub` reaches the OPPO's throwaway receiver in logcat. (where: by hand) (an MQTT broker.)
- [ ] A retained or empty message on the command topic: nothing sent. (where: by hand) (an MQTT broker.)
- [ ] The phone's "Send commands to its automation apps" off: refused, in the server's log. (where: by hand) (an MQTT broker.)
- [ ] A command removed in Settings: its button goes from the broker; another command keeps its id. (where: by hand) (an MQTT broker.)
- [ ] Home Assistant itself, and Tasker (the owner).

## 175. Copies sent by themselves (M10 part 2)

Built 2026-10-21; checked on the OPPO by adb: a copy noticed, the reading window started from the background, the clipboard read, two copies 6 s apart both read. Owed:
- [x] The copy reaching the computer's clipboard on a throwaway server with the clipboard seam (`POCKETDESK_CLIPBOARD_FILE`). 2026-10-21, on the OPPO by adb: `endtoend42` copied by keys in the Google app's search field reached the throwaway's clipboard seam by itself ("A copy sent by itself").
- [x] A password manager's copy (marked sensitive): read, not sent. 2026-10-21, on the OPPO by `scripts/device_checks.py` (`m10-sensitive`): the fixture's copy marked `IS_SENSITIVE` did not reach the throwaway's clipboard seam, and a plain copy right after it did. A real password manager is still owed.
- [ ] The switch off: nothing watched, nothing read (`dumpsys accessibility` shows no event types). (where: by hand) (Pocketdesk control's Accessibility service.)
- [ ] The keyboard and selection in the app copied from, after the read (focus moves away and back). (where: by hand)
- [ ] An hour with the switch on: the battery. (where: by hand)
- [ ] Another maker's Android 13+, and Android 12 (the row hidden).

## 176. The phone's music without a session, with its cover (N2)

Built 2026-10-21; checked on the OPPO against a throwaway server, with the fixture app's silent player and no session (also as `scripts/device_checks.py`'s `n2-media`): the report with `background: true` and a 256 px cover kept; Pause from the computer pausing the player; a player paused more than five minutes not sent after the app was reinstalled; A, then B, then A again with A's cover back; the server restarted while it played, the phone dialing again and the cover resent; the switch off clearing it on the computer. Owed:
- [ ] A real player (Spotify, YouTube Music) with the screen off, an hour: its cover, presses, and the battery by N7's script.
- [ ] Windows' media controls with the tray program running: the phone's song and cover in the volume flyout, the media keys (with the owner).
- [ ] The Overview's music line and buttons, and the tray's menu, by hand.
- [ ] Next and Previous from the computer. (where: by hand) (a real player on the phone.)
- [ ] Media turned off and on for the phone on the Devices page mid-track: the cover comes back at the next track. (where: by hand)
- [ ] Two sessions in one app (a browser's two tabs): the cover of the one reported. (where: by hand)
- [ ] Another maker's Android, and Android 10.

## 177. Open on the phone (N3)

Built 2026-10-21; checked on the OPPO against a throwaway server, by `scripts/device_checks.py` (`n3-open`, `n3-locked`): a fixture notification opened from the computer showing its field on the phone's screen, with Pocketdesk control on and the app in the background; refused while locked ("the phone is locked"). Owed:
- [ ] Without Pocketdesk control: "Tap to open" on the phone, its tap opening the app, gone after ten minutes or when the notification goes. (where: by hand)
- [ ] The button by hand on the Notifications page, in a Windows toast, and as a Linux D-Bus action.
- [ ] The switch off on the phone: "opening is off on the phone". (where: by hand)
- [ ] A real chat or mail app's notification, and one whose app blocks a background start (another maker's limits). (where: by hand)
- [ ] Android 15 and 16 (`ALLOW_ALWAYS`). (where: other hardware) (Android 15 or 16.)

## 178. The phone's ongoing updates on the computer (N4)

Built 2026-10-21; checked on the OPPO against a throwaway server, by `scripts/device_checks.py` (`n4-live`): the fixture's progress notification at 10, 50 and 52 % reaching the computer's card at 52 % (held back by the gap, then sent), then 100 %, and its end clearing the card; one event for the card. Checked here by an ignored live test: the toast shown at 10 % and updated in place with new words. Owed:
- [ ] A real download or upload (Chrome, Drive), a timer (Clock) and a delivery or ride app, by eye on the toast: no pop-up after the first, the words changing.
- [ ] Android 16's Live Updates (`ProgressStyle`) on a phone that has them. (where: other hardware) (Android 16.)
- [ ] Closing the toast mid-download: it stays closed; the card stays on the page. (where: by hand)
- [ ] The phone in hand at the first update: the toast comes once it is put down. (where: by hand)
- [ ] A Linux desktop (the `value` hint, the bar, a close).
- [ ] The battery with a long download. (where: by hand)

## 179. The computer's music in the phone's media controls (N5)

Built 2026-10-21; checked on the OPPO against a throwaway server whose music comes from a file (`POCKETDESK_MEDIA_FILE`), by `scripts/device_checks.py` (`n5-media`): the song in Pocketdesk's media session, not sent back as the phone's music with N2 on, a media key's Next reaching the file's presses, the session gone when nothing plays; `n2-media` passing beside it. Owed:
- [ ] The lock screen and the shade's media controls by eye: title, artist, cover, and Previous, Play/Pause, Next as the computer's player offers them.
- [ ] A real player on this computer (Spotify, a browser), with the owner: a press from the phone plays, pauses and skips it; never Pocketdesk's own entry (the phone's music) sent back.
- [ ] A headset's button and a watch's controls. (where: other hardware)
- [ ] The link dropped: the session gone within 150 s; back by itself when the link returns. (where: by hand)
- [ ] Audio turned off for the phone on the Devices page: nothing more comes, and the session ends. (where: by hand)
- [ ] A Linux computer (`playerctl`, `mpris:artUrl`).

## 180. Files into the phone's folders from the computer's drive (N6)

Built 2026-10-22; checked on the OPPO against a throwaway server with `phone_drive = true` (2026-10-22): two folders shared through Settings by adb, one marked (the picker opened at it, after a fix; another folder picked left it unmarked); `scripts/device_checks.py`'s `n6-put` PASS (a folder made through the drive and in the phone's next listing, a PUT into the unmarked folder 403); a PUT's file reached the phone as a fetch, which the computer refused to dial back over `adb reverse` (loopback, as for F3). Owed:
- [ ] A file's write into the marked folder on the LAN road (or the internet road), its SHA-256 read back through the drive. (where: owner) (the LAN road needs the throwaway's port open.)
- [ ] Unmarking: the write grant given back. (where: by hand)
- [ ] File Explorer with the drive mapped: copy a file and a folder in (Windows' empty file first, then its content), a large file past 45 s (answered 202, then on the phone), a name taken (the next free one). (where: by hand)
- [ ] A file larger than the phone's free space: refused, said in Explorer. (where: other hardware) (a full phone.)
- [ ] A Linux file manager (Nautilus, Dolphin) over `dav://`.
- [ ] Desktop Settings "The phone's folders take files" off: the drive read-only again. (where: by hand)
- [ ] Explorer's rename, delete and "New folder" (MOVE and DELETE are refused): what Explorer says. (where: by hand)
- [ ] A folder that is also where files from computers go: unmarking it leaves downloads there working. (where: by hand)
- [ ] A marked folder on an SD card with too little room: the phone checks only its own storage, so the copy fails part way and says so.

## 181. Toasts only on the computer in use (N7)

Built 2026-10-22. Owed:
- [ ] Two throwaway servers, both picked on the OPPO (L8), the switch on: a notification while one is in use pops up there only, and the other's Notifications page and Activity have it ("not shown: another computer was in use").
- [ ] Neither in use: both pop up. One's server stopped: the other pops up within 30 s of its last answer. (where: second computer)
- [ ] "Tell phones when this computer is in use" off on one: it always pops up. (where: second computer)
- [ ] The battery with the links kept, by N7's background-cost script. (where: by hand)
- [ ] A Linux computer: it does not say, and always pops up.

## 182. Leftovers: typing from the tray and a key, several links, the phone nearly full (N9)

Built 2026-10-22. Owed:
- [ ] The tray's "Type on the phone" for a linked phone: the typing window opens (both trays).
- [ ] "Type on the phone with a key": registered, a press opening the window; another app holding it said in Settings. (where: owner) (a key pressed on this computer.)
- [ ] A share with three links sent to "Open on computer": three open on the computer, and the toast says three. (where: owner) (it opens links in this computer's browser.)
- [ ] A phone with under a gigabyte free: one notification, none again until it has had room. (where: other hardware) (a full phone.)

## 183. Linux catch-up: the phone's music in MPRIS, the laser dot, the typing and cast windows (N10)

Built 2026-10-22. Run on a throwaway Azure VM (Ubuntu 24.04, headless Sway with waybar as the tray host, the release workflow's Linux build) with the OPPO (CPH2359) over the internet:
- [x] The phone's song in the desktop's media controls: `playerctl -l` lists `pocketdesk_phone`, with its title, artist, app and cover (`file://` in the state folder).
- [x] Pause and Play from `playerctl` reach the phone's player within 2 to 3 s, Paused shown at once and kept.
- [x] The player leaves the bus within 3 s of the phone's player stopping.
- [x] The typing window opens from the tray's request (`app_open` page `type`), and `wtype` into it types `Linux typing é` into the fixture's field.
- [x] "Show screen" opens the phone's window on the VM, live, with its Screenshot, Record and control bars.
- [x] Remote offers "Laser pointer" there; held, a red dot is drawn at the screen's middle through the layer shell, and gone once let go.
- [x] After the fixes, with no tray host: the tray program runs without an icon and still lists the phone's song in MPRIS; the window starts with no panic.
Owed:
- [ ] The laser dot moved by turning the phone (the phone lay still), and across two outputs.
- [ ] GNOME's and KDE's media controls by eye, and the media keys.
- [ ] A press on the cast window's picture (the VM has no pointer). (where: linux)
- [ ] Orca with the window (AccessKit's Linux backend, fixed here: it had panicked at start).

## 184. Automation apps start the computer's tasks and press its deck (O1)

Built 2026-10-22. Checked on the OPPO (CPH2359) against a throwaway server through `adb reverse`, by `adb shell am broadcast`:
- [x] From a cold app, `RUN_TASK` ran the task within a second; `TASK_FINISHED` told done, code 0.
- [x] `PRESS_DECK` ran a task-kind button; `DECK_PRESSED` told done.
- [x] Refusals told: no such task or button (`unknown`), an unsaved address (`not_saved`), an empty name (`bad_name`), the 11th in a minute (`too_many`), another computer than the phone's own with no link (`not_linked`).
- [x] With the switch off, nothing ran and nothing was told.
- [x] 2026-10-23, by `scripts/device_checks.py` (R1) on the OPPO, `o1-task` and `o1-deck`: RUN_TASK ran an `echo` task on the computer (code 0) and an unknown name started nothing; PRESS_DECK pressed a task button, its task ran.
Owed:
- [ ] Tasker itself: a Send Intent to the receiver, and Intent Received for the events.
- [ ] A task that asks first, allowed at the desk. (where: by hand)
- [ ] Over the internet road, cold. (where: by hand) (Tasker.)

## 185. A screenshot of the phone and its screen locked from the computer (O2)

Built 2026-10-22. Checked on the OPPO (CPH2359) against a throwaway server through `adb reverse`, the requests written as the desktop app writes them:
- [x] A screenshot asked: taken (ColorOS saved it) and picked up by "Send new screenshots".
- [x] A lock asked: the keyguard shown, the phone asleep.
- [x] Not done: a screenshot on the lock screen, a screenshot with the screen off, a lock with the computer's permission off.
Owed:
- [ ] The screenshot's arrival on the LAN road (over `adb reverse` the computer will not dial back to 127.0.0.1). (where: owner) (the LAN road needs the throwaway's port open.)
- [ ] The Overview's and the tray's buttons by hand, and their words when the phone is away or the permission off.
- [ ] Android 9 to 12, and a phone with a PIN.

## 186. A paired computer found again at a new address (O3)

Built 2026-10-22. Owed (it moves this computer to a second address, so with the owner):
- [ ] The computer on the phone's hotspot (or a new DHCP lease): its card moves to the new address with a snackbar, connects, and keeps its name, wake settings and pairing.
- [ ] Another computer announcing the first one's id at a new address (its own certificate): no move.
- [ ] A card saved by name (`mypc.local`) is left alone. (where: by hand)

## 187. Notifications shared by their kind as well as their app (O5)

Built 2026-10-22. Checked on the OPPO (CPH2359) with the fixture app's two channels against a throwaway server:
- [x] Both kinds listed under the app by their titles ("Message A", "Updating messages"), and both sent while on.
- [x] "Updating messages" switched off in Settings: the next one in that kind stayed on the phone, the next message went.
- [x] 2026-10-23, by `scripts/device_checks.py` (R1) on the OPPO, `o5-kinds`: a fixture kind kept on the phone stayed there (posted, never on the computer), another kind arrived.
Owed:
- [ ] A real chat app's kinds listed under it, by their titles, and one kept on the phone while its messages go.
- [ ] TalkBack reads each kind's switch with its kind.

## 188. Copies kept on the computer by program or by look (O4)

Built 2026-10-22. Checked on a throwaway server with the clipboard stand-in and the OPPO linked:
- [x] A copy matching a "Never send copies that look like" pattern held, said once in the log; an ordinary copy not.
Owed:
- [ ] A copy made in KeePassXC (or another listed program) on Windows: not on the phone, not in the history, not sent by the tray.
- [x] A phone asking in a session for a copy held by its look gets nothing: with `clipboard_never_like = ['^s5-secret-']` a matching copy stayed on the computer and a plain one crossed. (Seen 2026-10-24 on the OPPO against a throwaway server (S5).)
- [ ] A copy, and an image, from a listed program held the same. (where: by hand)
- [ ] The two Settings rows by hand, "Add the usual password managers" and "Add keys and tokens". (where: by hand)

## 189. Find a setting on the phone (O8)

Built 2026-10-22. Checked on the OPPO:
- [x] "ring" showed the Ring and ringer rows under their groups' headings, and no other heading (it had found "during" before the review).
- [x] "wake" showed the Wake group; "zzz" said no setting matches, with no choice rows left over.
- [x] Back with the box full emptied it, the whole list back.

Owed:
- [x] Clear by tap; Back again leaves Settings. (seen 2026-10-24 on the OPPO against a throwaway server (S5): "ring" found its rows, "Clear the search" emptied the box, one Back left the search and the next left Settings.)
- [ ] TalkBack reads the box and its Clear; Spanish and Tamil search their own words.

## 190. Received images onto the clipboard (O7)

Built 2026-10-22. Owed:
- [ ] A photo from the phone, with "Images sent here onto the clipboard" on: pasted into Paint upright (a portrait photo turned by its EXIF), and the file still in Downloads. (where: by hand)
- [ ] A PNG from the computer, with "Images from the computer onto my clipboard" on: pasted into a chat app, and not sent back by the tile or a session's clipboard sync. (where: by hand)
- [ ] Either switch off, or a folder of images, or a GIF: the clipboard unchanged. (where: by hand)
- [x] Linux: a JPEG onto the Wayland clipboard (`wl-paste --list-types` says `image/png`). (2026-12-27, Sway 1.9: `image/png`, the picture whole, the file in Downloads.)

## 191. Choose the computer's player (O6)

Built 2026-10-22. Checked on the OPPO against a throwaway server with the media seam holding two players:
- [x] The Sound sheet's card offered "Player" with the computer's choice, Chrome and "Spotify (playing)"; choosing Spotify showed its song, and Next reached it (`next Spotify.exe`).
- [x] Back to the computer's choice: the card showed Chrome's tab again, and Previous went unnamed.

Owed:
- [ ] Two real players on Windows (a browser tab and Spotify): the one chosen takes Play, Next and Previous from the Sound sheet, the widget and the lock screen. (where: by hand)
- [ ] The chosen player closed: the card reads "The computer's choice", and the choice comes back when the player opens again. (where: by hand)
- [x] Linux: two MPRIS players under `playerctl`. (2026-12-27, a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: the playing one is shown, either can be chosen.)

## 192. Diagnostics' firewall row on Linux (O9)

Built 2026-10-22. Owed (where: linux):
- [x] No ufw: "no firewall found". (where: linux)
      (2026-10-30 on the Linux laptop, no ufw or firewalld, the Diagnostics checks against a throwaway server: "[ok] Firewall: no firewall found (ufw or firewalld)".)
- [x] ufw on with the default deny: the row is red, naming 1716/tcp and 4716/udp with `sudo ufw allow …`; after allowing them, green. (where: linux) (2026-12-27, a network namespace on a test machine, ufw 0.36.2: as root red with those lines and the Pair page says it, green after them; a probe from the other side agreed each time.)
- [x] The app run without root: ufw's rules "need root to read", with `sudo ufw status`. (where: linux) (2026-12-27, a network namespace on a test machine, as another user: a warning with `sudo ufw status`.)
- [x] firewalld with KDE Connect's service: 1716/tcp in, 4716/udp named. (where: linux) (2026-12-27, a network namespace on a test machine, firewalld 2.1.1, once its zone's name was read right: 1716/tcp in, 4716/udp and mDNS named.)

## 193. The computer's announcement follows its network (P1)

Built 2026-10-22. Checked on the OPPO against a throwaway server (named apart from this computer's own, so its goodbye touched no other record), its addresses moved by the seam:
- [x] Announced at this computer's address: the saved card read "On this network".
- [x] Moved to a documentation address: "announced again" logged after two readings, and the card lost "On this network" (without the goodbye it had kept it: Android holds an old resolution).
- [x] Moved back: announced again, and the label returned.

Owed:
- [ ] A real move: the computer onto another Wi-Fi, or a VPN brought up, found at the new address within a minute. (where: away)
- [ ] A wake from sleep with a new lease. (where: owner)
- [ ] Linux. (where: linux)

## 194. Open an app on the phone from the computer (P2)

Built 2026-10-22. Checked on the OPPO (CPH2359) against a throwaway server through `adb reverse`, the requests written as the desktop app writes them:
- [x] The apps asked for: 77 listed on the computer (Settings among them, Pocketdesk left out).
- [x] An open with the control service off: "Tap to open: Settings" offered, and its tap opening Settings.
- [x] An open with "Let the computer open my apps" off: refused (`OFF`).
- [x] 2026-10-23, by `scripts/device_checks.py` (Q1) on the OPPO, `p2-apps`: 77 apps listed, Settings offered with Tap to open.
Owed:
- [ ] An open with the control service on: the app in front at once, also with the screen locked (refused) and from the background. (where: by hand) (Pocketdesk control's Accessibility service.)
- [ ] The Overview's "Open an app on the phone…" by hand: the search, "No answer from the phone" with the phone locked, Open greyed on an old list. (where: by hand)
- [ ] Android 13 and older, and a work profile's apps.

## 195. Quiet hours, and quiet while presenting (P3)

Built 2026-10-22. Checked on the OPPO (CPH2359) against a throwaway server through `adb reverse`, the fixture app's notifications, the config changed while it ran:
- [x] "While presenting or in full screen" on with the seam's file (`POCKETDESK_PRESENTING_FILE`): logged with `presenting`; without the file, not.
- [x] Quiet hours from two minutes ago to ten minutes on: logged with `quiet_hours`; with a span later today, not.
- [x] 2026-10-23, by `scripts/device_checks.py` (Q1) on the OPPO, `p3-presenting`, `p3-hours`: held with `presenting` and with `quiet_hours`, each with a control shown.
Owed:
- [ ] Windows' own state: a PowerPoint slideshow, a game in full screen, and a video in a browser's full screen. (where: owner)
- [ ] A notification under quiet hours with the phone locked: no pop-up, on Activity and, when answerable, on the Notifications page. (where: by hand)
- [ ] The Settings row by hand (the days, a bad time's warning) and the Overview's line, also on Linux.

## 196. Notifications held by their words (P4)

Built 2026-10-22. Checked on the OPPO (CPH2359) against a throwaway server through `adb reverse`, the fixture app's notifications, the config changed while it ran:
- [x] `big sale` held "Today only: BIG SALE" (logged with `held_by_words`); `Pocketdesk fixture: standup` held "Standup at 10"; "Lunch?" was not held.
- [x] 2026-10-23, by `scripts/device_checks.py` (Q1) on the OPPO, `p4-words`: held by its words, case aside, with a control shown.
Owed:
- [ ] The Settings box by hand: its warning for a line ending with a colon, and Activity naming the line with "Details in events" on. (where: by hand)
- [ ] An update held by its words closing the toast its first showed. (where: by hand)
- [ ] A call's note with words in it (a SIM): still shown.

## 197. A phone's ringing alarm on the computer (P5)

Built 2026-10-23. Checked on the OPPO (CPH2359) against a throwaway server through `adb reverse`, paused so nothing rang here, the alarm set with `SET_ALARM`:
- [x] With "Alarms on the computer" on and Clock not shared, the ringing alarm (ColorOS: no category, no-clear, a foreground service) reached the computer logged with `alarm`.
- [x] Seen first: with the switch off it never left the phone (dropped as ongoing).
- [x] 2026-10-23, by `scripts/device_checks.py` (Q1) on the OPPO, `p5-alarm`: the fixture's `CATEGORY_ALARM` notification reached the computer marked `alarm`, the server paused.
Owed:
- [ ] The Windows alarm toast by ear and eye: its sound, Snooze and Stop pressed from here, Dismiss, its close when the phone stops it, and its end after ten minutes.
- [ ] Linux's urgent notification.
- [ ] A finished timer, and a Pixel's clock (`CATEGORY_ALARM`, local only). (where: other hardware) (a Pixel.)

## 198. Files to several phones or computers at once (P6)

Built 2026-10-23. Checked on the OPPO (CPH2359) against a throwaway server through `adb reverse`, by the CLI:
- [x] `pocketdesk send <phone>,nosuchphone,<the phone's id> file --json`: the OPPO's send queued once (the repeat skipped), the unknown name refused, `"error": "1 of 2 did not go"`, exit 2.
- [x] 2026-10-23, by `scripts/device_checks.py` (Q1) on the OPPO, `p6-several`: the phone once, the repeat skipped, the unknown refused, exit 2.
Owed:
- [ ] Two real targets (the OPPO and a second computer, or two phones): both offered, each its own row in the sent list.
- [ ] The Files page by hand: "Also to…", "Every one", "And 2 more…", a drop's "All of them", the notice when one has left. (where: by hand)

## 199. Files copied in Explorer sent with the clipboard key (P7)

Built 2026-10-23. Checked on the OPPO (CPH2359) against a throwaway server through `adb reverse`, both clipboard seams set (`POCKETDESK_CLIPBOARD_FILE`, `POCKETDESK_CLIPBOARD_FILES_FILE`), the request written as the tray writes it:
- [x] Two copied files with the phone linked over `adb reverse` (which files cannot use): refused at once, "phone not connected", with the notification, nothing queued.
- [x] 2026-10-23, by `scripts/device_checks.py` (Q1) on the OPPO, `p7-files`: two copied files read through the seam and queued.
Owed:
- [ ] On the LAN: two files copied in Explorer, the tray's Send the clipboard and the key each sending them, rows in the sent list.
- [ ] Files off and text copied too: the text sent instead. (where: owner) (the clipboard key on this computer.)
- [ ] The Files page's "Paste copied files", one target and several; more than 100 copied. (where: by hand)
- [ ] Linux: files copied in Nautilus or Dolphin (`text/uri-list`).

## 200. Links by site (P8)

Built 2026-10-23. Unit-tested: the rules' reading and matching (the longest site, a name under it, an address whole, a backslash), and the links plugin with a stand-in opener and runner (a site shown, one handed to a program, one opened, a program that fails said).
Owed:
- [ ] A phone's link through each rule on a real server: `show`, `browser`, a program (Windows and Linux), a program that is not there.
- [ ] The Settings box by hand: its warning for a bad line, a .bat refused. (where: by hand)

## 201. Permission profiles (P9)

Built 2026-10-23. Unit-tested: the store (saved, replaced, removed, a broken file kept), the PIN file's `profile` line (with its space, CRLF, a bad name still someone else's), the pairing preset (a profile's permissions for a new phone, never widening one paired, none for a computer).
Owed:
- [ ] Devices page by hand: Save as profile, Replaced, Apply a profile (a narrowed one ending the phone's session once). (where: by hand)
- [ ] Pair page: a profile chosen, its words, a new code; a phone paired with it gets those permissions; the profile removed before the scan pairs as someone else's.

## 202. A ring that vibrates and flashes (P11)

Built 2026-10-23. JVM-tested: the torch's blink and the vibration's pattern. Checked on the OPPO (CPH2359) with `pocketdesk ring` from a throwaway server through `adb reverse`:
- [x] The ring vibrates (an alarm vibration of 30,009 ms) and blinks the torch every 0.4 s, both ending with the ring's 30 seconds.
- [x] 2026-10-23, by `scripts/device_checks.py` (Q1) on the OPPO, `p11-ring`: a 30 s alarm vibration and 38 torch blinks, off at the end.
Owed:
- [ ] Stop and a dismiss ending both at once. (where: by hand)
- [ ] Each switch off: no shaking, no torch; the camera open in an app: the torch left alone, the ring going on.

## 203. The phone's contacts on the computer (P10)

Built 2026-10-23. Unit-tested: the list's reading (names cleaned, numbers a call takes, each once, five a contact), the store, the phone's rule (its switch, its own computer, Android's permission, the minute), the desktop's search. Checked on the OPPO (CPH2359) against a throwaway server through `adb reverse`, the ask written as the desktop app writes it:
- [x] With the switch on and contacts allowed, the phone's list reached the computer (counts only were looked at; the file was deleted after).
- [x] 2026-10-23, by `scripts/device_checks.py` (Q1) on the OPPO, `p10-contacts`: the list reached the computer (its count only), then deleted.
Owed:
- [ ] The Messages page by hand: Ask, the search, Text filling the number, Copy, Call (and with Dial off), "No answer" with the switch off. (where: by hand)
- [ ] Texts turned off on Devices and the phone unpaired: the list forgotten.

## 204. The desktop's O and P pages after their design pass (Q2)

Built 2026-10-23. Unit-tested: what a profile turns off, the phone's switch against a screenshot, unread lines holding Save, a count's words. A harness test applies a profile through its question.
Owed:
- [ ] Devices by hand: Apply a profile's question (what it turns off, the session ending), Remove a profile…, Save as profile without a name, a broken profiles file said; the Pair page's choice wrapping with a long name. (where: by hand)
- [ ] The Overview: the line under a phone's buttons with its "Let the computer take screenshots and lock this phone" off; quiet hours' group and Change quiet hours. (where: by hand)
- [ ] V6: with only "Pocketdesk control" off on the phone, the line under its buttons names Accessibility and not notification access. (where: by hand)
- [ ] Files: a link's notice with "Also to…" ticked, "And 2 more…"'s hover, Paste copied files while reading and with several phones to choose from. (where: by hand)
- [ ] Messages and the apps box: "Asking…", Copied., Ask again, the box coming into view; Narrator or Orca reading a row's buttons.
- [ ] Settings on Linux: the presenting row naming Do Not Disturb (Q4), no "Never send copies from these programs" row; a bad link rule, words line or quiet hours keeping Save off.

## 205. The phone's O and P rows after their design pass (Q3)

Built 2026-10-23. Unit-tested: the switches report's list on both sides and what Settings hold back (alarms by phone notifications or "Phones' alarms ring here"). Checked on the OPPO (CPH2359) against a throwaway server built from the branch:
- [x] All 24 features reported, alarms, contacts, images, tasks and apps among them with the phone's own values.
- [x] "Let the computer open my apps" on: its summary says it opens at once with Pocketdesk control on, else as "Tap to open", and no Accessibility link is offered.
- [x] "Vibrate while it rings" and "Flash the torch while it rings" live with their "in a session too" summaries.
Owed:
- [ ] Settings' search with "This phone's notifications" off: "alarms" and "timer" find Alarms on the computer greyed, and the camera's "Also onto its clipboard".
- [ ] "Let the computer take screenshots and lock this phone" warning while Send new screenshots carries nothing, and gone once it does; hidden on Android 8.
- [ ] My contacts on the computer: the permission refused (the line and Android's page), then granted there; without notification access, its warning and link. (where: by hand)
- [ ] The Devices page and the phone's "What this computer allows" naming the five new features. (where: by hand)
- [ ] A kind of notification's row, Spanish and Tamil on screen, font scale 2.0, TalkBack across the moved and changed rows.

## 206. Linux catch-up for the P cycle (Q4)

Built 2026-10-23. Unit-tested: GNOME's `show-banners` and KDE's `Inhibited` answers read. The Linux code type-checked for `x86_64-unknown-linux-gnu`; CI builds it.
Owed:
- [ ] GNOME: Do Not Disturb on, "While presenting or in full screen" on: a phone's notification logged with `presenting`, no pop-up; off again, shown (within 5 s).
- [ ] KDE Plasma: its Do Not Disturb, and while it presents, the same.
- [ ] A phone's alarm on KDE: the urgent notification with the alarm sound; on GNOME, silent but urgent.
- [ ] X11 (no `WAYLAND_DISPLAY`): files copied in Nautilus or Dolphin sent with the clipboard key or "Paste copied files", through `xclip`; with `xclip` missing, nothing read and nothing hung.

## 207. Start beside KDE Connect (T1)

Built 2026-10-24. Unit-tested: the ports tried, `listening.json` believed only for the running server, the bind moving past a held port, the Diagnostics finding, the phone's candidates for a card's new port. Checked on the OPPO against a throwaway server (control port 1726 held by another listener): the server took 1727, said why and recorded it, a second start for the same folder stopped at once, and the phone connected on 1727; with 1726 free again it took 1726.
Owed:
- [x] Linux with a listener holding 1716: the server started on 1717, said why in its log, wrote `listening.json` (1717 for 1716), and a second start for the same folder stopped at once (Azure VM, Ubuntu 24.04, 2026-10-24).
- [ ] Linux with KDE Connect (or GSConnect) itself running: the KDE bridge off, Diagnostics' "Control port moved", and the pairing code naming 1717. (where: linux)
- [ ] A phone with a card saved at the computer's LAN address finding it on the moved port by itself (the toast), and its tailnet card following. (where: by hand)
- [ ] Windows: `pocketdesk install` opening TCP 1716-1725, and a phone reaching a server moved to 1717 through the firewall. (where: by hand)
- [ ] The desktop app's Overview label and Diagnostics with the port moved. (where: by hand)

## 208. The clipboard on X11 (T2)

Built 2026-10-24. Unit-tested: Wayland or X11 from `WAYLAND_DISPLAY` and `DISPLAY` (neither: Wayland, as before), `xclip`'s command lines and the best text target. The X11 watcher and the reads were type-checked and linted for `x86_64-unknown-linux-gnu` here; CI builds the server.
Owed:
- [x] X11 under Xvfb, the phone by the internet road: text copied with `xclip` reached the phone in the background (with its "Computer's clipboard in the background" on), read once per copy (no `xclip` but the copy's own over 10 idle seconds: the XFixes watcher); a text the phone sent from its history landed in the X11 clipboard, offered as `UTF8_STRING` (Azure VM, Ubuntu 24.04, 2026-10-24).
- [x] X11 on a real desktop (Mint, or Xfce): the same in a session, and an image both ways. (2026-12-27, a throwaway X11 with Openbox: the picture and taps, text both ways, typed é ß ñ and Tamil, an image told, fetched whole and received.)
- [x] X11 with KeePassXC: a password it copies stays on the computer. (2026-12-27, the same X11 and a GTK program that marks its copy as KeePassXC does: not told, an ask gets nothing, the next plain copy is told. KeePassXC itself was not run.)
- [x] X11 without `xclip`: nothing read, nothing hung, the server says so once. (2026-12-27, the same X11: the log says once that copies are not read and what to install, no wait; a phone's copy is not taken and the log says why.)
- [x] Wayland as before: Sway and GNOME, the watcher still `wl-paste --watch`. (2026-12-27, Sway 1.9: `wl-paste --watch`, text and images both ways. GNOME has none: its X11 side is watched now.)

## 209. New camera photos to the computer (T3)

Built 2026-10-24. Unit-tested: the camera's folder, taken since the switch, an empty file waited for, Wi-Fi only. Checked on the OPPO against a throwaway server: a photo and a video pushed into `DCIM/Camera` handed to the transfer service and offered to the computer, a photo in `Pictures` not, one taken with Wi-Fi off waiting and going when Wi-Fi came back.
- [x] Seen in `DCIM/Camera` and handed over; another folder not; Wi-Fi only holding one back (OPPO, 2026-10-24).
Owed:
- [ ] On a LAN (not `adb reverse`): photos and a video landing in the computer's received files, matching their bytes. (where: by hand)
- [ ] The phone's own camera: a burst of 20, a 4K video, and photos taken while the computer was off going when it is back. (where: by hand)
- [ ] Photo access taken back: the switch off and Home's notice; video access taken back: "Videos too" off. (where: by hand)
- [ ] The computer's Devices page listing "Its new camera photos here"; Settings in Spanish and Tamil. (where: by hand)

## 210. The whole photo gallery (T4)

Built 2026-10-24. Unit-tested: pages and `next`, the kept pages joined and bounded, the ids a fetch may name, the bridge's `before` and `clipboard`, the Phone page's video, HEIC Copy, More and Save the chosen (headless). Checked on the OPPO against a throwaway server with 30 photos and a video pushed into `DCIM/Camera`: the newest page of 24 with more waiting, newest first, the video marked, every thumbnail kept, the next page joined with no repeats, and a Copy taken by the phone.
- [x] Pages, the video among them, thumbnails, a Copy asked (OPPO, 2026-10-24).
Owed:
- [ ] On a LAN: Save the chosen landing, a video opening in the player, a HEIC photo's PNG on the computer's clipboard. (where: by hand)
- [ ] The desktop app's Phone page by hand: More photos, the ticks and their limit of 20, a page of screenshots only. (where: by hand)
- [ ] "Its videos too" asking for video access; Settings in Spanish and Tamil. (where: by hand)

## 211. Files to a KDE Connect device (T6)

Built 2026-10-24. Unit-tested: the send with real TLS on loopback, each side with its own KDE identity (the file byte for byte, a device with another certificate refused), the CLI finding a device by name or id, the desktop listing it as a target and a drop not going to it. No KDE Connect device was reachable here.
Owed:
- [ ] KDE Connect on Android, paired: a file from the Files page and from `pocketdesk send <device>` lands in its Downloads, its name and date kept; two files one after the other. (where: by hand)
- [ ] KDE Connect on a Linux desktop (or GSConnect), the same. (where: linux)
- [ ] The device not connected: the send fails in the Sent list with why; a folder refused with why. (where: by hand)
- [ ] Windows: `pocketdesk install` opening TCP 1739-1764, and a device coming for a file through the firewall. (where: by hand)
## 212. The phone's gamepad as a game controller on Linux (T7)

Built 2026-10-24. Unit-tested: the packet as the pad's events (changes only, sticks, triggers, the hat, X and Y as xpad's). The Linux code was type-checked and linted for `x86_64-unknown-linux-gnu` in a scratch crate; CI builds it.
Owed:
- [x] Linux with `/dev/uinput` access, the phone in a session by the internet road: "Pocketdesk Gamepad" (USB 045e:028e, an event and a `js` node) made at the first press; `evtest` saw A as `BTN_SOUTH`, X as 307 (`BTN_X`), Y as 308 (`BTN_Y`), the D-pad's up as `ABS_HAT0Y` −1, each let go (Azure VM, Ubuntu 24.04, 2026-10-24).
- [ ] Both sticks and the other buttons in `evtest`. (where: linux)
- [ ] A game or Steam's controller test seeing an Xbox 360 pad, A/B/X/Y in their places. (where: linux)
- [x] A held while the app was stopped: let go once the server saw the session end (about 30 s later) (Azure VM, Ubuntu 24.04, 2026-10-24).
- [ ] The same with a stick pushed. (where: linux)
- [ ] Without uinput access, or with the setting off: keys as before, said once in the log. (where: linux)

## 213. Lock when the phone leaves on Sway and Hyprland (T8)

Built 2026-10-24. Unit-tested: the idle seconds from when the compositor said idle. The Linux code was type-checked and linted for `x86_64-unknown-linux-gnu` against the locked wayland-protocols; CI builds it.
Owed:
- [x] Sway (headless): with the phone's "Lock this computer when it leaves" on and the keyboard untouched, the phone gone (Wi-Fi off, its link ended) locked the computer once, at the set 2 minutes, the idle time from `ext-idle-notify-v1` (version 1 there) (Azure VM, Ubuntu 24.04, 2026-10-24). Found: a phone that left while the computer had data for it stayed linked for over 15 minutes (fixed in U1's own PR, `TCP_USER_TIMEOUT`).
- [x] Sway: touched meanwhile, it does not lock. (where: linux) (2026-12-28, a throwaway headless Sway, set to 2 minutes after the phone had gone, with no restart: a key every 14 s for 140 s and it was not locked; left alone from then it locked once, about two minutes later.)
- [ ] Hyprland, the same; and a video playing (an idle inhibitor) not keeping it from locking where the compositor offers version 2. (where: linux)
- [x] A compositor without `ext-idle-notify-v1`: never locks, as before. (where: linux) (2026-12-28, a throwaway Weston: not locked 150 s after the phone left, set to 2 minutes.)
- [x] V5: the desktop app's Settings shows "Lock after the phone leaves" on Linux, and a change there is taken without a restart. (where: linux) (2026-12-28, the app on a throwaway GNOME: shown, changed and saved; a change to the file is taken by a running server, seen on Sway.)

## 214. Driving another computer from Windows (shared input)

Built 2026-10-28. Unit-tested: the driver's state machine (crossing, keys, crossing back with releases, the switch key, a lock, Win+L while away coming home and then locking, a hook that did not go in, a failed send, a relayed link, a computer that stops answering its pings for a second and is crossed onto again once it answers, the clamped cursor, the keep-awake), the scancode table against the injector's, Windows' logical pixels and the cursor's restore (counted, no hook installed, and by a guard that runs however the supervisor ends), a server stop waiting for the driver to come home within its bound, an input thread left behind as it started never taking or clearing a newer one's state; the gaming lock's decisions (a full-screen game, a listed program only in front, the snap back, the switch key forced, refused for a kernel anti-cheat or an elevated program, the setting off) and the driver's hooks out while a game is in front, no edge crossing until a window come to the front is looked at, and no stale point measuring the first move after the hooks come back; the badge's words for each switch and Identify (a name clipped, kept to one line, wrapped), Identify and the arriving badge only from a computer allowed to drive this one, which badges become a notification where none can be drawn, a peer's name tamed (bidirectional and zero-width characters) and clipped in the reasons too and on the Keyboard and mouse page, and the tray's line from the status file. Nothing here was run on a desktop, and no test puts a badge on a screen: the tests never hook, hide or move the cursor on the owner's computer.
Owed (Windows with `shared_input` on, the Linux laptop paired with Keyboard and mouse allowed, the link direct):
- [ ] Windows to Linux at the edge: the pointer off the Windows laptop's right edge lands on the Linux screen at the same height, the Windows cursor hidden; back off the Linux screen's left edge, it returns where it crossed and shows again. (where: owner)
- [ ] Typing in a terminal on Linux while away: letters, Shift and capitals, Ctrl+C, the arrows, AltGr, and nothing typed on Windows meanwhile. (where: owner)
- [ ] The switch key (Ctrl+Alt+Right) goes over and back, from the edge's side and from the middle of a screen; no Ctrl or Alt left down on either side. (where: owner)
- [ ] Win+L while away: the keyboard and mouse come home and then Windows locks; no "l" is typed on Windows or on Linux, the Super key is not left down on Linux; after unlocking, the edge works again. Linux gets a lone Super press and release (GNOME's Activities or KDE's launcher may open there; note whether it does), and holding L past the key-repeat delay can type "l" on Windows before the lock shows. (where: owner)
- [ ] The network unplugged while typing on Linux: the Windows cursor comes home and shows within about a second, its keys typing on Windows again; Linux lets go of the held key within about a second. Plugged back in, the pointer crosses onto Linux again once the link is back. (where: owner)
- [ ] The server killed while away (Task Manager): the Windows cursor shows again when the server starts; Linux lets go of everything within about a second. (where: owner)
- [ ] The server stopped while away (`pocketdesk stop`, then again by an uninstall): the Windows cursor shows again at once, Linux lets go of a held key at once (it hears the leave, not a second's silence), and the server exits within a couple of seconds. (where: owner)
- [ ] Mixed scales: a monitor at 100% beside the laptop at 125%; the pointer crosses between Windows' own screens as before, and onto Linux from the laptop's edge at the height it left. (where: owner)
- [ ] The gaming lock: a full-screen game in front keeps the pointer on Windows at the edge (the log says so, and no hook is installed meanwhile); Alt+Tab out and within a second the edge crosses again; a game started while the pointer is on Linux brings it home; a game that scrolls at the screen's edge, brought to the front with the pointer there, does not cross. (where: owner)
- [ ] The switch key mid-game goes to Linux and back, the game getting its mouse again; a program on the always-stay list locks only while it is in front. (where: owner)
- [ ] With a kernel anti-cheat running (Vanguard, FACEIT, Easy Anti-Cheat or BattlEye), the switch key mid-game is refused and the log says why; an elevated program in front is refused with the `install --elevated` hint. (where: owner)
- [ ] The badge on Windows: crossing onto Linux flashes "Keyboard and mouse: <laptop>" in the middle of each Windows monitor for about a second, and coming back "Keyboard and mouse: <this computer>"; sharp at 100% and 125%; a click on it lands on the window under it, the window typed in keeps the focus, it is in neither the taskbar nor Alt+Tab, and two quick switches show one badge, not two. (where: owner)
- [ ] Nothing flashes over a full-screen game in front (the gaming lock's words go to the log only), and the game draws as before. (where: owner)
- [ ] The badge on Linux (Hyprland or Sway): the cursor arriving flashes "Keyboard and mouse: <laptop>" in the middle of each output, sharp at the output's scale; clicks go through it and the keyboard focus stays; a screenshot of the headless session shows it. (where: linux)
- [ ] GNOME (no layer shell), or no font found: an ordinary switch shows nothing, while Identify and a return for a reason (the laptop's sharing turned off, its link pulled) come as a desktop notification. (where: linux)
- [ ] Identify on the Keyboard and mouse page: this computer flashes "This is <name>" for about 3 seconds and so does each computer it can drive; a computer not allowed to drive another makes it flash nothing. (where: owner)
- [ ] The tray's menu: "Keyboard and mouse: this computer", then the laptop's name within about a second of crossing; no line with sharing off or the server stopped. (where: by hand)

## 215. The shared keyboard and mouse: the computer driven, the arrangement, the clipboard and the latency (shared input)

Built 2026-10-28, with §214 (the driving side). Unit-tested: the wire (every message round-trips; cut short, unknown or trailing bytes are errors; names, screen lists and timings clipped to fit a frame), the channel over a real loopback iroh pair (the stream's order, moves as datagrams, a ping answered, a relayed link refused), the receiver (keys and moves from the computer that entered only, a stale move dropped, a cursor arriving over a relay refused and one whose link turns relayed let go of, everything let go of on leaving, on a lost link or permission and after a second of silence counted from when its messages came off the link (not when a busy loop got to them), the keep-awake, each key and move timed for `share-test`), the arrangement (snapping, no overlap, the default row, a file that does not read), the clipboard pushed once as the cursor arrives and never per move or key, and the latency's split (the clocks lined up by the fastest ping's answer; Pocketdesk's share and the network's). Images follow too since BK3 (2026-10-29), unit-tested: what follows (text, else an image, else nothing; never back to the computer it came from, never the same image twice in a row), the acceptance rule for a marked image as for marked text, a fetch served only for the image told at the last switch, the packets, and an image over the link's transfer streams in memory both ways (offered, and told then fetched), a later switch dropping one on its way. Nothing here changed the owner's clipboard or typed on this computer.
Run so far on the Linux laptop, into a headless Sway its own session never sees (WlrInput; `/dev/uinput` is root-only there), driven by `share-test` from a throwaway server on Windows:
- [x] Without the Keyboard and mouse permission nothing is typed or moved; with it, 102 key events arrive in the script's order, none left down (2026-10-28).
- [x] A sender killed with a key held: the key let go about a second after the last message (1027 ms and 1086 ms) (2026-10-28).
- [x] A lock screen (hyprlock inside that Sway) takes typed keys: the password field went from 5 to 9 dots after 4 presses (2026-10-28).
Owed (Windows with `shared_input` on, the Linux laptop paired with Keyboard and mouse allowed, the link direct):
- [x] `pocketdesk share-test <laptop> --keys 2000 --moves 2000`, the Linux laptop on Wi-Fi and Windows on Ethernet, into a headless Sway on the laptop, the link direct: Pocketdesk's share 54 µs / 444 µs and 69 µs / 355 µs (p50 / p95) over two runs, well under 5 ms; the network's one way about 16 ms at p50. That was not the Wi-Fi: it was Windows' 15.6 ms timer tick, a key handed to the link waiting for the next tick before it left (BK10, §221). With the laptop recording instead of injecting (`POCKETDESK_SHARE_TEST`), all 2000 keys arrived in the script's order and all 2000 moves arrived, each once and in order (2026-10-29).
- [ ] The share-test's result on the desktop app's Diagnostics page. (where: linux)
Notes from that run (2026-10-29), not failures of an item:
- 33 of the 2000 moves arrived ahead of the Hello and Enter (moves ride datagrams, Hello and Enter the stream, all within 0.2 ms), so a computer driven drops about the first 30 ms of motion after a crossing; harmless, as Enter carries the position. One move arrived after the Leave.
- After the laptop's server restarted, Windows' `shared_input_status.json` and `computers.json` still said direct and linked for 50 to 65 s while `share-test` said the laptop was not linked; the link came back by itself.
- [ ] Copy text on Windows, push the pointer onto Linux, paste there: the text is there, with "Clipboard with my computers" off on both; copy on Linux, come back, paste on Windows. (where: owner)
- [ ] A password manager's private copy (KeePassXC, or Windows' marks) does not follow; with "Clipboard follows the mouse" off on either side (with Clipboard with my computers off), nothing crosses that way. (where: owner)
- [ ] Take a screenshot to the clipboard on Windows (Win+Shift+S), push the pointer onto Linux, paste into an image editor there: the picture is there, with "Clipboard with my computers" off on both; the server's log says "Clipboard image followed the mouse" with its size and no more. (where: owner)
- [ ] Copy an image on Linux (a picture from a browser), come back to Windows, paste into Paint: the picture is there. Cross again with nothing new copied: the log shows no second send of it. (where: owner)
- [ ] An image from a program on "Never send copies from these programs", or one KeePassXC marks private, does not follow; with "Files over the internet" off on either side, no image follows (text still does). (where: owner)
- [ ] A large image (a full-screen screenshot of a 4K screen) does not hold up the pointer as it crosses; push the pointer across and straight back before it lands: the image does not land late on the computer left, and nothing older comes back. (where: owner)
- [ ] The first key after a minute without touching either computer, the pointer resting on the Linux laptop, arrives at once: with "Keep the connection quick while sharing" on (BK10), the laptop sends Windows a byte every 50 ms while it is driven and keys or moves come, so its Wi-Fi does not doze, and after ten seconds without input the driver's own pings five times a second mostly keep it awake; Wi-Fi power saving itself is left on (§221). (where: owner)
- [ ] Linux kept awake while driven: its screensaver and idle lock do not start while typing goes on from Windows for longer than the idle time. (where: linux)
- [ ] The arrangement page: drag the laptop to the left of the Windows screens, then below them; the pointer crosses where they now meet, within about two seconds; "Put them in a row" puts it back to the right. (where: owner)
- [ ] The Keyboard and mouse page's links and permission line, both ways: "Won't take input: sharing off there" when sharing is off on the laptop, and "may drive" switched from the computer that pasted the link. (where: by hand)

## 216. Files dragged across the edge (BK4)

Built 2026-10-29 (Windows driving). Unit-tested: the catcher up as the cursor parks only for a drag carried away with the setting on, down first on coming home, kept while the button is held, gone half a second after the button comes up with no files over it, or once their drop is done, or after three seconds whatever, and gone at once with the setting turned off; files taken as a copy, only where the drag's source allows one, and nothing else taken; Esc left to Windows only while files are over it; the drop sent to the computer the drag was on as it was let go (kept by the catcher at each crossing and read at the drop, not when the driver gets to it), nothing once it came home (said) or with the setting off, this computer's "Files over the internet" off said why, at most 100 at once (only the first 100 read from the drop), the rest counted; the words for the owner; a drop's sends watched in the sent list for the first that failed. Nothing here made a window, registered a drop target, moved the cursor or started a drag on this computer.
Owed (Windows with `shared_input` on, the Linux laptop paired with Keyboard and mouse and Files allowed, the link direct):
- [ ] Drag one file in Explorer across the edge onto Linux and let go: it lands in Linux's Downloads, "Sending 1 file to <laptop>" flashes on Windows, Linux shows its usual received notice, and the file is still in its Windows folder. This is the check of the design: that Windows' drag finds the catcher under the parked cursor and drops on it. (where: owner)
- [ ] Several files and a folder at once: all land, the folder as a folder with its files; the sent list shows each. (where: owner)
- [ ] Carry a drag across and back before letting go, then let go on a Windows folder: nothing is sent, and Windows copies or moves it there as usual. (where: owner)
- [ ] Esc while the drag is on Linux: the drag ends, nothing is sent, no Esc reaches Linux; let go afterwards and nothing is dropped anywhere. (where: owner)
- [ ] A window dragged by its title bar across and let go, and text dragged from a browser across: nothing is sent and nothing is dropped into the window under the parked cursor. (where: owner)
- [ ] A drag with the right button across: the files land on Linux too. (where: owner)
- [ ] Over 100 files at once (select 120 in a folder) dragged across: the first 100 land, "20 more left out: at most 100 go at once" flashes, and the drop is quick (only the first 100 paths are read). (where: owner)
- [ ] "Files over the internet" off on Windows: "Not sent" with the reason flashes and nothing goes; off on Linux, or Files not allowed there: the refusal's reason flashes within a few seconds. (where: owner)
- [ ] The catcher is never seen or felt: no box in the middle of the screen while away, the window typed in keeps the focus; with "Drag files across the edge" off no catcher is put up, and a drag carried across ends as before BK4. (where: owner)
- [ ] Files dragged out of a zip opened in Explorer, carried across and let go on Linux: note whether they land, or the drag is refused (no "Sending" badge, nothing dropped elsewhere). (where: owner)
- [ ] Photos dragged from the phone shown in Explorer (MTP, "This PC" > the phone), carried across and let go on Linux: note whether they land, or the drag is refused as above. (where: owner)
- [ ] With the server installed `--elevated`, note what a drag across does (Windows is expected to refuse the drop: nothing sent, nothing dropped elsewhere). (where: owner)

## 217. The phone as another screen (BK5)

Built 2026-10-29 (Windows driving). Unit-tested: the phone's packets (the screen report, the input batches with an unknown event passed over, moves kept to the last and batches cut to fit, the pong), its block in the layout (its size in dp at 80%, turning with it, kept and changed in place, dropped when unpaired, placed in the default row or where the owner put it), the driver crossing onto it as onto a computer and letting go of a press held there as the cursor leaves it and when it stops answering, what the driver sends put in the phone's words (the buttons, the wheel, keys as text on a US keyboard with Shift and Caps Lock, the keys that are no text, nothing with Ctrl, Alt or a Windows key held), its standing on both sides (linked, its switch, its service, this computer's permission; a profile never gives the permission), and on the phone what each event does (a tap, a swipe, Back, Home, a scroll at the pointer, text and keys in the field, the pointer hidden when idle, everything let go of on leaving, on the switch off and after a second of silence). Checked on the OPPO (2026-10-29) against a throwaway server sending with `pocketdesk phone-screen-test` (no hooks here): the phone said its screen and stood ready; the pointer showed where sent, followed the moves and went at the leave; two clicks on the keyboard's key typed it twice; keys typed text with Shift and digits, and Backspace took one back; a drag swiped the Settings list, the wheel scrolled it down and back to where it was; the right button went Back, the middle Home; every ping was answered; turning the switch off made the computer stand it "off on the phone" within about 16 s and refuse to send. No "No implementation found" from Pocketdesk. After the review's first round (2026-10-29, the throwaway with sharing on and driving off): a drag paused 4 s mid-way scrolled the Settings list exactly as far as the same drag unpaused (the press held past C8's 2 s idle lift), a drag at about 130 moves a second for 3 s showed no gap over 71 ms between the pointer's updates, the phone stood ready 4 s after its server restarted, typing still read back exactly, and turning the switch off was heard at once.
Owed (Windows with `shared_input` and driving on, the phone paired with "Let my computer's keyboard and mouse use this phone" and its Accessibility service on, and "Keyboard and mouse" allowed for it in Devices):
- [ ] The phone shows on the Keyboard and mouse page as a block shaped like a phone, Your phones says "Ready"; drag it beside a screen, push the real mouse off that edge, and a pointer shows on the phone at the same height; push back and the mouse is home where it left. (where: owner)
- [ ] With the real mouse on the phone: a click taps, a drag swipes a list, the wheel scrolls where the pointer is, the right button is Back and the middle Home; typed keys go into a field there, Enter sends, Esc is Back. The Windows cursor stays hidden meanwhile, and nothing typed lands on Windows. (where: owner)
- [ ] The switch key's cycle reaches the phone as it reaches a computer, landing in the middle of its screen. (where: owner)
- [ ] Turn the phone, then push onto it again: its block on the page has turned within a few seconds and the pointer lands on the edge that now faces the computer. (where: owner)
- [ ] A drag held while the phone's Wi-Fi is turned off: within about a second the mouse is home and the finger on the phone lifted (no stuck press when the phone comes back). (where: owner)
- [ ] Move slowly across the phone and drag a slider, and fast across a list: the pointer and the finger keep up without a visible lag or stall; a press held still for 3 s on an icon opens its menu and a drag after it goes on. (where: owner)
- [ ] Hold Backspace and an arrow in a field on the phone: after half a second they repeat until let go of; Enter and Esc never repeat. (where: owner)
- [ ] With the phone away from home (its link on the internet road, direct and then through a relay), hold a drag on it for a few seconds and move about: note the lag, and whether the watchdog brings the mouse home by itself (a pong late by a second); the phone is reachable that way, unlike a computer. (where: owner)

## 218. Sound follows the mouse (BK6)

Built 2026-10-29 (Windows driving, Linux or Windows driven). Unit-tested: the messages' bytes (`SoundWanted`, `SoundUnavailable`, `Sound` with its count and Opus, the largest within a datagram) and a message of a kind not known skipped on the stream; asking once each visit (a new arrival asks again, leaving or moving on lets go first, never a phone, the setting off lets go); on the computer driven, only the driver's ask counts and it ends with the leave, a new arrival, a second's silence, the link or the permission; capture only while asked, never two at once however fast the asks toggle (a capture that tears down slowly, as PipeWire's does, is waited for), all stopped once none asks, one that cannot start told once; the captured sound cut into whole 20 ms frames whatever the capture's quantum; a sound packet dropped rather than queued while more than 2 KB of datagrams wait; the jitter buffer (40 ms to start, a late or repeated packet dropped, at most 60 ms waiting with the oldest dropped past it, the count wrapping); only the computer listened to played. A 1 kHz tone crossed a real link between two endpoints on this machine and came out of the playing seam at its pitch and level (`a_tone_crosses_the_link_and_plays_into_the_seam`): the tone seam stood for the capture and the WAV seam for the speakers, so nothing was captured or heard. No live run between two servers here: the computer driven would have moved this computer's cursor at the arrival, and driving needs the hooks. Linux's capture now offers PipeWire the 16-bit format it reads (it offered none); that is compiled only by CI's Linux jobs.
Owed (Windows with `shared_input`, driving and "Hear the computer you're driving here" on, the Linux laptop paired with Keyboard and mouse allowed, the link direct):
- [ ] Play music or a video on Linux, push the pointer onto it: within a moment its sound plays on Windows' speakers; push back home and it stops at once (no tail over a fifth of a second), and it plays on Linux's own speakers throughout. (where: owner)
- [ ] By ear with headphones on Windows: no crackle or gaps over a few minutes of music on Linux, and the lag against a video playing on Linux's screen is small enough not to notice for speech (about 40 to 60 ms plus the link's). (where: owner)
- [ ] The switch key from Linux to a second computer and back: the sound follows the pointer, never both at once; quick crossings back and forth for ten seconds leave no sound playing at home and nothing captured on Linux once the pointer is home (`pw-top` shows no `pocketdesk-audio-capture` stream). (where: owner)
- [ ] A Bluetooth or USB headset as Windows' default output: the sound plays in it. Switch Windows' default output mid-visit: note whether the sound moves at once (unplugging the one playing moves it; one merely no longer the default may keep it until the next crossing, which opens the new default). (where: owner)
- [ ] Linux with no sound playing for a minute while the pointer is there, then a sound: it is heard on Windows (an idle sink suspended does not end it), and the keyboard and mouse were never slower meanwhile. (where: owner)
- [ ] Linux's sound is the music itself, not noise: the format PipeWire is now offered (16-bit stereo at 48 kHz) is what it sends, on a sink that runs in float (most do). (where: owner)
- [ ] With PipeWire stopped on Linux (`systemctl --user stop pipewire`), push onto it: "No sound from <laptop>" flashes on Windows once, and the keyboard and mouse work as before. (where: owner)
- [ ] The setting turned off mid-visit: the sound stops within about two seconds (the driver reads its settings every 2 s); turned on again mid-visit, it starts within about two seconds. (where: owner)

## 219. Another computer's screen in a window (BK7)

Built 2026-10-29 (the computer that paired from the other views it, either way round; Windows viewing Linux is the one owed first). Unit-tested: the view relay's messages both ways and a malformed or oversized one refused; the input a window may send (pointer, keys, text, keyframe, quality, view-only) and nothing else; the H.264 SPS's size from real libx264 bytes (High and Baseline, cropped and whole); the dial plan (the home network first, only IP addresses pinned to the computer's certificate, at its pairing link's streaming port, then the internet path); a late frame dropped; the screen session's ready byte saying input is taken (bit 2); the egui-key to evdev table, typing as text and shortcuts as keys, Shift held only for what needs it, Ctrl+C/X/V back to keys, moves at most one each 8 ms, the wheel in whole steps both ways, everything held let go; the window's words for each phase and for view-only; the worker against a stand-in relay (a real ffmpeg decode, the quality sent once shown, the end's reason kept). Over loopback: the relay with a stand-in screen session (frames at the SPS's size, the window's input reaching the session, a mic packet dropped, "Lost the connection" at the end), and the real streaming server on the test pattern (640x360, 60 frames, input reaching its channel, never injected). Live here between two throwaway servers, B on the test pattern and its trust entry for A with Input off and asking off: 606 frames of 1920x1080 in 10 s by the home network and 606 by the internet path, view-only said both times, A's session listed on B and gone once the view stopped. Owed (Windows with the desktop app, the Linux laptop paired from it, the server running on both):
- [x] Linux views Windows by both roads, view-only (PC9a): a throwaway server on the Arch laptop paired one way with a throwaway on the Windows laptop, Windows' trust entry for it with Input, Audio, Power and the rest off and asking off; a stand-in for the window on the laptop counted the frames and kept none, on Windows' real 2560x1440 screen (mostly still, NVENC H.264). By the home road the first frame came 2.0 to 2.3 s after the ask ("showing" at 0.5 s; most of the rest is Windows' encoder probe and start), the dial 7 to 30 ms, 16 to 17 frames a second at 0.8 to 1.3 Mbit/s, the round trip 5 to 11 ms; by the internet road (the home address made unreachable) direct, not relayed, the first frame at 2.0 s, the dial 12 ms, 16.7 frames a second. Every status said control off. Windows' `pocketdesk devices` listed the laptop "in a session"; `pocketdesk kick` there ended it, the window saying "<Windows> ended the view (kicked by user)." and not dialling again. No sound came. Found and fixed: Windows' server stopped mid-view left the window on a still picture with no "Reconnecting" until QUIC's 45 s idle timeout (the stopping server now closes its screen sessions' connections; after the fix, by the home road, the window said "Reconnecting" (1) within 0.1 s of the stop and the picture came back by itself 3.2 s after it, the screens still listed; after the review's round, by the internet road, "Reconnecting" (1) and the picture back by itself 4.4 s after the stop, the redial 1.1 s), and a view begun while the link was still coming up never listed the screens (asked again each 5 s while unknown). The desktop app's own window was not opened: it would show the owner's real screen on the laptop, and its Stats are read only from the picture (2026-10-31, PC9a).
- [x] Windows views Linux by both roads, view-only (the laptop's headless Sway at 1920x1080, Control off in its trust entry; a stand-in for the window counted the frames and kept none): by the internet road 197 frames of 1920x1080 in 10 s of a changing screen, the first at 3.8 s after the ask; by the home road 175 frames, the first at 0.8 s, through an ssh tunnel for the control port and a UDP-over-TCP bridge over a second one for the stream, as the laptop's firewall drops what comes in (so not pure home-network numbers, but the home dial plan end to end: "home network", the pinned certificate, the link's stream port). The laptop listed the session while it showed and none after StopView, which ended it (2026-10-29).
- [ ] Windows views Linux: Show its screen opens a window with Linux's screen within a few seconds, at its shape, the window's title and bar naming the Linux laptop; with "Ask before each session" on there, the picture waits for Allow once at the Linux laptop. (where: second computer)
- [ ] View-only by default: the window's bar says Linux does not take this computer's clicks and keys and where to turn Control on; clicks and keys in it do nothing there. Turn on "Control the mouse and keyboard" for the Windows laptop on Linux's Devices page, Reconnect: the pointer moves, clicks, drags and scrolls (both ways, a touchpad's too) where they land in the picture, the letterbox bars take nothing. (where: second computer)
- [ ] Keys from the window: typing (capitals with Shift, a non-US character), Enter, Tab, Backspace, Escape, the arrows, Home/End/PgUp/PgDn, Delete, F1 to F12, Shift+arrows selecting, Ctrl+C in a Linux text field then Ctrl+V into another there (Linux's own clipboard, not Windows'), Alt+Tab-like chords; nothing stays held on Linux after the window loses focus mid-press, or closes. (where: second computer)
- [ ] A monitor switch: with two screens on Linux, the bar lists them by name and size; choosing the second shows it, and the window keeps working; Linux's resolution changed mid-view: the picture comes back at the new size without a restart. (where: second computer)
- [ ] Wi-Fi dropped on Linux for a minute mid-view: never a silent black window (since PC2 the window says "Reconnecting… (n)" and comes back by itself, §224); by the internet path when the home network is gone. (where: second computer)
- [ ] Quality: Economy, Balanced, Best and Auto from the bar visibly change the picture within a few seconds (and the bitrate in Linux's session record); the Settings choice is what a new window starts at; View only in Settings starts it sending nothing. (where: second computer)
- [ ] Linux's session list (its desktop app's Sessions, and `pocketdesk sessions`) shows the Windows laptop's session by its name; End there ends it and the window says why; privacy mode, the away lock and one driver at a time behave there as for a phone. (where: second computer)
- [ ] Sound: with "Hear and change this computer's sound" on for the Windows laptop on Linux, Linux's sound plays on Windows while the window is open, and stops with it. (where: second computer)
- [ ] Linux views Windows (paired both ways, §223; or, paired one way, unpair on both, then paste Windows' pairing link on Linux): the same from the Linux laptop's desktop app, the Windows host's capture and encoder (and its session list) behaving as for a phone. (where: second computer)
- [ ] Screenshot and Record from the window save a PNG and an MKV of Linux's screen; Full screen fills Windows' screen and Exit full screen comes back. (where: second computer)

## 220. Linux drives too (BK8)

Built 2026-10-29 (the Linux laptop driving through the desktop's input-capture portal and libei; the owner's Hyprland laptop driving Windows is the one owed first). Unit-tested on every system: this computer's edges as the portal's barriers (several layouts, two zones side by side, zones apart, an edge onto two computers, the phone below, a computer not reachable, a walled edge), an activation as a push from the edge where it was (by id, or the nearest with none), the breaker walling an edge after three activations in a second (and not for crossings a person makes), the evdev keys with modifiers counted from them and the switch key spotted (and forgotten at each switch), the restore token kept owner-only and never shown, the driver taking evdev keys, a barrier's push and the desktop ending the capture, and the glue with a stand-in backend: barriers set onto the computers reachable, a hit crossing, motion with its fractions, buttons, discrete and smooth scroll, keys, home releasing the capture where the cursor lands, the one-second watchdog, Deactivated, Disabled and a closed stream bringing the keyboard and mouse home with key-ups first, a hit that leads nowhere let go of at once, the switch key going on and home; the page's words. A stand-in compositor (reis's EIS side on a socket pair) sends pointer, button, scroll and key events through the libei receiver and the glue to the messages Windows gets. The portal half (ashpd's session, its dialog and token, barriers, release) runs only on a real desktop. Owed (the Hyprland laptop with xdg-desktop-portal-hyprland 1.4 or later, paired with the Windows laptop, the server running on both, sharing on both and each allowed to drive the other):
- [ ] Before anything: `pacman -Q xdg-desktop-portal-hyprland xdg-desktop-portal hyprland` names xdph 1.4.0 or later, and `hyprctl monitors` names each screen's scale; the Keyboard and mouse page on the Linux laptop says "Ready" (or "Fractional scaling stops crossing" with a scale like 1.25), never "doesn't offer input capture". (where: second computer)
- [ ] The permission dialog, on GNOME and KDE: with no `input_capture.token` in the state folder, turning sharing on shows the desktop's dialog once; allowed, the page says "Ready"; after a server restart it does not ask again (the token replaced, owner-only); said no, the page says "Needs permission" and it does not ask again until sharing is turned off and on. Hyprland asks nothing: xdph 1.4.1 has no input-capture dialog and gives no restore token, so sharing goes straight to "Ready" (about 18 s after driving was turned on, 2026-10-29) and no token is written. (where: linux)
- [x] Hyprland 0.56.2 with xdph 1.4.1 drives, by the owner's real touchpad, a stand-in server in a headless Sway on the same laptop (Windows in recording mode answers no screens), placed to the laptop's left: off the left edge 7 crossings and 7 returns; motion, clicks and the wheel arrived (699 moves, 1 click, 28 wheel turns); "hello" typed in order; no modifier left held; the switch key (Ctrl+Alt+Right) brought it home once, inferred from its modifiers reaching the stand-in and its Right not, the other returns by pushing back over the edge (2026-10-29). Where the cursor came home was not in the log then (it is logged at debug since). Found: the switch badge said "this computer" as the keyboard left for a computer with driving off (fixed), and a Linux desktop with neither Hyprland nor X reported no screens (fixed, from Wayland's xdg-output).
- [ ] Cross to Windows and back: the pointer pushed off the Linux laptop's edge that faces Windows on the Keyboard and mouse page appears on Windows at the same height, Linux's own cursor hidden and still; moves, clicks, drags, the wheel and a touchpad's two-finger scroll work there; pushed back off Windows' facing edge, the pointer comes home where it crossed, and the other edges are walls. (where: second computer)
- [ ] Keys and modifiers: typing, Shift for capitals, Ctrl+C and Ctrl+V in a Windows text field, Alt+Tab there, the arrows, F-keys; Shift or Ctrl held while crossing in either direction is never left held on either computer (xdph bug 436); the switch key (ctrl+alt+right) while on Windows comes home, and pressed at home on Linux does nothing (no keys at home). (where: second computer)
- [ ] The safety nets: Wi-Fi turned off on Windows while driving it brings the keyboard and mouse home within about a second; locking the Linux laptop (its lock screen taking them back) brings them home with nothing held on Windows; plugging in or unplugging a monitor on Linux sets the edges again within a few seconds, and doing it while the pointer is on Windows keeps it there until it comes home (then the new edges are set). (where: second computer)
- [ ] A fractional-scale wall: with a screen scaled to 1.25 on Hyprland, pushing at the edge either crosses normally or, if the portal flips (bug 435), turns that edge into a wall at the third flip, flashing why once and the page saying "Fractional scaling stops crossing"; back to scale 1, the edge crosses again. (where: second computer)
- [ ] A game full screen: with "Stay on this computer while a game runs" on, a full-screen window in front on Hyprland (a game, or mpv with f) keeps the pointer on Linux at the edge; leaving full screen, the edge crosses again within a second. (where: second computer)
- [ ] The phone's screen sharing still works after driving: with shared input on, turn sharing off and on twice on the Linux laptop, then show its screen on the phone (GNOME or KDE, through the screen-sharing portal; on Hyprland too): it starts within a few seconds, never waiting on a portal call. (where: linux)
- [ ] GNOME at scale 2 in its default physical-layout mode: the computer's own screens in `shared_screens.json` (read from xdg-output where Hyprland's IPC is not there) are its logical size, 1920x1080 for a 4K screen at 200%, not 3840x2160 (mutter's xdg-output may report physical-layout boxes); if not, the screens come from somewhere else on GNOME. (where: linux)
- [ ] GNOME 45 or later and KDE Plasma 6.1 or later (a VM serves): the dialog, a crossing to a second computer and back, keys, and a lock bringing them home; on GNOME 46 a monitor change may need sharing turned off and on (its portal cannot re-enable a disabled session). (where: linux)

## 221. No lag while sharing (BK10)

Built 2026-10-29. "Keep the connection quick while sharing" (`shared_input_low_latency`, on), while this computer's keyboard and mouse are on another computer or a phone, while another computer's cursor is on this one, and while `share-test` runs: on Windows a 1 ms timer for the server (`timeBeginPeriod`, with Windows 11's power throttling told not to ignore it), given back as the last hold lets go; on any system a byte every 50 ms to the other computer at the address and port its link reaches it at (a port its firewall lets in, where QUIC drops the byte), only when that address is on this computer's own network or in a private, link-local or unique-local range, so this computer's Wi-Fi does not doze. Both let go after ten seconds without input and come back with the next. Nothing about the system is changed: Wi-Fi power saving stays on. Unit-tested: the timer's holds counted across holders and given back after the last (a stand-in, never the real timer), the byte sent while following a computer, spaced, and stopped when following none or dropped (on loopback), a public address never followed, the socket made again when the link moves from IPv4 to IPv6, a stray byte at a real iroh endpoint's port dropped with nothing sent back, nothing logged above debug and the link unharmed, the receiver's ten-second idle bound, the setting's default and round trip and its row on both systems, `share-test --pause` pinging as a driver away, and each key lined up by the pings near it.
Measured from a throwaway server on Windows (Ethernet, built from the branch) to one on the Arch laptop (Wi-Fi, power saving on as shipped, into a private headless Sway), the link direct, the same binary with the setting off and on in turn:
- [x] The steady 16 ms was Windows' timer: `share-test --keys 500 --moves 500`, the network's one way p50 17.8 and 16.5 ms off against 2.7 and 3.1 ms on, p95 18.1 ms off (and 244 ms in a run with a Wi-Fi stall) against 5.8 and 7.2 ms on; ping round trips median 20.4 and 17.8 ms off, 4.7 and 4.8 ms on. An earlier pair: 9.3 and 16.4 ms off, 3.7 and 3.6 ms on (2026-10-29).
- [x] The laptop's Wi-Fi awake: with no Pocketdesk traffic, idle pings to it p50 69 ms (p95 118 ms, power saving dozing between beacons; measured just before the trials below, where step 1's runs had 53.7 and 65.0 ms); a byte from it every 50 or 80 ms, p50 2.3 ms (max 2.9 ms at 80 ms); every 150 ms was not enough (p95 74 ms). Polkit refused NetworkManager's Reapply from an ssh session, and from a user service NetworkManager 1.58 refused it outright ("Can't reapply changes to '802-11-wireless.powersave' setting"), so the setting cannot be held off that way (2026-10-29).
- [x] A key after a 1 s pause (`share-test --keys 60 --moves 0 --pause 1000`, pinged five times a second meanwhile as a driver pings): the network's one way p50 1.8 ms off and 2.6 ms on, p95 32.7 and 26.8 ms; idle pings to the laptop alongside p50 2.4 and 2.6 ms, p95 6.5 and 4.6 ms. The pings themselves mostly kept the Wi-Fi awake here, so the byte barely shows (2026-10-29).
- [x] Again after the review, the byte aimed at the link's own port and held only while input comes: burst p50 16.1 ms off (79.8 ms in a run with a Wi-Fi stall) against 2.7 and 2.7 ms on; paused keys p50 2.1 ms off and 2.0 ms on, p95 32.8 and 29.0 ms; idle pings alongside p50 2.4 ms off and on, p95 5.2 against 3.5 ms, the most 111.6 ms off against 3.8 ms on. The byte's packets reached the laptop's card from Windows about 20 a second (2026-10-29).
Notes from those runs, not failures of an item:
- The tail of a key after a pause (p95 27 to 33 ms) is the link's congestion controller, not the Wi-Fi: BBR paces a quiet link at the rate it sees, so a key sent just after a ping waits for the pacer. A capture at the laptop's card had each such key leave Windows about 25 ms after the ping beside it. With `POCKETDESK_CC=cubic` on the Windows throwaway, the paused keys were p50 2.1 ms and p95 2.6 ms, and the burst p50 1.2 ms. Owed as its own item then: a congestion controller for the links between computers (BK11, §222, built).
- Pinging every 40 ms instead of the byte (tried first) made it worse for that reason: paused keys p50 25.8 ms.
Owed:
- [ ] At the desk, Windows driving the Linux laptop on Wi-Fi: typing in a terminal on the laptop keeps up with the keys; after a minute's pause with the pointer resting there (the byte stopped after ten seconds), the first key comes within a tenth of a second and the rest at once; with the setting off, the same by comparison. (where: owner)
- [ ] Windows' timer given back: with no other program holding a finer one (close browsers playing video), a timer tool such as ClockRes reads 1 ms while the pointer is on the laptop, and 15.6 ms within a second of it coming home; with the setting off it stays at 15.6 ms throughout. (where: owner)
- [ ] The Linux laptop driving Windows (BK8) with the setting on: `share-test <windows>` from the laptop, the network's one way p50 under 5 ms, and a byte every 50 ms from the laptop to Windows while the pointer is there (a capture on Windows' side, counts only). (where: second computer)
- [ ] The setting in the desktop app's Keyboard and mouse section on Windows and Linux; turned off, the next `share-test` says "the link kept quick: no". (where: by hand)

## 222. No pacing stall on the computer link (BK11)

Built 2026-10-29. The link between two computers dials its own ALPN, `pocketdesk-computer/1`, with `pocketdesk-control/1` offered beside it for an older computer, and sends on Cubic instead of BBR, which paced a quiet link so a key after a ping waited about 25 ms; the computer it dials reads the offered ALPNs from the first packet and accepts that one on Cubic too. Phones, a computer's screen viewed from another (BK7) and the home network's QUIC stay on BBR (or what `POCKETDESK_CC` names). Unit-tested: the ALPN choice, the controller each choice builds, the endpoint's ALPN order, and loopback pairs of real iroh endpoints: new to new (the computer ALPN, Cubic at both ends), new to an older computer (the control ALPN, Cubic here and BBR there), an older dialer or a phone to a new computer (the control ALPN, BBR at both ends), and a link accepted without its ALPNs read (the control ALPN on BBR).
Measured from a throwaway server on Windows (Ethernet) to one on the Arch laptop (Wi-Fi, power saving left as shipped, into a private headless Sway, built from this branch throughout), the link direct, Windows on main's binary (before, BBR) and this branch's (after, Cubic) in turn, with "Keep the connection quick while sharing" on:
- [x] A key after a 1 s pause (`share-test --keys 60 --moves 0 --pause 1000`): the network's one way p95 22.5 to 27.6 ms before (7 runs, median 23.8 ms) against 2.2 to 3.3 ms after (6 runs, median 2.6 ms); p50 1.6 to 2.2 ms before, 1.0 to 2.0 ms after (2026-10-29).
- [x] The burst (`share-test --keys 500 --moves 500`): p50 2.5 to 4.8 ms before (21.6 and 83.7 ms in two runs that stalled) against 0.6 to 1.6 ms after. The p95 was 5.3 to 21.6 ms before in 6 of 9 runs and 112 to 483 ms in the other 3 (Wi-Fi stalls); after, 2.2 to 3.5 ms in 6 of 12 runs and 24 to 73 ms in the other 6, five of them in a lossy spell (11:17 to 11:39Z) in which four runs got only 187 or 188 of 202 pings back (every ping came back under BBR, then too). Cubic sends about a packet a message: about 1060 packets reached the laptop's card a burst, against 310 to 410 under BBR, and the laptop's UDP counters showed no buffer drops (2026-10-29).
Notes from those runs, not failures of an item:
- In-link pings every 40 ms (a local build only, the driver's 200 ms changed) now cost nothing: paused keys p95 2.2 to 2.8 ms (3 runs). So BK10's byte outside the link could give way to pings inside it; it is kept for now, and that is for a later item.
- After the Windows server restarted, its first share-tests for about 50 s got no timings back, with either binary, though the laptop logged each arrival. Likely the laptop's receiver keeps its channel back to a computer on the connection from before the restart until a send on it fails (`receive.rs`, `send_to`); its answers (screens, refusals, timings) would be lost meanwhile. Confirmed and fixed after BK11 (a channel whose link was replaced is opened anew on the new one, `Channel::is_current`); its live check is owed below.
Owed:
- [ ] At the desk, Windows driving the Linux laptop on Wi-Fi: after a few seconds' pause the next key comes at once (no tenth-of-a-second catch), and fast typing and a fast mouse keep up. (where: second computer)
- [ ] The Linux laptop driving Windows (BK8): `share-test <windows>` from the laptop with a 1 s pause, the network's one way p95 under 5 ms. (where: second computer)
- [ ] Mixed versions: a computer on 0.8.2 (or earlier) and one on this build link both ways (each dialing the other), and the keyboard and mouse cross between them. (where: second computer)
- [ ] The phone on the internet road (mobile data) after this build: its control channel and its screen session connect and play as before. (where: away)
- [ ] Files between computers on Cubic: a large file (1 GB or more) sent from one computer to the other with 0.8.2 on both, then with this build on both, over a lossy or internet path (another network, or Wi-Fi far from the router), timed both ways; this build is not much slower. If it is, the transfers could ride a connection of their own on BBR. (where: away)
- [ ] A computer's answers follow its new link: with the throwaway pair of the runs above, restart the Windows server and run `share-test <laptop> --keys 20` as soon as the link is direct again: the timings come back on the first run, not after about 50 s; and restart the laptop's server while Windows' cursor is home: the next crossing from Windows reaches it (its screens answered at once). (where: second computer)

## 223. Both are mine (PC1)

Built 2026-10-29. "This is another of my computers (let it see and control this one without asking)" beside the Pair page's link for another computer (off by default; only with the owner's own code) pairs two computers both ways: each lists the other under Other computers ("Mine: sees and controls without asking"), each trusts the other with Control and Keyboard and mouse, and neither asks before the other's sessions. The link's `mine=1` only asks; the PIN file of the computer that made it decides. Of the two, only the computer whose id sorts first dials the link between them, and the other takes it. Unit-tested: the flag's round trip in the link and the PIN file, a guest's or someone else's code never carrying it; `computer_mine`'s permissions, kept by the trust store and put back by a plain pairing; the host pairing both ways only when the link asked and its own code was minted so, on a connection that proved a certificate; the computer listed in turn from what it said of itself, by that certificate (its name cleaned, a false endpoint dropped); the pasting computer's ask and the answer read (a "mine" answer to a plain ask not believed), its trust in turn with the keys bound first, and all of it gone when unpaired; one link kept in every order of ids; a computer paired both ways that Devices unpaired forgotten; the Pair page's box making a new code that says so, and Other computers saying which is mine. Live here between two throwaway servers on the test pattern, in each order of ids: a link with `mine=1` against a plain code paired one way; with a code minted for it, each trusted and listed the other, only the computer whose id sorts first dialed since (once, the other never), and each showed the other's screen by the home network with control and no prompt (about 487 frames of 1920x1080 in 8 s each way); unpaired on one, both halves went there. After the security review (PC1 review): a link for both ways pasted without the pasting owner's yes paired one way, that computer trusting the link's maker with nothing; the host's grant came once the link was up; a link reusing a listed computer's id with another certificate was refused; and a computer unpaired on Devices was forgotten there, in both orders of ids. After the re-review: a stranger with one of B's codes claiming A's id was refused as a computer and as a phone, A's keys on B untouched, and B's grant was logged no earlier than the new link's dial. Owed (the Windows laptop and the Linux laptop, the server running on both, neither paired with the other yet):
- [ ] Pair once: the box ticked on the Windows laptop's Pair page, its link pasted in the Linux laptop's Settings, Other computers, which names the Windows laptop and its addresses (the Windows laptop's own) and says it would see and control the Linux laptop at any time without asking; ticking that it is the owner's own turns the button to "Pair both ways". Within a few seconds each lists the other, Windows saying "Mine once linked" until the link is up and then, like Linux, "Mine: sees and controls without asking", and both say linked. Pasted again unticked, the button says "Pair one way". (where: second computer)
- [ ] The first link after pairing: Other computers says "linked" on both within about a minute of pairing, never "refused" for five minutes (a refusal in the first 2 minutes after pairing is retried on the backoff, link follow-ups 2026-10-30). (where: second computer)
- [ ] Each views and drives the other with no prompt: "Show its screen" on Windows shows Linux's screen with control, and on Linux shows Windows' with control, with nobody at the far computer to click Allow or turn Control on; the window's bar says the other takes this computer's clicks and keys. (where: second computer)
- [ ] The shared keyboard and mouse both ways with sharing on at both: Windows drives Linux and Linux drives Windows (BK8) over the one link, never "Waiting for <computer> to answer". (where: second computer)
- [ ] Turned back and unpaired: on Linux's Devices page, "Ask before each session" on and Control off for the Windows laptop; the next "Show its screen" from Windows waits for Allow once there and is view-only. Unpair under Other computers on Linux: the Windows laptop leaves both Linux pages, and Windows says refused or waiting for it. (where: second computer)

## 224. The window says how it's doing, and comes back by itself (PC2)

Built 2026-10-29 (a computer's screen window: a stats overlay, a view that reconnects by itself, and both roads dialled at once). Unit-tested: the view status's new fields (`reconnecting`, `stats`) read back, and a status without them, or with fields this version does not know, still reads; the frames counted for the stats (per second, the gaps in their numbers across a rebuilt encoder's new run); the waits between tries (1, 2, 4, 8, then 15 s), the tries stopping about two minutes after the drop, and starting afresh only after the view was shown again for 30 s; the close reasons that are not dialled again (kicked, refused, not paired, not allowed) and those that are (a server stopping, a link gone, the encoder rebuilt, permissions changed); the window's last quality and view-only said again to a new session; the race between the roads (a home address wins at once, the internet path is held 300 ms for a home address still trying, the losers closed or cancelled, every road failing says why each did); the overlay's lines, the decoder's clock (each picture timed against its access unit), the reconnecting words and Cancel's StopView. Over loopback: the relay against a stand-in that hangs up as its server stops and then takes the next session: the window hears "Reconnecting (1)", then the picture's size and frames again in the same view, and a Stop while it waits never dials again; the stand-in's End ("kicked by user") ends the view at once, saying so; the stats each second (frames, bitrate, round trip, dial time, H.264). Live here between two throwaway servers on the test pattern, view-only, no sound: both roads dialled at once and the home network won (dial 11 ms, the first frame 1.09 s after the window joined), the other computer listing one session; then the internet path alone (dial 8 ms, the first frame 0.99 s). Owed (Windows with the desktop app, the Linux laptop paired from it, the server running on both):
- [x] Stats and the roads, the Linux laptop showing Windows, view-only (§219's PC9a run, read from the view relay's status, not the overlay): road "home network" or "internet" direct (relayed false), dial 7 to 30 ms, 15 to 18 frames a second, 0.4 to 1.3 Mbit/s, the round trip 5 to 11 ms, H.264, nothing lost, late or dropped. A's server paused (SIGSTOP) for 5 s and for 30 s mid-view: the same session went on with no reconnect, the frames back within 0.01 s of it going on (under QUIC's 45 s idle timeout). Windows' server restarted mid-view: before the fix, 33 s of no frames with the status still "showing" and no "Reconnecting"; after the fix, "Reconnecting" (1) at once and the picture back by itself 3.2 s after the stop by the home road and 4.4 s by the internet road, as §219 says (2026-10-31, PC9a).
- [ ] Stats: the bar's Stats shows over the picture the road (home network, or internet direct or by a relay), how long it took to reach, the picture's size and H.264, the frames a second that came and were shown (about equal on a moving screen), a bitrate that rises when the screen moves, a round trip of a few ms at home and more over the internet, a decode time of a few ms, and lost, late and dropped at 0 on a good link; the choice holds when the window is closed and opened again, and Settings → Other computers shows it. (where: second computer)
- [ ] The first picture: with the laptop on the same network, the overlay says the home network won; with the laptop's home address unreachable (another network, or its firewall), the internet path's first frame comes sooner than BK7's 3.8 to 4.7 s (note the overlay's "reached in"). (where: second computer)
- [ ] The laptop's Pocketdesk server restarted mid-view (`systemctl --user restart pocketdesk`, or Stop and Start in its desktop app): the window dims the last picture and says "Reconnecting to … (1)", then the picture comes back by itself within a few seconds at the same Quality, with no click; the laptop's session list shows one session for the Windows laptop afterwards, not two. (where: second computer)
- [ ] The laptop's Wi-Fi off for 30 s mid-view: "Reconnecting… (n)" counting up, then the picture back by itself once the Wi-Fi returns; off for three minutes: the tries stop after about two minutes and the window says it did not come back, with Reconnect, which works once the Wi-Fi is back. (where: second computer)
- [ ] Cancel while it reconnects: the window says it stopped, with Reconnect, and the laptop gets no further sessions from it; End on the laptop's session list mid-view: the window says the laptop ended the view and does not reconnect; with "Ask before each session" on there, a reconnect waits for Allow once again, and a no ends it. (where: second computer)

## 225. Both computers driving at once, and two pairing papercuts (from the owner's first live test)

Built 2026-10-29, from the owner's first live test of 0.8.2 on the Windows laptop and the Arch/Hyprland laptop. (1) With both computers driving, Windows' cursor arrived on the laptop's left edge and the laptop's own barrier there carried the keyboard and mouse straight back; a computer being driven now watches no edge of its own (no portal barriers, no Windows mouse hook), lets go at once of a barrier hit that comes anyway, and puts an arriving pointer 4 pixels inside the edge. (2) A pasted pairing link with a byte-order mark greyed out Pair; whitespace, the mark and zero-width characters at its ends are dropped (desktop app, core, phone). A computer counts as driven only while the other sends input (2.5 s after its last key, click, wheel turn or move), and crossing onto the computer whose cursor rests here sends that cursor home there (PR #552 review I1); two crossing onto each other at once, both used, leave one visit, the first device id's (review I2). (3) The Pair page and Settings → Other computers say when Windows treats the network as Public, where the firewall rules (Private and Domain only, on purpose) let nothing in. Unit-tested: the driver crossing nowhere while driven and watching again after; the portal glue disarming, setting nothing at a rearm, letting go of a late hit where the pointer is, and arming again after; the arrival inset on one screen and on a shorter screen beside a taller one; the cleaned link (core, desktop, Kotlin); the Public notice's words. Live here: Windows' Network List Manager read (counts only). Not run on the Linux laptop (it was off): CI's Linux jobs build it. Owed (both laptops, sharing and driving on at both, both paired both ways):
- [ ] Windows drives the laptop while the laptop also drives: Windows' cursor arrives on the laptop's left edge and stays there; the laptop's log says it is driven ("driven by another computer (true)") and no "Keyboard and mouse: <Windows>" follows; moving around the laptop's screens, the pointer never bounces home, and pushing back off the left edge comes home to Windows as before. (where: second computer)
- [ ] Windows' cursor left resting on the laptop: after about 2.5 s without a key, click or move from Windows, the laptop's own touchpad crosses its edge onto Windows; Windows' cursor comes home there (its badge says the laptop's keyboard and mouse came here), and the laptop's touchpad drives Windows. (where: second computer)
- [ ] Then the laptop drives Windows from its own touchpad: once Windows' cursor left, the laptop's edge facing Windows crosses again within a second or two; Windows' cursor arriving on Windows' right edge stays there too. (where: second computer)
- [ ] Windows' watchdog: the laptop's Wi-Fi off while Windows drives it: Windows' keyboard and mouse come home within about a second, and once the Wi-Fi is back the laptop's edges lead to Windows again. (where: second computer)
- [ ] A pairing link copied with a byte-order mark or a trailing line break (from a text editor) pastes into Settings → Other computers with Pair enabled, and pairs. (where: second computer)
- [ ] With Windows' network set to Public: the Pair page and Settings → Other computers say "Windows treats the network "<name>" as Public…" within about 10 s; set back to Private, the line goes within about 10 s. (where: owner)

## 226. Pairing and disabled controls say why (Desktop UX 1)

Built 2026-10-29. Kittest drove every piece headless (the link box, the reasons and fixes, the bar, the progress and its outcome words), but not the real clipboard, a real server start or a real failed pairing.
- [ ] Paste on Settings → Other computers fills the box from the real clipboard, on Windows and on the Linux laptop, and the line under it names the other computer and its addresses. (where: second computer)
- [ ] Start server in the bar at the top of a page starts the stopped server on the Linux laptop, and the bar goes once it runs. (where: second computer)
- [ ] A real failed pairing: with Pocketdesk stopped on the other computer, Pair shows its progress, then "The other computer didn't answer…" with Details and Run diagnostics, which opens Diagnostics and runs its checks. (where: second computer)

## 227. The clipboard and files follow the window (PC3)

Built 2026-10-30. While a computer's screen window controls that computer, its focus moves the clipboard: what was copied here goes there as the window gets the focus (after it has held for 0.3 s), and what was copied there comes back as the window loses it or closes; files and folders dropped on the window go to that computer's Downloads, with a note at the window's foot saying where they landed or why not. `computer_view_clipboard`, on by default, in Settings → Other computers on both computers. Unit-tested: the focus edges (said once each way, only after holding, a flicker saying nothing, no lose before a gain, a lose as the window leaves); the server's choice (push as it comes, ask back as it goes, nothing with the setting off, with "Clipboard with my computers" on, or without control); the window's marks on text, told images and offered images, never read as the mouse's; a window push taken only from a computer that controls this one through its window or that this one asked, once, within 15 s; the ask taken only from a computer whose screen session here takes its input; the focus message on the view relay; a drop refused at once with the link down or "Files over the internet" off, each path one request, the sent list read until all settled (a request the server never took failing after 3 minutes), and the note's words for each reason; a denied file share from a computer naming its key. Live here between two throwaway servers on the test pattern, the clipboards and Downloads stand-in files, a stand-in window that says its focus and sends no input: the focus in took A's copy to B, out brought B's back to A; in again with nothing new on A sent B nothing; a dropped 300,000-byte file landed in B's Downloads with the same SHA-256; with Files off for A on B it was refused in 0.25 s by name; with the setting off on B nothing moved either way; after the security review, with Clipboard off for A on B and view-only, nothing moved either (asks answered at most every 2 s with news only, drops capped at 100, the relay's focus passed on only as it changes, all unit-tested). Owed (Windows with the desktop app, the Linux laptop paired from it with Control on, the server running on both, "Clipboard with my computers" off on both):
- [x] View-only, the Linux laptop showing Windows (PC9a, Clipboard on and Input off for the laptop on Windows, both clipboards stand-in files): the window's focus said in and out twice moved neither clipboard; a 300,000-byte and a 5,000,000-byte test file dropped landed in Windows' Downloads stand-in in 0.10 s and 0.48 s with the same SHA-256; with Files off for the laptop there the drop was refused by name ("Files is turned off for that computer here") in 0.09 s (2026-10-31, PC9a).
- [ ] Copy a line on Windows, click into the laptop's screen window: within a second the laptop's clipboard holds it (paste it there with Ctrl+V through the window); copy something on the laptop through the window, click back on a Windows app: Windows' clipboard holds the laptop's copy. A quick Alt+Tab through the window and back moves nothing. (where: second computer)
- [ ] Copy an image on Windows (a screenshot with Win+Shift+S), focus the window: the laptop's clipboard holds the image; with "Files over the internet" off on either, it does not go. A KeePassXC password copied on the laptop does not come back to Windows as the window loses the focus. (where: second computer)
- [ ] With View only on in the window's bar, or Control off for Windows on the laptop's Devices page, focusing the window moves nothing; with "Clipboard follows a computer's screen window" off on either computer, nothing moves; with "Clipboard with my computers" on on both, copies cross as that sync sends them and the window adds no second copy. (where: second computer)
- [ ] Drop three files and a folder from Explorer onto the window: the note says "Sending 3 files and 1 folder to <laptop>…", then "Sent 3 files and 1 folder to <laptop>'s Downloads.", and they are there; with Files off for Windows on the laptop's Devices page, the note says Files is off for this computer there; with the laptop's Wi-Fi off, it says the link is down. (where: second computer)

## 228. The always-on computer clipboard asks the Clipboard permission

Built 2026-10-30. A unit test covers the decision; the link itself was not run.
- [ ] With the two laptops paired both ways and "Clipboard with my computers" on both, turn Clipboard off for the Linux laptop on the Windows Devices page: a copy on the laptop no longer lands on Windows; turn it back on and it does. A pairing one way only keeps syncing as before. (where: second computer)
- [ ] With Clipboard off for the laptop on Windows' Devices page but Shared input on, cross from the laptop to Windows with something copied: Windows' clipboard does not take it; with Clipboard on, it does. (where: second computer)

## 229. Pair a computer nearby, and one place per task (Desktop UX 2)

Built 2026-10-30, from the owner's first live test of pairing two computers (the link had to be carried across, and Windows' Public network blocked it). Pair → Computer lists the computers on this network and pairs one with a matching code on both screens; Pair has a Phone | Computer switch, and the Keyboard and mouse page has a setup checklist and its options. Unit-tested: the code (both sides alike, another certificate or nonce another code), the host's ask, accept, decline and run-out, the pace per address, the Nearby list's rows, reading an announcement, the link an accepted answer makes. A live test paired two throwaway servers on the Windows box from an ask (decline, then accept both ways). Not run: real mDNS between two machines, a real prompt and notification, Linux.
- [ ] Pair the two laptops from the nearby list: on Windows, Pair → Computer lists the Arch laptop under Nearby within about 10 s, with its address; Pair on it shows a six-digit code with "Same code on both?" and Confirm; the Arch laptop shows "<Windows' name> wants to pair" with the same code, as a notification too; Confirm on Windows (it says "Confirmed. Waiting for … to accept") and Accept on the laptop, and Windows says "Paired with …" with Set up keyboard and mouse, and each lists the other (Windows under Settings → Other computers, the laptop on its Devices page). (where: second computer)
- [ ] The same the other way (the Arch laptop asks Windows), with "Both are mine" ticked on both sides: each lists the other as Mine. (where: second computer)
- [ ] Both owners must say yes (PR #556 security review): Accept on the asked computer while the asking one still shows "Same code on both?" pairs nothing until Confirm there; Accept first then Confirm, and Confirm first then Accept, each pair. Cancel on the asking computer takes the other's prompt down at once, and a new ask can be made right away. (where: second computer)
- [ ] The Arch laptop asks Windows, and its Wi-Fi is turned off while Windows shows the prompt: the prompt goes at once, and the other takes a new ask. (where: second computer)
- [ ] Decline on the asked computer, and Escape on its prompt: the asking one says it declined; nothing is paired. A minute without an answer declines too. (where: second computer)
- [ ] The asked computer's window hidden to the tray: the notification shows the code, and the window comes forward with the prompt. (where: second computer)
- [ ] "Let computers nearby ask to pair" off on the asked computer: the asking one says it isn't taking asks now, and no prompt shows there. (where: second computer)
- [ ] Windows set to a Public network: the Arch laptop's Nearby list never shows Windows, and after about 10 s says why (the reasons, with how to make it Private on Windows' own list) and offers Run diagnostics. (where: second computer)
- [ ] The Keyboard and mouse page's Setup on both laptops ticks each step as it becomes true (running, paired, sharing on, linked directly, may drive, arranged), and each fix button does what it says. (where: second computer)
- [ ] An option changed on the Keyboard and mouse page (Clipboard follows the mouse off) is saved at once and the next crossing follows it; Settings' search for "game" finds the pointer, whose button opens the page. (where: second computer)

## 230. Look and feel (Desktop UX 3)

Built 2026-10-30. Kittest drove the Overview's status card, Details fold and first-run steps, and each Devices group switch against the trust store; the snapshots were drawn by Mesa. Not seen on a real screen: fonts, scaling and the focus ring with a real keyboard.
- [ ] On Windows at 100 % and 150 % scaling, and on the Linux laptop (Hyprland), the Overview, Devices and Keyboard and mouse pages read well in light and dark: cards, the status dot, buttons not clipped, the pages' list down the left fits without scrolling at the window's usual size. (where: owner)
- [ ] Tab through the Overview and Devices: every button, checkbox and group switch shows the blue 2 px focus ring, and Space toggles a group switch. (where: owner)
- [ ] With the server running, the Overview's status card shows "The server is running" with Restart server, and Restart works; stopped, its Start server starts it and no bar shows above the Overview (other pages keep the bar). (where: second computer)
- [ ] A paired computer shows on the Overview with its link state; Show its screen opens its window; Share keyboard and mouse opens that page. (where: second computer)
- [ ] On a phone's Devices entry, a group switch turned off ends that phone's running session (when it holds Control or sound), and turned on leaves Run commands off. (where: OPPO)

## 231. Keys that reach the other computer (PC4)

Built 2026-10-30. The bar of a computer's screen window has **Send keys** while it controls that computer: the Windows key, Alt+Tab, Alt+F4 and Print Screen on any host, and Ctrl+Shift+Esc and Lock (Windows+L) on a Windows host, each as key presses in order and releases in reverse (Print Screen with any Alt held there let go first, never Alt+SysRq, except to a Windows host, where Alt+Print Screen is its window picture); no Ctrl+Alt+Del for any host (on a Linux text console it reboots); the host says its system in its screen session's ready byte (the values 4 and 8). On Windows, "Send Win and Alt+Tab there" (`computer_view_grab_keys`, on by default, in Settings → Other computers and on the bar) puts a `WH_KEYBOARD_LL` hook in while the window controls, has the focus and fills the screen: the Windows key (and every key pressed while it is held), Alt+Tab, Alt+Esc and Ctrl+Esc go there and not to Windows; Ctrl+Alt+Shift pressed and let go alone gives them back until the window leaves full screen or loses the focus; the hook stands down while the shared keyboard and mouse have this keyboard on another computer, passes injected keys on, and a watchdog unhooks it when the window stops beating for over a second. On Linux the window has the menu only (winit asks for no keyboard-shortcuts inhibit). Unit-tested: the menu for each system and for a host that has not said; each chord's order; the ready byte's system bits both ways and from a host before PC4; the view relay passing the system on (loopback, a stand-in Windows host); the grab's decision (focus, full screen, the setting, control and view-only, shared input across, the release held until the window leaves the front); the hook's verdicts (Win and its shortcuts, Alt+Tab, Alt+Esc, Ctrl+Esc, a modifier held as it goes in, the release chord and the stats chord that is not one); the watchdog's clock; a grabbed key let go with the rest; the window asking for the hook only in front, never again after a failure, never with shared input across, and a test build's installer never hooking. Not run here: the hook itself (an ignored test, `the_real_hook_goes_in_and_comes_out`, never on the owner's box). Owed (Windows with the desktop app, the Linux laptop paired from it with Control on, the server running on both):
- [ ] Windows viewing the Linux laptop, windowed: Send keys lists Windows key (Super), Alt+Tab, Alt+F4 and Print Screen, and not Ctrl+Alt+Del, Task Manager or Lock; each reaches the laptop (record with `wev` on the headless sway stand-in: key names and counts only), Super opening Hyprland's launcher and Alt+F4 closing the focused window there; with Alt held through the window, Print Screen arrives as Alt up, Print Screen, Alt down (`wev`), never Alt+SysRq. (where: second computer)
- [ ] The Linux laptop viewing Windows: Send keys lists Ctrl+Shift+Esc (Task Manager) and Lock (Windows+L) as well; Task Manager opens on Windows, and note whether Lock locks it (Windows may ignore an injected Windows+L; if it does, Lock needs a server action instead). (where: second computer)
- [ ] With View only on, or Control off for this computer there, the bar shows no Send keys and no "Send Win and Alt+Tab there". (where: second computer)
- [ ] Windows viewing the laptop in full screen with the grab on (never press Windows+L here: it still locks this computer, the owner's box, whatever the grab does): Win alone, Win+1 to Win+4 (Hyprland's workspaces), Win+Enter, Alt+Tab, Alt+Esc and Ctrl+Esc act on the laptop, and Windows' Start menu and task switcher never open, nor does Alt let go after Alt+Tab leave the window's own menu waiting for a key; windowed, or with the setting off, they are Windows' again. (where: second computer)
- [ ] In full screen with the grab on, tap Alt+Tab as fast as possible ten times: note how many reach the laptop as a plain Tab (Alt and Tab let go within one pass of the window send the Tab after Alt's release; review M6, left as is unless it shows). (where: second computer)
- [ ] In full screen with the grab on, press and let go of Ctrl+Alt+Shift: Win and Alt+Tab are Windows' again; leave full screen and come back, and they go to the laptop again. Ctrl+Alt+Shift+S still switches the stats without giving the keys back. (where: second computer)
- [ ] In full screen with Win held through the window, Alt+Tab away by a mouse click elsewhere (a second monitor) or a toast: nothing stays held on the laptop, and Windows' own Win key works at once. (where: second computer)
- [ ] With the shared keyboard and mouse across on another computer while the window is in full screen, keys go where the shared keyboard is, once, never to both. With privacy mode turned on here from the phone, Win and Alt+Tab go nowhere (the shield keeps them), not to the laptop. (where: second computer)
- [ ] On a Windows test machine (never the owner's box), run `POCKETDESK_HOOK_TEST_MACHINE=1 cargo test -p pocketdesk-desktop the_real_hook_goes_in_and_comes_out -- --ignored` (without the variable it skips): the hook goes in and the watchdog takes it out within about 1.5 s, the keyboard working throughout. (where: owner)
## 232. Your computers on the Overview and in the tray, and waking one that sleeps (PC6)

Built 2026-10-30. Each computer tells the computers linked with it how to wake it (`kdeconnect.pocketdesk.computer_wake`: MAC and broadcast of the adapter its link leaves by), kept on that computer's entry in `computers.json`; Wake on the Overview's card, in Settings → Other computers and in the tray sends the magic packet; Show its screen on a sleeping computer offers "Wake it and show" (a two-minute countdown with Cancel; the link is dialed again at once); the Overview's computers and the tray's come viewed-last first, with "viewed 2 h ago". `computer_wake_facts`, on by default, in Settings → Other computers. Unit-tested: the packet round-trip, the facts taken (a usable MAC, an IPv4 broadcast) and forgotten on an empty packet, kept only for a listed computer; the targets (the broadcast only when on this computer's networks, the last address, once each); when Wake and the offer show; the countdown, Cancel, the window as the link comes and the notice after a minute; the tray's items and their order; the recents' order and words. Live on loopback only: the magic packet sent for a computer at 127.0.0.1 on a high port reached a listener there byte for byte (matched yes). No packet went to a real address or MAC, and nothing slept. Only computers paired both ways tell each other; one paired one way learns nothing (unit-tested at the seed). Owed (Windows with the desktop app, the Linux laptop paired with it both ways, both servers running, Wake-on-LAN on in the laptop's firmware and adapter):
- [ ] With the link up, Windows' `computers.json` holds the laptop's entry with `wake` (its adapter's MAC and broadcast); the laptop's own Diagnostics names the same adapter. Paired one way instead, neither computer's entry gets `wake`, and no Wake shows. Turn "Let my computers wake this one" off on the laptop and restart its server: once the link is back, the entry has no `wake`, and Wake no longer shows. (where: second computer)
- [ ] Sleep the laptop by hand, on the laptop itself, never this Windows box (wired, if it has a port): its card on Windows' Overview shows Wake with the note on wired and Wi-Fi; Wake wakes it, and its card says linked again within about a minute. Once more on Wi-Fi only: say whether it woke. (where: second computer)
- [ ] With the laptop asleep, Show its screen on its card offers "Wake it and show": the countdown runs, the laptop wakes, and its window opens by itself (note how many seconds the countdown had used); Cancel during the countdown stops the wait (the window does not open later). With Wake-on-LAN off on the laptop, two minutes later the notice says it did not come up. (where: second computer)
- [ ] The tray on Windows (and the laptop's tray, SNI, for a computer it pasted) lists "Show <name>'s screen" above Quit, the most recently viewed first, and "Wake <name>" only while that computer sleeps; Show opens the window, or with it asleep the Overview with the offer to wake it. (where: second computer)
- [ ] Show two computers' screens one after the other: the Overview's cards and the tray list the last one shown first, with "viewed just now". (where: second computer)

## 233. Privacy for the far computer from the window (PC8)

Built 2026-10-30. While a computer's screen window controls that computer, its bar has **Hide what I do there**: the window asks its server (view relay message `0x14`), and the server asks that computer for its existing privacy mode with the phone's own packet (`kdeconnect.pocketdesk.privacy`), on its connection or the link one keeps to the other; that computer judges it by its "Lock, sleep, privacy and wake others" (Power) switch for this one, off by default for a computer. Held, it is renewed every 10 s (`renew: true`, refused once it ended there), given up after 8 s unanswered, and let go as the window closes, View only goes on, the view ends or drops, or control is taken away; that computer also ends a computer's grab as the connection or link it asked on closes. **Lock it when I close the window** (`computer_view_lock_on_close`, off by default, on the bar and in Settings → Other computers) sends a status with `lock`, after any release, as the window's last word while it shows that computer; a lock not done there (refused, its locker failing, no answer in 10 s) raises a notification here. Quitting the app with the window open asks it too, first, each write held to 100 ms (window-stall follow-ups). No "blank its screen": the host's privacy mode shows a ring and blanks nothing, and no monitor-power action was added. Tested here: the relay message both ways and its refusals; the ask's steps (hidden only while shown and controlled), packets, answers, renewal and give-up clocks and ends; a hold letting go once however it ends; the bar's words, its ask to the relay and the closing lock; the setting's default, save and Settings row; on the host side the renewal rule, a computer's grab ending with its connection, answers never answered; a loopback relay test with a stand-in host (nothing grabbed or locked): asked, held, ended there, refused by Power, held again, and closed with the lock, let go once; and a view stopped while held lets it go. Not run here: anything that grabs, shows the shield or locks (never on the owner's box). Owed (Windows with the desktop app and the Linux laptop paired both ways, Control on, the server running on both; the shield and the lock act on the laptop only):
- [ ] Windows viewing the laptop with the laptop's "Lock, sleep, privacy and wake others" off for Windows: Hide what I do there stays off and the bar says that switch is off there, by its name. (where: second computer)
- [ ] Turn that switch on on the laptop: Hide what I do there turns on within a second, the laptop's keyboard and touchpad stop working there while the window still drives it, and the bar says it is hidden; the laptop's ring shows on its screen (look at the laptop, or a screencopy count of red edge pixels) and is not in the window's picture. (where: second computer)
- [ ] Turn it off from the bar, turn View only on, and close the window, each in turn: the laptop's keyboard and touchpad work again within a second each time. (where: second computer)
- [ ] With it on, cut the link (stop Windows' server, or turn Wi-Fi off on Windows): the laptop's keyboard and touchpad come back without waiting for the 10-minute TTL (note how long), and the window, once back, says privacy ended. (where: second computer)
- [ ] With it on, end the desktop app on Windows from Task Manager (a crash, not a close): the laptop's keyboard and touchpad come back within about 8 s (the relay waits 4 s for the window to come back first). (where: second computer)
- [ ] Both ways of the link: repeat the on and off with the laptop as the computer that keeps the link (its id sorts first) and with Windows keeping it, by pairing the other way round or a throwaway pair of ids. (where: second computer)
- [ ] Lock it when I close the window, on (bar or Settings), with the switch on there: closing the window locks the laptop (`loginctl lock-session` or hyprlock); with the switch off there it does not, and a notification here says "Couldn't lock" with that switch's name; with the option off it does not. Never the other way round: Windows here is the owner's box and is never the one locked. (where: second computer)
- [ ] With a phone holding privacy on the laptop first, Hide what I do there says another phone or computer holds privacy mode, and closing the window with the lock option still locks the laptop and leaves the phone's grab as it was. (where: second computer)
- [ ] Lock it when I close the window on, the switch on there: quit Pocketdesk here from the tray with the window open (showing the laptop): the laptop locks, the app is gone within about a second, and the laptop's session list no longer shows the view. With the window reconnecting as you quit, it does not lock. Signing out of Windows (or shutting it down) with the window open quits the app the same way and locks the laptop too. (where: second computer)
- [ ] With Hide what I do there on, stall the window's writes (on a test machine: slow the link with `clumsy` on Windows or `tc qdisc ... netem delay 2000ms` on the laptop while dragging the mouse fast, so the relay's input queue fills): the window's connection ends and it joins again within a second, the bar stays “hidden” and the laptop's keyboard and touchpad stay blocked throughout (no “Privacy ended: the window closed”). (where: second computer)
- [ ] Lock it when I close the window on, the pointer locked, the link slowed as above: close the window during a stall: the laptop locks (the lock goes before the pointer's free, and one that cannot be written goes with the stop), or a “Couldn't lock” notification here says why; never neither. (where: second computer)

## 234. A faster picture: hardware decode, NV12 and HEVC (PC5)

Built 2026-10-30. A computer's screen window's ffmpeg sidecar decodes on the graphics card where it can: `-hwaccel d3d11va` on Windows and `-hwaccel vaapi` on Linux (each `/dev/dri/renderD*` in turn as the encoder orders them, or only `POCKETDESK_VAAPI_DEVICE`), with `-hwaccel_output_format` so a card that cannot decode gives no picture (ffmpeg stops or gives nothing) rather than decoding on the processor unsaid, then `-hwaccel auto`, then software; a way that gives no picture within 2 s of its first access unit, or ends, is left for the next, and the way that worked holds for the view (`computer_view_hw_decode`, on, in Settings → Other computers). Pictures come out as NV12 (a third of RGBA's bytes) and a glow shader in an egui paint callback turns them to RGB as the stream says (unsignalled: BT.601 limited, as the encoders' ffmpeg conversion makes it and as ffmpeg's own RGBA read it); another renderer or a shader that fails gets RGBA. HEVC: the desktop app decodes a 91-byte HEVC sample with its own ffmpeg once as it starts, and its view ask says `hevc` with that good, `computer_view_hevc` ("Use HEVC when both can") and `computer_view_hw_decode` on; the server then offers `CODEC_CAP_HEVC`, and if the last way gives no HEVC picture the window asks again without it, once; a keyframe with an HEVC VPS sends the window view message `6`, and the sidecar takes the size from the first decoded picture. The stats overlay says the decode p50 and p95, the way, and the bytes a picture. Unit-tested: the plane maths (sizes, strides, odd widths and heights against ffmpeg 8's own output), the colour matrices, NV12 from the sidecar against its own RGBA, the arguments for each way, ffmpeg's lines read for the size, colours and `auto`'s way, the order of the ways on each system, the give-up rule, the planes' fallback, HEVC's shape and caps, the probe. Run here (Windows, RTX 3060 laptop): the shader drawing a known NV12 picture in a real glow window (ignored test `the_shader_draws_nv12_as_its_rgb`), and the live harness below. Not run: Linux at all (the laptop was off).
- [x] The Linux laptop's decoder on Windows' real 2560x1440 screen (PC9a, `view_live`'s `the_decoder_on_a_running_pairs_view`, 10 s a way, numbers only): software RGBA p50 10.5 ms p95 21.6 ms, 14.7 MB a picture; software NV12 6.8/10.7 ms, 5.5 MB; vaapi on the Intel node 9.8/12.0 ms; vaapi on the NVIDIA node no picture (the window's ladder moves on); auto 9.1/11.0 ms. On this boot the Intel iHD node was renderD128 and the NVIDIA one renderD129, the other way round from AGENTS.md's note: the node numbers can swap between boots, so read `/sys/class/drm/renderD*/device/vendor` (0x8086 Intel) before naming one (2026-10-31, PC9a).
- [x] Live on this box, two throwaway servers, view-only, the window's decoder fed by A's view relay for 10 s a way (`view_live`, numbers only): H.264 test pattern 1080p60 software RGBA (before) p50 9.1 ms p95 10.1 ms, 8.3 MB a picture; software NV12 4.9/5.3 ms, 3.1 MB; d3d11va NV12 4.8/5.2 ms; HEVC test pattern software RGBA 12.6/14.1 ms, d3d11va NV12 3.9/4.3 ms; this screen 1440p H.264 RGBA 16.0/18.9 ms, 14.7 MB, against NV12 6.1/8.7 ms, 5.5 MB; HEVC RGBA 20.2/24.7 ms against d3d11va NV12 6.7/9.0 ms. HEVC negotiated end to end with B's `allow_hevc` on. (where: by hand)
- [ ] In the real window on Windows viewing the Linux laptop: Stats say `d3d11va`, and the picture's colours match the laptop's screen (a red, a skin tone and a grey side by side; NV12 by the shader against the window's own Screenshot, which converts on the processor); resize, full screen, the dimmed picture while it reconnects and another screen all draw. (where: second computer)
- [ ] The Linux laptop viewing Windows: Stats say `vaapi (renderD129)` (the Intel iHD node, past the NVIDIA renderD128 that has no VA driver); with `POCKETDESK_VAAPI_DEVICE=/dev/dri/renderD128` the window moves on to `auto` or `software` within about 2 s and the picture comes; the shader draws on the laptop's GL (colours as above). (where: linux)
- [ ] HEVC both ways: with `allow_hevc` on on the other computer, Stats say `HEVC` and the picture is right; another screen, or a resolution change there, restarts it at the new size; with "Use HEVC when both can" off here (next view) it is H.264 again. Note the bitrate Stats say for each codec on the same screen. (where: second computer)
- [ ] Record a view that came as HEVC (Stats say `HEVC`) for ten seconds: the MKV plays in a player and is ten seconds long (`ffprobe` says `codec_name=hevc`). (where: second computer)
- [ ] "Decode a computer's screen on the graphics card" off: the next view's Stats say `software`; on again, the card. Compare the ffmpeg sidecar's CPU in Task Manager (or `top` on the laptop) for the card and software at the same screen, 1440p and full motion. (where: second computer)

## 235. Pointer lock and relative mouse (PC7)

Built 2026-10-30. While a computer's screen window controls that computer, **Lock the pointer** on its bar, or Ctrl+Alt+Shift+M, locks this computer's pointer to the window (`CursorGrab(Locked)` on Wayland; `Confined` on Windows and X11, put back in the picture's middle as it strays), hides it, and sends the mouse's raw movement as relative moves (`MouseMove`), summed a pass with the remainder kept. The window tells its server (view relay `0x15`); the relay passes relative moves only while that connection's last word is locked, and meanwhile shared input's edges lead nowhere and its switch key waits. Freed by the chord again, Ctrl+Alt+Shift alone, focus loss, closing, View only, or the view ending or reconnecting. Unit-tested: the message and the gate, a loopback reader, the hold's count, the driver's pause, the lock's decision, the release chord, the grab mode, re-centring, the accumulation. Not run here: any real grab (never on the owner's box). Owed (Windows with the desktop app and the Linux laptop paired both ways, Control on, both servers running; only a test machine's pointer is grabbed):
- [ ] On a test machine (never the owner's box), run `POCKETDESK_POINTER_TEST_MACHINE=1 cargo test -p pocketdesk-desktop the_real_grab_locks_and_frees -- --ignored` (without the variable it skips) and move the mouse during the five seconds: the pointer stays hidden and inside the window, the test reports relative moves above zero, and the pointer comes back free as the window closes. On Windows, and on the laptop under Hyprland (Wayland, locked in place) and under an X11 session if one is at hand (confined). (where: owner)
- [ ] The laptop viewing Windows, a 3D or mouse-look program in front on Windows (Blender's viewport fly mode, or a game in a window): Lock the pointer turns it as the mouse moves, with no edge stop; "Ctrl+Alt+Shift+M frees the pointer" shows for about 3 s; the chord frees it. Never the other way round with the owner's box grabbed. (where: second computer)
- [ ] Windows (a test machine) viewing the laptop's headless sway stand-in, locked: `wev` on the stand-in counts relative motion events while the mouse moves (counts only), and none once freed (the moves go absolute again). (where: second computer)
- [ ] Locked, each of these frees it at once and the pointer shows again: Ctrl+Alt+Shift pressed and let go alone (in full screen with “Send Win and Alt+Tab there” on, note that it also gives Win and Alt+Tab back to this computer until the window leaves full screen; Ctrl+Alt+Shift+M frees only the pointer); Alt+Tab or a click elsewhere (focus loss); View only; closing the window; the view dropping into Reconnecting. Coming back to the window does not lock again by itself. (where: second computer)
- [ ] With the shared keyboard and mouse on and the laptop placed beside the viewing computer: locked, pushing against that edge (and pressing the switch key) never crosses, the badge says a screen window holds the pointer; freed, the edge crosses again. With a game in front holding the edges already, locking and freeing says nothing more. (where: second computer)
- [ ] A long, slow drag of the mouse while locked (a few pixels a second) moves the far pointer the same distance as a quick one, with no drift lost to rounding; and a fast circle on a slow internet road comes back about where it started (a relative move the relay's full queue drops is owed and goes with the next, up to 256 counts each way; past that, after a long stall, the rest is dropped so the view never spins, PR #563 review M5 and re-review N4). (where: second computer)
- [ ] Locked from the bar (on Wayland, where the hidden pointer stays on the bar's switch), click in the picture several times: each click reaches the far computer and the lock stays on; the bar looks greyed out until it is freed. (where: second computer)
- [ ] Locked, stop the window answering (suspend the desktop app with Resource Monitor's Suspend Process on Windows or `kill -STOP` on Linux, on a test machine): within about 3 s the shared keyboard and mouse's edges lead on again, and the badge says so. (where: second computer)
- [ ] Locked, on a slow far link (`clumsy` or `netem delay 2000ms` as above), move the mouse hard for 30 s: the window drops and joins again several times (the picture stays), the moves resume after each, and the view does not end with “kept dropping this window”; only a link that stays stalled past about 20 rejoins in a minute ends it, saying the link stayed too slow. (where: second computer)

## 236. The rest of the pages (Desktop UX 4)

Built 2026-10-30. Kittest drove each new empty card and its button, the greyed reasons and Pair at the smallest window; the Sessions snapshots were drawn by Mesa. Not seen on a real screen: fonts, scaling, and the cards with real data.
- [ ] On Windows at 100 % and 150 % scaling, and on the Linux laptop (Hyprland), with nothing paired: Sessions, Files, Messages, Notifications, Phone files, Clipboard, Activity, Diagnostics and Logs each show a card saying what will show there and how, light and dark, nothing clipped at the smallest window; each button on them (Pair a phone, Open Devices, Turn it on in Settings, Clipboard settings) opens what it says. (where: owner)
- [ ] With the OPPO paired and a session or two over: Sessions lists them as cards with a grey dot (amber for a refused one), and a live session's card has a green dot; Files lists a sent and a received file as cards with their dots. (where: OPPO)
- [ ] Pair → Phone at the smallest window (640×440): the code is smaller but scans from the OPPO, and the PIN and "Whose phone is it?" are whole. (where: OPPO)
- [ ] Keyboard and mouse with the Linux laptop paired: Your computers shows it as a card with its dot (green linked directly); with the server stopped its "may drive" box is greyed with the line and Start the server, which starts it. (where: second computer)

## 237. The window's mic to the other computer (PC10)

Built 2026-10-30. While a computer's screen window controls that computer, **Send my mic** on its bar (off by default) reads this computer's microphone (WASAPI shared mode at 48 kHz mono 16-bit on Windows; `pw-record --raw`, else `parec --raw`, on Linux; the one `computer_view_mic_device` names, else the system default), cuts it into 20 ms frames, encodes them with core's Opus encoder at the phone's 32 kb/s and sends them as `Mic` packets after a start, having told its server first (view relay `0x16`). The relay passes them only while that connection's last word is on, and sends the other computer the stop as it goes off or the connection ends; that computer plays them as a phone's mic, under its "Use the phone as a microphone" for this computer. The bar says "Mic on" in red; it stops on close, View only, loss of control (the view ending, reconnecting, Control off there) and a microphone that fails (the bar says why), not on focus loss. Unit-tested here with a fake microphone (known PCM): the frame size, the framer, the packets' shape, the pump and its stops, the thread, the switch, the device-name match, the recorders' arguments, the sample reading; the relay's gate, its stop on off, on close and on a dropped viewer, and through the loopback relay to a stand-in computer; the window telling the relay before any frame and stopping on View only and close, and a microphone that cannot open. Not run here: any real microphone or sound (an ignored test, `the_real_microphone_gives_frames`, behind `POCKETDESK_MIC_TEST_MACHINE=1`, never on the owner's box). Owed (Windows with the desktop app and the Linux laptop paired both ways, Control on, both servers running; nothing is played on the owner's box, and what is checked is counted, never listened to; every item that opens a microphone is the owner's to run, or a test machine's, never an agent's sweep on the owner's box, PR #569 review I4):
- [ ] On a test machine (never the owner's box), run `POCKETDESK_MIC_TEST_MACHINE=1 cargo test -p pocketdesk-desktop the_real_microphone_gives_frames -- --ignored` (without the variable it skips): it reports about 50 frames in a second. On Windows, on the Linux laptop (PipeWire 1.6: `pw-record --raw`), and once there with `pw-record` hidden from `PATH` so `parec` is used. With `POCKETDESK_MIC_TEST_DEVICE` set to part of a second microphone's name, that one opens. (where: owner)
- [ ] Windows viewing the laptop, Control on: Send my mic on; the bar says "Mic on"; on the laptop `pactl list short sources` lists `pocketdesk_mic` within a second, and `pw-record --target pocketdesk_mic` for 5 s gives a file of about 5 s with samples above silence while someone speaks at Windows (count them; never play it on the owner's box). (where: owner)
- [ ] Turn it off from the bar, turn View only on, close the window, and cut the link (stop Windows' server), each in turn with it on: `pocketdesk_mic` is gone from the laptop's `pactl list short sources` within about 2 s each time, and the bar no longer says "Mic on". (where: owner)
- [ ] The laptop's Devices page for Windows with "Use the phone as a microphone" off: Send my mic on at Windows makes no `pocketdesk_mic` there; on again there, from the next session, it does. Its hint on a computer's page names the screen window's Send my mic. (where: owner)
- [ ] The laptop viewing Windows (Windows with VB-CABLE installed, its speakers muted): Send my mic on at the laptop plays into "CABLE Input" on Windows, counted by a recorder on "CABLE Output" for 5 s (samples above silence, counts only). (where: owner)
- [ ] Windows (a test machine) with Privacy & security, Microphone, "Let desktop apps access your microphone" off: Send my mic says "Couldn't use this computer's microphone: Windows keeps the microphone from desktop apps (...)" and turns off. "Microphone for computer windows" set to a name no microphone has: it says no microphone is named like it. (where: owner)
- [ ] With Send my mic on, Alt+Tab to another window here, and minimise the window: the window's title (and its taskbar button) starts with "Mic on", the main window says "Mic on: this computer's microphone goes to …" on every page, and the laptop's `pocketdesk_mic` stays; the main window's Stop stops it. Minimised, turn Control off for Windows on the laptop: the mic stops within a second (the laptop's `pocketdesk_mic` goes) with no look at the window. The window dropping into Reconnecting turns it off, and it stays off as the picture comes back until turned on again. (where: owner)
- [ ] Task Manager (or `top` on the laptop): the desktop app's CPU with Send my mic on is a few percent at most, and the Stats' bitrate barely moves. On a slow internet road (a relay), typing while it sends: keys arrive as without it, and the laptop's mic lags well under a second. (where: owner)

## 238. Every screen of the other computer (PC11)

Built 2026-10-30. The window's bar has a numbered button for each of the other computer's screens, laid out as they sit there, and Ctrl+Alt+Shift+1 to 9 switch; a screen's right-click has "Open in a new window", up to four windows, each its own view on the server (`view.json`, `view-1.json` to `view-3.json`). Relay tests with a stand-in computer of two screens (two windows at once, each window's input on its own screen's session, one stopped and the other going, privacy carried across a switch) and unit tests ran here; no window was opened and no throwaway server started. Not run: anything on a real screen. Owed tonight, view-only first and with counts only:
- [ ] The Linux laptop with two screens (or Windows with two) shown from the other computer: the bar's buttons sit as its screens do (one above the other or side by side as in its display settings), the one shown highlighted; with a computer on 0.8.2 or older they are a row. (where: second computer)
- [ ] Switch with a button, then with Ctrl+Alt+Shift+2 and +1 (the far computer gets no keys from them: `wev` on a Linux far side counts none): the last picture dims with "Switching to …" and the new one comes; note the Stats' "Last switch" over five switches each way, home network and internet path (before PC11 the window's own part alone was about 0.3 s more). (where: second computer)
- [ ] A switch while locked (Lock the pointer), hiding (Hide what I do there, the far side's Power switch on) and recording: the pointer is free and shows after it; privacy stays on there throughout (the far computer's keyboard stays blocked; its ring stays); the recording's first file ends and a second starts for the new screen, both play. (where: second computer)
- [ ] Right-click screen 2's button, Open in a new window: a second window shows screen 2 beside the first's screen 1, both moving (a video playing on each); the far computer's session list shows two sessions; the Stats in each say "Views on this server: 2 of 4". With control: on a Windows far side, and on a Linux far side on a wlroots compositor or Hyprland from this build on (checked in Sway and Hyprland only; not verified elsewhere), a click in each window lands on its own screen there (each window's corners on its screen's corners; note the far side's scales and where its screens sit), and still does after moving or rescaling a screen there mid-session; on a Linux far side on GNOME, KDE or X, or on a build before it, the second window opens View only and its bar says that computer takes clicks over its first screen (the first window says so too when switched to screen 2) (turn View only off there and note where a click lands). (where: second computer)
      *2026-10-31, the Linux per-screen remap (no real second monitor): two windows of a throwaway pair on the laptop's loopback, into a headless Sway and a nested Hyprland with two outputs each (scale 1 side by side; 1.5 beside 1.25 with the second at -2048,-300; scale 2 above the first with Xwayland off; Hyprland 1 beside 1.33; Hyprland 1.5 beside 1.5 at -1280,-300 with Xwayland off), each run moving and rescaling the second output mid-session and clicking again: `wev` on each output saw 100 of 100 clicks (corners and middle of each window, both before and after the change) on that window's own output, the corners on its corner pixels; the live test asserts it. Owed: the same with real monitors, and the pen (a phone's stylus on one screen of such a computer goes through the same remap onto uinput's tablet, not checked).*
- [ ] Close the second window: the first goes on untouched, the far computer lists one session; open it again, then stop the first window: the second goes on. Quit Pocketdesk with both open and "Lock it when I close the window" on: the far computer locks once, after both stopped. (where: second computer)
- [ ] Open four windows, then a fifth from any bar: "At most 4 screen windows at once" shows and nothing else opens; the server's memory and the far computer's CPU with four views (counts only). (where: second computer)
- [ ] With "Hide what I do there" on in one window, ask it in the second window of the same computer: it says another window already hides it, and nothing changes there. (where: second computer)

## 239. The range review after 0.8.2

Built 2026-10-30. Fixes from the review of everything merged since 0.8.2: a computer this one shares its keyboard and mouse with is refused this computer's privacy mode, and so is any computer while they are away; unlocking the session here ends a computer's grab.

- [ ] Windows and the Linux laptop sharing the keyboard and mouse (Power on for the laptop on Windows' Devices page): at the laptop, open Windows' screen window and turn on "Hide what I do there", once with Windows' keyboard on the laptop and once with it home: both times the bar says it was refused (it shares its keyboard and mouse), and Windows' keys and clicks still work. With shared input off on Windows, the same ask is taken (keyboard blocked, ring shown); then Ctrl+Alt+Del, Lock, and unlock Windows (and again with Windows+L): within about a second of the unlock the grab ends and Windows' keyboard and mouse work. On the laptop as the far side (a grab from Windows' window, shared input off there): `loginctl lock-session`, then `loginctl unlock-session` over ssh, ends the grab only with a locker that sets the locked hint (note which: hyprlock, swaylock, GNOME); and unplugging and plugging the laptop's USB keyboard back in gives a keyboard that types while the grab holds. (where: second computer)
- [ ] Two computers paired both ways after this build (fresh pairing): the laptop's Devices page for Windows shows "Use the phone as a microphone" on. At Windows, Send my mic on with Control on: `pocketdesk_mic` appears on the laptop. Turn the window's View only on, then back off and Send my mic on again: no frames play on the laptop while view-only (counts of samples above silence only). With the switch off there, the bar says the laptop does not play this computer's microphone. (where: owner)
- [ ] Two windows on the laptop's two screens: copy a line in window 1, click window 2 and paste: the line pastes. With a window on the laptop and one on a third computer: copy in the laptop's window, click the other window and paste: the copy from the laptop arrives. (where: second computer)

## 240. Keys by position in a computer's screen window

Built 2026-10-30. The window's bar has **Keys by position** (while it controls that computer): every key, letters and digits too, goes as the evdev code of where it sits (egui's `physical_key`), with no text from this computer; kept per computer in `computers.json` (`keys_by_position`, asked with `computers_out/` `keys_by_position`), and `computer_view_scancodes` (off) in Settings → Other computers is the start for a computer never switched. Locking the pointer while keys go as text offers it once a window. Hosts: Windows presses each by its scancode (`KEYEVENTF_SCANCODE`; the keypad's Enter and slash and the Japanese keys were added); Linux uinput and the portal press the evdev code; an X11 desktop (enigo) now presses printing keys as their X keycode (evdev + 8) instead of a character looked up in its layout. Tested here: the table (every egui key placed once or unplaced on purpose, no place twice, every place a Windows scancode the host presses as itself), the X keycode rule, the window's keys and text by position and not, held keys let go on a switch, View only, focus loss and close (a test window, the relay a local socket), the offer, the per-computer choice and the setting. Not run: any key reaching a real computer (no input on the owner's box). Owed, with `wev`/`xev` or a key-test page on the far side and counts only:
- [ ] The Linux laptop viewing Windows, Keys by position on, Windows' layout US: in Notepad, the laptop's keys type as on Windows' own keyboard; switch Windows to French (AZERTY): the key labelled Q on the laptop types "a" there. Off again: typing gives what the laptop's keys say, whatever Windows' layout. (where: second computer)
- [ ] Windows viewing the laptop (Hyprland, uinput), Keys by position on: `wev` on the laptop shows each key's code as pressed at Windows (W is 17, the ISO key beside Shift 86 on a 105-key keyboard), Shift going down as pressed; holding W for a second shows one press and repeats, and one release. A game or `wev` sees WASD and Shift held together. (where: second computer)
- [ ] With W held, switch Keys by position off, Alt+Tab away, turn View only on, and close the window, each in turn: `wev` shows W let go each time, nothing stuck. The view reconnecting (stop the laptop's server for a moment) leaves nothing held either. (where: second computer)
- [ ] Lock the pointer with Keys by position off: the bar says "Games usually want Keys by position" with its buttons; free the pointer and click Turn on: it is on, and closing and opening the window for the same computer starts it on (another computer starts as Settings say). "Not now" in a fresh window: locking again does not offer it. (where: second computer)
- [ ] A Linux far side on X11 (enigo, no uinput) with a German layout: Keys by position on, the laptop's Y key types "z" there (by its place, as on uinput and Windows hosts). The phone's own keys on that desktop now go by place too: note what the phone's shortcut sheet's Ctrl+Z does there with a German or AZERTY layout (before this, enigo looked the letter up in the layout). (where: second computer)
- [ ] An input method here (Windows' Japanese IME, or Linux fcitx): note that it does not compose in the window in either mode (the picture asks for no input method), and that with Keys by position on, its keys go by place with nothing typed twice. (where: owner)
- [ ] Keys by position on, Windows far side with two layouts (Alt+Shift switches them): press Ctrl+Alt+Shift+M and Ctrl+Alt+Shift+S at the laptop: a key logger there sees only the first two modifiers pressed and let go, never the third (Alt+Shift alone does switch the layout there, as it should). In a game there: W held, then Ctrl (crouch), then Shift (run): all three are held at once. Ctrl held then C held: C is held as long as it is, not tapped at its release. On a Dvorak layout here, Ctrl and the key printed C copies there and nothing keeps repeating after it is let go. (where: second computer)
- [ ] A Japanese (JIS) or Brazilian (ABNT) keyboard at the laptop, Keys by position on, a Windows far side with that layout: the Ro, Yen, Henkan, Muhenkan and Katakana/Hiragana keys and the keypad's Enter and slash do there what they do on its own keyboard; with a US layout there, note what each does (the scancodes are written from Microsoft's table, not seen on a device). (where: second computer)

## 241. Remove a lost device from another of yours (remote revoke)

Built 2026-10-30. An owner device (a phone paired with the computer's own code, or a computer paired both ways) lists a computer's paired devices and removes one there: `kdeconnect.pocketdesk.remote_devices` and its answer, Settings → Other computers → "Devices there…" on the desktop, the computer card's "Devices on this computer" on the phone. Unit-tested only; the bridge .so with it was not built.

- [x] Rebuild the bridge from this tree and install; logcat shows no "No implementation found" for `nativeDevicesThere` or `nativeRemoveThere`. Pair the OPPO with a throwaway server's own code (Pair page, not "Someone else's"): `pocketdesk devices --json` there says `"owner": true` for it; a phone paired before this build says `false` until it pairs again. Checked 2026-10-31 on the OPPO, a throwaway on this Windows box (A) and one on the Linux laptop (B), input off on both: no "No implementation found" at all; the OPPO paired with A's own code is `"owner": true`.
- [x] On the OPPO, the throwaway computer's card → Devices on this computer: the list shows the OPPO first ("phone, this phone, connected") with no Remove, and each other device with Remove…; the answer names no address or key (logcat of the answer, counts only). Checked 2026-10-31: the OPPO first, "phone, this phone, connected", no Remove; B "computer, yours, connected" and seeded phones each with Remove…. The phone does not log the answer; its type (`ThereDevice`) carries id, name and flags only.
- [x] Pair a second device (a guest grant, `pocketdesk pair --grant 15m`, from a scripted client or a second phone) and Remove it from the OPPO: the dialog names it, Remove takes it off at once (`pocketdesk devices --json` no longer lists it), its open session and control connection end within a second, and the throwaway computer shows "<OPPO's name> removed <device> from this computer" once; `pocketdesk events` shows `device_removed` with `by` the OPPO's id. Partly checked 2026-10-31 with seeded trust-store entries (no scripted client): the dialog named the guest, it went at once, `device_removed` with `by` the OPPO's id, and A logged "A phone (<id>) removed <guest> from this computer" (the asker is named by this computer's rename only, as N3 rules). Not seen: an open session or control connection of the removed device ending (none existed), and the Windows toast. Checked 2026-10-31 (second batch, both throwaways on the Linux laptop) with a third throwaway computer (C) paired one way with A standing in for the second device, a view of A's screen open from C: the dialog named C, Remove took it off at once, A's session from C was gone within the second and A closed C's connection ("it was removed") 0.8 s later, C's link was refused on its next dial, A notified once "A phone (<id>) removed Dchk C from this computer" (read from a notify-send stand-in), and `device_removed` had `by` the OPPO's id.
- [x] Pair the OPPO as someone else's (the Pair page's "Someone else's") or with a guest grant: Devices on this computer says the computer lists and removes devices only for a device of yours, and nothing is removed. Checked 2026-10-31 (`pair --someone-else`): the sheet says it lists and removes only for a device of yours; nothing was removed.
- [x] On the throwaway computer, Settings, Other computers, "Let my devices remove others from afar" off: the OPPO's Devices on this computer says the owner turned it off, and nothing is removed; on again, it lists. Start a removal and close the sheet before the answer, then open it again: the list shows what is there now, never another ask's answer. Checked 2026-10-31 with `remote_revoke = false` in A's config (read live): "The computer's owner turned off removing devices from afar"; on again, Retry lists. A removal with the sheet closed before the answer: reopened, the list showed what was there, no stale line.
- [x] Six removals in a minute from the OPPO (pair throwaway ids with scripted clients): the sixth says too many and removes nothing; a minute later one goes. Checked 2026-10-31: five went in 49 s, the sixth said "Too many removals in a minute" and removed nothing; a minute later one went.
- [ ] Two computers paired both ways (Windows and the Linux laptop): at the laptop, Settings → Other computers → Windows → Devices there… lists Windows' devices, the laptop marked "this computer"; Remove… a throwaway device there: it goes from Windows' Devices page, and Windows notifies. Do it once with the laptop keeping the link and once with Windows keeping it (pair again from the other side). (where: second computer) Partly checked 2026-10-31 through B's `computers_out/` asks (what the desktop page sends), with B keeping the link: `devices_there` listed A's devices with B marked as the asker, `remove_there` took a seeded device off A (`removed: <name>`), and A logged "Dchk B (computer <id>) removed …". Not run: the desktop page itself, the Windows toast, and the direction with Windows keeping the link. 2026-10-31 second batch: the other direction too, A keeping the link (A pasted B's link): B's `devices_there` listed A's devices (B `you`, the phone yours, C a computer not yours), `remove_there` took C off A (`removed: Dchk C`) and A notified "Dchk B (computer <id>) removed Dchk C from this computer". Still not run: the desktop page itself (the headless app's Settings opened, but the headless compositor took no clicks to open Other computers).
- [ ] A computer paired one way (no "Mine" tick): its Other computers card has no Devices there…; a scripted `remote_devices` ask from it on its link is answered `refused: not_owner`. (where: second computer) Half checked 2026-10-31: C paired one way with A, a scripted `devices_there` ask from C answered `refused: not_owner` and A logged the refusal. Not seen: C's desktop card.
- [x] From the OPPO, remove the laptop (paired both ways) from Windows: the laptop's link to Windows ends, Windows forgets it under Other computers, the laptop's own list says Windows refused it. Pair them again both ways afterwards. (where: second computer) Checked 2026-10-31 (by a tap that landed on B's row): A forgot B at once, B's link said `refused` ("Another computer refused the link"); paired both ways again after.

## 242. One version across my devices

Built 2026-10-31. Each identity says the release its sender runs (`pocketdeskVersion`); the server keeps a paired device's in the trust store and a linked computer's in `computers.json`, the phone keeps each computer's per address, and both apps show it: the desktop's Devices page and Settings → Other computers ("runs 0.8.1, older than this one: update it", in the warning colour), and the phone's computer card on Home ("runs 0.8.1, older than this app: update it"). Each app's "Tell me when my devices run different versions" (on) turns the advice off and leaves the release shown. Unit, round-trip, kittest and JVM tests ran here; no phone or second computer was used. Owed, counts and screenshots kept in the scratchpad (they show names):
- [ ] The OPPO on this build with a throwaway server on this build: after a connection, the computer's card on Home says "runs <this release>" in the muted colour, and the server's `pocketdesk devices --json` lists the phone's `version` as the app's. Then the phone on 0.8.2 from F-Droid or a release APK: the card says nothing (the server on 0.8.2 sends no release), and a 0.8.2 phone against this build's server leaves the phone's `version` null. (where: here) Half checked 2026-10-31: A's card says "runs 0.8.2" in the muted colour and A's `devices --json` lists the phone's `version` 0.8.2. Not run: a 0.8.2 phone from F-Droid or a release APK (a differently signed APK needs an uninstall, which wipes the phone's pairings). 2026-10-31 second batch: this build's phone against a 0.8.2 throwaway (built from the tag on the laptop): the card shows no release line, and "runs 0.8.3" for the 0.8.3 throwaway. Still not run: a 0.8.2 phone.
- [ ] A throwaway server whose `pocketdeskVersion` differs from the phone's (a build from a commit with the workspace version raised, say 0.9.0): the card says "runs 0.9.0, newer than this app: update this app" in the tertiary colour; with Settings → Pairing's switch off it says "runs 0.9.0" only. Its Devices page lists the phone with "older than this one: update it" in the warning colour, and plainly with Settings → Phones' switch off. (where: here) Phone half checked 2026-10-31 against B built at 0.9.0: "runs 0.9.0, newer than this app: update this app" in the tertiary colour, "runs 0.9.0" alone with Settings → Pairing's switch off. B's `devices --json` lists the phone at 0.8.2; its desktop Devices page was not opened.
- [ ] Windows and the Linux laptop paired both ways, one on this build and one a release behind: each one's Settings → Other computers shows the other's release, with the advice on the newer one's row only pointing at the older; on the computer that dials the link it comes from `computers.json`, on the other from the trust store. (where: second computer) Data checked 2026-10-31 (A 0.8.2, B 0.9.0, B dials): B's `computers.json` `versions` has A at 0.8.2, A's trust store has B at 0.9.0. The desktop Settings rows were not opened.

## 243. The card menu, window chips and font scale (Android UX 2)

Built 2026-10-31. The computer card's menu is headed sections with its upkeep under Manage; a session's window chips cut long titles in the middle and show the whole title on a long-press; the background card's maker link ends its sentence; a debuggable build takes a font scale from `files/debug_font_scale`; a computer's last use is stamped as a session ends and for cast, camera and phone-sound sessions.

- [x] The card menu folded and with Manage open, every action reachable, Remove last; the background card with its link inline, and the link opens the maker's guide; Home and the menu at font scale 0.85 and 1.3 (through the debug file). Checked 2026-10-31 on the OPPO against a throwaway server, by screenshot.
- [x] A window chip with a long title is cut in its middle, and a long-press shows the whole title. Checked 2026-10-31 on the OPPO.
- [x] A screen session of a few minutes, then Exit: back on Home, the card says "Used just now", not the time it started. (where: OPPO + throwaway) Checked 2026-10-31: a 3-minute view-only session to A, then Exit: "Used just now", the stamp taken at the Exit.
- [x] Show camera, then Stop, with a computer whose card had no time: its card then says "Used just now"; the same for Show screen. (where: OPPO + throwaway) Partly checked 2026-10-31: a camera session to B stamps the card at Ready and again as it ends (ended with `pocketdesk kick`, as ColorOS folds the low-importance cast notification out of adb's reach). Found: the card kept its old text while Home stayed resumed (fixed in this PR: `HostStore.usedStamps`). Show screen not run. Checked 2026-10-31 (second batch) with both, each ended by the notification's Stop (reachable once the Silent group and then the notification are expanded): Show screen to A, "Used 26 min ago" before, "Used just now" after Stop; Show camera to A, "Used 1 min ago" after a minute running, "Used just now" after Stop. The card had a time before, not none.
- [ ] The same for "Play this phone's sound there" (it makes sound, so never in a script run). (where: by hand)
- [ ] TalkBack on the card menu: the two headings are read as headings, Manage as collapsed and then expanded; on a window chip, the whole title and the "Show the full title" action. (where: by hand)
- [x] The card menu in Spanish and Tamil at font scale 1.3. (where: OPPO) Checked 2026-10-31 (per-app locale, the debug font file): nothing cut, every action reachable, Remove last. Found: items that wrap ran into the next with no space between (fixed in this PR, re-checked in Tamil). Note: the Spanish menu mixes "equipo", "ordenador" and "computadora".

## 244. One pairing for all my devices: a computer introduces the phone

Built 2026-10-31. A phone paired with one computer's own code is offered the owner's other computers paired both ways and, after its owner taps Pair, is paired with one through the link between the two (`kdeconnect.pocketdesk.introduce`, `introduce_phone` and their answers; docs/protocol.md §2.8). Unit-tested only, with A, B and the phone's pairing run in one process; the bridge .so with it was not built.

- [x] Rebuild the bridge from this tree and install; logcat shows no "No implementation found" for `nativeIntroductions` or `nativeIntroduce`. Checked 2026-10-31: none.
- [x] Two throwaway servers paired both ways (Windows and the Linux laptop), input off on both. Pair the OPPO with the Windows throwaway's own code: Home then shows "Also pair with <laptop>?". Pair: the laptop's `pocketdesk devices --json` lists the OPPO with `"owner": true`, the laptop notifies "<Windows> added <phone> to this computer" once, `pocketdesk events` shows `device_introduced` with `by` the Windows throwaway's id, and a view-only session from the OPPO to the laptop opens. Counts only. (where: second computer) Mostly checked 2026-10-31: Home offered "Also pair with Dchk B?" (after the session that pairing opened was left); Pair: B lists the OPPO `"owner": true` with nothing A does not give it (input off), `device_introduced` with `by` A's id, and a view-only session to B opened. The laptop's firewall drops LAN connections except ssh, so the phone reached B through `adb reverse` and an ssh tunnel, with A's record of B's address set to 127.0.0.1 first. Not watched: B's "added" notification. Checked 2026-10-31 (second batch, both throwaways on the laptop, A and B on loopback with the phone through `adb reverse` and an ssh tunnel, B reached as 127.0.0.2): introduced from the card's menu, B notified once "Dchk A (computer <id>) added OPPO Reno8 5G to this computer" (read from a notify-send stand-in), `device_introduced` with `by` A's id, B lists the OPPO `"owner": true`.
- [x] Not now leaves the laptop untouched; the card's Manage → Pair with my other computers… offers it again; with the OPPO already paired with the laptop, it offers nothing. (where: second computer) Checked 2026-10-31. Note: once, after Not now on the offer Home made by itself, a second sheet said none was waiting. A phone whose card for B says "No longer paired" is offered nothing until that card is removed. 2026-10-31 second batch: a card that says "No longer paired" no longer hides that computer from the offer (fixed in this PR, re-checked on the OPPO: offered and paired, the card back to Paired).
- [x] The laptop's "Let my computers add my phones here" off: Pair says the other computer's owner turned it off, and nothing is added there; on again, it pairs. The phone's Settings line says how the last one went. (where: second computer) Checked 2026-10-31: the refusal named the switch, B gained nothing; on again it paired; Settings shows "Last: paired with Dchk B" in the switch's help.
- [x] The OPPO paired with the Windows throwaway as someone else's, or with a guest grant: the offer says only a phone paired with the computer's own code can be introduced, and the laptop gets nothing. A computer paired one way is never offered. (where: second computer) Half checked 2026-10-31 (`--someone-else`): "Only a phone paired with the computer's own code can be introduced", B's events unchanged. Not run: a computer paired one way. 2026-10-31 second batch: a computer (C) paired one way with A was never offered ("None of the computers Dchk A is paired with both ways is waiting"), while C stayed linked.
- [x] Unpair the introduced OPPO on the Windows throwaway (Devices → Unpair): within seconds of the link being up it is gone from the laptop too, the laptop notifying "<Windows> removed <phone> from this computer". With the laptop's "Let my devices remove others from afar" off, the Windows throwaway says the phone stays paired there. Pair the OPPO again with its own code afterwards. (where: second computer) Checked 2026-10-31: gone from B in 6 s, B notified once "Dchk A (computer <id>) removed OPPO … from this computer"; with B's `remote_revoke` off B kept it and A logged it kept (`reason="off"`) and raised "A phone stays paired elsewhere" (the toast itself not seen). Paired again after.
- [x] An older server on one side (the last release): the phone says the computer did not answer, and nothing is added. (where: second computer) Checked 2026-10-31 with the phone (this build) paired with a 0.8.2 throwaway's own code: Pair with my other computers… said "The computer did not answer. One with an older Pocketdesk cannot introduce this phone." and nothing was added anywhere; Devices on this computer said the same for listing. (0.8.2 cannot pair both ways, so an older computer on the far side of a link cannot be set up.)
- [x] On the laptop, turn Control off for the Windows throwaway on its Devices page, then introduce the OPPO: the OPPO's entry there has Control off. Unpair the Windows throwaway on the laptop: within seconds the laptop says the OPPO is no longer treated as yours, `pocketdesk devices --json` keeps it with `"owner": false`. (where: second computer) Partly checked 2026-10-31: input was off for A on B and for the phone on A, so B's entry for the phone had it off too (not a test of the narrowing alone). Unpairing A on B: `"owner": false` for the phone, kept, and "A phone is no longer treated as yours", which called A a phone (fixed in this PR: a listed computer is named a computer). Checked 2026-10-31 (second batch) for the narrowing alone: the phone allowed Control on A (never used: A had no display or uinput), A's Control off on B; introduced, B's entry for the phone has Control off. Unpaired both ways again: B kept the phone with `"owner": false` and said so once. Found: with A forgotten under Other computers before the unpair, that notice names A "A phone (<id>)" again (nothing left says it was a computer).
- [x] With the OPPO paired with the laptop through the Windows throwaway, its card for the laptop offers nothing under Pair with my other computers… (an introduced phone is not introduced onward). (where: second computer) Checked 2026-10-31: B's card says only a phone paired with the computer's own code can be introduced.

## 245. A second screen at the phone's shape on Hyprland

Built 2026-10-31. On Hyprland 0.56 a phone's screen is a headless output named `PD-<tag>-<n>` (the tag from the server's state folder), its rule set first with `eval hl.monitor({…, position = "auto-right"})`, then made with `output create headless` (it comes up at the rule's size) and removed with `output remove`; a server that starts removes its own tagged outputs that its record does not list.

- [x] Spike on the Linux laptop (Hyprland 0.56.2, one monitor), 2026-10-31: `output create headless` and `output remove` work over socket1 (not caught by hyprwm/Hyprland#16224); the output shows in `j/monitors`; `eval hl.monitor` sets its mode, which shows a frame later, and a rule set before `output create` is honoured at once; grim (screencopy) captured it at the asked size; a fixed position moved the laptop's own monitor (its rule is `auto`) and `auto-right` did not; the monitor list ended as it began.
- [x] `live_hyprland_screen_is_added_captured_and_removed` on the laptop, 2026-10-31, re-run on the final code (the rule set before `output create`, 8-digit tags, the time-limited socket): a 1080x2400 screen added through the plugin's answer, screencopy's first frame 1080x2400, asked again the same screen, removed, the monitor list back to the laptop's own.
- [x] A throwaway server started with an output of its tag left from a crash: it removed it within a second, logged it, and was listening a second later. Checked 2026-10-31 on the laptop, re-run on the final code (8-digit tag, start-up waiting at most 5 s for the sweep).
- [ ] From a phone on the laptop: "Add a screen for this phone" in the picker, the session switches to it and a window dragged onto it shows on the phone; the screen goes about 10 s after the phone leaves. (where: linux)
- [ ] A Hyprland whose config has a monitor rule for every output (`output = ""` with a fixed position): the phone's screen still lands right of the others. (where: linux)

## 246. Linux firewall: nftables and iptables, said at pairing

Built 2026-10-31. Diagnostics' Firewall row reads plain nftables and iptables rules too (the rules running with root, else the file their service loads), and the Pair page and Settings → Other computers say when the firewall shuts the control or stream port.
- [x] The laptop's own nftables rules, read without root: red, "nftables does not let phones in on 1716/tcp or 4716/udp or 1714-1764 (KDE Connect) or 5353/udp (mDNS) (read from /etc/nftables.conf: …)", with the `sudo nft 'insert rule inet filter input …'` lines; the Pair page's line says the same for 1716/tcp and 4716/udp. (where: linux)
      (2026-10-31 on the Linux laptop, the ignored live test `this_computers_firewall_is_read`, read-only: `nftables.service` enabled but inactive (a oneshot), the owner's own rules file. The same verdict from its `nft list ruleset` read with root.)
- [ ] The desktop app on the laptop: the Pair page (Phone and Computer) and Settings → Other computers show the firewall line, and it goes within 30 s of the ports being opened. (where: linux) Half checked 2026-10-31: the desktop app for a throwaway in a headless sway on the laptop, its Pair page's Phone tab: "This computer's firewall (nftables) does not let other devices in on 1736/tcp and 4736/udp, so pairing will time out…" (its own ports). Not seen: the Computer tab and Settings (no clicks in the headless rig), and the line going (the laptop's firewall is never changed).
- [x] Arch's stock `/etc/nftables.conf` loaded: the row names "Arch's stock rules, which let in ssh only". (where: linux) Checked 2026-10-31 without touching the laptop's firewall: the stock file from the cached nftables 1.1.7 package loaded into a throwaway network namespace, its `nft list ruleset` judged by the ignored live test (`POCKETDESK_NFT_RULESET`): "nftables (Arch's stock rules, which let in ssh only) does not let phones in…", the Pair page's line naming them too. The laptop's own `/etc/nftables.conf` is modified (pacman says so) and is rightly not called stock.
- [x] The hint's `nft insert` lines run by hand: the row turns green and a phone pairs. (where: linux) (2026-12-27, a network namespace on a test machine, default drop: a stand-in phone's pairing timed out, and paired and connected after the two lines; the row turned green.)
- [x] iptables (`iptables.service` with a DROP policy): the row is red with the `iptables -I INPUT` lines. (where: linux) (2026-12-27, a network namespace on a test machine, without root: red with those lines, read from the rules file, and the lines opened both ports.)
## 247. Shared input A: the receiving end, measured end to end

Built 2026-10-31. `share-test` stamps each key and move as the script captures it and prints each stage end to end at p50, p95, p99 and the most (captured to the link, the network one way, off the link to injected), with how many moves were injected. The computer driven no longer waits on a file read before injecting (the settings, each computer's standing and the status are read and written in the background), injects only the newest of moves queued behind each other, writes each uinput frame in one `write(2)` with one SYN_REPORT, keeps the X11 display size, and takes a click's last move on the stream ahead of the click.

- [x] Two throwaway servers on the Linux laptop's loopback, the receiver injecting into a headless sway (its virtual pointer, and its Xwayland through enigo), `share-test --keys 500 --moves 2000`, before and after each change (2026-10-31; numbers in the status history).
- [ ] Windows driving the Linux laptop for real (the owner's mouse and keyboard, not the script): `share-test --keys 500 --moves 2000` from Windows to the laptop, before and after this build, and a feel check that the pointer keeps up and clicks land where it is. (where: second computer)
- [ ] The uinput path on a Linux computer where `/dev/uinput` is writable: the same run, the receiver's write calls per move a quarter of before. (where: linux)

## 248. Software encoding through OpenH264 on stock Fedora

Built 2026-10-31. The sidecar's software rung, reached by an explicit Software config and by the default Auto config when no hardware encoder runs, takes libx264, else libopenh264 (after a one-frame encode, at most 5 s, proves it is not Fedora's `noopenh264` stub), else fails saying what to install. `ffmpeg -hide_banner -encoders` is remembered for 10 minutes or until the binary changes; the libopenh264 check for an hour if it passed, 5 minutes if it failed. OpenH264 runs as Constrained Baseline, bitrate rate control, `-g` at two seconds, frame skipping off. `pocketdesk capabilities` names the software encoder; a session on it records `ffmpeg-sidecar-openh264`.
- [x] Fedora 44's `ffmpeg-free` 8.1.3 (a throwaway `systemd-nspawn` container on the Linux laptop, no GPU bound in) with the `noopenh264` stub: `pocketdesk capabilities` says "none: the system ffmpeg lists libopenh264 but cannot open it (…sudo dnf install openh264…)". (where: linux)
      (2026-10-31, the tarball-style build: `pocketdesk-server --no-default-features`.)
- [x] The same container after `dnf install openh264`, all on the default Auto config except the bench: the ignored live test `openh264_sidecar_encodes_frames_a_phone_decodes` opens the default config through `VideoEncoder::new`, lands on `ffmpeg-sidecar-openh264`, and ffprobe reads its 60 frames back as Constrained Baseline H.264, every access unit decoded; the real streaming server's session on the test pattern (`computer_view_real_session`, `StreamingConfig::default()`) delivered 60 frames at 640x360, its ffmpeg calls (logged by a wrapper) being the NVENC check, the libopenh264 check and the sidecar on `libopenh264 -profile:v constrained_baseline -rc_mode bitrate -b:v 8000000 -maxrate 8000000 -g 120 -allow_skip_frames 0`; `capabilities` says libopenh264; `pocketdesk bench --target software --frames 60` (the bench pins its rung, it has no Auto) records `ffmpeg-sidecar-openh264`, 1280x720 at 5 Mbit/s, p50 9 ms, 1.25 MB for 2 s, no frame without a packet. (where: linux)
- [ ] A phone session against the tarball's server on a real stock Fedora machine with no working hardware encoder and `ffmpeg-free` plus `openh264`: the picture appears and stays, Diagnostics' last session names `ffmpeg-sidecar-openh264`, and the picture quality at the default bitrate is acceptable. (where: linux)
- [ ] install.sh on a fresh stock Fedora: it lists `ffmpeg-free` and `openh264` and, once they are installed, `pocketdesk capabilities` names libopenh264; with `fedora-cisco-openh264` disabled it says how to enable it and enables nothing. (where: linux)

## 249. Fine scrolling end to end

Built 2026-10-31. The wheel goes in 120ths of a notch (`wheel120`) from a computer's screen window (egui's touchpad deltas) and the phone's two-finger scroll, beside the whole notches an older computer reads; shared input sends fine turns to a computer that says it takes them. Each backend scrolls as finely as it can: uinput `REL_WHEEL_HI_RES`, wlroots a `continuous` source in pixels for a motion with parts of notches (whole notches as a wheel), KDE's portal pixels, Windows `WHEEL_DELTA` fractions; GNOME's portal and X11 whole notches added up (X11's turned the right way now). "Smooth scrolling" (on) in both apps' Settings.
- [x] Two throwaway servers on the Linux laptop's loopback, the second injecting into a headless sway (its virtual pointer), a `wev` filling its output: a whole notch up from a sender before fine scrolling gave source wheel, `axis` -15 and `value120` -120; four quarter notches down gave source continuous and `axis` 3.75 each, no `value120`; two half notches right continuous `axis` 7.5 each, no `value120` (the ignored live test `a_touchpads_fine_scroll_lands_in_120ths`). (where: linux)
      (2026-11-01, after review I1; a GTK4 window in the same sway read the notch as one wheel step and every fine turn as surface pixels: see the status history.)
- [ ] Firefox and a GTK app under Sway or Hyprland without uinput: a slow two-finger scroll moves the page about as far as the same scroll on a laptop's own touchpad, with no jump at notch boundaries. (where: linux)
      (2026-12-28, Chromium in a throwaway Sway: a notch 120 px, 40 turns of a twentieth or 8 of a quarter 360 px, down and up, none the wrong way; Firefox and a touchpad by hand are owed.)
- [x] X11 (an Xorg session without uinput, through XTEST): the wheel scrolls up and down the right way, a click a notch. (2026-12-27, a throwaway X11: up, down, left and right one event a notch, the three buttons at the place tapped.)
- [ ] KDE Plasma through the portal: a slow touchpad scroll from the window or the phone moves a few pixels at a time (`NotifyPointerAxis` pixels, 3.75 a quarter notch), the right way. (where: linux)
- [x] GNOME through the portal: a slow touchpad scroll still scrolls, a notch once the turns make one. (Headless 2026-11-01, by the probe into `wev`: four turns of a quarter notch made one `value120` 120 notch; a real touchpad by hand is owed.) (where: linux)
- [ ] uinput on a Linux computer where `/dev/uinput` is writable: `libinput debug-events` shows `v120` values below 120 for a slow scroll, and a mouse wheel's notch from an older phone app still scrolls one notch. (where: linux)
- [ ] Windows host: a slow two-finger scroll from the phone or another computer's window scrolls a browser page a little at a time (`SendInput` wheel data below 120). (where: second computer)
- [ ] The phone's trackpad: a slow two-finger scroll moves the page smoothly; with Settings' Smooth scrolling off it moves a notch at a time as before. (where: linux)
- [ ] Shared input between two computers on this build: a touchpad's slow scroll on the driving one scrolls finely on the other; with one on an older build, by notches. (where: second computer)

## 250. Approve with my phone: sudo, polkit and the lock screen

Built 2026-10-31. `pocketdesk-pam-ask` in PAM as `auth sufficient`: a request with a fresh nonce, bound to the computer's certificate, the service, the user, sudo's command and the time, put to the linked phones; a Yes is an ECDSA P-256 signature by the phone's Keystore key (fingerprint or screen lock per use), checked by the helper against the key root pinned in `/etc/pocketdesk/pam/<user>.json`. Off on both sides by default; nothing edits `/etc/pam.d`.
- [x] A throwaway `systemd-nspawn` container on the Linux laptop (Arch bootstrap, a test PAM service `pocketdesk-test` with the helper line then `pam_unix`, a pamtester-like `pam_authenticate` driver, and a stand-in for the server and the phone that signs with openssl): with the feature off, no pin, the server down, no phone linked, a PAM host (ssh), a lock screen with its switch off, user root (no pin) and a pin writable by its group, the helper gives up and the password prompt follows (each in under a second of its own; the rest of each run is pam_unix's 2 s delay after the wrong password); a signed Yes approves with no password prompt (602 ms, 500 of them the stand-in's own wait); a replayed signature, another key's and No each give the password prompt; no answer gives it after the 5 s wait; `--pin` as root writes `/etc/pocketdesk/pam/alice.json` root-owned `0644` and prints the key, and as alice is refused; the helper, root under PAM, read and wrote alice's state as alice and left no request behind. The helper links only glibc and libgcc. (2026-10-31; the OPPO has no screen lock, so no Keystore key could be made on it: the phone side is JVM-tested only.) (where: linux)
- [x] After the re-review, the same container again: `--pin-without-attestation` asks for the code the phone shows for its new key and pins nothing with no code typed or a wrong one, and pins with the right one (the last eight hex digits of the key's SHA-256, worked out separately from the phone's key); requests now name the pinned key, signed; every earlier case (the four wrong PAM lines, attested pin refused without a chain, no pin, off, server down, no phone, signed Yes, replay, another key, No, no answer, ssh, another user, polkit and lock screen both ways, root, the rate limit, a group-writable pin) behaves as before, and nothing is left in the state folder. (2026-11-01.) (where: linux)
- [x] After the security review, the same container again: every wrong PAM line (`--lines`, `--help`, `--test`, `--kind root`) fails to the password, also when the phone would say Yes; `--pin` refuses a phone whose answer has no attestation chain and pins nothing, and `--pin-without-attestation` pins the phone's own key with the warning and its whole fingerprint (the pinned key is the phone's); a request asked by another user (`PAM_RUSER`), polkit with its switch off and polkit asked by another user fall through, polkit with its switch on and its own user is approved; the fourth request in a row within a minute falls through at once; the phone is shown the real executable and arguments, the tty and the asking processes; the earlier cases (no pin, off, server down, no phone, signed Yes, replay, another key, No, no answer, ssh, lock screen both ways, root, group-writable pin) behave as before and nothing is left in the state folder. (2026-11-01. Key Attestation itself is checked against Google's real TEE sample chain in unit tests: the OPPO has no screen lock, so it cannot make an attested key.) (where: linux)
- [ ] A real fingerprint on the owner's phone approves `sudo true` on the owner's desk, and the phone shows sudo's command; No, no answer and a phone out of reach each give the password prompt (at once with no phone linked, after the wait otherwise). (where: owner)
- [ ] polkit on the owner's desk: a `pkexec true` (or a GUI admin prompt) with the line in `/etc/pam.d/polkit-1` is approved on the phone. (where: owner)
- [ ] The lock screen on the owner's desk (hyprlock): with "The lock screen too" on and the line in `/etc/pam.d/hyprlock`, the phone unlocks it; with the switch off, only the password does. (where: owner)
- [ ] Pinning on a real phone with Key Attestation: `sudo pocketdesk-pam-ask --pin <user>` asks the phone, the fingerprint makes an attested key, the phone says it replaces the current key and shows a code, root asks for that code and pins only when it is typed right, reports the key attested (TEE or StrongBox), and the old key keeps approving until a request names the new one. (where: owner)
- [ ] "Fingerprint only, not the PIN" on the phone: the prompt offers no PIN, and a fingerprint enrolled afterwards makes the phone say its key no longer works until it is made and pinned again. (where: owner)
- [ ] `sudo` over ssh to the owner's desk with "Only from this desk" on asks for the password at once, and the phone is not asked. (where: owner)

## 251. Shared input B: the driver loop, batched and kept light

Built 2026-10-31. The computer driving sends its moves at most every 2 ms with "Keep the connection quick" on (the newest kept, never a key, click or wheel turn), takes queued input in one turn with the rest on a timer, reads its files, settings, monitors, Hyprland and what is in front on threads of its own, sends a move with no allocation or link lookup, and at rest wakes at its next deadline (the receive loop once a second while nobody drives this computer).

- [x] The Linux driver loop through a scripted portal on the laptop (`driver_bench`), before and after each change (2026-10-31; numbers in the status history).
- [ ] Windows driving the Linux laptop for real with this build (its hook loop has the same changes and builds on CI only): a 1 kHz mouse keeps up and feels smooth, clicks and drags land where the pointer is, keys typed during a fast move arrive in order, and the gaming lock still takes the hooks out within about half a second of a game coming to the front. (where: second computer)
- [ ] The Linux portal driver for real (the owner's Hyprland driving another computer): the same feel check, and the edge still crosses after a screen is plugged in or rescaled. (where: second computer)
- [ ] A running server at rest with driving on: the `pd-shared*` threads wake about 7 times a second at home (`/proc/<pid>/task/*/status`), and its receive loop about once a second while nobody drives this computer. (where: linux)

## 252. The phone's camera as this computer's webcam (Linux)

Built 2026-11-01. "Use as a camera" on the Overview asks a phone with Webcam on; a tap on the phone's notification starts its camera in the cast service, and the computer publishes "Pocketdesk camera (<phone>)" as a PipeWire camera (NV12, YUY2) until the cast ends.
- [x] The node, its formats and its frames, on the Linux laptop against a private PipeWire: 90 of 90 pictures to an app taking NV12 only and one taking YUY2 only, the node gone when dropped and after a SIGKILL. (where: linux)
- [x] The OPPO's back camera through the ask and a tap, at 1280x720 30 fps: 593 pictures in 20 s as NV12 and 292 in 10 s as YUY2; with the screen off 5,345 in 180 s (ColorOS does not stop it); a kick takes the node and the phone's notification away within 4 s; with the setting off the ask is dropped. (where: here)
      (2026-11-01, a laptop throwaway on a private PipeWire, counts only.)
- [x] Turning the phone's Webcam permission off, and then the phone's own switch, each end a running camera: the node and the phone's notification gone within about a second. (where: here)
      (2026-11-01, PR #604 review round, counts only.)
- [ ] "Offer phones as a camera" turned off and "Stop camera" on the Overview each end a running camera, and the "in use" notification shows plainly (default importance, silent) on the phone. (where: linux) Partly checked 2026-11-01 (the OPPO, a laptop throwaway on a private PipeWire, counts only): with the setting turned off the running camera ended and the node was gone in 0.7 s, the phone's "in use" notification with it; the Overview's Stop camera, as its seam (a device kick, what `end_sessions_of` writes), took the node away in 0.6 s and the notification too; the notification's channel is of default importance (3) with no sound and no vibration. The desktop button itself was not clicked.
- [ ] Stop on the phone's "Your camera is in use" notification ends the cast and the node goes. (where: here) Partly checked 2026-11-01: the Stop action could not be reached by the script: ColorOS's shade shows the notification as a one-line row inside Pocketdesk's group, without its buttons (also with only two Pocketdesk notifications left), and `CastService` is not exported, so adb cannot fire the action's own intent. Nothing else was learned; Stop by hand on the phone is still owed.
- [ ] A real video call on the owner's desk: Firefox (and Zoom or Meet in the browser) picks "Pocketdesk camera (<phone>)" in its camera list, the other side sees the phone's picture, and it stops when the phone's notification's Stop is pressed. (where: linux)
- [ ] OBS 30+ and GNOME Snapshot list and show the camera; `pw-v4l2` lets a V4L2-only app (e.g. `pw-v4l2 ffplay /dev/video0` or Cheese) open it. (where: linux) 2026-11-01: `pw-v4l2` is not installed on the laptop (and nothing was installed for it); not run. Half checked 2026-12-27 (a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: GStreamer lists and shows it, two programs at once, and `pw-v4l2 ffmpeg` opens it; OBS and Snapshot are left).
- [x] Front camera and 1080p at 24 fps from Settings: the phone's notification says so and the app's picture is 1920x1080. (where: linux) The OPPO, 2026-11-01 (counts only): with `phone_camera_lens = front`, `phone_camera_height = 1080` and `phone_camera_fps = 24` the phone's notification said "Tap to start the front camera at 1080p, 24 frames a second", the node was published at 1920x1080 and 24 fps, and an app taking NV12 got 165 pictures in 10 s, every one of 3,110,400 bytes (a whole 1920x1080 NV12 picture; the rate was 16.5 a second, below the 24 asked: the phone's own exposure or the road, not looked into). (where: linux)
- [ ] The ask refused: Webcam off in Devices (the button is greyed and says why), the phone's switch off (no notification), and the setting off (a camera cast from an older ask is closed with "does not offer phones as a camera"). (where: linux) Partly checked 2026-11-01 (the OPPO): the phone's switch off left no notification on the phone; the setting off dropped the ask ("does not offer phones as a camera", no notification) and ended a running camera ("phones are no longer offered as a camera", 0.7 s); Webcam off for the phone dropped the ask ("its permission is off", no notification). The Devices button's greying and its reason are desktop UI, not looked at.

## 253. Fit the screen to this window, on a Linux computer

Built 2026-11-01. A computer's screen window with "Fit the screen to this window" on (its bar, and Settings under Other computers; off by default, greyed for a Windows computer) asks the other computer for an extra headless screen of the size of its picture area in pixels (`ComputerAsk::View`'s `fit`; the host's `virtual_screen` `fit` and `remove` over the link or the connection; an output made as phones' second screens are, Sway or Hyprland 0.56), shows that screen, and asks again at the new size once a resize has held 500 ms, the same screen resized in place. Each window has a screen of its own within the four screens the host makes in all. It is an empty extra desktop: nothing is moved onto it. It is removed as the window closes, another screen is picked or the switch goes off; the host's start-up sweep and its sweeper stay the backstop.
- [x] A headless Sway 1.12 on the Linux laptop in a private runtime folder, two real throwaway servers on loopback (A paired to B, Input on for A), `server/tests/fit_screen_live.rs` (ignored): a window asked at 1280x720 and B's outputs gained one of 1280x720, the picture the stream said was 1920x1080 on the test pattern and 1280x720 with B's real output captured; a new ask at 1000x600 resized that same output (one extra output still, the picture 1000x600); a second window got an output of its own (800x800); that window turned to a plain screen gave its output up; stopping the other window left B's outputs as they were. (2026-11-01.) (where: linux)
- [x] The same test in a nested Hyprland 0.56.2 (a Lua config; `eval` needs it) in the laptop's session, as a window of it: the same sizes, the output named `PD-<tag>-<n>`, the same resize in place, the real output captured at the fitted size, B's outputs as they were at the end. (2026-11-01.) (where: linux)
- [x] Unit tests: the host's `fit` (made, resized in place, the same size left alone, clamped, a refused resize said and the screen kept, a window each within the shared limit, removal by window), Hyprland's resize by a rule again (and never a name that is not this server's), the answer's `id` and the gate that hears an answer before the Input permission, the asker's waits (link not up yet, no answer, answers matched by `id`, by computer), the relay with a computer that cannot be asked (the view shows the screen asked for and says why), the window's ask held for its first measure, its debounce, the switch and a picked screen, the saved setting.
- [ ] The desktop app on Windows with a window onto the laptop's real Hyprland session (the laptop paired from it, Input on): the bar's switch turns on, a new screen of the window's size appears in the laptop's `hyprctl monitors`, the picture follows a drag of the window's edge about half a second after it stops, and closing the window removes the screen (`hyprctl monitors` as before). (where: owner)
- [ ] The same on a laptop with a real second monitor, and with two windows fitted (two `PD-` screens) while one is resized: the other's place does not move onto the laptop's own monitors (Hyprland's `auto-right` is set again for the resized one). (where: owner)
- [ ] A Windows computer as the other end: the window's switch is greyed with the reason once it says it runs Windows, and the switch turned on before that (Settings) is answered "only Sway and Hyprland" and shows the screen asked for. (where: second computer)
- [ ] A host with "Phones may add a screen" off, or with Input off for the asking computer, says why on the window and shows the screen asked for. (where: owner)
- [ ] A program started on the fitted screen by its own keys (the window drives the empty desktop: a workspace of it, a launcher) works as on any screen. (where: owner)

## 254. Unattended on GNOME (mutter's own D-Bus, no dialog)

Built 2026-11-01, off by default (`gnome_unattended`; Settings → Connection). On a GNOME session with it on, the capture makes the screen (and, where input is wanted, the keyboard and mouse) through `org.gnome.Mutter.ScreenCast` and `org.gnome.Mutter.RemoteDesktop`, as gnome-remote-desktop's headless mode does; if mutter's D-Bus is missing or refuses, the portal is used and the log says so once.
- [x] A throwaway Arch container on the Linux laptop running `gnome-shell --headless --wayland --virtual-monitor 1280x720` (gnome-shell and mutter 51, PipeWire, `wev`, GTK's fishbowl as the animated window), the `portal_live` probe with `PD_PORTAL_PROBE_MUTTER` set: the capture started with no dialog (0.0 s), BGRx 1280x720, 118 frames in 3 s of the fishbowl for the screen alone and 103 with input; GNOME's own screen-sharing indicator showed in the top bar of a snapshot of the stream; the cursor was not in the picture. (where: linux)
- [x] The same session's input into `wev`: a click at the asked spot (surface x, y 319.5, 439.2 of a window at 320, 136 for 0.5, 0.8 of the screen), left button down and up, `a` by evdev code and `a`, `b` by keysym; a wheel of three notches was three `axis_value120` of 120 (axis 10.0), one up -120, two sideways 120 each, and four fine turns of 30 one notch; `é` by keysym sent nothing (the layout was US). (where: linux)
      (2026-11-01, counts and coordinates only.)
- [x] The first-input race on a real session: a pointer move sent before an app has bound the seat's pointer is lost to that app until the next time the pointer enters it (seen with `wev` started before the session); check a click right after a session starts lands in a window the pointer was already over. (2026-12-27, a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: the race was real there too and is fixed, the first tap and the first key both land.)
- [ ] A real GNOME desk (Ubuntu 24.04 or newer, Fedora 41 or newer) with the switch on and no one at the desk: a paired phone starts a session with no dialog, the picture and a tap and a typed word arrive, the screen-sharing indicator shows while it runs and goes when the phone leaves, and nothing is left in `~/.local/state/pocketdesk` for it (no restore token). (where: linux) Half checked 2026-12-27 (a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: no dialog, the picture, taps and typed words arrive; a real desk is left).
- [x] The same with two monitors: `monitor_index` 1 records the second one (the logical monitor at its corner), and an absolute click lands on it. (2026-12-27, a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone on two screens.)
- [x] With the switch off the capture goes through the portal, and on Sway with it on through the compositor's own screencopy, as before (no mutter call in `busctl --user monitor org.gnome.Mutter.ScreenCast`). (2026-12-28, a throwaway GNOME and a throwaway Sway.)
- [ ] On KDE with the switch on the capture goes through the portal as before, with no mutter call. (where: linux)
- [x] With `gnome-shell` stopped in the container (mutter's names gone) and the switch on: the log said once "Unattended GNOME capture through mutter did not start (… ServiceUnknown …): using the screen-sharing portal", and the portal path ran after it. (where: linux)
- [ ] An older GNOME whose mutter has the ScreenCast API but no `org.gnome.Mutter.RemoteDesktop` (or refuses it): the same single log line and the portal's dialog. (where: linux)
- [ ] The "Allow Remote Interaction" off case through the portal on a real GNOME: the server logs "Portal input not taken" once, and another computer's window onto this one (Settings → Other computers → Show its screen) goes view-only without a reconnect; the phone is no longer offered the pen. (where: second computer)
- [x] The desktop app's Settings → Connection shows "Unattended on GNOME" on Linux only, off by default, and a session started after turning it on takes the new path with no server restart. (where: linux) (2026-12-28, the app on a throwaway GNOME: off at first, turned on and saved there, and the next session was recorded through mutter with no server restart. That other systems leave it out is by the code alone.)

## 255. The phone's location for this computer's apps (GeoClue, Linux)

Built 2026-11-01. With "Location from my phone" on (desktop Settings → Phones, off) and "Give my computer my location" on the phone (off), GeoClue's network-NMEA source finds the computer's loopback source through Avahi; the computer asks the phone for one fix when an app wants a place (at most every ten minutes) and sends GGA and RMC. City (about 1 km) by default; exact needs the computer's setting and the phone's "Exact location". Print only counts and accuracies below, never a place.
- [x] The spike on the Linux laptop (GeoClue 2.8.2, Arch): `[network-nmea] enable=true` is the default and GeoClue browses `_nmea-0183._tcp` through Avahi, so avahi-daemon must run; it connects to the service's host name, not the resolved address, so a `.local` name (what an mDNS library announces) fails with "Error resolving" without nss-mdns, and a `*.localhost` name published to Avahi with a 127.0.0.1 address record on `lo` works. Every app needs a GeoClue agent in the session (the demo agent here). (where: linux)
- [x] `server/tests/phone_location_live.rs` (ignored) on the laptop with a stub phone giving a made-up fix and the real `where-am-i -a 8`: 7 updates in 14 s, all the made-up place, all described "GPS GGA+RMC"; and the loopback source refuses the laptop's own non-loopback address (1 of 1). (2026-11-01.) (where: linux)
- [x] Unit tests: the NMEA checksums (NMEA's own example sentence), coordinates and time, the peer check (own, loopback, IPv4-mapped, other), the refusal of a client the check turns away, the ten-minute and one-minute pacing, one shared ask for clients that come together, rounding to 0.01 degrees on the phone (Kotlin) and the computer, `Debug` that hides a place, an answer taken only from the phone asked and only once, a phone's own words never echoed.
- [ ] The OPPO for real: Settings "Give my computer my location" asks for location and turns on; with a throwaway server and `where-am-i -a 4` (city) the computer logs "fix sent, accuracy 1000 m" or more and `where-am-i` reports a place within about 1 km of the phone's true one (compare by distance only, never print either place); Activity shows "city location, accurate to N m". (where: here) Found, not fixed (2026-11-01, the OPPO, a throwaway on the laptop with avahi-daemon started for the run and a client run as the `geoclue` user standing in for GeoClue, which is not installed there; print nothing of any place): (1) The phone's answer never reaches the computer: `RustCore.sendPhonePacket(..., FIX, ...)` ends in the bridge's `send_phone_packet`, which refuses any type not in `PHONE_PACKETS` (`android/bridge/src/api.rs`), and `kdeconnect.pocketdesk.phone_location` (`phone_location::FIX`) is not in that list. So every answer, a fix or a refusal (`off`, `permission`, `background`, `unavailable`), fails on the phone (log "could not answer the computer's location ask") and the computer logs "no fix (the phone did not answer)" after the full 30 s. Fix: add `phone_location::FIX` to `PHONE_PACKETS` (the array's length changes to 18) and a test that every packet type the app sends is in the list. (2) Probably: a fix that does not come hangs the phone's answers for good. `fetch` cancels `getCurrentLocation` after 20 s, and cancelling a `LocationManagerCompat.getCurrentLocation` does not call its consumer, so `done` never runs and `inFlight` stays true: from then on `answer` returns silently at `if (!inFlight.compareAndSet(false, true)) return` (seen: after one ask with location services on and no fix to be had, three later asks over six minutes left no line in the phone's log, and the computer logged "no fix (the phone did not answer)" each time). Fix: finish with `done(null)` on the timeout path itself (and reset `inFlight` there), not through the consumer. Not run past these: no fix could be had (the phone has no SIM and was indoors), so "fix sent, accuracy N m" and "Activity shows city location" were not seen.
- [ ] The same with the computer on Exact and the phone's "Exact location" on (accuracy of tens of metres, GPS), and with only one of the two on (the phone still gives the city). (where: here) Not run 2026-11-01: blocked by the two bugs above (no answer reaches the computer, and no fix was to be had).
- [ ] The phone in the pocket with the screen off: with "Allow all the time" the ask is answered; without it the phone answers `background` and the computer logs "no fix" and tries again a minute later; with Pocketdesk open it is answered. (where: here) Partly checked 2026-11-01 (the phone's own decisions, from its log; the answers themselves did not arrive, see the first item): with "Give my computer my location" on, only the approximate-location permission (no "Allow all the time") and location services off, an ask with Pocketdesk not on screen was decided `background`; with Pocketdesk open the same ask was decided `unavailable`. A real fix with the screen off, and with "Allow all the time", was not seen.
- [ ] The switch off on the phone answers `off` at once (no wait of 30 s); location permission taken away in Android settings answers `permission`; location turned off for the phone answers `unavailable`. (where: here) Partly checked 2026-11-01: the switch off was decided `off` within 1.0 s of the computer's ask (the phone's log), and location services off was decided `unavailable` (Pocketdesk open); but neither answer reached the computer (the first item's bug 1), so the computer waited the full 30 s. `permission` was not tried: revoking a runtime permission by adb ends the app's process, and Pocketdesk's control service must not be cut off.
- [x] The computer's setting turned off while `where-am-i` runs: the source goes within about 5 s, Avahi no longer lists `_nmea-0183._tcp`, and turning it on again announces again; restarting avahi-daemon while on re-announces within about 5 s. (where: linux) On the laptop throwaway, 2026-11-01 (counts only; GeoClue and `where-am-i` not installed, so no client held the source): with the setting turned off the `_nmea-0183._tcp` listing went in 5 s and the loopback source's `::1` listener was gone; turned on again it was listed in 3 s; with avahi-daemon restarted while on it was listed again in 2 s at most. (where: linux)
- [ ] A real session on the owner's desk (GNOME or KDE): night light or the time zone panel takes the phone's city; the server's log and `events.jsonl` hold no coordinates (search them for the first digits of the phone's true latitude: none). (where: owner)
- [ ] Two computers of the owner's, both with the setting on: each asks only its own phone, and a computer the phone is not paired to gets no answer. (where: second computer)

## 256. A direct link (no shared network): this computer's own Wi-Fi, joined by the phone for Pocketdesk only

Built 2026-11-01 (Linux and Android; Windows is its own change). The Pair page's "Make a direct link" asks the server to make a volatile WPA2 hotspot through NetworkManager over D-Bus (a second virtual interface where the card and the server's privileges allow it, else it takes over the card, said first and only with the owner's yes); the code is the pairing link with `ws`/`wp` on the end; the phone joins with `WifiNetworkSpecifier` + `requestNetwork`, binds the process to the network it returns, pairs, and lets it go when the session ends. It turns off by itself after `direct_link_idle_minutes`, on server exit, and a left-over one is swept at start.
- [x] On the Linux laptop, read-only (`iw list`, `iw dev`, `cargo test -p pocketdesk-core --features local direct_link::tests::this_computer -- --ignored`): the card allows one managed interface and one access point at once, on one channel (`#channels <= 1`); the server has no `CAP_NET_ADMIN`, so the plan is "takes over the card" and "this computer's Wi-Fi will disconnect". Nothing was started, no interface added, no hotspot made. (where: linux) (2026-11-01, no names or addresses.)
- [ ] A throwaway server (not the laptop's own ssh Wi-Fi: a USB Wi-Fi adapter as the card, the built-in one keeping ssh) with a request left in `direct_link_out/` (or the Pair page's button): the hotspot comes up (`nmcli -t -f NAME,TYPE connection show --active` names "Pocketdesk direct link"; print nothing else), `direct_link.json` says `on` with an address, mode 0600, and `nmcli connection show` lists no saved "Pocketdesk direct link" (volatile). (where: linux)
- [ ] The second-interface road: the server run with `AmbientCapabilities=CAP_NET_ADMIN` on a card whose `iw list` allows AP and managed together: the plan is "second interface", `iw dev` shows `pdlink0` of type AP beside the card's managed interface on the same channel, the laptop's own connection never drops, and `iw dev pdlink0 del` has run when the link ends. (where: linux)
- [ ] The takes-over road, on the USB adapter only: the Pair page says "This computer's Wi-Fi will disconnect while the direct link is on" before the first click, and asks once more ("Disconnect Wi-Fi and make the link"); a request without `accept_takeover` is refused with a status of `failed` and nothing changes. (where: linux)
- [ ] The OPPO, in range, scanning the Pair page's code from a screenshot pushed by adb: Pocketdesk asks "Pair with the computer at 10.42.x.1?" with the direct-link note, Android's own prompt to join `pocketdesk-…` comes up once, the phone joins, pairs, and a session starts; a file moves both ways (counts and a checksum only), and a 30 s session counts frames. `dumpsys connectivity` meanwhile shows the phone's mobile data still the default network. (where: linux)
- [ ] The OPPO refusing Android's prompt (or the code scanned out of range): "The phone did not join the computer's Wi-Fi", nothing paired, nothing left bound, Cancel and back both leave. (where: linux)
- [ ] After the session ends, and after Cancel, the phone is back on its own Wi-Fi (`dumpsys connectivity | grep -c WifiNetworkSpecifier` is 0) and Pocketdesk's sockets are no longer bound. (where: linux)
- [ ] "Join computers' direct links" off on the phone: scanning a direct link says joining is turned off, joins nothing. (where: linux)
- [ ] The idle timer on a real link: with no phone it turns off after the setting (a 1-minute setting is enough), the Pair page counting down; with a phone connected it does not, and starts counting again once the phone leaves. (where: linux)
- [ ] The server stopped (`pocketdesk stop`) with a link on: the hotspot is gone at once; the server killed with `kill -9` and started again: the first start's log says it swept one, and no "Pocketdesk direct link" is left. (where: linux)
- [ ] A firewall on the computer (firewalld, then ufw with its default deny): the phone reaches 1716 and 4716 on the hotspot's address under firewalld's `nm-shared` zone, and what ufw needs is what the guide says. (where: linux)
- [ ] The Settings rows: "Offer a direct link" off hides the card and a running link goes off within 5 s; the band row's 5 GHz on a card that allows it makes a 5 GHz network, and on one that does not says why the link failed. (where: linux)

- [ ] The takeover's restore, on the USB adapter only: with the adapter joined to a network, make a link (taking over), then turn it off: the adapter's own connection is active again within seconds (`nmcli -t -f NAME,DEVICE connection show --active`, names not pasted), and the same after the server is stopped with a link on, and after a link that fails to come up (for example `dnsmasq` missing). (where: linux)
- [ ] The sweep is this folder's: with the main server's link on and a second throwaway server (its own state folder) started, the main link stays up and the throwaway sweeps nothing; with the main server killed and started again, its first start removes its own left-over link (and `pdlink0` if it made one) and restores the card's connection. (where: linux)
- [ ] The longest life: with a phone connected (so never idle), the link goes off at eight hours (a test build with the constant cut to a minute is enough). (where: linux)
- [ ] The OPPO opening a direct link from another app (an `adb shell am start -d "pocketdesk://pair?..."` link, not scanned): Pair first, then a second screen naming the Wi-Fi network and asking again; "Join the network and pair" is the only way on, and Cancel and back both leave with nothing joined. After `adb shell am kill` or a rotation mid-pairing, the restored link has no Wi-Fi keys. (where: linux)

## 257. A direct link on Windows: the Mobile Hotspot

Built 2026-11-01 (the Windows host of §256). The same Pair-page button asks the server to make the hotspot through `NetworkOperatorTetheringManager` (the internet connection's profile): it records the owner's own Mobile Hotspot (name, passphrase, band, on or off) in the owner-only owned record, sets a random `pocketdesk-` name and passphrase (band: 2.4 GHz for auto where the card has it), starts it, and finds this computer's address on the new network. Ending it (the button, idle, eight hours, the server stopping, the setting off) stops the hotspot and puts the owner's settings back (off stays off, on comes back on); a start after a kill puts back what the record names. Nothing was started on the owner's computer when it was built; every item below needs a Windows computer whose hotspot may be used. Unit tests (any system): the restore steps, the band choice, the address choice, the refusal words, the owned record's shape.
- [ ] Read-only, on a Windows computer (`cargo test -p pocketdesk-core --features local direct_link::tests::this_computer -- --ignored --nocapture`): "PLAN mode=SecondInterface" with an internet connection; with the network cable and Wi-Fi off, "NO PLAN: NoConnectionProfile" and the Pair page says Mobile Hotspot needs an internet connection; with the owner's own hotspot on, "NO PLAN: HotspotInUse". Print nothing but the plan or the reason. (where: owner)
- [ ] The Pair page's "Make a direct link" on a Windows computer with an internet connection and its own hotspot off: the status says `on` with an address in 192.168.137.0/24, Windows' Settings (Network & internet, Mobile hotspot) shows a name starting `pocketdesk-` and the hotspot on, and the Pair page shows the code. (where: owner)
- [ ] The owner's settings come back: note the hotspot's name, passphrase and band in Windows' Settings first (outside the repo, never pasted anywhere); after "Turn off" the hotspot is off and its name, passphrase and band are as they were; with the hotspot on first, a link is refused (HotspotInUse), and after turning it off in Settings, made, ended, and turned back on by hand, the settings are the owner's own. (where: owner)
- [ ] The OPPO scanning the Windows computer's code (a screenshot pushed by adb): Android asks once to join `pocketdesk-…`, the phone joins (WPA2: if Windows' hotspot is set to WPA3 only the phone cannot join, which the first run should report), pairs, and starts the session over it; `direct_link.json` says in use while the phone's session runs. (where: owner)
- [ ] The idle timer and the longest life on a real Windows link (a 1-minute idle setting is enough): with no phone it ends after the setting, the hotspot off and the owner's settings back; with a phone's session it stays on; and turning the hotspot off in Windows' Settings while a link is on is not noticed (a known gap: the page keeps showing the code until the idle time ends the link, and the owner's settings then go back). (where: owner)
- [ ] The server killed with a link on (`taskkill /F` on the server only, and only when the owner says so) and started again: its first start's log says it swept one, the hotspot is off, and the owner's settings are back. A record that could not be put back (the internet unplugged during the kill) stays and the next start retries it. (where: power)
- [ ] The band row: 5 GHz on a card that allows a hotspot on it makes a 5 GHz network; on one that does not, the link comes up on the card's own band and does not fail. A card that cannot host beside its own Wi-Fi connection (Windows drops the Wi-Fi uplink) is reported in the first run's words. (where: owner)
- [ ] A put-back that fails is retried: with a link on, unplug the internet and turn the link off (the owner's settings may not go back at once); the log says the hotspot was not fully put back, the record stays, and within a minute of the internet returning the settings are back and the record is gone. The hotspot does not come up with the link's name in the meantime. (where: owner)
- [ ] A hotspot still named `pocketdesk-…` (left by a killed server whose record was lost): "Make a direct link" says to give it a name of your own and starts nothing. (where: owner)
- [ ] The Pair page's card follows the server's plan, not the desktop's own look: with the internet unplugged the card says Mobile Hotspot needs a connection within about 30 s, and after plugging it in the button comes back within about 30 s; the desktop app itself never calls WinRT. (where: owner)
- [ ] The Settings rows on Windows: "Offer a direct link" off hides the card and a running link goes off within 5 s; the note names the Mobile Hotspot, not NetworkManager. (where: by hand)

## 258. Open any phone app from the computer (Phone apps page, Apps part 1)

Built 2026-11-01 over P2 (§194). The Phone apps page lists a linked phone's launcher apps as icons (a search, the apps opened from here first), opens one on the phone and shows the phone's screen in a window here; the icons go once by package and version; the phone says how an ask went (`opened`, `needs_screen`, `control_off`, `locked`, `asleep`, `off`, `not_listed`, `not_found`, `too_many`). No new permission: the list uses the launcher `<queries>` entry, never all packages. Checked by the unit and Rust tests (the packets, the icon cache, the refusals, the page's states, search and order) and `assembleDebug`/`lintDebug`; nothing yet on a phone. Run on the OPPO against a throwaway server, with the phone's own screen only (never anything of the owner's shown, and no sound):
- [x] The page lists the apps with their icons within a few seconds of opening, Pocketdesk itself left out; opening it again sends no icons (the phone's log says "0 of 0 app icons" or none), and after one app is updated (or its icon file deleted from the throwaway state folder) only that one comes. (where: OPPO) The OPPO, 2026-11-01, against a throwaway (the asks written as the desktop writes them, so the page itself, its look and its order, were not seen): an ask for the list gave 77 apps and 77 icons (sent in two packets, 40 and 37), Pocketdesk itself not among them and Settings among them; the same ask again: "0 of 0 app icons were sent" (the phone) and nothing in the computer's log of icons; with one icon file deleted from the state folder only that one came ("1 of 1"), and the folder had 77 again. (where: OPPO)
- [x] A click on an app with the control service on and a screen already shown (Show the screen from the phone's Cast first): the app is in front on the phone within a second or two, the screen window here comes up in front, and Android showed no consent question. (where: OPPO) The OPPO, 2026-11-01: with the phone's screen shown to the throwaway ("Show screen", the cast up), an open of Settings with `screen: true` was answered `opened` 1.3 s after the computer asked (the server's log), Settings was in front with the phone on its home screen, and no consent question was shown. The window here was not looked at. (where: OPPO)
- [ ] A click with no screen shown yet: the page says to tap the notification; the phone shows "Tap to show your screen and open …", its tap brings Android's one screen-capture question, and after Start the app opens and the window here shows it. A second app then opens with no question and no notification (the one consent serves the connection). With Android 14's "single app" choice picked in the question: what the window shows (the app chosen, not what is opened after) is noted, nothing depends on it. (where: OPPO) Partly checked 2026-11-01 (the OPPO): with no screen shown, the open was answered `needs_screen` and the phone posted "Tap to show your screen and open Settings"; its tap brought Android's one screen-capture question ("Start recording or casting with Pocketdesk?", Cancel and "Start now" only: ColorOS 14's question has no single-app choice, so that part has nothing to note), and after "Start now" Settings opened (`opened`); a second open (Calculator) then opened with no question and no notification. The window here was not looked at.
- [ ] The control service off: a click is answered `control_off`, the page says to turn on Pocketdesk control in Android's Accessibility settings, and nothing is asked of the phone's owner by itself. (where: OPPO) Partly checked 2026-11-01 (the OPPO, Pocketdesk control found off in Accessibility settings): an open asked of the phone was answered `control_off` at once. Found: beside it the phone also posted a "Tap to open: Settings" notification (the P2 fallback, `PhoneActions.open` for the plain, no-screen ask, for ten minutes) — by design in the code, but the item's "nothing is asked of the phone's owner by itself" is true only of dialogs, not of that notification; decide which the item means. The page's wording is desktop UI, not looked at.
- [ ] The phone locked (a secure lock) and asleep: "locked" and "unlock the phone once", then the same click works after the unlock. A swipe-only lock is dismissed by Hands-free (see section 259), not answered "locked". (where: OPPO) Partly checked 2026-11-01 (the OPPO has a swipe-only lock, no secure lock to try): asleep with the lock screen up, awake with the lock screen up, an open was answered `locked` both times (the swipe lock was not dismissed); after swiping it away the same open was `opened`. A secure lock and its "unlock the phone once" wording were not tried.
- [ ] "Let the computer open my apps" off on the phone: the page says the phone keeps its apps to itself and names the setting; turned on, "Ask again" lists them. A computer that is not the phone's own gets no word from it at all. (where: OPPO) Partly checked 2026-11-01 (the OPPO): with the switch off an ask for the list and an open were each answered `off`; turned on, the next ask for the list gave the 77 apps again. "A computer that is not the phone's own gets no word" needs a second computer and was not tried; the page's words are desktop UI.
- [ ] Whether a background start by the control service itself works on the OPPO (ColorOS 14) and, if it can, on a phone with Android 15 or 16: the app starts from the service's own context with the phone's screen on another app. If it only appears behind, the fallback (N3's opt-in) is the next thing to try. (where: other hardware) Partly checked 2026-11-01 on the OPPO (ColorOS 14, Android 14): yes — with Calculator in front and the cast shown, an open of Settings from the control service's own context brought Settings to the front (`opened`). Android 15 or 16 hardware was not available.
- [ ] The page by hand on Windows and on Linux: the search narrows as it is typed, "Opened from here" shows the last apps in the order opened, the phone's name picker with two phones, the layout in a narrow window, and Settings' "Show the Phone apps page" off takes the page out of the list. (where: by hand)

## 259. Hands-free apps: a paused share, the screen-sharing question accepted, a lock swiped away

Built 2026-11-01 over section 258 (the Phone apps page). The phone keeps the screen-share consent for ten minutes after the computer leaves (nothing captured, its notification up), and the same computer's next open resumes it with no new question; with the phone's "Accept screen sharing for my computers" on (off by default) the control service presses Android's own screen-sharing question; a lock with no secret behind it is swiped away and a screen that is off is woken for an open; a secure lock is never touched and is answered `locked_secure` (the page then names Extend Unlock / Smart Lock). The rules are JVM-tested (`CastPauseRuleTest`, `ConsentRuleTest`, `LockRuleTest`, `PhoneActionRuleTest`, `AppOpenRuleTest`); none of this has run on a device.

- [ ] Whether ColorOS 14 on the OPPO exposes the screen-sharing question's confirm button to the control service: with "Accept screen sharing for my computers" and "Let the computer open my apps" on and no cast running, a click on an app on the Phone apps page opens the app with no tap; the phone's log (`ConsentPress`) says "pressed after N looks" and nothing of the screen's words. If the question is hidden from accessibility or worded differently, the log says "not_found" and the page says "Tap needed on the phone": that is the expected fallback, and what the OPPO does goes in the results. (where: OPPO)
- [ ] The window-state event of the question names the activity Pocketdesk's intent names (`ConsentPress` presses nothing before it): the log shows "pressed" only after it; a second system dialog raised by another app at the same time is not pressed; a button whose words are not a known confirm word (set the phone to a language not in the list) is not pressed and the page says a tap is needed. (where: OPPO)
- [ ] The question was raised for the entire screen on Android 14 and later, with no one-app choice (the question has no chooser); and if the OEM's question has a chooser, entire screen was picked before Start, and a chooser reading as one app was never confirmed. (where: OPPO)
- [ ] Nothing else is ever pressed: with the opt-in on, open a second system dialog (a permission question) during the five seconds, and with no open asked at all, raise Android's screen-sharing question from another app; neither is touched, and with the opt-in off nothing is pressed even for an open. (where: OPPO)
- [ ] Pause and resume: show an app's screen, close the window on the computer, and the phone's notification says "Paused" with Stop and minutes left; the status bar still shows Android's own sharing indicator. Click an app again within ten minutes: the window comes back and the app opens with no question and no tap, and the encoder started again (the picture is live). A different computer's open (or a second pairing) gets a new question, and the old pause is gone. Stop ends it; after ten minutes it ends by itself; locking the phone ends it (Android stops the projection), and the next open then asks as before. (where: OPPO)
- [ ] The pause is kept only with the apps switch and the opt-in on and for the phone's own computer: turn either off while paused and the notification goes and the projection is given back within about two seconds (the status bar's sharing indicator goes); unpairing the computer does the same. Whether the OPPO also ends a paused projection when the phone locks (the guide and SECURITY do not rely on it). (where: OPPO)
- [ ] A swipe-only lock (set the lock to "Swipe" in Android's settings), screen off: an open from the Phone apps page wakes the screen, swipes the lock away and opens the app; the log (`KeyguardDismiss`) says "the lock screen was dismissed". With the lock set to a PIN: the page says the phone has a lock Pocketdesk never bypasses and names Extend Unlock / Smart Lock / Trusted devices, the phone stays locked, and the screen is not woken by the ask; a lock set to a PIN a moment after an open is asked is given up on within about 2.5 seconds. (where: OPPO)
- [ ] Extend Unlock: with a trusted device or place keeping the phone unlocked behind a lock screen that still shows, an open swipes it away and opens the app; with the trust gone (PIN needed), it is refused as above. (where: OPPO)
- [ ] The desktop pages by hand: "Tap needed on the phone" appears in the accent colour with the message, and "locked_secure" shows the Extend Unlock sentence, on Windows and on Linux. (where: by hand)

## 260. Phone folders kept on the computer, by themselves (Settings, Folders kept on my computer)

A phone folder picked with Android's folder picker is copied one way to the computer on a schedule: new and changed files only, resumable and whole-file checked, into `<root>/<phone>/<folder>/` on the computer, deletions never unless two switches say so, all of it under a size cap. Run each of these against a throwaway server (a fresh state and config folder, `kept_folders_root` inside it) with a generated test folder on the phone (a few dozen small files and one of about 200 MB, names made up); read counts and hashes only, never file names or contents. Everything here is unverified on a device.

- [ ] Add a folder: "Add a folder" opens Android's folder picker; no permission dialog about all files or storage appears, and the app lists the folder with "Not run yet". Adding the same folder twice makes one row. (where: OPPO)
- [ ] "Run now": the files land under `<root>/<phone>/<folder>/` with the same paths; the Files page's Kept folders row shows the same count and total bytes as the test folder, and a hash of each file there equals the phone's (generate the files from a seed so both sides can be recomputed). (where: OPPO)
- [ ] Run again with nothing changed: nothing is sent (no transfer notification stays in the shade, the phone's log says 0 sent). Change one file, add one, run: only those two go, the changed one replacing its older copy (no `(1)` copy), and its date is the phone's. (where: OPPO)
- [ ] Kill mid-file: with the 200 MB file part way (turn Wi-Fi off, or force-stop the app), then run again: the transfer continues from where it stopped (the server's log says "Continued ... from N of M bytes") and the final file's hash is the phone's. (where: OPPO)
- [ ] Mirror deletions off (the default): delete a file on the phone, run: it stays on the computer. With the phone's switch on and the computer's `kept_folders_allow_delete` off: it stays, and the Files page says one file was kept although deleted. With both on: it is deleted on the computer, and the folder it leaves empty goes too. (where: OPPO)
- [ ] The guards: with both switches on, hide the phone's storage from the app (revoke the folder's access in Android's settings) and run: nothing is deleted on the computer, and the row says the access is gone; remove 30 of 40 files at once, or empty the whole folder, and run: the deletions are held and the row says so; with the phone's guard bypassed by hand (a computer-side check: a run that names 5 of 6 files, sent by a stub), the computer refuses it and the Files page says so. (where: OPPO)
- [ ] An emptied file: empty one file on the phone (keep its name) and run: the computer's copy is emptied (size 0), not left with its old content, and a file that is empty on the phone from the start is made empty there. (where: OPPO)
- [ ] The size cap: set "Size cap for kept folders" to 1 GB and keep more than that: the run stops with the notice on the phone ("the computer's kept folders are full"), the Files page row shows the problem, and one desktop notification came, not one per file. Raising the cap and running again finishes it. (where: OPPO)
- [ ] The schedule: the job is queued with its constraints (`adb shell dumpsys jobscheduler` lists the app's WorkManager job needing an unmetered network and charging; with "Every few hours" the charging need goes); on mobile data with Wi-Fi off, nothing runs; plugged in on Wi-Fi it runs within the period, and on ColorOS 14 the transfer service's notification shows during the run and goes when it ends (or the run waits for the app to be opened or the notification listener's next look, which the log says). (where: OPPO)
- [ ] A phone that is not one of this computer's owner phones (a guest's pairing) is refused ("Kept folders take only the owner's own phones") and nothing is made on the computer. With "Phones may keep folders here" off, every run is refused with its reason on the phone. (where: OPPO)

## 261. Phone apps on the computer's Start menu, from notifications, and dropped files shared into the app in front

Built 2026-11-02 over sections 258 and 259. An app on the Phone apps page is pinned (right-click) to the Start menu (Windows) or the applications menu (Linux) as "<App> (phone)", with the app's icon, and its shortcut opens the app on the phone; a notification on the Notifications page opens its app; a file dropped on the phone's screen window is shared into the app in front when that app takes it. The pure parts are unit-tested (the arguments and their checks, the `.desktop` Exec quoting and the shortcut text, the `.ico`, the registry and Unpin, the pending-open watch, the notification key, the share's matching and verdict); the `.lnk` is written through the Windows shell and read back in CI's Windows job; nothing has run against a phone. Run against a throwaway server and the phone's own screen only, with made-up files (no sound):
- [ ] Windows: right-click an app, Pin to Start: "<App> (phone)" is in Start's All apps with the app's own icon (not Pocketdesk's), and its right-click offers Pin to taskbar. Click it with Pocketdesk running: the app opens on the phone and the phone's screen window comes up, and the Pocketdesk main window does not move; click it with Pocketdesk closed: Pocketdesk starts, then the same. Unpin on the page removes the shortcut and the icon file. A second pin of an app with the same name keeps the first. (where: by hand)
- [ ] Linux (KDE, GNOME, Hyprland with a launcher): Pin to the applications menu: the entry "<App> (phone)" shows in the launcher (after a moment on some desktops) with the icon; running it opens the app and the screen window. An app whose name has quotes, `$`, `%`, a backslash or a path separator pins and runs with the name as given and nothing else started (check the `.desktop` file by eye). Unpin removes `pocketdesk-phone-*.desktop` and the icon. (where: by hand)
- [ ] The pin with the phone away or the phone's switch off: the shortcut says why on the main window's notice line, never opening anything; with the apps list never fetched it says to open the Phone apps page once. After the phone app is restarted (its list is forgotten), the pinned shortcut still opens the app: the list is asked for again and the open follows once. (where: OPPO)
- [ ] A notification with a reply or button (a chat) on the Notifications page: "Open app on the phone" opens that chat app and brings up the screen window; with the phone off or unlinked the button is grey and says why; a notification of an app the phone does not list has no such button. (where: OPPO)
- [ ] Drop a PNG on the phone's screen window with a notes or messaging app in front: the file arrives, Android's share screen for that app opens (never sent by itself), and the window's line says "Shared ... into <App>". With an app in front that takes no images (a calculator): nothing opens, the file is in Downloads/Pocketdesk, and the line says so. With the launcher in front: "could not tell" and Downloads. Two files dropped at once: both go to Downloads, none is shared. (where: OPPO)
- [ ] The guards: "Let the computer open my apps" off, then the control service off, then a secure lock, then the screen shown to another computer only: each drop leaves the file in Downloads and the line names the reason; the foreground package is read once per drop (the phone's log names no package of any other window), and Pocketdesk's own screen in front is refused. Whether a share started from the service with another app in front appears on ColorOS 14 and Android 15 or 16, and whether Android's chooser fallback shows when the direct share is refused. (where: OPPO)
- [ ] Settings on both: "Offer to pin phone apps to Start or the applications menu" off removes the right-click menu and keeps made shortcuts working; "Share a dropped file into the phone's app in front" off sends dropped files as before. (where: by hand)
- [ ] A computer that is too old (a throwaway built from before this change): the phone says the computer cannot keep folders yet and sends nothing; no copies appear in that computer's Downloads. (where: other hardware)
- [ ] Names: a file named with a colon, a Windows device name (`NUL.txt`), a hidden file and a trailing-dot name on the phone are left out (the phone's log counts them) and the run goes on. A folder renamed on the phone keeps its place on the computer. (where: OPPO)
- [ ] Remove a folder in Settings: its row goes, the computer's copy stays, and Android no longer lists the folder in its granted folders for the app (`adb shell dumpsys package` shows no persisted grant for it) unless Folders the computer may open still shares it. (where: OPPO)
- [ ] The Files page's Kept folders section and the three Settings rows on the desktop (the folder box with Choose folder, the cap, the deletion switch) by hand on Windows and on Linux, light and dark, and in a narrow window; the Show in folder button opens the folder. (where: by hand)

## 262. A spare phone at home as the wake helper (Settings, Wake helper for this home)

An old phone on a charger at home sends the magic packet for the owner's other phones when they are away. Run each of these against a throwaway server on a computer that may sleep (never this Windows box or the laptop that carries the gates: they are not put to sleep), with the OPPO as the helper and a second phone, or the laptop's test client, as the one away. A packet capture prints only matched or not, never the hardware address (a listener that compares the payload to the expected magic packet and says yes or no, as `docs/development-setup.md` 3b describes).

- [ ] The switch: with "Wake helper for this home" off (the default) nothing listens (`adb shell dumpsys activity services dev.pocketdesk.android` lists no `WakeHelperService`, and the phone's iroh endpoint is not bound). Turn it on: a quiet notification "Waiting for a charger and Wi-Fi", or "Waking your computers for your other phones" when plugged in on Wi-Fi. (where: OPPO)
- [ ] Charger and Wi-Fi gate: unplug the helper: within a few seconds the notification says it is waiting and the log says "not listening" (the endpoint is closed: a wake asked now says the helper could not be reached); plug it in: it listens again. Turn Wi-Fi off with the charger on: same. On the battery for 30 minutes with the switch on, the app uses no measurable battery (no timer, no wake lock). (where: OPPO)
- [ ] Introduction: with the helper phone paired with the throwaway computer's own code and connected once while the computer is awake, the desktop's Settings, Wake shows "<phone> is this computer's wake helper" and the computer showed one notification "<phone> is now this computer's wake helper". A phone paired as a guest (a time-limited grant, or another owner's code) that sends the offer is not listed (the server's log says an offer from a phone that is not an owner phone was dropped). (where: second phone)
- [ ] Owner phones learn of it: another owner phone, connected once while the computer is awake, shows "Wake through my helper" in the computer's Wake settings with the helper's name (off by default); a guest phone shows "No wake helper yet". (where: second phone)
- [ ] The wake: the computer asleep (suspend it by hand on the throwaway machine), the owner phone on mobile data with "Wake through my helper" on: Wake sends the request, the computer wakes, and the helper's capture shows the magic packet matched the computer's own MAC (matched or not only). With the same phone at home on the same Wi-Fi, Wake sends the packet from the phone itself, as before. (where: away)
- [ ] The limit: two Wakes in a row work; a third within 30 seconds says "the helper was asked a moment ago: try again in half a minute", and one half a minute later works. (where: second phone)
- [ ] A stranger: a phone paired with nothing, or another owner's phone, dialing the helper by its key is closed (the helper's counts show a dropped request, no packet sent). A request line with a MAC in it sends nothing (the packet capture shows none). (where: other hardware)
- [ ] Revoking: remove an owner phone from the computer's Devices page: within a minute the helper's list drops it and that phone's Wake now fails ("the helper could not send it" or "could not be reached"); the packet capture shows nothing for it. (where: second phone)
- [ ] Removing: Remove on the desktop's Settings, Wake: the helper phone's switch goes off at its next link with the computer (within a minute) and a wake through it fails. It does not come back by itself: after 20 minutes it is still off. Turning the switch on again on the phone makes it the helper again. (where: OPPO)
- [ ] Another network: take the helper to a different Wi-Fi network (the computer elsewhere) and ask for a wake: the answer is that the helper could not send it, and the packet capture there shows nothing. A helper on a VPN-only network is told its duty is withdrawn: an owner phone revoked meanwhile can no longer ask once the helper hears it (within a minute). (where: away)
- [ ] A refused helper stops listening at once: remove it on the desktop while it is serving: within a minute the notification goes and the endpoint is closed (the log says "not listening"), and it sends no offer again. (where: OPPO)
- [ ] Unpairing the helper phone from the computer: it is no longer the computer's helper at the next check (the desktop's row says none) and its duty is gone. (where: OPPO)
- [ ] Survives: reboot the helper with the switch on and on the charger: the service starts after boot (Android may refuse a start from the background: it starts the next time the app is opened, and the notification says why it waits); on ColorOS 14 the helper keeps answering with the screen off for an hour on the charger. (where: OPPO)
- [ ] A helper whose relay changed (move the helper to another Wi-Fi network, with the computer awake): it offers again and the owner phone's next connection gets the new relay; an owner phone that has not connected since asks the old one and is told it could not be reached. (where: away)
- [ ] The words in Spanish and Tamil (Settings, the Wake settings dialog, the notification), and the desktop's Settings, Wake row, light and dark, in a narrow window, by hand on Windows and on Linux. (where: by hand)

## 263. Phone apps in windows of their own, several at once (Settings, Separate windows (Shizuku))

Built 2026-11-02 over sections 258 to 261. With Shizuku already running on the phone and the phone's "Separate windows (Shizuku)" on (off by default; the row is shown only while Shizuku runs), the Phone apps page, a pinned app and a notification's Open app open an app in a window of its own on the computer: Shizuku's helper process (shell identity) makes a display for it at the size the computer asked, the app is started on it, the display draws into a video encoder whose frames are one more stream of the phone's cast (window-tagged, up to four), and the computer's touch, wheel, Back and typing are injected into that display. The pure parts are unit-tested: the packets and the caps (Rust: window streams, control events, the pass rule, the relay's per-window files and viewers, the ask and its files, the mode choice; Kotlin: `WindowRuleTest`, `WindowInputTest`); the display, launch and injection code (reflection in a shell process) and the foreground service have never run. Needs the OPPO (CPH2359, ColorOS 14) with Shizuku installed and started by the owner (never install it or turn on wireless debugging from here: the owner does that), against a throwaway server, no sound, made-up apps only:

- [ ] Shizuku not running: the phone's Settings has no "Separate windows" row at all, and the computer's Phone apps page says apps open on the phone's screen; the Phone apps page opens an app as before. (where: OPPO)
- [ ] Shizuku running, switch off: the row is shown and off; the page still opens apps on the phone's screen. Turn it on: Shizuku's own permission dialog appears once and nothing else; after Allow the row says on; after Deny the switch stays off and nothing is asked again at once. (where: OPPO)
- [ ] Switch on, "Let the computer open my apps" on, phone unlocked: click an app on the Phone apps page: a window with the app's name opens on the computer, the app's picture in it, and the phone's own screen stays as it was (try with it off, and with another app in front); the log (`WindowCast`, `WindowHost`) names the display. Try Android 14 first, then a phone on 10 to 13 if one is at hand. (where: OPPO)
- [ ] Open a second, third and fourth app: four windows at once, each its own app and stream; a fifth says the phone already shows four and opens nowhere; closing one lets it open. The page says "N of 4 open". (where: OPPO)
- [ ] Touch, scroll, Back and typing in a window (a notes app, a browser with a made-up page): each reaches only that window's app, even with two windows open; Home and Recents are not offered; a letter outside the keyboard's map is skipped, not typed wrong. Watch only (the window's bar) stops input. (where: OPPO)
- [ ] Close a window on the computer: the app's display goes (the phone's `dumpsys display` no longer lists it) and the encoder stops within a second or two; the last window closing ends the phone's notification after a moment. Quit the desktop app with windows open: the phone closes them about 30 seconds later. (where: OPPO)
- [ ] Turn the switch off with windows open, then separately stop Shizuku, then turn off "Let the computer open my apps", then unpair: each gives every window back within a second and the computer's windows close. (where: OPPO)
- [ ] Lock rules: with a PIN lock on, an open for a window is refused like any open (the page says locked and to unlock or use Extend Unlock) and no display is made; after unlocking and opening a window, lock the phone: the window goes on. (where: OPPO)
- [ ] A foreground service start from the background: with Pocketdesk not in front and the screen off or on another app, a window ask starts the cast service; if Android refuses, the page falls back to opening the app on the phone's screen (`windows_unavailable`) and the log says why. The notification says "Showing app windows on <computer>". (where: OPPO)
- [ ] A screen cast running at the same time (the phone's screen shown to the same computer): a window opens beside it and each has its own window here; stopping the screen cast keeps no window open unless the session is still up. With the screen shown to another computer, a window ask is answered `windows_unavailable`. (where: OPPO)
- [ ] An older computer (a throwaway built before this change) answers no such ask; a computer without the setting (`phone_app_windows` off in the desktop's Settings) opens apps on the phone's screen as before. (where: other hardware)
- [ ] The display flags: the display is neither public nor a presentation, so check on each Android at hand that `am start --display <id>` from the helper still launches another app on it (Android 14 first; on 10 to 12, where it may refuse a private display, the page then opens the app on the phone's screen and the log says the launch failed), and that the helper's touch, scroll, Back, Enter and Delete reach that app and no key outside those three is ever pressed. (where: OPPO)
- [ ] The deny-list: Settings, the package installer, the permission screens, Play Store, the Shizuku manager and Pocketdesk, asked for in a window from the Phone apps page, are not opened in a window (the page opens them on the phone's screen under the usual rules, or says so); in a session of windows alone a screen-control batch from the computer does nothing to the phone's screen. (where: OPPO)
- [ ] The Phone apps page's line about how apps open, and Settings, "Open phone apps in windows of their own", by hand on Windows and on Linux, light and dark, and in a narrow window; the window's title, its Back-only bar and its control hint; the viewer windows in a Wayland session. (where: by hand)

## 264. Wear OS tile, complication and list (Settings, Watch controls; `android/wear`)

Built 2026-11-02 (item 9 of next-plan-3). A Wear OS watch pairs with the phone app over Bluetooth, with no Google Play services, and has a tile (wake, ring the phone, play/pause, next, a question's No, Deck), a complication ("PD") and a short list (pairing, the deck's buttons, the questions). **No real watch has run any of it:** the JVM tests cover the wire, the session rules, the pairing and the tile's choices; every item below is owed on a watch. No Wear OS emulator image is installed on the development box, and none was downloaded.
- [x] The F-Droid check, here: the release watch APK's dex holds no `com.google.android.gms`, `firebase` or `play-services` (searched), and `:wear:dependencies` lists only `androidx.*`, Kotlin, `org.jetbrains.*`, `org.jspecify` and Guava's `listenablefuture`; the phone app gained only the `watchlink` module (no dependency) and two permissions (`BLUETOOTH` up to Android 11, `BLUETOOTH_CONNECT`). (where: here)
- [ ] **The one assumption the design rests on:** a secure RFCOMM socket from the watch to the phone's Pocketdesk service connects on a real Wear OS 3, 4 and 5 watch (a Pixel Watch and a Galaxy Watch, if both can be had). On the phone, Settings → Watch controls on, then on the watch Pair: the connect succeeds and the phone logs "a watch was paired" (no address). If `connect()` fails on a model ("read failed", "service discovery failed") note the model and Wear OS version: the fallback is an L2CAP channel (Android 10 and later) or a BLE GATT service behind the same `watchlink` frames, which only changes the socket in `PhoneLink` and `WatchLinkServer`. (where: other hardware)
- [ ] Pairing: Settings → Watch controls → Pair a watch, then on the watch Pocketdesk → the phone → six digits; typing them on the phone pairs ("Paired with ..."). A wrong code: the watch says "Not paired: the phone refused"; three wrong codes from the watch shut it out until the window is opened again. A second bonded device (earbuds, a car) that connects during the window and fails does not use up the watch's tries. Closing the dialog, or two minutes, closes it: a later watch connect gets nothing. With the window closed, a bonded device that connects is dropped at once. (where: other hardware)
- [ ] The permission: turning "Watch controls" on the first time shows Android's nearby-devices question once; declining leaves the switch off; the phone's Settings never asks for location. On the watch, Pocketdesk asks for the same once. (where: other hardware)
- [ ] The tile: add it on the watch; it shows the buttons the phone has on (and no Deck chip by default), the computer's name, and "Nothing is on in the phone's Watch controls" when every switch is off. Turning a switch off on the phone removes its chip the next time the tile is shown. (where: other hardware)
- [ ] Wake: with the laptop asleep by hand (never by Pocketdesk's tests), the tile's Wake wakes it as the phone's Wake tile does, and says "Sent"; with wake off for that computer it says why. (where: second computer)
- [ ] Ring: the tile's "Ring phone" makes the phone sound the alarm for 30 s with Stop on the phone; the notification says "Your watch is ringing this phone"; a second press within a minute says "Too soon, wait a moment". (where: by hand)
- [ ] Music: play/pause and next on the tile change the computer's player as the phone's music tile does; with Audio off for the phone on the computer the tile says the computer refused. (where: second computer)
- [ ] A question: with a `pocketdesk ask` waiting, the tile shows "No: ..." and the list shows its words; No on the watch answers No on the computer and takes the phone's notification away; with the watch's lock set it works unlocked and says "Unlock the watch first" when locked; with no watch lock it says "Set a watch lock to use this". (where: second computer)
- [ ] An "Approve with my phone" request (sudo): the list shows its command and "Yes needs your phone's fingerprint"; there is no Yes on the watch; No on the watch denies it; Yes on the phone still takes the fingerprint and signs. (where: other hardware)
- [ ] Deck: with Deck switched on the list shows the computer's buttons (at most eight) and a press runs it (a button the computer's own rules refuse says so); with it off the list shows none. Two presses within 1.5 s: the second says "Too soon". (where: second computer)
- [ ] The phone not near: switch the phone's Bluetooth off, or walk out of range: the tile says "The phone is not reachable" within about twelve seconds, and a wake pressed then does not go out when the phone comes back. Phone's Pocketdesk "Watch controls" off: the watch says the buttons are off or the phone is not reachable; "Forget" on the phone: the tile says "Pair with the phone first". (where: other hardware)
- [ ] The complication ("PD") opens the list from a watch face that offers it; it shows no live data and never refreshes. (where: other hardware)
- [ ] Battery and idle: with the setting on and the phone idle overnight, the tile still works in the morning and the phone's battery stats show no wake lock for Pocketdesk's Bluetooth service; the tile's own connect ends within the timeout and leaves no open socket on the phone (`adb shell dumpsys bluetooth_manager` shows none after a press). (where: other hardware)
- [ ] The size: the release watch APK is about 1 MB; note the installed size on a watch. (where: other hardware)

## 265. Keys to taps: a phone game played from the keyboard and mouse (Settings, Keymaps for phone apps)

Built 2026-11-02 (item 7 of next-plan-3) on section 263's windows. With the desktop's "Keymaps for phone apps" on (off by default), an app window has "Keys to taps" on its bar and an editor: keys that tap a point, a stick (WASD as one finger), a swipe, and an aim area the locked mouse drags; the keymap is saved per app on the computer. The phone's helper injects several fingers at once into the window's own display (section 263's Shizuku helper, one new call). Unit tests cover the keymap, its file, the key to finger state machine, the wire event and the finger set the phone builds; nothing here has run on a phone. Use a throwaway laptop server, a touch visualiser ("Pointer location" and "Show taps" in Developer options) and `adb exec-out screenrecord` frames, and a plain game or a drawing app (a test pattern with known points).

- [ ] Off by default: with the setting off an app window's bar has no "Keys to taps" and typing, touch and scroll work as in section 263; the phone's own screen window says nothing about keys. Turn the setting on: each app window's bar shows "Keys to taps" and the warning that some online games flag injected input; the phone's own screen window says keys to taps works in an app window only. (where: OPPO)
- [ ] A tap: Edit keys, Tap, click a point on the picture, press a key, Done, turn the keys on: holding the key shows one touch at that point in "Pointer location" and the app reacts as to a finger; letting go lifts it. The mark was drawn over the picture while editing and not afterwards. (where: OPPO)
- [ ] A stick: the Stick tool, WASD: W puts a finger down in the stick's middle and moves it up by its reach, W with D moves it on a diagonal of the same reach, letting go lifts it from where it was; opposite keys together leave the finger in the middle; the reach slider changes how far it goes. The stick is round on a tall phone window. (where: OPPO)
- [ ] A swipe: the Swipe tool, drag from a start to an end, a key: pressing it draws a swipe from the start to the end over the set time (a list scrolls by the right amount) and lifts at the end; pressing again meanwhile does nothing; the time slider changes its speed. (where: OPPO)
- [ ] Several fingers at once: hold W (stick), a tap key and the aim together: "Pointer location" shows three pointers at once, each moving on its own, and a drawing app or a map pinch (two taps either side of a point moving apart) responds as to a real multi-touch; releasing them in any order leaves nothing stuck. (where: OPPO)
- [ ] Aiming: with an Aim area, "Aim with the mouse" (and Ctrl+Alt+Shift+M) hides and locks the pointer to the window; moving the mouse drags one finger around the area (a camera in a 3D game or a map pans); still for a moment lifts it, moving again puts it down in the middle; running to the area's edge lifts and puts it down in the middle again; a mouse button mapped as a key taps; Ctrl+Alt+Shift+M again or Ctrl+Alt+Shift alone frees the pointer. Try a 1000 Hz mouse and a 144 Hz screen: no lag builds up and the phone logs no flood. (where: other hardware)
- [ ] Nothing stuck: with a key, the stick and the aim held, switch to another window (Alt+Tab), turn "Keys to taps" off, open the editor, turn control off, close the window, kill the desktop app: each lifts every finger within a moment (no touch stays in "Pointer location"); the helper's display going with the window ends them anyway. (where: OPPO)
- [ ] The injection stays on the window: with keys held in a window, the phone's own screen shows no touch of them (its own touches in "Show taps" are none), on every Android at hand (14 first; 10 to 13 owed as for section 263); two windows with two different keymaps play only their own app. (where: OPPO)
- [ ] Held fingers survive nothing: hold a mapped key, then pull the desktop's network cable or kill the desktop app, stop the control stream (stop the relay), turn the phone's "Separate windows" off, stop Shizuku, and just stay still with a key held for longer than two seconds (it stays down, kept by the half-second keep-alive in "Pointer location"): after a dropped stream, the switch off or two seconds of silence the touch is gone; with a helper killed (`kill` its process) the next open window works without a phantom touch. (where: OPPO)
- [ ] The limits: a desktop test loop sending 1000 finger downs a second to one window lets about 100 through a second (the rest are not seen in "Pointer location"), finger lifts of fingers that were down always arrive, no finger stays down afterwards, and ordinary aiming at 144 Hz is not cut. (where: OPPO)
- [ ] Without Shizuku nothing changes: with the phone's "Separate windows" off or Shizuku stopped, apps open on the phone's screen, its window shows no keys, and the bar says keys to taps works in an app window only; stopping Shizuku with keys held gives the windows back within a second and nothing stays down. (where: OPPO)
- [ ] The keymap file: one per app in the state folder under `keymaps/`, named `app.<package>.json` (a package such as `con.example` is `app.con.example.json`, a file from before the prefix is renamed as it is read); a second window of the same app opens with it; another app has its own; a file edited into something unsound (a key twice, Escape, a radius out of range, a name with a slash) or past 64 KiB is ignored and the editor starts empty; removing every binding removes the file. No keymap is in any log or sent to the phone. (where: by hand)
- [ ] The typing rule: with keys on, letters typed in the window go nowhere (not to the phone's text fields), Backspace and Enter and Escape (Back) still work when not mapped, and Ctrl+key shortcuts are not taken as keys. (where: OPPO)
- [ ] An older phone (a build before this change) with a keymap played: it ignores the finger batches and still takes touch and typing; the desktop does not break. (where: other hardware)
- [ ] The Settings row and the bar by hand on Windows and on Linux, light and dark, in a narrow window; the editor's list beside the picture, the markers' labels and the warning; the pointer lock on Windows (confined and recentred) and on a Wayland session (locked). The Settings page's snapshot (`settings_*.png`) shows only the top of the page: confirm by eye the Phones section row, as the snapshot test cannot run without a GPU here. (where: by hand)

## 266. The computer turns on the phone's hotspot (Settings, Let my computers turn on my hotspot; Overview, Use my phone's hotspot)

Built 2026-11-02 (the last item of next-plan-3) on section 263's Shizuku helper. With the phone's "Let my computers turn on my hotspot" on (off by default, shown only with Shizuku running, Android 11 or later), the computer's Overview shows "Use my phone's hotspot" and "Turn its hotspot off" for that phone. The ask carries only "on" or "off"; the helper starts Android's own Wi-Fi hotspot with the settings Android already holds (the tethering manager, hidden API, run as the shell), and stops it the same way or by one fixed `cmd wifi stop-softap`. **Nothing here has been run on a phone yet**, and the start call in particular is written from the platform's source: the first check is whether it starts at all, per Android version. Do not turn the phone's hotspot on, or install Shizuku, outside the owner's go. Each item below is owed.

- [ ] Off by default and quiet: with the switch off (or on a phone without Shizuku running) the phone's Settings shows no hotspot row (or the row off), the Overview shows no hotspot buttons for it, and an `hotspot_on` ask written by hand into `phone_actions_out/` is logged by the phone as "not done: OFF" and starts nothing. A phone on Android 10 or older shows no row. (where: here)
- [ ] Turning the switch on asks Shizuku's own dialog once; with Shizuku running and Pocketdesk allowed, notification access on, the row says "On" and, within a minute, the Overview shows both buttons for the phone (the phone's switches report says `hotspot` on with android true). Stopping Shizuku greys the buttons with the reason in a minute. (where: here)
- [ ] The first check, per Android: "Use my phone's hotspot" starts the phone's Wi-Fi hotspot within about 15 seconds with no tap and no screen on the phone, under its own saved name and password (the computer sent neither), Android shows its usual hotspot indicator, and the helper's log line says it started. Record the Android version and maker for each phone tried; if the helper logs "no tethering manager" or "did not start", record the exact line (the call may need another route on that Android). Android 11, 12, 13, 14 and 15 are each owed. (where: other hardware)
- [ ] The computer connects: another device or this computer joins the phone's network with its own saved password and has internet through the phone's mobile data (open a page, or `ping` an address by number). (where: here)
- [ ] Turning it off: "Turn its hotspot off" stops it within about 10 seconds and the indicator goes; the same with the switch off (an `off` ask is taken with the switch off); stopping the tethering manager's call by making it fail (the fallback) runs `/system/bin/cmd wifi stop-softap` only (see the helper's log), and nothing else. (where: here)
- [ ] The phone's own switch turned off while the computer's hotspot is on turns that hotspot off at once; a hotspot the owner turned on themselves is not turned off by the timer or by the switch. (where: here)
- [ ] The auto-off: with 15 minutes chosen (tap the row to change it; the values go round 15, 30, 60, 120, never), a hotspot the computer turned on is turned off by the phone about 15 minutes after the last ask to turn it on, a second ask meanwhile renews the time, and "never" leaves it on until asked, turned off, or the 4-hour cap. The phone's process killed in between (swipe the app away) still turns it off at the next tick after it restarts. (where: here)
- [ ] A locked phone with a PIN or fingerprint lock still turns the hotspot on and off when asked, with the screen off; nothing appears on the phone's screen but Android's own indicator. (where: here)
- [ ] The rate limit: nine asks (on and off together) in ten minutes: the first eight go, the ninth is logged "TOO_MANY" and does nothing; ten minutes later it goes again. (where: here)
- [ ] Only its own computer: another paired computer's `hotspot_on` (sent by hand) is logged "NOT_OWN" and does nothing, and a paired computer with "Screenshot, lock and open its apps" turned off in Devices on the computer cannot ask at all. (where: second computer)
- [ ] No other command: while turning it on and off, `ps` and logcat on the phone show no `cmd wifi start-softap`, no shell and no hotspot name or password anywhere in the helper's command lines; the computer's Activity and the phone's log never show the hotspot's name or password. (where: here)
- [ ] An older phone (a build before this) or an older computer: the computer shows no buttons for a phone that never reported `hotspot`; an older phone drops an `hotspot_on` ask it does not know and nothing breaks. (where: other hardware)
- [ ] Joining on Linux with NetworkManager: with "Join my phone's hotspot network" set to the phone's saved Wi-Fi name, "Use my phone's hotspot" says "Joining ..." and the computer joins it once it appears (the notice says "Joined"); with a name that is not saved here it says so and joins nothing and asks for no password; with the setting empty it only tells you to connect. No password prompt appears and none is stored by Pocketdesk. (where: linux)
- [ ] A stop that fails is never forgotten: with the computer's hotspot on, stop Shizuku and press "Turn its hotspot off" (or turn the phone's switch off): the hotspot stays on, nothing is cleared, the log says the stop did not go through and tries again about every 15 seconds; start Shizuku again and allow Pocketdesk: it goes off within about 15 seconds. (where: here)
- [ ] The hard cap: with "never" chosen for the auto-off, a hotspot the computer turned on goes off 4 hours after the first ask of that run, and asking again at 3 hours does not move it. (where: here)
- [ ] The asking computer gone: with the hotspot on, turn off the computer's Wi-Fi or stop its server for over 2 minutes: the phone turns the hotspot off (and not before 2 minutes); unpair the phone on the computer, or remove the computer on the phone: it goes off at once. (where: second computer)
- [ ] The owner's own hotspot: turn the hotspot on yourself in Android, then press "Use my phone's hotspot": nothing is started, and neither the timer, the cap nor the switch ever turns it off; only "Turn its hotspot off" from the computer ends it. A USB tether you started does not stop the hotspot from being started. (where: here)
- [ ] A helper that hangs: with Shizuku stopped half way (or its service unresponsive) an ask ends within about 45 seconds and the next ask works (nothing stays "busy"). (where: here)
- [ ] Two saved networks of one name on Linux: with the phone's name saved twice in NetworkManager, nothing is joined and the notice says so; with one, it is joined by UUID (`ps` while it joins shows `nmcli ... connection up uuid ...`, no name or password). (where: linux)
- [ ] The Settings rows by hand: the phone's switch, summary and auto-off row (light, dark, narrow, Spanish and Tamil), and the desktop's Phones row on Linux (the field limits at 32 characters; the row is not drawn on Windows). (where: here)

## 267. Input to picture on a real link (the latency probe, phase 0 of the window handoff)

Built 2026-11-02: `desktop/src/view_latency_live.rs` measures the time from a pointer move sent through the computer window's relay to the first decoded picture that shows it. The loopback baseline (both throwaway servers on the Arch laptop) is in `docs/status-history.md`; what is owed is the same number across a real link, which is what the window handoff's budget (p95 of 30 ms on 5 GHz Wi-Fi) is about.

- [ ] Across 5 GHz Wi-Fi: a throwaway server on one computer with `POCKETDESK_TEST_PATTERN=probe` (its trust entry for the viewing computer allows Input; a throwaway state folder), the other computer a viewer paired with it, then `PD_LIVE_A_STATE=<the viewer's state folder> PD_LIVE_B_ID=<the shown computer's id> cargo test -p pocketdesk-desktop input_to_picture_on_a_running_pair -- --ignored --nocapture` on the viewer: p50, p95 and max for H.264 and, with `PD_LIVE_HEVC=1`, HEVC, with no more than 2% misses; the numbers go in `docs/status-history.md` beside the loopback ones. Never against a server that shows a real screen. (where: second computer)
- [ ] Probe mode injects nothing: while that run goes, the pointer, windows and typing of the computer running the probe-mode server are not touched at all (watch it for the minute), and its log says "Latency probe: no input is injected". (where: second computer)

## 268. A still screen sends nothing to another computer's window (the window's stats, a still desktop)

Built 2026-11-02 (phase 1a of the window handoff, "ultra-low latency, low resource use"). The window that shows another computer's screen now says in its codec caps that it needs no idle repeats (`CODEC_CAP_NO_IDLE_REPEATS`, bit 1 of the `[0xFD,0x00]` byte), and the host's encode task drops the capture's once-a-second repeat of a still screen for it, before the encoder (a phone is unchanged). Changed frames, a keyframe asked for, and two settling repeats after each change still go. The Linux laptop was offline when it was built, so no live number exists yet: these items give the first.

- [ ] Before and after, numbers only: with a Windows computer as the host (a mostly still screen: nothing moving, the cursor left alone) and a Linux computer showing it in a window, once with a build from before this change on the host and once with one from after, read the window's stats (Ctrl+Alt+Shift+S) or the view relay's status for a minute of stillness each way: frames a second in and the bitrate. Record both pairs in the status history. After: within about 4 seconds of stillness the line reads "Frames: none (a still screen sends nothing)" with "Decode: idle" and "Pipe: idle", the bitrate near 0, and "Lost 0 \· late 0 \· dropped 0" stays 0; before: about 1 frame a second from the repeats (more only where something on the screen really moves). (where: second computer)
- [ ] A change shows at once: from the still state, move the mouse on the host or type into a text editor there; the window shows it with no more delay than before (compare against the old build's feel and the stats' delay), and a second later the picture is as sharp as the old build's (the two settling repeats let the encoder refine it); no blur stays on text typed and left alone. (where: second computer)
- [ ] A keyframe on a still screen: leave the host still for a minute, close the window and open it again (a rejoin asks for a keyframe), and press "Fit" or switch screens: the picture is back within about 2 seconds each time and never stays grey or empty. (where: second computer)
- [ ] The link is not taken for dead: leave a window on a still screen for 10 minutes: it does not say "Reconnecting", the host's log (`pocketdesk logs`) shows the session unbroken, and "Encoding task complete" at the end names `repeats_skipped` above 0. (where: second computer)
- [ ] The stats overlay on a still screen says the screen is at rest, not that frames are missing, and returns to the numbers ("Frames: 24 a second in, 24 shown") as soon as the host moves. (where: second computer)
- [ ] Both directions of the mix: a window from after this change on a host from before it still gets its repeats (about 1 frame a second on a still screen; nothing breaks), and a window from before on a host from after still works (it sends no bit, so repeats go on). (where: second computer)
- [ ] The switch: Settings → Other computers → "Send nothing while the other screen is still" (`computer_view_no_idle_repeats`, on) turned off, then a new window on the same still host: from the next view the stats read about 1 frame a second again ("Frames: 1 a second in", no "the screen is still") and `repeats_skipped` stays 0 in the host's "Encoding task complete"; turned on again, the next new window is quiet as above. The switch is read as each view dials, so an open window keeps what it started with. (where: second computer)
- [ ] The phone is unchanged: the OPPO against a throwaway server on a still screen still gets its frame every second (the phone's decoder reads 10 silent seconds as a dead link), a session that stays up for a minute, and the server's log says `no_idle_repeats=false` for it. (where: here)
- [ ] A Linux host on Hyprland or another wlroots desktop (screencopy's heartbeat), viewed from another computer: the same stillness numbers as the first item and a change shown at once. (where: linux)
- [ ] A keyframe on a still screen, with the FFmpeg sidecar encoder (a Windows host on its default NVENC, AMF, QSV or Media Foundation rung, not the opt-in `inproc-windows`): the sidecar cannot be told to emit a keyframe, so after one is asked for (the window's gap recovery, or a crop moved at the same size) the host keeps sending the capture's once-a-second repeats until its next scheduled keyframe goes out (the log's "Keyframe encoded" line), then they stop again ("Encoding task complete" names `repeats_skipped` above 0 for the whole run); the window never stays grey. (where: second computer)
- [ ] An encoder that holds frames, on a still screen: a Windows host on an AMD card (AMF holds one frame) and one on Media Foundation (holds several; the debug log's "holds N frame(s) until the next input" names the lag). At session start on a still desktop the first picture comes out (never a blank window), and after a change the last picture is whole and sharp, not the one before it: the repeats go on for about N + 2 more after a change, then stop. (where: second computer)
- [ ] Hyprland, a change the compositor did not report: Hyprland says "no damage" at once, so the capture's once-a-second copy is the only way some changes get out. Change the screen (type, play a video, drag a window) and let it rest: the window shows each new picture within about a second, none is dropped as a repeat, and a screen that then stays the same goes silent after the settling repeats. (where: linux)

## 269. VA-API encodes each frame as it comes (phase 1b of the window handoff: `async_depth` 1, a yield after each packet send)

Built 2026-11-02: the VA-API encoders, in-process and sidecar, keep one frame in flight instead of two, so a frame's packet is out when it is encoded and not at the next frame; the encode task yields to the transport task after sending a frame's packets. On the Arch laptop (Ice Lake Iris Plus, loopback, 1080p60) the input-to-picture median fell by about 9 ms (H.264) and 12 ms (HEVC) and the held frame is gone from the stage trace; the numbers are in `docs/status-history.md`. The encode is no longer overlapped with the next frame's copy and conversion, so the headroom at a high frame rate on a slow GPU is smaller; what is owed is other hardware and the phone.

- [ ] An AMD host with VA-API (Mesa radeonsi, `pocketdesk bench --target vaapi --frames 300` before and after, and the input-to-picture probe with `PD_LIVE_HEVC=1` too): the stage table's "enc: sent > packet out" near 0 and "frames in before its out" 0 for H.264 and HEVC, the encode call's p50 within the frame period at 1080p60 (the bench's p50 well under 16 ms), and no more dropped frames than before (the pictures count of the probe's run). Record the numbers in the status history. (where: linux)
- [ ] An Intel host newer than Ice Lake, and a slower one (an Atom or Celeron iGPU): the same at 1080p60 and at 1440p or 4K at 60, where the sum of the copy, conversion and encode may pass the frame period; if it does, the session's picture rate falls below the asked rate (the stats overlay's frames a second in). (where: linux)
- [ ] The phone on a real device is unchanged or better: the OPPO against a throwaway server on this laptop's VA-API encoder at 1080p60 and 1080p30, H.264 and HEVC (`allow_hevc`): a smooth picture for a minute, the HUD's delay no higher than before, no drop in the frames a second, a keyframe after a pause and a rejoin comes within about 2 seconds, and the server's log has no "ignored async_depth" warning. (where: here)
- [ ] A host whose FFmpeg lacks `async_depth` on the VA-API encoders (an older FFmpeg, or a vendor build without it): the open logs "ignored async_depth: it may hold a frame until the next" and the stream works as before. (where: linux)
- [ ] The sidecar VA-API rung (a host where the in-process VA-API open fails and the ladder falls to the sidecar, or a build without the `inproc` feature): the stream starts and the FFmpeg child accepts `-async_depth 1` with both `h264_vaapi` and `hevc_vaapi`. (where: linux)
- [ ] The other hardware rungs for a held frame, with the stage probe or a stopwatch on the host's side: NVENC in-process and sidecar on a Windows host (`delay 0`), AMF and QSV (`-async_depth 1`) and Media Foundation: the frame's packet comes out at its own frame, not the next (the debug log's "holds N frame(s) until the next input" absent). None of these can run on the laptop. (where: second computer)

## 270. Lending a window to another computer (the host side, phase 3a of the window handoff)

Built 2026-11-02: `server/src/lend_window.rs` and `server/src/sway_tree.rs`; the live test `server/tests/lend_window_live.rs` ran in a throwaway headless Sway and a Hyprland 0.56.2 nested in the Arch laptop's session (the results are in `docs/status-history.md`). There is no app UI yet: the ask is a `lend` / `return` of `kdeconnect.pocketdesk.virtual_screen` (`docs/protocol.md`), so these checks need the live test's way of asking, or the viewer of the next step.

- [ ] On a real desktop session: the Arch laptop's own Hyprland, "Let my computers borrow my windows" on in Settings, Other computers, a computer paired both ways with Input allowed asking for an unimportant window (a terminal): the window leaves the laptop's screen, its picture is on the asking computer at its size, and typing and clicking there reach it; returned, it is on its old workspace, tiled or floating as it was, and the extra screen is gone. (where: linux)
- [ ] The same on a real Sway session, with a window that has a title bar and border (the default `border normal`): put back with the same title bar, border and size. (where: linux)
- [ ] The switch off (the default): the same ask is answered that the computer does not lend its windows, and nothing moves; a phone and a computer paired one way are told only a computer paired both ways may. (where: linux)
- [ ] The borrowing computer's session, connection and link all gone (close its window, then stop its server): within a couple of seconds (the watcher's look a second; the 5-second sweeps are the backstop) the lent window is back and its screen gone. (where: linux)
- [ ] The server stopped (`pocketdesk stop`) with a window lent: the window is back on its workspace before the server exits. A server killed (`kill -9`) with one lent, then started again in the same compositor: the window is back and the extra screen gone at start. (where: linux)
- [ ] A browser (or any program that hides its toolbars when it is told it is full screen) lent on Hyprland keeps its toolbars: the program is not told it fills the screen. (where: linux)
- [ ] A window closed while lent has its empty screen removed within a couple of seconds, and the window list no longer shows the window. (where: linux)
- [ ] A tiled window lent from a workspace with others comes back to that workspace; it may not come back to its old slot among them (the limit the guide names). (where: linux)
- [ ] A window that will not go back stays lent and is retried: on a throwaway Sway or Hyprland make the compositor refuse the move back (a workspace name the record cannot use, or the compositor socket briefly unreachable), then ask `return`: the answer is an error, the window and its screen are still there, and once the compositor works again the next `return`, or the sweep after the borrower is gone, puts it back and takes the screen away. (where: linux)
- [x] An X11 (Xwayland) program's window on Sway lent and returned: its title and class are in the window list, and it moves and returns like a Wayland one. (2026-12-27, a throwaway headless Sway 1.9 and a stand-in phone (`borrow_resize_live` with `xterm`): named by title and class, lent, resized and back at its size.)

## 271. VA-API converts BGRA to NV12 on the card (phase 1c of the window handoff: `scale_vaapi`, no processor conversion)

Built 2026-11-02: the in-process VA-API encoder uploads the capture's BGRA bytes straight to a BGR0 VA surface and runs the VA-API video processor (FFmpeg's `scale_vaapi`) to NV12, so the processor does no per-pixel work and no longer copies the frame first; the old path (copy, `sws_scale`, upload of the NV12) stays as the fallback, taken once, with one warning, where the card's processor cannot build the graph, and with `POCKETDESK_VAAPI_CPU_CONVERT=1`. On the Arch laptop (Ice Lake Iris Plus, loopback, 1080p60) the numbers are in `docs/status-history.md`; this section is the other hardware and the phone. Zero-copy (importing the capture's DMA-BUF into the surface, which also skips the upload) is phase 2 and not built.

- [ ] An AMD host with VA-API (Mesa radeonsi): the encoder's open logs "colour conversion on the card" (not the "unavailable ... converting on the processor" warning); `pocketdesk bench --target vaapi --frames 300` with and without `POCKETDESK_VAAPI_CPU_CONVERT=1`: the card path's encode call p50 no higher, the CPU use of the server lower; the probe (`POCKETDESK_TEST_PATTERN=probe`, `POCKETDESK_LATENCY_TRACE`) shows "enc: upload to card" and "enc: BGRA > NV12 (card)" and no copy or processor-conversion rows. Colours as before: a picture of a colour test card (or the probe's pattern) next to the old path's, no shift in skin tones, greys or saturated reds and blues (the card path is asked for BT.601, limited range, as the processor path always produced). Record both in the status history. (where: linux)
- [ ] An Intel host newer than Ice Lake (Tiger Lake, Alder Lake, Arc) and an older or slower one (Skylake to Comet Lake, an Atom or Celeron iGPU): the same, at 1080p60, and at 1440p or 4K where the processor path could not keep the rate; on a very old driver (i965) the log may say the card's conversion is unavailable and the stream must still work on the processor path. (where: linux)
- [ ] A driver or FFmpeg that cannot do it: the open logs "conversion on the card unavailable (...); converting on the processor" once (later opens, for a resolution change or a new session, log it at debug only) and the stream works as before. Try an FFmpeg without `scale_vaapi` (a vendor build) or a VA-API driver without BGR0 surfaces. (where: linux)
- [ ] The phone on a real device: the OPPO against a throwaway server on this laptop's VA-API encoder at 1080p60 and 1080p30, H.264 and HEVC (`allow_hevc`): a smooth picture for a minute, colours as before (compare a known test picture on the phone's screen with the old build's), the HUD's delay no higher, and a keyframe after a pause and a rejoin within about 2 seconds. (where: here)
- [ ] A host with two GPUs (Intel and NVIDIA, as the laptop): the encoder opens on the render node whose driver has VA-API, and the card path works there; with `POCKETDESK_VAAPI_DEVICE` pointing at a node with no VA driver the open fails as before and the ladder goes on to the sidecar. (where: linux)
- [ ] A resolution change in a live session (the host's display changes mode, or the viewer asks for another size): the encoder is rebuilt at the new size and the picture continues on the card path, no restart of the session and no "does not hold" error in the log. (where: linux)

## 272. Borrowing a window of another computer (the viewing side, phase 3b of the window handoff)

Built 2026-11-02: the desktop app's Settings, Other computers, "Borrow a window..." (`desktop/src/computers_view.rs`, `desktop/src/computer_view.rs`), the viewer's server side (`server/src/borrow_window.rs`, `server/src/computer_view.rs`) and the host's follow-ups in `server/src/lend_window.rs` (`list`; the watcher that gives windows back when the switch goes off or the borrower goes, and removes the screen of a closed window). The live test `server/tests/lend_window_live.rs` ran in a throwaway headless Sway on the Arch laptop (`list`, then one absolute pointer move and click onto the lent screen landing on the window; the results are in `docs/status-history.md`). A headless Hyprland could not be run without a Hyprland inside the owner's session, so Hyprland is covered by fake-compositor unit tests only and its live checks are owed here.

- [ ] The Windows app against the Arch laptop's real session (Hyprland or Sway), a computer paired both ways with Input allowed and "Let my computers borrow my windows" on there: Borrow a window... lists the laptop's windows with their titles, Borrow on a terminal opens a window here titled with the terminal's title, its picture is the window's size, typing and clicking there reach the terminal, and closing the window puts the terminal back on its old workspace. (where: second computer)
- [ ] The same from a Linux desktop app (the laptop as viewer, its Sway as host in a second session or a second computer): a borrowed window, then a second one in a window of its own, then a fifth refused with "At most 4 screen windows at once". (where: second computer)
- [ ] The same on Hyprland 0.56 as the host (a headless Hyprland, or a real session): `list` names the windows, a click aimed at the lent screen lands on the window (the live test's check, which has only run on Sway). (where: linux)
- [ ] The host's switch turned off while a window is borrowed: it goes back within a couple of seconds, and the viewing window says the other computer closed that window or stopped lending. (where: second computer)
- [ ] The borrowing computer's link dropped (its network pulled, or its server stopped) with a window borrowed: the window is back on the host within a couple of seconds, not after a minute. (where: second computer)
- [ ] A borrowed window closed on the host (its program quit): its empty screen is removed within a couple of seconds and the viewing window ends with a note, never a frozen picture. (where: second computer)
- [ ] "Lock it when I close the window" on, a borrowed window closed: the other computer is not locked (only a screen window locks it). (where: second computer)
- [ ] A short network gap (the viewing computer's Wi-Fi off for about 10 s, then on) with a window borrowed: the view dims and reconnects and the window is still lent, not ended; the window is back after 60 s if the viewer stays gone, and the host lends it again if the viewer comes back after that. (where: second computer)
- [ ] A borrowed window's `return` lost (the link up but the packet not delivered, for instance the viewing server killed at the moment the window closes): within about a minute the host takes the window back without the viewer. (where: second computer)
- [ ] Two windows cannot borrow the same window: its Borrow is greyed in the picker once lent, and a second view asked for by the local API says it is already shown. (where: second computer)
- [ ] The app quit while the picker is open (or killed): the windows' titles are gone from the state folder's `computers.json` within a minute (and at the server's next start). (where: second computer)
- [ ] A borrowed window resized on the host (dragged, or its program resizing itself) keeps showing its first size: following the host's own resize is still later (its screen stays the size lent); following the viewer's window is section 278. (where: second computer)
- [ ] A window with a very long or odd title (emoji, right-to-left text) in the picker and in the viewing window's title bar: shown cut and without control characters, never garbled past the picker. (where: second computer)

## 278. A borrowed window takes the size of its window (resize follows the viewer, window handoff)

Built 2026-11-03. A window borrowed from another of the owner's computers ("Borrow a window...") is shown in a window here; when that window is resized, maximised or moved to a screen of another scale, the other computer sizes the real window, and the hidden screen it is on, to the window's picture area in pixels, so the picture stays sharp (a pixel to a pixel). The viewing window's picture area is measured in physical pixels each pass (`desktop/src/computer_view.rs`, `follow_borrow`; the rules are `view_fit::borrow_step`: steady for 200 ms, more than 2 pixels off what the window there has, one ask in flight), the ask is the same borrowed view with `fit` set to that size (`ComputerAsk::View`), the viewer's server puts it on `lend` as `width` and `height` (`server/src/borrow_window.rs`), and the host (`server/src/lend_window.rs`, `lend_sized`) gives the screen the new mode in place (`virtual_screen::resize_for_lend`: Sway `output <name> mode --custom`, Hyprland the monitor rule again over Lua `eval`) and the window follows (Sway `resize set` and `move absolute position`, Hyprland the compositor's full screen, set again if it did not fill). Settings, Other computers, "Borrowed windows take the size of their window here" (`borrowed_window_follows_size`, on by default, applies to an open window at once). While the new size is in transit the last picture is scaled to the window, undimmed. Unit tests cover the debounce and tolerance, the asks the window sends, the lend's size on the wire, the host's resize and follow against a fake compositor, the clamp, the refusals and the Sway and Lua command builders; the ignored live test `server/tests/borrow_resize_live.rs` ran in a throwaway headless Sway on the Arch laptop (see the status history for what it measured). Not run anywhere else:

- [ ] A real second computer (the Windows app or the laptop's Linux app as the viewer, a Sway or Hyprland host): borrow a window, drag the viewing window's edge, maximise it, restore it, and the real window on the host follows each time with the text sharp (look at small text 1:1), the old picture scaled and undimmed meanwhile with no black frame, and the new picture in a moment (say how long it took on the home network). (where: second computer)
- [ ] The viewing window moved between a 100 % and a 150 % or 200 % scale monitor: the host's window takes the new physical size (not the point size) and the picture is sharp on both. (where: owner)
- [ ] Hyprland 0.56 as the host (never started on the Arch laptop beside the owner's session): the lent window fills its resized screen at once through the compositor's full screen, and `hypr_refill` (out of full screen and in again) puts one right that did not; the index a session captures it by is still right after the output is placed right of the others again (`j/monitors`, then the next view's dial). (where: other hardware)
- [ ] A real program with a minimum size (a browser, a terminal with its own steps of a character cell): asked for a size smaller than it takes, the host's window ends larger than the screen or at its own steps, the viewing picture shows what is there (scaled, letterboxed) and nothing loops asking again. (where: second computer)
- [ ] The setting off with a window already borrowed: the open window stops following at once and keeps its size; turned back on, it follows the window's size again without reopening. (where: here)
- [ ] The host on an older Pocketdesk (it ignores `width` and `height`): the borrowed window keeps its size, the viewing picture is scaled, and after two asks nothing is asked again for that view (a reconnect carries no size). (where: second computer)
- [ ] A short network gap or a drop while a resize is in flight: the view dials again, the host's screen keeps the last size asked, and the window there is not left at a size that does not match its screen. (where: second computer)
- [ ] A resize the host cannot do (Hyprland refuses the monitor rule, or the mode takes more than 2 s to show): the borrowed view stays up at the size it had, the window is not returned, a later resize is tried again, and the loan's capture index is right after it (the window is still there a minute later). (where: other hardware)
- [ ] The viewer's server cannot reach the host just as a resize is asked (the link dropped for a moment): the view does not end; it tries again on the reconnect backoff and the window comes back at the new size. (where: second computer)
- [ ] The pointer locked, or the mic sent, in a borrowed window that is then resized (a tiling window manager, a keyboard shortcut): the lock stays and the mic carries on across the redial, with no click and no word on the bar. (where: here)
- [ ] Sway: several outputs placed right of the lent screen (a second lent window's screen) when the first is enlarged: their pictures stay their own (Sway's outputs keep their places, so a larger one overlaps the next one's; the capture takes each by its own origin). (where: linux)

## Recording results

Update `AGENTS.md` Current Status (mark verified items / list failures) and
record real device results — items marked
"device behavior unverified" are not done until this file says they are.

## 273. The window's wait for the display (phase 1d of the window handoff: a setting to draw without vsync, and the window's stage trace)

Built 2026-11-02 (on Wayland the swap never waits whatever the setting says, since §274). Settings, Other computers, "Show pictures without waiting for the display" (`display_no_vsync`, off by default, read as the app starts) asks the app's windows to swap without waiting for the display's refresh. Measured on the Linux laptop in a headless Sway, a computer's screen window waited 7 to 10 ms at the median (15 ms at the 95th percentile) between a picture being decoded and the window's pass drawing it, because the vsync swap holds the whole event loop until the compositor's frame callback; with the setting on that wait is under half a millisecond. The window's stage trace is `POCKETDESK_VIEWER_TRACE=<file>`, the harness is the ignored test `view_present_live::present_stages` (Linux, a Wayland compositor of its own, never the owner's session).

- [ ] On a real Hyprland desktop (and a real GNOME and KDE session), the setting off then on, the window showing a moving screen at the display's refresh: the picture is a frame sooner (a high-speed camera or the probe's marker against a stopwatch shows it), and Wayland shows no tearing. (where: linux)
- [ ] X11 (an X11 session, or XWayland with the window forced onto it): the setting on can tear, and the setting says so; off never tears. (where: linux)
- [ ] Windows: the setting on tears at most, never freezes the window, and an animating page (a spinner) does not pin a core for long; off is as before. (where: owner)
- [ ] The app's other windows with the setting on: the main window's animations do not run at hundreds of frames a second for long, and the tray, the other computer windows and the notices are as before. (where: linux)
- [ ] The same measurement between two real computers over Wi-Fi: `view_present_live` cannot cross a network, so read the window's own Stats (frames in and shown, decode time) with the setting off and on. (where: linux)

## 274. A window the compositor does not show no longer stops the app (the swap never waits on Wayland, and the windows are paced)

Built 2026-11-02. Found measuring §273: with the swap waiting for the display (vsync, the default), a computer's screen window on a workspace that is not shown, or a window fully under another one, gets no frame callbacks from the compositor, so its `eglSwapBuffers` waited for ever, and since one thread draws every window of the app, the main window and the other computers' windows stopped with it. Reproduced in a headless Sway (`view_stall_live::a_window_the_compositor_does_not_show_does_not_stop_the_app`: covered and hidden spells made no pass at all). Now on Wayland the swap never waits, and `frame_pacing` keeps each window to twice the display's refresh (a spinner without it drew 14,500 frames a second and a whole core; with it 120 and 4%). X11 and Windows keep the waiting swap by default (no tearing) and the Settings switch is as before. A decoded picture asks for one frame instead of two (egui's second "settling" frame was drawn for every picture once the swap stopped waiting). Measured (Ice Lake laptop, headless Sway, 1080p60 H.264, release, p50 / p95 ms): decoded picture to the window's pass 9.5 / 15.4 before, 0.2 / 0.4 after; host frame to GPU done 29.5 / 41.0 before, 24.6 / 25.7 after.

- [ ] On the owner's Hyprland desktop (and a real GNOME and KDE Wayland session): a computer's screen window moved to a workspace that is not shown, and one covered by another window, leave the main window and the other windows drawing (the app's window animates, its tray works), and the window draws again when shown. (where: linux)
- [ ] Hyprland, GNOME and KDE: no tearing and no visible judder in a computer's screen at the display's refresh with the swap not waiting (a moving screen at 60 and 120 Hz), and the main window's animations are smooth. (where: linux)
- [ ] A computer's screen window that is not shown on Wayland keeps decoding and drawing its pictures (the compositor shows no signal of it): its cost on the processor and the card is about the same as shown, so say what a long hidden window costs on a battery. (where: linux)
- [ ] X11 (an X11 session, or XWayland with the window forced onto it): the swap still waits by default (no tearing), a window covered or on another workspace does not stop the app (X11 reports it covered, and eframe stops drawing it), and the Settings switch on makes pictures sooner and tears at most. (where: linux)
- [ ] Windows: the swap still waits by default; with the Settings switch on, an animating page (a spinner) does not pin a core and the pictures show no worse than before (the pacing sleeps in ticks of the Windows timer, up to 15 ms, only for a window that asks for frames closer than half a refresh). (where: owner)

## 275. The other computer's pointer drawn here (local cursor, phase 2 of the window handoff)

Built 2026-11-02. Settings, Other computers, "Draw the other computer's pointer here" (`computer_view_local_cursor`, on by default, read as each view starts). The other computer takes its pointer out of the picture where its capture can (Sway and Hyprland through the cursor session of `ext_image_copy_capture_v1`; the portal and mutter through the stream's cursor metadata) and sends its shape apart; the window shows it as its own system pointer, or paints it at the place the other computer says while the pointer is locked. Windows and X11 hosts keep the pointer in the picture. Checked in a headless sway on the laptop (the shape, the places, the end-to-end messages); a headless sway draws its pointer in software, into the output's buffer, so the picture there still has it.

- [ ] A real Hyprland host (the owner's laptop) shown in a window on another computer: the picture has no pointer in it (move the pointer over a plain wallpaper: nothing is drawn in the picture while the window's own pointer follows the mouse at once), the shape follows the host's pointer (an arrow, a text cursor over a text field, a hand over a link, a resize arrow on a window edge), and it hides when the host hides its own (a full-screen video, typing). If the cursor session never answers on Hyprland 0.56, the log says "The pointer stays in the picture" and nothing is lost. (where: second computer)
- [ ] A real Sway host on a real output (a cursor plane): the same; and a Sway session that draws its pointer in software (a GPU or driver with hardware cursors off) shows both pointers, the window's own and the picture's. (where: second computer)
- [ ] A GNOME host (the portal, with Allow Remote Interaction, and Unattended on GNOME's mutter path) and a KDE host: the portal offers cursor metadata, the picture has no pointer in it and the shape arrives; with a portal that offers none, the log says so and the picture is as it was. (where: second computer)
- [ ] A Windows host shown on Linux, and a Linux X11 host: the pointer stays in the picture as before, the window's own pointer is the system arrow, and nothing is hidden or doubled. (where: second computer)
- [ ] An older computer (before this build) as the host, and an older one as the viewer: neither hides or draws anything extra; the view works as before. (where: second computer)
- [ ] "Lock the pointer" on the window (Ctrl+Alt+Shift+M) over a host that sends its pointer apart: the other computer's pointer is painted over the picture where that computer says it is and follows the relative moves; freed, the window's own pointer takes the shape again. (where: second computer)
- [ ] The setting off: the pointer is in the picture as before (and, from a GNOME or KDE host, as the portal gave it) and the window's pointer is the system arrow. A change applies from the next view. (where: linux)
- [ ] A very large pointer (an accessibility size, over 256 pixels) shows shrunk, not cut; a pointer that changes often (a program animating it) costs no more than the shapes it sends, each sent once. (where: linux)
- [ ] Over the internet and over Wi-Fi: a move of the free pointer is as quick as the mouse (it waits for nothing), and a locked pointer's painted copy follows the host's within about the link's round trip. (where: second computer)
- [ ] A lossy link (Wi-Fi with loss, or `tc netem loss 10%` on the host): a pointer message that is lost does not leave the window with a wrong or no pointer for more than about two seconds (the host says the whole pointer again every 1.5 s), and a shape that changed during the loss shows after the next refresh. (where: second computer)
- [ ] A Hyprland host shown in a window on another computer, a borrowed window of that host (its picture comes from the compositor's toplevel export): the window's picture shows the host's pointer (drawn into it) and the window draws none of its own, so there are never two or none, and showing the whole screen again leaves it out of the picture and draws it in the window. (where: second computer)
- [ ] The host's pointer capture ending mid-view (kill the host's compositor-side client or restart the compositor's capture): the window goes back to its own pointer within a moment and the picture shows the host's pointer again. (where: second computer)
- [ ] A GNOME or KDE host (portal or mutter) with a window of that host cropped in software, with this window's pointer locked: the painted pointer is placed over the whole screen's coordinates, not the crop's, so it is off by the crop's offset (a known gap; the free pointer is not affected). (where: second computer)

## 276. Smooth keyframes (low-latency window handoff, phase 1: no whole keyframe on a two second beat)

Built 2026-11-03. Settings, Phones, "Smooth keyframes" (`smooth_keyframes`, on by default since #646, read when the server starts; `POCKETDESK_KEYFRAMES=smooth` or `periodic` overrides it for a test). With it on, libx264 (software, in process, H.264) and NVENC on Windows (in process, H.264) spread a keyframe's work over the stream as intra refresh and send a whole keyframe only first, on request and every 30 s; VA-API (in process) sends one on request and every 10 s (FFmpeg's VA-API encoder has no intra refresh); the FFmpeg sidecar (AMF, Quick Sync, Media Foundation, NVENC on Linux) keeps its two seconds. The numbers from the Arch laptop (Ice Lake VA-API, libx264, a headless Sway) are in `docs/status-history.md`; what is owed is everything that needs a phone or other hardware.

- [ ] The OPPO as the viewer of a computer with the setting on (VA-API and the software encoder in turn): the picture starts at once, plays as before, and a stalled link that comes back shows a picture again within a few seconds (the computer's keyframe on request, `RequestKeyframe`); say how long a "decoder took no input" skip waits for the next whole keyframe (10 s on VA-API, 30 s on the software encoder: no phone asks for one then yet). (where: here)
- [ ] The OPPO over Wi-Fi with some loss (`tc netem loss 5%` on the host's interface), the setting on, the software encoder: the picture heals within about two seconds of a loss on its own (the refresh wave), with no freeze, and no longer than with the setting off; with VA-API, a loss is healed by the keyframe the phone asks for. (where: second computer)
- [ ] A phone that joins mid-session, and one that reconnects after a drop, with the setting on: each gets a picture as fast as with it off (every connection opens its own encoder, which starts on a keyframe). (where: here)
- [ ] Windows with an NVIDIA card, in-process NVENC, H.264, the setting on: the stream opens, plays, and a keyframe still comes on request (`forced-idr`), with no keyframe on a two second beat in the log of a session; HEVC through NVENC with the setting on gets whole keyframes every 10 s and on request (no intra refresh: a wave's start is told from an IDR only for H.264). `h264_nvenc` with `intra-refresh` is untested on a real card. (where: other hardware)
- [ ] An AMD, Intel Windows or NVIDIA-on-Linux computer (the FFmpeg sidecar): with the setting on nothing changes (a keyframe every two seconds, no intra refresh), and the setting off is as before. (where: other hardware)
- [ ] A phone's own screen cast to the computer (the phone is the encoder): unchanged by this setting (its keyframe every five seconds and on request). (where: here)
- [ ] A slow link, the setting on, the software encoder: the queue that waits for a link trims to the newest whole keyframe as before, and with the keyframes far apart the wait is the queue's depth (8 frames), not the keyframe's distance. (where: second computer)

## 277. Zero-copy capture (low-latency window handoff, phase 2: the screen goes from the compositor to VA-API as a DMA-BUF)

Built 2026-11-03. On a wlroots desktop (Sway, Hyprland) with the in-process VA-API encoder, the capture has the compositor render into DMA-BUFs made by GBM on the encoder's own render node (`zwp_linux_dmabuf_v1`), and the encoder imports each as a VA surface and converts it where it is: no readback, copy or upload. Settings, Phones, "Copy the screen through memory" (`capture_copy`, off by default, read when the server starts; `POCKETDESK_CAPTURE_COPY=1` for one run) goes back to the copy; `POCKETDESK_CAPTURE_DMABUF_MODIFIER=linear` or a hex modifier offers the compositor that one only. Each new kind of buffer is checked once against the compositor's own copy of the same picture. Anything that fails turns the capture back to copies with one warning. Hyprland's per-window capture (toplevel export) and the PipeWire (portal) capture are not changed: they copy.

- [x] Linux (2026-11-03, a headless Sway 1.12 on the GLES2 renderer, the Intel Ice Lake card, iHD, Mesa, FFmpeg 9): the card's keyframe of a still window is byte for byte the copy's keyframe (X-tiled; a unit test and the live test `zero_copy_live`); X-tiled, Y-tiled and linear buffers each pass the check, and the CCS (two plane) modifier is skipped; 1080p at 59.6 frames a second against 30.9 for the copy on the same compositor, the host process at 7 % of a core against 18 %, the encode call 6.5 ms against 8.8; 1,200 frames leave the descriptors flat; a still screen repeats its last frame once a second from the card's buffer; the setting's switch (the streamer's) turns the capture back to copies and a copy comes at once; two real servers (the fit-screen test with `PD_FIT_REAL=1`) streamed three screens of different sizes by DMA-BUF, and with the software encoder forced the capture turned back to copies at the first frame and the stream played. (where: linux)
- [x] A wlroots compositor that offers no DMA-BUF (Sway on its software renderer): the capture copies, no warning, 58.7 frames a second at 1080p. (where: linux)
- [x] Linux (2026-11-03, the same headless Sway, the review fixes): the stream goes on while a modifier is checked (the capture's handshake 0.6 s, the longest gap between frames 0.03 to 0.15 s, descriptors flat after the capture ends); an empty screen is copied from, then trusts linear only (on the card after 6.3 s), and a screen with detail trusts X-tiled at the first check; the compositor's buffers are made once per pool and the compositor answers `created` for each (`create`, not `create_immed`). (where: linux)
- [ ] A wlroots compositor that answers `failed` to the import of a modifier it advertises (a driver quirk; Sway on this card imports all it offers): the next modifier is used, or the capture copies with one warning, and the connection is never closed with `invalid_wl_buffer`. (where: other hardware)
- [ ] A compositor whose `zwp_linux_dmabuf_v1` is version 3 or older (no main device): the log says once that the capture copies because the compositor's GPU is not named, and the stream plays. (where: other hardware)
- [ ] AMD and other Intel generations: the output surface of the video processor is ready when the conversion returns (the unit test `the_buffer_is_free_when_the_conversion_returns` passes and is not skipped), and an empty desktop reaches the card as linear after a few seconds. (where: other hardware)
- [ ] AMD (radeonsi VA-API) with Sway or Hyprland: the log's "Zero-copy capture: ... modifier=..." line names a modifier the compositor and the card agree on, the picture is the same as with "Copy the screen through memory" on (look at it, then compare the frames a second and the host's processor use), and a card whose import fails turns the capture back to copies with one warning. (where: other hardware)
- [ ] Other Intel generations (Gen 8 and 9 with i965 or iHD, Xe with its 4-tiled modifiers): the same, and the modifiers with a second plane (compressed ones) are skipped. (where: other hardware)
- [ ] A hybrid laptop whose compositor renders on the discrete card while the encoder opens the integrated one: the log says "the compositor renders on another GPU" once and the capture copies; with both on one card the DMA-BUF capture works. (where: other hardware)
- [ ] NVIDIA (proprietary driver; NVENC or the software encoder as the encoder): no DMA-BUF is made (only the in-process VA-API encoder takes one) and the capture is unchanged. (where: other hardware)
- [ ] A real Sway on its DRM backend (not headless), a monitor at its native size: "Zero-copy capture: ..." in the log, the picture right, no tearing, a still desktop sends one frame a second, and the frames a second under a moving window are the monitor's rate. (where: linux)
- [ ] The owner's Hyprland session, whole screen: the capture takes DMA-BUFs (a Hyprland screencopy that reports no damage at once: a still screen sends its heartbeat each second, as repeats only while the picture is the same, read back by the card), the picture is right, and a window crop from a phone (Hyprland's toplevel export) still works and still copies. (where: linux)
- [ ] A window crop on a host without the toplevel export (Sway), set mid-session from a phone: the log says "Capture back to copies through memory", the stream goes on at the crop's size, and a second session starts on DMA-BUFs again. (where: linux)
- [ ] An output whose size changes mid-session (a monitor's mode, a window's fitted screen resized): new buffers are made and checked, the encoder is rebuilt at the new size, and the stream goes on. (where: linux)
- [ ] X11 hosts: unchanged, the capture copies as before, and the new Settings row is shown and harmless (GNOME and KDE are §282). (where: linux)
- [ ] The Settings row "Copy the screen through memory" on this Windows box's app: it shows under Phones, saves with the rest, and says the server reads it at its start. (where: here)
- [x] PipeWire's DMA-BUF negotiation (`SPA_DATA_DmaBuf` with the modifiers the card imports) for GNOME and KDE hosts: built, §282. (where: linux)

## 279. Dragging a window past the edge (phase 4 of the window handoff)

Built 2026-11-03, MVP. With the shared keyboard and mouse between a Linux computer (Hyprland 0.56 with xdg-desktop-portal-hyprland's input capture; GNOME and KDE have the capture but no window lending) and another of the owner's computers, both paired both ways with Input and the Linux one with "Let my computers borrow my windows" and "Drag windows to my other computers" on, a floating window dragged to the edge that leads to the other computer is lent to it when the drag ends there, and opens as a borrowed window where the pointer was. The rules (trigger, pick, place, return) are unit-tested, the pick and the return are live-tested in a headless Sway; the drag itself, and the input capture saying a button went up that it never saw down, are not tested anywhere yet.

- [ ] Hyprland 0.56 with a real second computer (Linux, the app running): hold Super, drag a floating window with the left button to the edge and over it, let go on the other computer: the window leaves this screen within about a second and opens as a borrowed window there, its picture sharp, and the pointer is where it was. Say how long from letting go to the first picture. (where: second computer)
- [ ] xdg-desktop-portal-hyprland with a button held at the barrier: the capture activates (the pointer crosses) while Super and the left button are down, and libei then sends the left button's and Super's release with no press before them, which is what the driver reads. If the compositor ends or refuses the capture while a button is held, or sends no release, say which (the log at debug names "no window to hand over" or nothing). (where: other hardware)
- [ ] The window moved locally before the drag crossed: as the capture takes the pointer, Hyprland's own window drag ends cleanly (no window left half-dragged, stuck to the pointer, or the button stuck down over there). (where: other hardware)
- [ ] A text selection dragged to the edge and over it, with the default trigger: no window is taken. With "Any left-button drag": a selection inside a floating window at the edge takes that window (said in the Settings note). (where: other hardware)
- [ ] A tiled window, a full-screen window, a drag with the right button (Super and right drag resizes): the pointer crosses and nothing is taken or lent. (where: other hardware)
- [ ] A Windows computer as the other side: the pointer crosses as before, no window moves, nothing is said. Windows source is phase 5. (where: second computer)
- [ ] The other computer's "Let my computers borrow my windows" off, or the computer paired one way, or no link: the pointer crosses, the window stays on its screen, and the borrowed window never opens. (where: second computer)
- [ ] The other computer's app not running when the window is dropped: no window opens after ten seconds, the window is not lent, nothing is stuck. (where: second computer)
- [ ] The dropped window's place on a Linux desktop that honours it (X11, or a Wayland compositor that lets a program place its window) and on one that does not (Sway, Hyprland: the compositor floats it where it likes; say where); its size is the window's own, then follows the viewing window as in section 278. (where: second computer)
- [ ] Drag the borrowed window by its bar back over the edge with Super and the left button held: the window comes home within about a second, put where the pointer comes in with the pointer where it held it, and the viewing window says "The window went back to ..." (it is not closed by itself: say if that is a nuisance). Without the key held, the pointer comes home and nothing returns. (where: second computer)
- [ ] The window dragged out and back twice in a row, and out to one computer and back from it with a second computer in the row. (where: second computer)
- [ ] Review fixes (PR #641): with a window handed over and its view open on the other computer, drag a text selection or a file, then another floating window with Super and the left button, back over the edge: nothing comes home, the view stays. Then drag the view itself back: it comes home. (where: second computer)
- [ ] The window dragged back almost at once after it was let go, before its view opened (within a second): the offer is withdrawn, the window stays on this screen and the other computer's view says "That window was dragged back before it was lent" (or never opens). (where: second computer)
- [ ] "Drag windows to my other computers" off on the other computer, on here: the window stays, nothing opens there. A window narrower or shorter than 64 px at the edge is not offered. (where: second computer)
- [ ] Two windows dropped on the other computer in the same second (from two computers, or two drags): both open. (where: second computer)
- [ ] A view that is view-only is not dragged back by its window (it reports no focus): say if that is a nuisance. (where: second computer)
- [ ] Sway as the offering computer: it has no input-capture portal, so no edge is watched; the pick of the window in front and its return were live-tested in a headless Sway (a floating window at the edge picked, a tiled and a full-screen one left, a drag back put the container's top left where asked, 1.0 s). Whether Sway will ever drive the shared input is a separate question. (where: linux)
- [ ] The window following the pointer while the button is held (the viewing window moving with the pointer until it is let go): not built. The window appears when the button is let go. Wayland gives a program no way to move its own window; X11 and Windows could. (where: here)
- [ ] The Settings rows "Drag windows to my other computers" and "What starts a window drag across the edge" under Other computers on a Linux computer: they save, apply within a couple of seconds without a restart, and are not drawn on Windows. (where: here)


## 280. A Windows computer lends one of its windows (phase 5 of the window handoff: Windows as the source)

Built 2026-11-03. The same `list`, `lend` and `return` of the virtual-screen packet and the same gate (paired both ways, Input, "Let my computers borrow my windows" on), with the viewing side unchanged, against a Windows host. There is no hidden screen on Windows (that needs a display driver), so the window stays where it is on the host's desktop and is captured alone by Windows.Graphics.Capture under a capture index 1000 to 1007; the borrower's pointer lands in the window's frame and the window is raised before a click, a scroll or a key. A borrower is confined to that one window by the lease (the device, the window, the program and thread that own it, a generation) and by the input guard (`core::streaming::window_guard`); the confinement rules are listed in limit 88 of SECURITY.md. Everything pure (id parsing, the list's filters and what may be lent, the sizing and on-screen math, the restore decision, the lend, resize, return, sweep and closed-window flow over a fake desktop, the lease table, the device check, and the guard's rules over a fake desktop: what is sent, where, and when it is dropped or the session ends) and the capture-attempt rule are unit-tested on Linux, and the Windows build compiles the calls to Windows; **no real Windows computer has run any of it**, and the owner's PC is not driven by the build. Every item below needs a Windows host with a real desktop session (10 version 1903 or later) and a second computer as the viewer (Linux or Windows), both paired both ways with Input.

- [ ] The Windows host with "Let my computers borrow my windows" on, the viewer's Settings, Other computers, "Borrow a window…": the list shows the host's windows by title and program (Notepad, a browser, Explorer), none of Pocketdesk's own (the app, the server), none minimised, none on another virtual desktop (cloaked), none that are tool windows or dialogs owned by another window. Say what a UWP app (Calculator, Settings) and a window of the Microsoft Store do. (where: second computer)
- [ ] Borrow Notepad: a window opens on the viewer within about two seconds and shows that one window, title bar and borders included, not the shadow around it, and not the host's monitor at any moment. Say how long from Borrow to the first picture, and whether Windows draws its yellow capture border around the window (it should not). (where: second computer)
- [ ] The picture's size: the viewer's window says the size the host answered (compare it with the window's size on the host with a ruler or a screenshot); on a 150 % and a 200 % monitor, and for a window on the second monitor and one on a monitor left of the primary (negative coordinates). (where: second computer)
- [ ] The pointer: moving over the viewer's window moves the host's real pointer to the same place in the window (check the four corners and the middle, a menu, the title bar's buttons: do not click Close); on the 150 % monitor and on the monitor left of the primary; a move never lands outside the window's frame. (where: second computer)
- [ ] Click and type: a click in the viewer's window places the caret in the host's Notepad and typing arrives there; the mouse wheel scrolls it. Say whether the window is on top of every other window after the first click. (where: second computer)
- [ ] The window covered by another (maximise a browser over it, then click in the viewer's window): the lent window comes to the front and the click lands in it, not in what covered it; say whether Windows refused the focus (the title bar not going active, keys going to the browser) and how often. A move alone must not raise it. (where: second computer)
- [ ] The host's owner moving the real mouse or typing while the viewer drives: the two compete (said in the guide); nothing hangs, and when the owner stops the viewer carries on. (where: second computer)
- [ ] A window minimised on the host before it is lent cannot be picked (the list leaves it out, and a lend of it by id is refused as not there); one minimised after the lend: the capture brings it back out of the taskbar within about a second (and on the next ask), so the viewer's picture does not stay frozen. Say whether the restored window takes the focus, and whether it is a nuisance that a window the owner minimised on purpose comes back (the owner returns the window to keep it minimised). (where: second computer)
- [ ] Resize follows the viewer: drag the viewer's window larger and smaller, maximise it, move it to a screen of another scale (the existing "Borrowed windows take the size of their window here" setting on); the host's Notepad takes the size within about a second of the picture settling and the picture is sharp, one pixel to a pixel. Say what a window with a smallest size does (Calculator, a browser) and whether the viewer's picture then scales rather than breaks. (where: second computer)
- [ ] A maximised window on the host is lent as it is and is never sized or moved (the picture is scaled in the viewer, the answer says the size it has, no error); on return it is still maximised. A normal window near the right or bottom edge of its screen that the viewer's window makes larger: it grows and is moved back so that all of it is on the screen (not under the taskbar); on return it is back at its first place and size. (where: second computer)
- [ ] Return, by closing the viewer's window: the host's window is as it was lent: a minimised one (restored during the lend) minimised again, a maximised one maximised, a normal one at its old place and size even after the viewer resized it and after the host's owner moved it. Say whether it takes the focus on the way back. (where: second computer)
- [ ] The host window closed while lent: the viewer's window says it closed within about two seconds and ends; the host shows no leftover; borrowing another window works. A viewer that redials just after the return does not show the host's monitor, whatever happens (the index of a window no longer lent captures nothing). (where: second computer)
- [ ] The host's "Let my computers borrow my windows" turned off while a window is lent: the window is given back within about two seconds, the viewer's window ends, the list is refused. The viewer's computer going away (network cable out, app killed): the window is back within a few seconds to a minute (the sweep and the 60 s lease). The host's server stopped from the tray or by `pocketdesk stop` (the owner does this, never the build): every window is put back as it was. (where: owner)
- [ ] A server crash or kill while a window is lent (the owner does this): the window stays at the size the viewer last gave it and is not touched again at the next start (handles are not kept), and nothing is lent after the restart. (where: owner)
- [ ] Two windows lent at once (Notepad and a browser) to one viewer: each its own window, no mix-up of pictures or clicks; a ninth lend at once is refused with "Too many windows are lent at once" and the first eight carry on. (where: second computer)
- [ ] An elevated window (a program run as administrator): the picture shows but the input does not reach it (Windows blocks input into a higher integrity window); say what the viewer sees and whether anything is sent to another window by mistake. A window showing protected or hardware-overlay content (a video player, a game): say whether the picture is black. (where: second computer)
- [ ] The Windows desktop app as the viewer of a Windows host's window (two Windows computers), and a Linux viewer: both behave the same; frame rate and latency of a window capture against the same window's monitor capture (say the numbers). (where: second computer)
- [ ] The Settings row "Let my computers borrow my windows" on a Windows computer: drawn, saves, takes effect without a restart, and its note says what happens on Windows (the window stays where it is, is raised and used with the real pointer and keyboard, may be resized, and is put back as it was). (where: here)
- [ ] The host's whole flow with the viewer's view-only switch on: the picture shows, no input moves the host's pointer and the window is not raised. (where: second computer)
- [ ] The window dragged across the edge (phase 4) with a Windows computer as the other side still does nothing there (a plain crossing); Windows as the offering side of a drag is not built. (where: second computer)
- [ ] **Confinement, a third computer:** a second computer of the owner's, paired both ways with Input, that is not the one the window was lent to, dials the lent window's index (1000 to 1007, found by trying them: the app's own picker never offers one) as a screen: the session is refused at once (no picture, no input, its connection closed with "that window is not lent to this device"), while the first computer's view carries on. (where: second computer, a third)
- [ ] **Confinement, the pointer:** with the lent window partly covered by another window, moving over the viewer's picture where the cover is does not move the host's pointer into the cover (the pointer stays where it was); a click there raises the lent window first and then lands in it; a click in the viewer's window with the pointer never moved in it (a fresh view) is dropped. The pointer is never seen outside the lent window's frame on the host, at any scale, on the left monitor and on the 150 % monitor. (where: second computer)
- [ ] **Confinement, the keys:** the viewer types into the lent Notepad while the host's browser is in front and Windows refuses to give the focus back: nothing is typed into the browser (the keys are dropped, none sticks: Shift or Ctrl held in the viewer is let go on the host), and typing works again as soon as the lent window is in front. Pressing the Windows key, Win+D, Win+L, Alt+Tab, Alt+Esc, Ctrl+Esc, Ctrl+Shift+Esc, Print Screen and the volume and power keys in the viewer does nothing on the host (never run Win+L or a power key against the owner's own computer: watch for nothing happening). Alt+F4 in the viewer closes the lent window and only it. A dialog of the lent window (Notepad's Save As, a menu) takes the keys and the clicks without the window being raised over it. (where: second computer)
- [ ] **Confinement, the end of a lend:** the viewer keeps clicking and typing in its window while the host's owner gives the window back (from the host's side: the switch turned off, the window closed, or a return sent from the viewer's own second view): the session ends within about a second and nothing more reaches the host (no stray click, no key left pressed); lending another window to the same viewer is a new session. Lending, returning and lending the same window again in quick succession: the first session never drives the second. (where: second computer)
- [ ] **Confinement, what may be lent:** the desktop (Progman), the taskbar, Task Manager or any program run as administrator, and the app and server's own windows are not in the list, and a lend of one of their handles sent by hand (`0x` and hex) is refused as "No such window on this computer"; a window closed and another program started at once (a handle that may be reused) is never moved, sized or driven by the old lend (not forceable; unit-tested only). A borrowed window carries no sound of the host and no microphone. (where: second computer)

## 281. A GNOME computer lends a window to look at (phase 6 of the window handoff: GNOME as the source)

Built 2026-11-03. The same `list`, `lend` and `return` and the same gate (paired both ways, Input, "Let my computers borrow my windows" on) with "Unattended on GNOME" on as well, against a GNOME host: the window stays where it is, mutter's `RecordWindow` streams it alone, and the session is view-only. A stock GNOME Shell refuses a program its window list, so on one nothing can be lent; it works where the Shell gives the list (unsafe mode, or a Shell extension that is not built). Measured only in a throwaway headless GNOME Shell 51.1 (the live test `server/tests/lend_window_gnome_live.rs`); KDE is not built.

- [ ] A real GNOME desk (stock, no extension), "Let my computers borrow my windows" on, "Unattended on GNOME" on: the other computer's "Borrow a window…" says GNOME Shell does not give its window list and that it would take a Shell extension, in the picker's words; no window is lent and nothing is registered. With "Unattended on GNOME" off it says that instead. (where: second computer)
- [ ] A real GNOME desk where the list is given (a Shell started in its unsafe mode, from a throwaway session): the picker lists the windows by title and app, none of Pocketdesk's own and no hidden one; Borrow opens a window on the viewer within about two seconds showing that one window alone, at its own size, with no pointer of the host in it and none of the rest of the screen. Say how long to the first picture and how it looks scaled. (where: second computer)
- [ ] View only: clicking, scrolling and typing in the viewer's window do nothing on the host (no pointer movement, no focus change, no key typed into any window); the viewer's window says view-only (the ready stream clears input) and its screen buttons are the view-only ones. Say what the viewer shows. (where: second computer)
- [ ] The lent window covered by another (open a browser over it), and on another workspace: the viewer's picture is still the lent window's own, not the cover. Say what a covered window and a window on another workspace give (a frame, nothing, the last frame). (where: second computer)
- [ ] The lent window resized by its owner, maximised, and moved to another monitor while lent: the viewer's picture follows the window's size (the crop record changes; the encoder is rebuilt at the new size) with no frame of the whole screen in between; say how long it takes and whether any frame is the stage-sized one. (where: second computer)
- [ ] A window minimised while lent stays lent (not ended) and its picture stops or stays; restored, the picture comes back. A window closed ends the viewer's view within about two seconds, with its borrower told it closed and no leftover on the host. (where: second computer)
- [ ] Return by closing the viewer's window, the other computer going away (cable out, app killed), the switch turned off, the server stopped: each ends the capture within a second or two (the host's screen-sharing indicator goes), and a restart of the server lends nothing (no file is written). (where: second computer)
- [ ] A third paired computer dialling the lent index (1000 to 1007, found by trying them) is refused at once with the words of a window not lent; the window is not shown to it. (where: second computer)
- [ ] GNOME's screen-sharing indicator shows in the top bar while a window is lent and goes when it ends; the host's own pointer and keyboard are not affected at any moment. (where: owner)
- [ ] The phone's apps and the computer's other captures run beside a lent window with no change (a screen session of the host's monitor while a window is lent; the index range does not collide). (where: second computer)
- [ ] A Shell extension that answers the list with places, stacking and focus: built in section 283 (the Pocketdesk GNOME Shell extension), its checks are there. (where: owner)
- [ ] KDE Plasma (not built): the measured facts to confirm on a real Plasma 6 desk: an ordinary program can load a KWin script and read the windows, stacking and active window; whether `zkde_screencast_unstable_v1` and `org_kde_kwin_fake_input` are offered to a program with no desktop-file entry. (where: owner)

## 282. Zero-copy capture on the PipeWire path (low-latency window handoff, phase 2b: GNOME's and KDE's screen goes from the compositor to VA-API as a DMA-BUF)

Built 2026-11-03. With the in-process VA-API encoder, the PipeWire capture (the portal's ScreenCast, and mutter's own ScreenCast for Unattended on GNOME) offers the compositor DMA-BUF buffers with the modifiers the card can render to and import (EGL's list, each tried on a buffer of its own through VA-API), before the memory format; the compositor picks, each new buffer is imported and converted once before its first frame is sent, and the encoder imports each frame's buffer where it is. A frame holds its stream buffer until the encoder is done with it. Anything that cannot be done turns the stream back to memory buffers for the rest of the session, with one warning; a lent window's stream (cut to the window's rectangle on the processor) always copies. The same setting as for wlroots, "Copy the screen through memory" (`capture_copy`, `POCKETDESK_CAPTURE_COPY=1`), keeps the capture on copies; `POCKETDESK_CAPTURE_DMABUF_MODIFIER` offers one modifier only.

- [x] Linux (2026-11-03, a throwaway systemd-nspawn container with GNOME Shell 51 and mutter headless at 1280x720, PipeWire 1.6, only `renderD128` bound in; the Ice Lake card, iHD, Mesa, FFmpeg 9; `core/tests/pw_dmabuf_live.rs`, docs/development-setup.md §3a-3): mutter's stream settles on DMA-BUF buffers (it left the modifier open and the capture fixed it to the first of its list, X-tiled; the two-plane compressed modifier was not offered), the keyframe of each of X-tiled, Y-tiled and linear decodes to the right picture, 100 s of the moving window gave 5,016 frames with the descriptors flat, the host process at 4.9 % of a core against 9.6 % on the copy, 4.5 ms in the encode call against 5.4 ms, and the frame 0.8 ms sooner at the packet; the switch turns the stream back to memory within a tenth of a second and no frame is on the card after it; `capture_copy` keeps it on copies from the start. (where: linux)
- [ ] KDE Plasma 6 (KWin) through the portal, in a throwaway container (KWin as `kwin_wayland --virtual`, the rig of §100's KDE check): the log says "The PipeWire stream settled on DMA-BUF buffers", the picture is right, and the frame rate and the host's processor use against `capture_copy` on. Say which modifier KWin fixed and whether it fixed one itself or left it open. (where: linux)
- [ ] GNOME through the portal (the dialog path, "Remote Desktop"/"Share Screen") on a real or headless session: the same as above, and the tearing check: a fast-moving window (a video, the fishbowl) over several minutes with no garbled or half-drawn frame in the viewer (the buffers' implicit fences are all the capture waits on; the rig cannot show a tear). (where: linux)
- [ ] The local cursor with DMA-BUF buffers (a viewer that draws the pointer itself): the pointer's metadata arrives on every buffer, the picture has no pointer in it, and a buffer that only moved the pointer is queued back at once (`chunk.size` 0). (where: linux)
- [ ] The screen's size changes mid-session (a virtual monitor's mode, a window's fitted screen): the stream renegotiates, the new buffers are imported once each, the encoder is rebuilt at the new size, and the stream goes on on the card. (where: linux)
- [ ] A phone's window crop (the window pick), set mid-session on a GNOME or KDE host: the log says "Capture back to copies through memory", the stream asks for memory buffers and goes on at the crop's size. A lent GNOME window (`RecordWindow`) copies from the start, as before. (where: linux)
- [ ] A session pinned to NVENC or the software encoder on a host with VA-API: no DMA-BUF format is offered (the log shows no "offers DMA-BUF buffers" line) and the capture is as before. (where: linux)
- [ ] AMD (radeonsi VA-API) with GNOME or KDE: the offered list, the modifier the compositor fixes, the picture, and that PipeWire's mapping of the buffers (the stream is connected with `MAP_BUFFERS`) does not fail for a buffer the card cannot map into memory. If the stream errors in DMA-BUF mode the capture connects it again on memory buffers once (the log says "the stream failed with DMA-BUF offered" and "connected again, memory buffers only") and ends only if that fails too: say which happened. (where: other hardware)
- [ ] NVIDIA or a hybrid laptop with the proprietary driver: the capture's probe runs libEGL and VA-API inside the server process, so a driver that crashes there takes the server down (no process isolation is built); start a session with the PipeWire capture and say whether the probe returned or the server died. (where: other hardware)
- [ ] Other Intel generations (Gen 8 and 9 with i965 or iHD, Xe with its 4-tiled modifiers) and NVIDIA (the proprietary driver: no VA-API device, so nothing is offered and the capture is unchanged). (where: other hardware)
- [ ] A hybrid laptop whose compositor renders on the discrete card while the encoder opens the integrated one: the card refuses the compositor's buffer, the log says once that the capture is back to copies, and the stream plays. (where: other hardware)
- [ ] Cropping on the card (`scale_vaapi`'s crop, so a window pick or a lent window need not copy): not built. (where: linux)
- [ ] The Settings row "Copy the screen through memory" on this Windows box's app: its help now names GNOME and KDE. (where: here)

## 283. A GNOME computer lends a window to use, through the Pocketdesk GNOME Shell extension (phase 6b of the window handoff)

Built 2026-11-05. An optional extension (`contrib/gnome-shell-extension/pocketdesk-windows@pocketdesk.dev`, GNOME 45 and later, off until the owner installs and enables it) serves `dev.pocketdesk.Windows` on the session bus (`List`, `HitTest`, `Activate`, `Layout`). With it the server lists windows through it before falling back to GNOME's own list, and a lent GNOME window takes input under the Windows guard's rules through a RemoteDesktop session of its own for that window's stream; without it nothing changes (stock GNOME lends nothing, an unsafe-mode Shell lends to look at). No real GNOME desk has run it.

Run 2026-12-25 on a throwaway headless GNOME Shell 46.0 (Ubuntu 24.04, software drawing), by `server/tests/lend_window_gnome_live.rs`: the extension loads and lists; a click aimed at (185, 230) of the lent window was seen by it at (185, 230), in `wev` and in a GTK 4 window with a header bar and shadow; a click where another window covers it was sent to neither while it could not be raised, and once to the lent one alone when it could; a key reached only the lent window; a closed window's lend ended at the second look; without the extension the list and the lend are refused in the install words. `HitTest` over the top bar and the overview names no window, and disabled, its name leaves the bus. `List` took 1.5 ms (median) and `HitTest` 1.1 ms with three windows open.

- [ ] A real GNOME desk (stock Shell, GNOME 45 or later), the extension copied into `~/.local/share/gnome-shell/extensions/` and enabled after logging out and in, "Let my computers borrow my windows" and "Unattended on GNOME" on: `gdbus call --session --dest dev.pocketdesk.Windows --object-path /dev/pocketdesk/Windows --method dev.pocketdesk.Windows.List` lists the open windows with titles, places and the focus flag; the other computer's "Borrow a window..." lists them (none of Pocketdesk's own, no hidden one) where before it said to install the extension. Say the GNOME version and whether the extension loaded without a Shell restart error (`journalctl --user -b | grep pocketdesk`). (where: owner)
- [ ] The extension on GNOME 45, 47, 48, 49, 50 and 51 (46 ran, above): does it load and answer (`Version` is 1), is `Meta.WindowActor`, `global.stage.get_actor_at_pos` and `Main.activateWindow` still what it uses. Disable it: the bus name goes and the other computer's picker is back to the install words. (where: other hardware)
- [ ] Clicking into the lent window from the other computer: the click lands in that window at the place pointed (within a pixel), the pointer does not move on the owner's own screen elsewhere, and the owner's own pointer and keyboard are not otherwise affected. Say where a click lands that is aimed at the window's edge and at its title bar. (where: second computer)
- [ ] A window covering the lent one (open a browser over it, and the lent window's own dialog over it): the lent window is brought forward before the click is sent (the first click may be dropped; say how long it takes and whether the other computer's picture shows it), a click aimed at a spot another window covers is never sent when the lent window cannot be raised (an always-on-top window over it), and the lent window's own dialogs and popup menus take clicks as the window's own. (where: second computer)
- [ ] The overview, a top-bar menu or the lock screen over the lent window: clicks and keys are dropped, none reaches the Shell. Typing into the lent window while another window has the keyboard: the lent window is brought forward and typed into once, and no key reaches the other window; a key held down when the window loses the keyboard is let go. (where: second computer)
- [ ] The lent window on another workspace or minimised: input is dropped (there is no frame to place a click in); `Activate` brings it back to the owner's current workspace and says so: say whether the owner is warned, and how disturbing the workspace switch is. (where: owner)
- [ ] The lent window moved or resized by its owner while the other computer is clicking: no click lands outside it (the place is dropped when the window no longer holds it); say how long the picture and the click take to follow. (where: second computer)
- [ ] A monitor left of or above the primary (negative desktop coordinates), a fractional scale (125 percent, 150 percent) and two monitors of different scales: the click lands where it is aimed. The extension's frame is in logical pixels; the place sent to mutter is window-relative, so check that a scaled window is hit at the aimed place. (where: owner)
- [ ] The latency of an answer: a click costs a `List` and a `HitTest` call (plus a `List` in the RemoteDesktop worker); say the delay between a tap on the other computer and the click on the window, and the owner's Shell load while the other computer moves the pointer across the window (a move asks both). (where: second computer)
- [ ] A second computer's session on a monitor of this one, running beside a lent window with input: the monitor session's input does not reach the lent window's stream and the window's does not reach the monitor (the lent window has its own RemoteDesktop session). (where: second computer)
- [ ] The extension while Wayland's Shell restarts or the session ends: the lent window's session ends within a moment (the extension's answers go), no click is sent. (where: owner)

## 284. A KDE Plasma computer lends a window to look at (phase 6 follow-up of the window handoff: KDE as the source)

Built 2026-11-05. **Nothing in it has run on a real Plasma desk**; the live test has run in a throwaway KWin on a GitHub runner (2026-11-06), which the items below say where it settles them. The same `list`, `lend` and `return` and the same gate (paired both ways, Input, "Let my computers borrow my windows" on) against a KDE Plasma 6 host on Wayland: the window stays where it is, a resident KWin script of Pocketdesk's reports the window table (titles, places, stacking, the active window), the screen-sharing portal gives a window source (one dialog at the host for each window the first time, the grant kept after), the stream is matched to the lent window, and the session is view-only. The unit tests run the table, the guard's questions over it, the stream match, the words and the whole lend over fakes; the calls to KWin and the portal, the script and the portal capture have run nowhere. The live test `server/tests/lend_window_kde_live.rs` (ignored; a throwaway `kwin_wayland --virtual` container, docs/development-setup.md section 3a-2b) is the first thing to run.

- [ ] The script loads: `list` on a KDE host loads the script (`org.kde.KWin /Scripting loadScript` then `run` on `/Scripting/Script<id>`; if that object path is not right on this KWin, the fallback `start`), the first report arrives within three seconds, and `list` names the ordinary windows of programs by title and app, none of Pocketdesk's own, no panel, desktop, menu, notification or dialog. Say which KWin version and whether the script's object path or the fallback worked. (where: linux) Partly checked 2026-11-06 (a GitHub runner's throwaway Arch container, KWin 6.8.2 as `kwin_wayland --virtual`, kglobalacceld 6.8.2, `.github/workflows/rig-kde.yml` on a `rig/` branch): the script loaded, the first report came at once (`LIST_SECS 0.0`) and `list` named the one `wev` window by title and class with its size; the rig has no panel, desktop, menu, notification or dialog, so leaving those out is not shown.
- [x] The script reports when asked: the global shortcut `PocketdeskPoke` is triggered through `org.kde.kglobalaccel /component/kwin invokeShortcut` (with its context, `default`, as the second argument, else the name alone) and a second report follows within a second and a half; the log does not say the script "does not report when asked". If it does, say how stale a quiet table got (the script's own change signals) and that the minute's reload happened. (where: linux) Checked 2026-11-06 (a GitHub runner's throwaway Arch container, KWin 6.8.2 as `kwin_wayland --virtual`, kglobalacceld 6.8.2, `.github/workflows/rig-kde.yml` on a `rig/` branch): a look made the script report again (`POKE_REPORT true`) once the call named the context `default`; with an empty context the call was taken and nothing happened, which is what the first rig run found.
- [ ] The report's facts are right: a window's frame, minimised flag, "shown" (a window on another virtual desktop is not shown), transient-for parent (a dialog), the stacking order (a window raised or lowered), the active window, and `normalWindow` (a panel, the desktop, a menu and a notification are not ordinary). Say which of `normalWindow`, `skipTaskbar`, `desktops`, `transientFor`, `stackingOrder` and `activeWindow` did not behave as the script assumes. (where: linux)
- [ ] Only KWin's report is taken: a second program on the session bus calling `dev.pocketdesk.Windows.Update` with a table that names a made-up window changes nothing (no new window listed, the table's age unchanged). (where: linux)
- [ ] Refusals in words: a KDE session on X11 says it needs Wayland; the KWin scripting interface unavailable (or scripts disabled in `kwinrc`) says KWin did not take the script; xdg-desktop-portal stopped says the portal is missing; a portal whose `AvailableSourceTypes` lacks windows says it cannot share a single window; a non-KDE desktop never picks this path. (where: linux)
- [ ] The first lend of a window shows the portal's dialog at the host and the viewer waits for it (up to a minute, then the session says no one answered). Choosing the lent window shows its picture alone (not the screen) within about two seconds, with no pointer of the host in it; say how it looks and how long the first picture took. (where: second computer)
- [ ] The kept grant: lend the same window again (return, then borrow): no dialog, the picture within about two seconds; the server's state folder has one owner-only file for that window and nothing else new. Restart the server with the window still open and lend again: no dialog. Close the window: its file is forgotten at the next lend or list. (where: second computer)
- [ ] The match: choosing another window in the dialog (of a different size) ends the session saying the window cannot be shown to be the lent one, shows nothing, and keeps no grant; choosing a monitor says it was a screen; two windows of the same size lent or chosen: the session refuses (cannot tell which), and say whether the portal names the window (its stream id or mapping id) so that twins can be told apart. Say what size KWin reports for a window's stream against its frame and client geometry at scale 1, 1.25 and 1.5 (the match compares device pixels, the client area or the frame times the output's scale, within 2 pixels): which of the two it is, whether it includes a shadow, and whether a window with a server-side title bar differs; and that the script's `output.scale` and `clientGeometry` read right. A window on a fractional-scale output is lent without being refused, and a 533x400 window at 1.5 and an 800x600 one at 1 are refused as twins. (where: linux)
- [ ] The picture follows the window: the lent window resized, maximised, moved to another monitor and put on another virtual desktop while lent: say what the stream does (follows the size, stops, shows black) and whether a window covering it shows in the picture. (where: second computer)
- [ ] View only: clicking, scrolling and typing in the viewer's window do nothing on the host (no pointer movement, no focus change, no key typed into any window); the viewer's window says view-only. (where: second computer)
- [ ] A lent window minimised stays lent; one closed ends the viewer's view within about two seconds with the borrower told it closed; return, the other computer going away, the switch turned off and the server stopped each end the capture within a second or two, and the script is unloaded when nothing is lent (and a minute after a list nobody lent from): `org.kde.KWin /Scripting isScriptLoaded pocketdesk-windows` says false; a server killed with a window lent, or after only a list, leaves a script that the next first list or lend replaces, not doubles; a server stopped cleanly after only a list unloads it within two seconds. System Settings, Shortcuts, KWin lists "Pocketdesk: report the windows" while the script is loaded; after the unload say whether the entry stays. (where: second computer)
- [ ] Input, once it is wired (not built): a click, scroll and key through the portal's RemoteDesktop on a window source land in the lent window only, with another window over it and with another window active; the guard's questions over the table (`window_kde::KdeOs`) agree with what KWin does. (where: linux)

## 285. Faster recovery (BG6: a dead link noticed in about 3 s, and the home and internet dials raced)

Built 2026-11-05. The phone's screen session (only that mode) pings the computer every second (QUIC keepalive 1 s, on the home road and the internet road; every other connection keeps 15 s and iroh's 5 s). A connection that has heard nothing for 3 s is quiet: the stream says "Reconnecting…", keeps its last picture, and the network is nudged; heard from again, it clears with nothing torn down. At 8 s of silence the session ends and reconnects by itself through the race (`StallWatch`, `QUIET_NOTICE_MS` and `QUIET_DEAD_MS`; the ten seconds without a frame or video byte stays as the backstop). A session to a computer whose internet identity the phone holds dials home and the internet road at once, the internet road after 300 ms (at once when home fails, or from away), and the first to give a session carries it. The unit tests prove the decisions and the timings on paused time (`dial_race.rs`, `StallWatchTest`) and that a pinging client hears an idle peer every second on loopback; these are the checks they cannot make. Run each against a throwaway server on the laptop with the OPPO on the same Wi-Fi (Wi-Fi switched off and on over adb, input off through `trusted_devices.json`), and print only times.

- [ ] A live session on a still screen (the desk idle for a minute, on a capture backend that sends no idle repeats, such as PipeWire or X11): the session is not dropped for a quiet link, and the log never says "link dropped: quiet". Say how long it ran. (where: here)
- [ ] Wi-Fi off on the phone mid-session: "Reconnecting…" shows within about 3 s of the radio going (the last picture stays, no card), and the session ends and reconnects by itself at about 8 s, against about 10 s before (read them off `adb logcat`: "link quiet", "link dropped: quiet" and the radio going off). Say both times over five runs. (where: here)
- [ ] Wi-Fi off for 5 s and back on mid-session (a roam's gap): "Reconnecting…" shows and then clears, the picture never leaves, and the log shows no "link dropped" and no new session on the computer. Say how many of five runs recovered without a teardown. (where: here)
- [ ] A remote, a sound session and a camera session open on the phone: none of them pings every second (the radio's wakes and bytes for the link's keepalives stay as before). (where: here)
- [ ] Wi-Fi back on after the drop, the session reconnecting by itself: the time from the radio's return to the first picture; with a cached internet identity and the computer on the same network, the session comes up at home (the card says LAN), not by a relay, and the log shows no internet dial when home answered within 300 ms. Say the time to the first picture over five runs, and the road. (where: here)
- [ ] The computer reachable only by the internet road (the home address silent: the server's LAN firewalled from the phone, or the phone on its own hotspot): the session comes up in about the internet road's own dial plus 0.3 s (against 10 s of a silent home first), the card says WAN, and no half-open session is left on the computer (its session list has one entry). Say the time and the road. (where: away)
- [ ] A slow link carrying a large keyframe (the chaos proxy or a shaped interface at 2 Mbit/s with delay): the link is not read as quiet while the keyframe arrives; no "link dropped". (where: linux)
- [ ] A lossy link (5 % loss): say whether the 3 s quiet limit drops a live session (three of the 1 s pings or their acknowledgements lost in a row); if it does, the limit or the ping rate needs raising. (where: linux)
- [ ] Both roads answering at the same moment (the computer on the same network with the internet identity cached, the home dial slowed to 300 ms): one session on the computer afterwards, never two (the loser's dial is dropped, not installed). (where: here)
## 286. Bluetooth when Wi-Fi drops (phase 1: the light features over RFCOMM, Windows and Android)

Built 2026-11-06. When the phone reaches its computer neither at home nor over the internet road, it dials the computer it was linked to over Bluetooth (a secure RFCOMM socket to the bonded radio the computer named, nothing else bonded, no scan) and runs the same control link over it: TLS with the pinned key, then the internet road's rules. The clipboard, notifications, the remote and the other light features ride it; files go one at a time on a second RFCOMM service, those over 8 MiB wait for Wi-Fi, and any wait while the phone plays to Bluetooth audio or is in a call. The computer listens on Windows only (Winsock `AF_BTH`), behind `bluetooth_fallback` (on, followed within about a second); the phone has its own switch, a one-time notice, and moves back to home or the internet road when one answers. The screen does not go over Bluetooth yet (phase 2). Unit tests cover the rules, the framing, the road's choice and back-off, and the listener's pure parts; **none of it has run on a device**: the Windows listener has not met a real radio, and the checks below are written (`scripts/device_checks.py`, `bt1`-`bt6`, run only when named) but not run. They need the OPPO bonded with this Windows PC, a throwaway paired with it at home, and a USB cable (wireless adb is lost when Wi-Fi goes): `python scripts/device_checks.py --server-root DIR --server-exe %LOCALAPPDATA%\pocketdesk-test\pocketdesk.exe --only bt1-takeover bt2-clipboard bt3-notification bt4-off-switch bt5-back-to-wifi bt6-big-file-waits`. Each listens on its own service (`POCKETDESK_BT_SERVICE_UUID`, a fixed test UUID, never the owner's), turns the throwaway's internet road off for its run, cuts the home link by taking `adb reverse` away and restarting adb's server, turns the phone's Wi-Fi off with `svc wifi disable` and always back on, and never turns this PC's radio off or unpairs anything. Home coming back is the reverse put back with Wi-Fi on.

- [x] `bt1-takeover`: Wi-Fi off on the phone and its home link cut: the throwaway's log shows a control link with `transport="bluetooth"`. Say the time from the cut (the target 10 s; over 20 s is a failure, and a server-side or phone-side fix is owed) and the phone's own "the control link runs over Bluetooth" time. Run it five times and give the spread. (where: here) Checked 2026-11-06, the OPPO (Android 14) bonded with the owner's Windows laptop, a throwaway from main at 990a1737 on the test service, by `scripts/device_checks.py --only bt1-takeover … bt6-big-file-waits`: a control link over Bluetooth 8.6 s after the cut (the 10 s target). *2026-11-13, main at bedab4a8: 33 to 46 s in six of seven runs, since nothing dialed again after the link ended until the next feature that asks for it; with the phone dialing as soon as its network goes (#673), 5.9 to 7.2 s in every run of `bt1` to `bt7`.*
- [x] `bt2-clipboard`: over Bluetooth alone, a copy on the phone reaches the computer and a copy on the computer is sent to the phone (and the phone says it took it); no home or internet link meanwhile. (where: here) Checked 2026-11-06, the OPPO (Android 14) bonded with the owner's Windows laptop, a throwaway from main at 990a1737 on the test service, by `scripts/device_checks.py --only bt1-takeover … bt6-big-file-waits`: over Bluetooth 9.5 s after the cut; the phone's copy reached the computer, and the computer's was sent to the phone and taken.
- [x] `bt3-notification`: over Bluetooth alone, the fixture's notification reaches the computer; say how long it took. (where: here) Checked 2026-11-06, the OPPO (Android 14) bonded with the owner's Windows laptop, a throwaway from main at 990a1737 on the test service, by `scripts/device_checks.py --only bt1-takeover … bt6-big-file-waits`: over Bluetooth 7.1 s after the cut (the phone said so 7.4 s after its Wi-Fi went); the notification reached the computer in 0.7 s.
- [x] `bt4-off-switch`: linked over Bluetooth, the throwaway's `bluetooth_fallback` turned off in its config: "Stopped listening over Bluetooth" within about a second (say the time), the link ends, status says `off`, nothing links again for 45 s and the phone's card does not say "Over Bluetooth"; back on, it listens again. This is also the check that turning the switch off ends live links within about a second (the away lock's side is the last item). (where: here) Checked 2026-11-06, the OPPO (Android 14) bonded with the owner's Windows laptop, a throwaway from main at 990a1737 on the test service, by `scripts/device_checks.py --only bt1-takeover … bt6-big-file-waits`: over Bluetooth 17.5 s after the cut; stopped listening 0.3 s after the switch went off and the link ended; status said `off`; nothing linked for 45 s; the card no longer said Over Bluetooth; switched back on, it listened again.
- [x] `bt5-back-to-wifi`: linked over Bluetooth, Wi-Fi back on and home reachable: the link is back at home within 30 s (say the time), the phone says it left Bluetooth, and one link remains. (where: here) Checked 2026-11-06, the OPPO (Android 14) bonded with the owner's Windows laptop, a throwaway from main at 990a1737 on the test service, by `scripts/device_checks.py --only bt1-takeover … bt6-big-file-waits`: over Bluetooth 7.2 s after the cut; back at home 25.1 s after Wi-Fi came back.
- [ ] `bt6-big-file-waits`: over Bluetooth, a 9 MiB share from the phone says "Waits for Wi-Fi" in its notification and does not cross. Also by hand: after 8 minutes it gives up with "Not sent: over Bluetooth, files over 8 MB wait for Wi-Fi", and is not counted as the computer not answering. (where: here) Partly checked 2026-11-06, the OPPO (Android 14) bonded with the owner's Windows laptop, a throwaway from main at 990a1737 on the test service, by `scripts/device_checks.py --only bt1-takeover … bt6-big-file-waits`: over Bluetooth 7.2 s after the cut, the 9 MiB share said Waits for Wi-Fi within 30 s and did not cross. The by-hand half (after 8 minutes) is still owed.
- [ ] The Windows listener on real hardware: all three SDP records ("Pocketdesk", "Pocketdesk transfers" and "Pocketdesk screen") are registered and the phone finds them (the throwaway's on its test service, the owner's own server's untouched beside it); the radio's address is read and the phone saves it with its computer after a home connect (and a phone connected before the listener started saves it on its next connect); `pocketdesk status` says "Bluetooth: listening", "no radio" with the PC's radio off in Windows' own settings by the owner, and "off" with the switch off; the desktop's Settings row says the same, fresh after a save. (where: here) Partly checked 2026-11-06, the OPPO (Android 14) bonded with the owner's Windows laptop, a throwaway from main at 990a1737 on the test service, by `scripts/device_checks.py --only bt1-takeover … bt6-big-file-waits`: the control service was registered and found by the phone (every check above dialed it); the transfer service's record is not shown yet (no file crossed over Bluetooth); the screen service's was added after.
- [ ] `SO_BTH_AUTHENTICATE`/`SO_BTH_ENCRYPT` with a bonded and an unbonded device: the bonded OPPO gets through with no prompt; an unbonded phone that knows the address (a second phone, its Pocketdesk given the throwaway's info by hand) dialing the service: say what Windows does (a pairing prompt on the PC or the phone, a refusal, or nothing), and that Pocketdesk then refuses it at TLS whatever Windows did. (where: second phone) Partly checked 2026-11-06, the OPPO (Android 14) bonded with the owner's Windows laptop, a throwaway from main at 990a1737 on the test service, by `scripts/device_checks.py --only bt1-takeover … bt6-big-file-waits`: the bonded OPPO got through with no prompt. The unbonded half is still owed. Seen first: before the OPPO was bonded, the phone never dialed (it dials only a bonded computer), and the runner did not say why.
- [ ] The RFCOMM dial lands within its 12 s; the socket-pair pumps carry TLS both ways under load (the clipboard, notifications and a file at once, for a few minutes) with no stall or garbled packet. (where: here) Partly checked 2026-11-06, the OPPO (Android 14) bonded with the owner's Windows laptop, a throwaway from main at 990a1737 on the test service, by `scripts/device_checks.py --only bt1-takeover … bt6-big-file-waits`: each dial landed (the link came up 7 to 18 s after the cut, home and internet tried first). The load half is still owed.
- [ ] The phone's radio turned off mid-link, and separately its Nearby devices permission revoked in Android's settings mid-link: the link ends at once and cleanly, the app shows it lost (no spinner left turning), and nothing dials until the radio or the permission is back. Say what the computer's log shows for each. (where: here)
- [ ] Only the computer is dialed: with earbuds (or a car kit) bonded and connected to the phone, Wi-Fi off: `adb shell dumpsys bluetooth_manager` shows no RFCOMM connection to them from Pocketdesk, and no scan runs. (where: by hand)
- [ ] Files over Bluetooth: a file from the computer (`pocketdesk send`) and one shared from the phone, each under 8 MiB, cross on the transfer service; say the speed. Back-to-back transfers (the next asked while the last link's channel is still closing: the phone's ~8 s connect retry), and two at once: the second is refused "one file at a time over Bluetooth" and goes by its retry (5 s, 15 s, 45 s budget), with a file near 8 MiB at RFCOMM speed. Say whether any retry budget ran out. (where: here)
- [ ] Back to Wi-Fi with a transfer under way over Bluetooth: it is cut and finishes by its retry at home; say how long the link was down. (where: here)
- [ ] Home over the real Wi-Fi, not the reverse: the phone saved the throwaway at this PC's address on the home network, Wi-Fi off then on by the phone's own quick settings: over Bluetooth within the target, back at home within about 30 s. (where: by hand)
- [ ] Leaving Bluetooth for the internet road: the phone over Bluetooth, then on another network where home does not answer but the computer's internet road does (a stranger's Wi-Fi, or mobile data coming back): it moves to the internet road; say how long the link was down. On mobile data alone the 15 s home check never runs. (where: away)
- [ ] The 15 s home check's cost on a stranger's Wi-Fi (connected, home not there) over 30 minutes on Bluetooth: the phone's battery use and data use, against the same 30 minutes without the fallback. (where: away)
- [ ] Battery with the option on and Wi-Fi fine: over a few hours at home, nothing Bluetooth runs on the phone (no RFCOMM socket in `dumpsys bluetooth_manager`, no Pocketdesk wake lock beyond the usual) and the battery use matches the switch off. (where: here)
- [ ] Battery on Bluetooth: an hour linked over Bluetooth (Wi-Fi off, mobile data up where the phone has a SIM), against an hour at home: the phone's and the laptop's battery use. (where: sim)
- [ ] Earbuds on the laptop while `bt2-clipboard` and `bt3-notification` run (and while a file crosses): music in them does not stutter or drop. If it does, a server-side throttle comes in before phase 1 ships (the design's call 2); say how bad. (where: by hand)
- [ ] Earbuds on the phone: music playing to them, or a call, while over Bluetooth: a share says "Waits until the call or music stops" and goes once it stops (or gives up after 8 minutes); the clipboard and notifications still go; the music does not stutter. (where: by hand)
- [ ] The one-time notice: the first time the link goes over Bluetooth, a dialog with the app in front, else a notification on the "Bluetooth link" channel ("Wi-Fi dropped, so Pocketdesk is using Bluetooth to reach …"), with "Turn this off" opening Settings at the switch; told once only (Wi-Fi off and on again does not show it again); with notifications off and the app away, it shows when the app opens. (where: here)
- [ ] The phone's switch, "Keep working over Bluetooth when Wi-Fi drops" beside "Files over the internet": on by default; turning it on asks for Nearby devices where not granted; refused, the switch shows off and says why, and nothing dials; off while linked, the road ends. (where: here)
- [ ] The words on the phone: "Over Bluetooth" on the computer's card on Home while linked so (and "On this network" again after); the transfer notification's "Waits for Wi-Fi" and "Waits until the call or music stops"; the computer's own refusals (over 8 MiB, one at a time) in the app's words, in English, Spanish and Tamil; the bridge's road 2 shown as Bluetooth wherever the app names the road (the Home card; say whether any other place, such as the connection details or the doctor, calls it home or the internet). (where: here)
- [ ] The away lock over Bluetooth: with the throwaway's lock seam and `away_lock` on, the phone linked only over Bluetooth counts as near (no lock), and once the throwaway's switch goes off it no longer does (a lock line in the seam file after the away minutes). (where: here)
- [ ] A refusal said: a phone paired with the throwaway at home, its key then changed (the app's data cleared and paired with another throwaway), Wi-Fi off: the throwaway's Activity shows "Refused over Bluetooth: not the key paired here" once, `pocketdesk events` holds one `bluetooth_refused` with `reason` `other_key` within the minute however often the phone dials, and one desktop notification shows. (where: here)
- [ ] Not bonded: the OPPO's bond with this computer removed by hand in the phone's Bluetooth settings, Wi-Fi off: the phone's log says "not dialing the computer over Bluetooth: this phone is not bonded with it" once, not at each dial, and again only after a bond and its removal; `bt1-takeover` then SKIPs with "not bonded" before it cuts Wi-Fi. (where: here)
- [ ] The screen over Bluetooth (phase 2, #664 to the app's side): the OPPO linked to a throwaway over Bluetooth (Wi-Fi off), a screen session opens over it (the server's log: `transport="bluetooth"`, a stream session), shows the throwaway's screen at about 540 lines and at most 15 frames a second, takes taps, and ends cleanly; the session rides the screen service of its own (`Pocketdesk screen`; the phone's log says which UUID it dialed), so a share from the phone during it does not wait for it (a small file crosses on the transfer service while the picture runs; say the picture's frame rate while it does, and whether the file's time changes), and the same for a file sent from the computer meanwhile; a phone app from before this (the transfer service dialed with the stream hello) still opens a screen session against this server, and then a share does wait for it; with a phone paired but its key changed, the session is refused. Say the frame rate and the delay. (where: here) *Partly checked 2026-11-13 on the OPPO, scripted as `bt7-screen`: main at bedab4a8 with the network-loss fix (#673), a throwaway at the fixed path, Wi-Fi off: on Bluetooth 5.9 s after the cut, Connect opened a stream session over Bluetooth, the encoder rebuilt at 540 lines, the session was up and ran 24 s (85 kbit/s, an idle desktop) and ended cleanly. With a moving picture (`bt8-screen-moving`: the throwaway's test pattern, every frame changed, 60 s), the session held for 63 s at 160 kbit/s, far under the low setting's 900 kbit/s cap, so the link and not the cap set the rate; capture to phone took 339 ms at the median, 370 ms at p95 and 401 ms at p99; 3606 frames were replaced before they were sent and none trimmed. Its first run did not take over within 60 s (the second took 36.5 s, `bt7` 12.8 s), so the takeover time still varies. Both records say `outcome lan_direct` for a Bluetooth session. Takeover times vary widely (bt1 on main plus the logging, seven runs 2026-11-13: 6.8, 9.3, 10.3, 22.5, 30.7, 40.0 and 45.9 s). The phone's own lines show where the time goes: in one run it saw its network go only 29.8 s after the cut; in another it saw it at 0.6 s and then waited 22 s for the link to end (`networkGone` waits up to 45 s, and the test's link rides `adb reverse`, which goes quiet slowly); in another it logged no network loss at all and Bluetooth came from the features' own tries at 46 s. Not fixed yet; the site should not promise a quick switch until it is. Still owed: taps, the frame rate the phone shows, a share each way during it, the older app, the changed key.*
- [ ] The Linux listener (phase 3, BlueZ over D-Bus; built 2026-11-10, **nothing of it has run on a device**: CI only compiles it): on a Linux computer with Bluetooth and bluetoothd running, a throwaway server from this branch on a test service, the OPPO bonded with that computer in its desktop's Bluetooth settings and connected once at home: the log says "Listening over Bluetooth" and `pocketdesk status` says "Bluetooth: listening" (and "no radio" with the adapter switched off by `bluetoothctl power off`, listening again within 10 s of `power on`, "off" with the switch off, the profiles gone from BlueZ); `sdptool browse local` (or the phone's SDP lookup) shows the three records ("Pocketdesk", "Pocketdesk transfers", "Pocketdesk screen") each on an RFCOMM channel; with Wi-Fi off on the phone the link moves to Bluetooth (`transport="bluetooth"` in the log) and the control link, a transfer link and a screen session each reach their service; an unbonded device is refused or offered pairing by BlueZ, and Pocketdesk refuses it at TLS; `systemctl restart bluetooth` mid-link ends the link and the listener starts again; a ninth connection is refused. Also say whether `Channel` 0 has BlueZ pick a free channel and write it in the record it makes (as its 5.72 source does), whether an RFCOMM socket fd from `NewConnection` works through tokio's `UnixStream`, and what a clean close (the server done with a connection) does to the phone's side (RFCOMM shutdown ends both directions). (where: linux)

## 287. Frames side by side (BG3)

The phone reads each frame's stream on its own and decodes them in order; a keyframe makes the frames before it moot (the computer resets them, the phone stops them); the wire numbers frames once per session. Unit tests cover the order (`frame_order.rs`), the computer's reset (`in_flight.rs`) and a stuck frame over a real QUIC loopback (`client.rs`); nothing has run on a device.

- [ ] The measuring stick: `lossy_link_smoothness` at 2 % loss against the BG baseline (53 fps, gaps p99 149 ms and max 485, 13 stalls of 200 ms or more in 40 s, e2e p95 435 and p99 623 ms), and on a clean link (no worse than 60 fps, gaps p99 28 ms). Say the numbers and the keyframes asked for. (where: linux) *Partly measured 2026-11-09 on a runner (the Lossy link workflow, software x264, 45 s, 20 Mbit/s, 10 ms each way), before (360dcaf9) and after (f2fafeeb) BG3: no stall of 200 ms or more in any run, before or after. 720p clean: the same (60 fps, gaps p99 18 ms). 1080p at 2 % loss: gaps p95 39 to 22 ms, p99 57 to 55, max 73 to 72. 1080p at 5 %: gaps p95 47 both, max 96 to 91. The e2e tail rose (2 %: p99 27 to 42 ms; 5 %: 30 to 60) mostly because since BG3 the sample counts a frame's wait behind a hole, which the old loop hid. The software encoder's small frames never stalled even before BG3, unlike the desk's NVENC baseline, so the hardware run is still owed.*
- [ ] A screen session on the OPPO for 10 minutes with the picture moving: no frame shown out of order or twice (no flicker back), sound steady, and the server's log shows keyframes asked for only after a real loss (`Video hole` at debug on the phone, `Reset frames a keyframe made moot` on the computer). (where: here)
- [ ] An encoder rebuilt mid-session (Quality changed on the phone, and a crop): the picture goes on within a second, with this server, and with a server from before BG3 (which numbers each encoder from 0: the phone takes its keyframe 0 as a new run). (where: here)
- [ ] A phone app from before BG3 against this server: the picture and an encoder rebuild as before (the wire's numbers no longer start again, which it only counts). (where: here)
- [ ] Over the internet road with loss (the phone on a weak signal, or `POCKETDESK_CHAOS_*` on a throwaway): the picture recovers from a lost packet in about a round trip, without a keyframe each time, and a keyframe asked for does not cause a second one while it is on its way. (where: away)

## 288. The 2026-12-24 bug sweep, the phone's side

Found by reading the code; the server's halves have unit tests. None of these has run on a device.

- [ ] An empty file made on the phone drive (`touch x` in the mounted folder): it is on the phone, 0 bytes long. (where: here)
- [ ] A cast and a file at once: with a screen cast running from the phone, send a file to the computer: both notifications show, and when the file is done the cast's is still there with its Stop. (where: here)
- [ ] An app window during a cast (Android 14 or later): with a screen cast running, open one of the phone's apps in a window from the computer: the cast's picture goes on, and the cast's notification keeps its words. (where: here)
- [ ] Codec changed mid-session: a session on HEVC falls to H.264 (the computer's encoder rebuilt as H.264 on a throwaway): the picture goes on on the same surface, with no "surface already connected" in the phone's log. (where: here)
- [ ] Texts written while away: two texts queued with no link, then the link back while the app is opened: each is sent once. (where: SIM)
- [ ] Android 15's six hours of data sync: with `adb shell device_config put activity_manager data_sync_fgs_timeout_duration 60000`, a transfer longer than a minute: the app does not crash, and a file offered after that is refused or received, not left waiting. Put the setting back after. (where: here)

## 289. The 2026-12-24 UI audit, the phone's side

Changed from the code: compiled and unit-tested, never seen on a screen.

- [ ] A session over a white window (a browser's blank page): the mode, keyboard and screen chips read as white on a dark plate with a light edge; the workspace and window chips are 32 dp tall and the whole of each takes the tap; the bar over the picture still fits a 360 dp wide phone. (where: here)
- [ ] The code scanner: its hint and Cancel read over a bright monitor, clear of the gesture bar; with the camera refused twice, "Allow camera" opens the app's page in Android's settings, and coming back with it allowed shows the camera. (where: here)
- [ ] Add a computer: port 0 or 99999 and a half-typed MAC are marked with what is wanted; the wake's result shows under its button. A wrong PIN is red, read out by TalkBack, and Pair is off while one is being tried. (where: here)
- [ ] The paired watch's Forget asks first; the deck shows a spinner while it loads, and TalkBack reads a button's "Done" or refusal. (where: other hardware)

## 290. Deck pages that follow the program (BF5)

Compiled and unit-tested; never run against a real desktop or phone.

- [ ] On Windows, two pages tied to two programs (`notepad.exe`, a browser), a button on each and one on every page: with the deck open on the phone, bringing each program to the front turns the deck to its page within about 2 s, and a program with no page leaves it. A page tapped on the phone stays until another tied program comes to the front. (where: here)
- [ ] The same on Hyprland, by window class. (where: linux)
- [ ] The phone's "Deck follows the program" off: the pages show and change by tap alone. (where: here)
- [ ] A phone up to 0.9.1 shows all the buttons, as before. (where: here)

## 291. Notifications after the notification server restarts

- [x] On a Linux desktop, restart its notification server (`systemctl --user restart dunst`, or the shell's own) while the phone is sending notifications with buttons: one shown just after the restart still has working buttons, and dismissing it on the phone closes it here. (2026-12-27, a throwaway headless Sway 1.9 and a stand-in phone with dunst 1.9.2: one shown 0.2 s after a restart has working buttons, and goes when the phone dismisses it.)

## 292. A received file is in its place before "saved"

- [ ] Send a file from the computer to the phone, into Downloads and into a picked folder: each arrives under its own name, opens from the notification, and the computer's Sent list says it arrived. (where: here)
- [ ] The same into a folder shared as the phone drive, and with a transfer broken and continued. (where: here)
- [ ] Delete the pending part (the picked folder's `.part`) as a large file is arriving: the computer's Sent list does not say it arrived. (where: here)

## 293. Power and Run a command, from the phone

Compiled and unit-tested; no action was ever performed. Save open work first.

- [ ] On Windows, from a computer's menu on the phone: Power, Sleep puts it to sleep and the phone says so; Restart and Shut down ask first, and Cancel does nothing. (where: power)
- [ ] The same on Linux under systemd, from the session menu; Hibernate on a computer with no swap for it says the computer cannot. (where: linux)
- [ ] With "Lock, sleep, privacy and wake others" off for the phone, Power says it is turned off there. (where: here)
- [ ] Run a command: with "Run commands" off it says so; on, `echo hello` shows its output and exit code 0, a wrong command its error in red, and one of two minutes (`ping -n 120 127.0.0.1`, `sleep 120`) is stopped at a minute (nothing it started is left in Task Manager), with the session's other controls working meanwhile. (where: here)
- [ ] Both from away, by the internet road. (where: away)
- [ ] The new rows in Tamil and Spanish fit the menus at a large font. (where: here)

## 294. Smaller things in the settings and Messages

- [ ] Desktop app, Settings: a port, "Texts kept" and "Hand control back after" are typed in their box and stepped with − and +; a number past the limit goes back within it on leaving the box, and Save writes it. (where: here)
- [ ] Desktop app, Settings in a wide window: the small explanations wrap at a comfortable width. (where: here)
- [ ] Phone, Settings: with TalkBack, the search box is read as "Find a setting" with text in it too; the label does not cut off in Tamil. (where: here)
- [ ] Phone, Home: the header, cards and gaps line up with Settings and look right on a small screen. (where: here)

## 295. The decoder told the frame rate

- [ ] A session on Balanced or Sharp, a video playing on the computer: the HUD's decode time (median and p95) is no worse than with 0.9.1's app, and the picture starts and changes size (a window picked, the phone turned) as before. (where: here)

## 296. Text and codes from a peek

Peek at this screen on for the phone.

- [ ] Peek with a QR code of a web address on the computer's screen: it shows under the still with its address, Copy puts it on the phone's clipboard and Open link opens the browser. (where: here)
- [ ] "Get its text" with a document open on Windows: its words come within a few seconds, a part of them can be selected, and Copy all pastes elsewhere. (where: here)
- [ ] The same on Linux: with `tesseract` installed its words come; without it the phone says what to install. (where: linux) Half checked 2026-12-27 (a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: its words in 2.5 s with it, and the answer that says none is installed without; the app is left).
- [ ] By the internet road, and over Bluetooth, "Get its text" comes too. (where: away)

## 297. Files sent later

"Send files later" on in the computer's Settings, "Files from the computer in the background" on in the phone's.

- [ ] The phone's Wi-Fi off: the Files page offers it as "…, when it connects", and a file sent there shows "waiting for it to connect". Wi-Fi on: it arrives by itself, and the row says "saved there". (where: here)
- [ ] The same with the computer's server restarted while the file waits. (where: here)
- [ ] Cancel on a waiting row: the row says so, and nothing arrives when the phone is back. (where: here)
- [ ] The phone leaves Wi-Fi in the middle of a large file sent this way, for more than ten minutes: it is sent again when it is back. (where: here)

## 298. A window shown on the phone

A key set under "Show a window on the phone with a key" in the computer's Settings, "Phone actions" on for the phone, "Windows from the computer" on in the phone's Settings.

- [ ] With a browser in front and no session open, the key: a notification with its title comes, and a tap opens a session with that window alone, touches landing where they should. (where: here)
- [ ] The same with a session open: the tap crops it to the window; "Whole desktop" goes back. (where: here)
- [ ] The window closed before the tap: the session opens whole and says it is no longer open. (where: here)
- [ ] Settings says the key is registered; the same key as another one is warned about. (where: here)
- [x] On Hyprland or Sway, `pocketdesk window <phone>` from a key of the compositor's. (2026-12-27, a throwaway headless Sway 1.9 and a stand-in phone: Mod+w offers the window in front.)
- [ ] On GNOME or KDE Plasma (Wayland), the key itself: the portal registers it and a press offers the window, or says none is known. (where: linux)
- [ ] A window shown, then the phone's Wi-Fi off and on: the picture comes back with that window, and touches land where they should. (where: here)

## 299. Recent files from the computer

- [ ] On Windows: a document opened and saved, then the phone's session, Files: it is first under "Recent on the computer", with its folder, and downloads. (where: here)
- [ ] On Linux (GNOME or KDE Plasma): the same. (where: linux) Half checked 2026-12-27 (a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: a file opened in a GTK program is listed; the app is left).
- [ ] A file outside the home folder, or since deleted, is not listed. (where: here)
- [ ] Either side's switch off: the sheet opens with the folders as before. (where: here)

## 300. A terminal on the phone

"Run commands" on for the phone in Devices, "Terminal on the phone" on in the computer's Settings.

- [ ] A computer's menu, "Run a command", "Open a terminal": PowerShell on Windows with its prompt; `dir` answers, the arrows bring back the last line, Tab completes, Ctrl then C stops a `ping -t`. (where: here)
- [ ] The phone turned, and its keyboard hidden: the text fits the new size. A drag looks back, typing returns to the end. (where: here)
- [ ] On Linux: `htop` and `vim` draw right and take the keys; the phone's Back closes it and `htop` is gone. (where: linux) (2026-12-27, a stand-in phone with the app's own screen reader: `htop`, `vim`, `mc`, `tmux` and a dialog box draw right and take keys, and `htop` goes with the terminal. The app itself is left.)
- [ ] With either switch off it says which. Turned off while one is open, it ends and says so. (where: here)
- [ ] A Bluetooth keyboard types in it, Ctrl and the arrows with it. TalkBack reads the text. (where: here)

## 301. TalkBack on the phone's sheets

TalkBack on.

- [ ] Peek: "Taking a still of the screen…", then the time of the still, and the words after "Get its text", are read without touching them. (where: here)
- [ ] Files, a computer's devices, and the window and monitor lists with the computer's server stopped: why there is no list is read as it shows. (where: here)
- [ ] Moving by headings reaches each sheet's title. (where: here)

## 302. NVIDIA's encoder inside the Windows server, as a release has it (BG7, BG8)

The setup.exe of a release after 0.9.2, on a Windows computer with an NVIDIA card. The encoder was measured on one in October (§BG8 of the history); what is new is that a release has it, from an FFmpeg of its own.

- [ ] A session from the phone: Diagnostics' stream details say `in-process-nvenc`, no `ffmpeg.exe` runs for the video, and the picture is right in H.264 and, with H.265 allowed, in HEVC. (where: here)
- [ ] The phone's Quality changed twice while a video plays: no pause and no second connection. (where: here)
- [ ] Settings, "NVIDIA encoder" on and the server started again: `ffmpeg.exe` runs for the video, as in 0.9.2. (where: here)
- [ ] A laptop with an Intel or AMD card driving the screen and an NVIDIA one beside it: the picture comes, with the server's log saying the frames are read back. (where: other hardware)
- [ ] An NVIDIA driver too old for it (before 530): the log says why and the session runs through `ffmpeg.exe`. (where: other hardware)

## 303. The app on a TV

An Android TV or Google TV device whose Android is 64-bit (`adb shell getprop ro.product.cpu.abilist` names arm64-v8a), a release after 0.9.2 installed over adb. No finger, mouse or keyboard: the remote alone.

- [ ] Pocketdesk is in the launcher's apps with its banner, and opens. (where: other hardware)
- [ ] Home: the arrows reach every button, and the one they are on is plain to see across the room. No "Scan pairing code" is offered. (where: other hardware)
- [ ] A computer found on the network is added and paired with its PIN, typed with the TV's keyboard. (where: other hardware)
- [ ] In a session: the first message says what the keys do; a tap of an arrow moves the pointer a little, a held one crosses the screen in about two seconds and stops when let go; OK clicks, held it right-clicks. (where: other hardware)
- [ ] Back shows the bar with a button chosen, and hides it again. Scroll turns the wheel the way the arrow points; Arrow keys turns a slide and moves in a menu, OK is Enter. (where: other hardware)
- [ ] The keyboard from the bar types into the computer, and Back leaves it. The session menu opens and is walked with the arrows. Exit ends the session. (where: other hardware)
- [ ] The computer's server stopped: the arrows reach Retry and Exit. (where: other hardware)
- [ ] A game controller connected to the TV still plays, and its D-pad does not move the pointer twice. (where: other hardware)

## 304. Slides and notes on the phone

"Slides and notes on the phone" on in the computer's Settings, the phone with Input. A deck of a few slides with notes, one slide hidden, one with a step that appears on a click.

- [ ] Windows, PowerPoint: the slideshow started, then Remote, "Slides": the number, the notes and the next slide's title are right, an accent and a Tamil word among them; Next goes through the step, then past the hidden slide. (where: here)
- [ ] The same: a slide passed with the computer's own keys shows on the phone within a second or two; Black screen and back, First slide, End the show; ended, the phone says no slideshow is running. (where: here)
- [ ] PowerPoint's presenter view on a second screen open at the same time: both follow. (where: here)
- [ ] LibreOffice Impress on Windows, then on Linux: the same. (where: here)
- [ ] No window flashes on the computer as the phone opens it, and a minute after leaving it no `powershell.exe` or `python` of it runs. (where: here)
- [ ] The setting off: the phone says where it is turned on. The phone's Input off: it says so. (where: here)
- [ ] TalkBack reads the new slide's number as it changes, and the buttons by name; at the largest text the buttons are still on the screen. (where: here)

## 305. A link for a browser

- [ ] Files page, "Link for a browser…", two files added, "Make the link": the phone's camera reads the code, its browser lists both and each downloads whole. (where: here)
- [ ] With "let the browser send files here too": a photo and a large video sent from the phone's browser, with the percentage counting; both arrive in the received files, with a notification each. (where: here)
- [ ] The first link on Windows brings no firewall question, and another computer's browser opens it. (where: here)
- [ ] "End the link" closes it: the page no longer opens. Left alone, it closes after its minutes, and a download that was going finishes. (where: here)
- [ ] An iPhone's browser (Safari): the list, a download, a photo sent. (where: other hardware)

## 306. Files taken with Quick Share

- [ ] With `quick_share` on and both on one Wi-Fi, an Android phone's Quick Share list shows this computer by its name. (where: here)
- [ ] A photo sent: the window comes up with the phone's name, the file and a number, the same as the phone's; "Take them" brings the file and the phone says it was sent. (where: here)
- [ ] "No", and leaving it for a minute: the phone says it was declined, and nothing is kept. (where: here)
- [ ] Ten photos and a video of 1 GB or more at once arrive whole. (where: here)
- [ ] Cancelled on the phone half way: nothing is left in the received files. (where: here)
- [ ] A Samsung phone, and Windows' own Quick Share app, as the sender. (where: other hardware)
- [ ] The setting off: the computer leaves the phone's list within a few seconds. (where: here)

## 307. The phone as a desk panel

- [ ] Home, a computer's menu, Deck, "Desk panel": the time, the computer's line and its deck fill the screen, bars hidden; upright in one column, on its side in two. (where: here)
- [ ] Turning the phone keeps the panel open; Back and the cross close it, and the screen may sleep again. (where: here)
- [ ] Music on the computer shows with its buttons, which work; with none playing the row is gone. (where: here)
- [ ] A deck button does its action and says so. (where: here)
- [ ] The computer put to sleep: the panel says it does not answer, and fills again by itself once it wakes. (where: here)
- [ ] Left on for an hour on the charger: no warm phone, and the clock is right. (where: here)

## 308. The phone's Settings in pages

- [ ] Settings opens on the list of topics; each opens its page, Back and the arrow come back to the list where it was, then Home. (where: here)
- [ ] "ring" typed in the search finds rows of several topics under their names; Back empties it. (where: here)
- [ ] "Turn this off" on the Bluetooth notice opens Settings at that switch. (where: here)
- [ ] TalkBack reads a topic's name and line as one button, and the page's name as a heading. (where: here)
- [ ] On a TV the remote's arrows go down the topics and into a page. (where: other hardware)
- [ ] With the phone on its side, Settings' rows stand in the middle, a swipe at either side of them scrolls too, and the search box keeps its width as something is typed. (where: here)

## 309. Home's cards with shortcuts

- [ ] A computer at home shows "On this network" with a coloured dot; turned off, or with the phone on mobile data, "Not seen on this network", and Connect still works away from home. (where: here)
- [ ] Remote, Deck, Files and Power open from the card, with no session. (where: here)
- [ ] The same with the phone on mobile data and "Reachable from the internet" on at the computer: Files lists the folders and downloads a file, and a Deck button does its action. (where: away)
- [ ] Files from Home: a folder opens, a file downloads whole to Downloads, and there is no "Download this folder"; in a session there is. (where: here)
- [ ] Show screen from the card's menu puts the phone's screen on the computer. (where: here)
- [ ] TalkBack reads each shortcut as a button by its name, and the largest text leaves every name readable. (where: here)
- [ ] With two computers saved, a phone on its side with 680 dp or more across shows their cards side by side; narrower, or upright, one under the other. A computer added, renamed or removed leaves the list at its place. (where: here)
- [ ] On a TV the remote's arrows reach every card and shortcut with two cards in a row. (where: other hardware)

## 310. The computer app's new look

- [ ] On Windows at 100% and 150%, the menu's icons are sharp, and all fifteen pages show in the window as it first opens. (where: owner)
- [ ] A screen reader says each page's name in the menu as before, with its count, and not the icon. (where: owner)
- [ ] In Settings, a switch turns over by a click on its name, on its words and by Space, and a screen reader says its words with on or off. (where: owner)
- [ ] With a phone linked, its card on the Overview has Send file… and Ring at the right, and each still works; a permission switched off on Devices reaches the phone. (where: owner)
- [ ] Messages with real texts: those that came at the left, a reply at the right with "sent" under it once the phone sent it, the newest in sight as the conversation opens, and a screen reader says "You:" before a reply. (where: owner)
- [ ] Phone files with a phone linked and "Recent photos on the computer" on: every photo of the page can be seen and saved, in the window as it first opens and in the smallest. (where: owner)
- [ ] A computer's and a phone's screen windows in the light theme: the bar over the picture is dark with edged buttons that can be read, and every one of them still works. (where: owner)

## 311. The phone's sheets and menus, tidied

- [ ] Files, Tasks, Window, Monitor, Sound, Check connection and, with the terminal on in Settings, Run a command: no paler box behind a row, in light and in dark, with the phone's own colours on and off. (where: here)
- [ ] Sound: a tap anywhere on Mute's row or on an output's row works, and TalkBack says each as one switch or one choice. (where: here)
- [ ] Deck: the buttons of a row are equally tall with a long name among them, and the desk panel's page names can be read in the dark. (where: here)
- [ ] Power and a computer's "…" menu show an icon beside each choice, and TalkBack reads only the words. (where: here)

## 312. zbus 6, pipewire-rs 0.10 (Linux)

The Linux computer's D-Bus and PipeWire libraries went up a major version for RUSTSEC-2026-0724. The tests cover them on a private bus; these want a real desktop.

- [x] The screen and its sound reach a phone through the portal (KDE or GNOME), and the pointer and keys work back. (2026-12-27, a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: the picture, a clean 440 Hz tone at 50 packets a second, the pointer, the wheel and keys.)
- [x] A phone as a camera: the picture shows in a program on the computer. (2026-12-27, a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone.)
- [ ] A phone's notification shows, and Reply on it answers on the phone. (where: linux) Half checked 2026-12-27 (a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone and dunst: it shows and its buttons answer; Reply needs KDE).
- [ ] The tray icon and its menu; the shortcuts the desktop asks about once still fire after the computer sleeps; the phone's music in the desktop's media controls. (where: linux) Half checked 2026-12-27 (a throwaway GNOME 46, PipeWire 1.0.5 and a stand-in phone: the phone's song with its buttons in GNOME's panel; the rest is left).
- [ ] The Wi-Fi link and the Bluetooth fallback start and stop, and refused ones say why. (where: linux)
- [ ] Orca reads the app's window. (where: linux) Half checked 2026-12-27 (GNOME 46, AT-SPI, what Orca reads from): every button, switch, box and list of the window is there with its name and state, and a press through it opens a page. Orca itself was not run.

## 313. The phone's camera as this computer's webcam (Windows 11)

Built 2026-12-28. "Offer phones as a camera" works on Windows 11 too: the server makes a virtual camera, whose DLL setup.exe registers, and Windows' camera service reads the phone's pictures from it. Needs an install by setup.exe and `ffmpeg.exe` on `PATH`.

- [ ] With the setting on and a phone's "Use its camera as a webcam" on, "Use as a camera" and a tap on the phone: the Windows Camera app lists "Pocketdesk camera (<phone>)" and shows the phone's picture, moving, with the right colours (skin and white paper look as on the phone). (where: owner)
- [ ] A video call: Teams, Zoom or Meet in a browser picks the camera and the other side sees it; two programs at once both show it. (where: owner)
- [ ] The phone turned upright shows whole with black beside it, and turned back fills the picture, the program open all the while or opened again. (where: owner)
- [ ] Stop on the phone, and "Stop camera" on the Overview, take the camera out of the lists, and a call that had it goes on without a picture and without a hang; starting it again brings it back. (where: owner)
- [ ] "Let desktop apps access your camera" off in Windows' Settings: "Use as a camera" ends with a notification that says so. (where: owner)
- [ ] Setup run again over a Pocketdesk whose camera was just in use: no error, no restart asked for, and the camera works afterwards; `Pocketdesk\camera` in Program Files holds one DLL, or two until the next setup. (where: owner)
- [ ] A Windows 10 PC, and a copy from the zip: Settings shows the switch with why it cannot be used, and "Use as a camera" is greyed with the same words. (where: owner)

## 314. Each program's volume from the phone

Built 2026-12-28. On the phone, a computer's Sound page (or Remote's sound button) lists the programs with sound open on it.

- [ ] On Windows, with a browser playing and one more program open: both are listed by the names Windows' volume mixer gives them, "System sounds" too; a slider moves the mixer's, Mute mutes only that program, and a change made in the mixer shows on the phone within a few seconds. (where: owner)
- [ ] A program playing to a second output (headphones chosen for it in Windows' settings) is listed and follows its slider. (where: owner)
- [ ] The same on a Linux computer, against pavucontrol. (where: linux)
- [ ] TalkBack reads each row as "Mute <program>", its state, and "Volume of <program>" with its value; on a small phone the list scrolls down to the outputs. (where: here)
- [ ] "Each program's volume" off in the phone's Settings: the list is gone, the rest of the page as before. (where: here)

## 315. Voice typing

Built 2026-12-28. The phone's Settings → Input → "Voice typing" (off by default) puts a microphone key first above the phone's keyboard. The recognizer is Android's, so only a phone can check it.

- [ ] On an Android 12 or newer phone, in Remote with an editor open on the computer: the key asks for the microphone once, then "Listening"; two sentences with a pause between them are typed as said, a space between, and Enter starts a new line. (where: owner)
- [ ] In airplane mode with Wi-Fi on but no internet, it still works (the phone recognizes by itself). (where: owner)
- [ ] Saying nothing: it stops by itself, with "Nothing was heard" when no phrase came before, else back to the keys. (where: owner)
- [ ] The app left while listening: the microphone indicator goes at once. (where: owner)
- [ ] The computer using the phone's microphone: the row says so and does not listen. (where: owner)
- [ ] A phone without recognition of its own: the row names the setting; with "Also with the phone's speech service" on it works. (where: owner)
- [ ] A language the phone does not have yet: the row says so, and the phone offers to get it. (where: owner)
- [ ] The phone's voice input set to Tamil: Tamil words arrive whole. (where: owner)
- [ ] Stop pressed while the last words are still in the row: they are typed, then the keys come back. Enter pressed then: the words first, then Enter, and it listens on. (where: owner)

## 316. Paper scanned on the phone

Built 2026-12-28. "Scan paper" in a computer's menu on the phone. Finding, straightening, whitening and the PDF were run on drawn photos (three desks, one saved on its side); these want a real camera.

- [ ] A printed A4 page on a table, from above and from an angle: outlined right, or put right by dragging a corner with the magnifier; the PDF on the computer opens, is A4, straight, white and sharp enough to read small print. (where: owner)
- [ ] By lamplight with the phone's shadow on the page, and a page with a colour picture: no grey patches, the colours still right. (where: owner)
- [ ] White paper on a white table: when nothing is found, the corners start near the photo's and can be dragged. (where: owner)
- [ ] With TalkBack on: each corner is found by its name, and its actions move it. (where: owner)
- [ ] Three pages, one turned and one removed: the PDF has the other two in order. (where: owner)
- [ ] The phone turned while the page is looked for, and Back out of the camera app on the first page: nothing lost, nothing left open. (where: owner)
- [ ] The computer away when Send is pressed: the usual transfer notification, and it goes on the retry. (where: owner)
- [ ] The computer away for good after Send: "Scan paper" opened later shows the same pages, and Send puts them there. (where: owner)
- [ ] After that, "Scan paper" opened and Pocketdesk then swiped away from the list of recent apps: the pages are there the next time. (where: owner)

## 317. Power off later

Built 2026-12-28. "Later…" in a computer's Power on the phone. On the Windows PC only Sleep is to be tried this way, or a plan that is cancelled: nothing may restart or shut it down.

- [ ] On the Linux computer, Shut down in 30 minutes from the phone: the phone says at what time, the computer app says it on every page, by the phone's name, and Cancel there leaves the computer on. (where: owner)
- [ ] On the Linux computer, Sleep "At a time" two minutes off: a warning with Cancel a minute before, then it sleeps. (where: owner)
- [ ] On the Windows PC, Sleep (never the Shut down that is chosen at first) "At a time" two minutes off: the warning comes with Cancel, over a full-screen window too, and Cancel on it leaves the computer on. (where: owner)
- [ ] A Sleep plan made, the computer put to sleep by hand and woken after its time: it stays on; also when put to sleep for a few seconds after the warning came. (where: owner)
- [ ] On the Windows PC with Pocketdesk's notifications turned off in Windows' settings: a Sleep plan is refused, and the phone says why. (where: owner)
- [ ] An older computer: the phone says that it did not answer, and that one with 0.9.2 or older cannot plan this. (where: owner)

## 318. End a stuck program

Built 2026-12-28. "End programs from phones" in the computer app's Settings on, then "How it is doing" in the computer's menu on the phone. On both computers, end only a program opened for this, with nothing unsaved in it.

- [ ] Off: the phone says where to turn it on; turned on with the sheet open, the list comes by itself. (where: owner)
- [ ] On the Linux computer, a program that uses the processor (a game, a video) is near the top, by a name a person knows. (where: owner)
- [ ] On the Windows PC, the list has the browser once, by its own name, and neither Explorer nor anything of Windows'. (where: owner)
- [ ] On the Windows PC, Notepad with text not saved: "End" brings up its own question on the computer, and the phone says that it is still open; Cancel there leaves it. (where: owner)
- [ ] On the Windows PC, a program that does not respond: "Not responding" and first in the list; "Force it" ends it, and the computer says who asked. (where: owner)

## 319. Screen brightness from the phone

Built 2026-12-29. "Power" in the computer's menu on the phone, then "Screen brightness". No real screen has been changed by it yet.

- [ ] On the Windows PC, each monitor that takes it is listed by its name, and its slider makes that one brighter or darker. (where: owner)
- [ ] On a Windows laptop, "Built-in screen" is there once, and Windows' own slider follows it. (where: owner)
- [ ] On a Linux laptop, "Built-in screen" changes it, with the server run as a service too. (where: owner)
- [ ] On the Linux computer with `ddcutil` installed (or on KDE Plasma 6.2 or newer), a monitor is listed by its name and changes; without it, the phone says what is needed. (where: owner)
- [ ] The slider all the way to the left leaves a picture that can still be seen, or at least a screen that is on. (where: owner)
- [ ] "Screen brightness from phones" off in the computer app's Settings: the phone says where to turn it on. (where: owner)

## 320. Print from the phone

Built 2026-12-29. Print in any app on the phone, and the computer's printer picked there. Print to a real printer on Windows has not been tried: there the pages are drawn by Windows' own reader of PDFs, which only a Windows PC has.

- [ ] On the Windows PC, a printer it has: a page of text and a photo come out sharp, whole, and as large as they should be, on the paper that was picked. (where: owner)
- [ ] On the Windows PC, two copies on both sides, and black and white, as the printer can: as asked. (where: owner)
- [ ] On the Windows PC, a document with a page that lies sideways: that page is printed the long way; one whose pages all do, on both sides, turns at the edge that was picked. (where: owner)
- [ ] On the Linux computer, the same three, its printer set up in the system's own settings. (where: owner)
- [ ] A printer that is off: the phone does not wait for ever, and the document is in the computer's own queue. (where: owner)
- [ ] In the phone's print dialog (a photo in the gallery, a page in the browser), the computer's printers are listed by their names with the computer's name under them, within a few seconds, with the app closed too; picked, the paper, colour and both sides are what that printer has. (where: owner)
- [ ] Away from home, over the internet: the same, and it prints. (where: owner)
- [ ] The job cancelled in the phone's print notification while it is sent: nothing is printed. The computer switched off after the printer was picked: the notification says that it was not printed, and why. (where: owner)
- [ ] "Print on the computer" off in the phone's Settings: Pocketdesk is gone from Android's print settings; on again, it is back, and "Not in the print dialog?" opens them. (where: owner)

## 321. NFC tags

Built 2026-12-29. A tag written on the phone and touched with it: opens a computer's screen, wakes it, puts it to sleep, or presses a deck button. No real tag has been written or read yet. Needs a phone with NFC and a tag that can be written (an NTAG213 sticker).

- [ ] Settings → Automation → "Set up an NFC tag": a new sticker held to the phone is ready in about a second, and does nothing while it still lies there; taken away and touched, with "The tag is ready" still open, it does its work. (where: owner)
- [ ] Touched with the phone unlocked and Pocketdesk closed, one tag of each kind: the screen opens; the computer wakes; it sleeps; the button is pressed, and a short message says so. (where: owner)
- [ ] The tag left against the phone for ten seconds: it does its work once. (where: owner)
- [ ] The phone locked: nothing happens. (where: owner)
- [ ] A tag that already had something on it (a web address) is set up as well, and opens Pocketdesk's action only. A bank card held to the phone while setting up: it says that it cannot be written, and the card still works. (where: owner)
- [ ] "Remove" beside a tag, then touched: "This tag is not set up on this phone", or nothing of Pocketdesk's once none is left. (where: owner)
- [ ] A tag of Pocketdesk's held to the phone while the computer is still being picked: nothing happens. Set up again for something else, the list has it once, with its new work. (where: owner)
- [ ] NFC off in Android: Settings says so, and opens Android's switch. (where: owner)
- [ ] Away from home, on mobile data with the app closed, a tag that presses a deck button does so within half a minute. (where: owner)

## 322. Record a session

Built 2026-12-29. "Record the session" in the session's menu writes the computer's video, and the sound the phone plays, into an MP4 in Movies/Pocketdesk. The writing is checked with a real session on a headless Sway and ffmpeg, without sound; no phone has recorded yet.

- [ ] A minute of a video with speech on the computer, recorded: the phone's gallery plays it, picture and sound together to the end, and it can be scrubbed. The same file plays on the computer. (where: owner)
- [ ] The red dot counts, and a tap on it ends the recording; "Saved in Movies/Pocketdesk" and Open come up. (where: owner)
- [ ] With the phone on its side, the dot alone stays once the controls are away, and a touch there goes to the computer. (where: owner)
- [ ] The Wi-Fi off for some seconds while a video with speech is recorded, and on again: sound and picture are together after it. (where: owner)
- [ ] A single window picked while it records: two videos, each at its own size. (where: owner)
- [ ] The session left, and the phone's screen turned off, while it records: the video up to then is saved. (where: owner)
- [ ] With "Sound in recordings" off, the video is silent. (where: owner)
- [ ] The picture of the session is as smooth with the recording on as without. (where: owner)

## 323. Find a file from the phone

Built 2026-12-30. "Files on this computer" on the phone, with a session or from the computer's card, has a search box over the folders. No real phone or Windows PC has tried it yet.

- [ ] On the Windows PC, a word of a document's name in Documents: it is listed within a few seconds with its size and folder, and downloads. One kept in OneDrive only is listed too, and looking for it does not download it to the PC. (where: owner)
- [ ] On the Linux computer, the same, with another disk mounted in the home folder and a share of another computer that is off: the search ends all the same. (where: owner)
- [ ] A folder that is found opens, and Up goes on from there. (where: owner)
- [ ] Back, and the box's cross, go back to the folder that was open before. (where: owner)
- [ ] Away from home, over the internet: the same. (where: owner)
- [ ] "Find files from phones" off in the computer app's Settings: the phone says where to turn it on. (where: owner)

## 324. Open a program from the phone

Built 2026-12-30. "Open a program" in the menu of a computer's card, and in a session's menu, lists the programs of the computer's own menu. No real phone or desktop has tried it yet.

- [ ] On the Windows PC the list has the programs of the Start menu, those of the Store too, and Notepad, Calculator and a browser open in front. (where: owner)
- [ ] On the Linux computer the list is that of its own menu, in its language, and a browser, a Flatpak or Snap program and a terminal program (htop) open. (where: owner)
- [ ] A program opened on Linux stays open when Pocketdesk is restarted there. (where: owner)
- [ ] In a session the list closes once the program was opened, and the program shows. (where: owner)
- [ ] The computer locked (Windows, GNOME or KDE Plasma, which say so): nothing opens, and the phone says why. Behind another locker, such as swaylock, a program does open. (where: owner)
- [ ] "Open programs from phones" off in the computer app's Settings: the phone says where to turn it on. (where: owner)

## 325. Draw on the computer's screen from the phone

Built 2026-12-30. In a session, the squiggle button beside the keyboard's lets a finger draw lines and arrows over the computer's screen. No real phone or desktop has tried it yet.

- [ ] On the Windows PC: lines, arrows, each colour and width show on its screen and in the phone's picture, where the finger was; undo and clear take them away. (where: owner)
- [ ] The same on the Linux computer, if it runs Sway, Hyprland or KDE Plasma; on GNOME the button is not there. (where: owner)
- [ ] A click on the computer goes to the window under the drawing, and a full-screen video or slide show goes on under it. (where: owner)
- [ ] With two screens, and with a screen at 150%, a line is where the finger drew it, on the screen the phone shows. (where: owner)
- [ ] Two fingers zoom without leaving a mark, and a line drawn while zoomed in is where the finger was. (where: owner)
- [ ] The tick, Back, and leaving the session take the drawing away. (where: owner)
- [ ] "Drawing on the screen from phones" off in the computer app's Settings, and Pocketdesk restarted: the button is gone. (where: owner)

## 326. Type a scanned code

Built 2026-12-30. "Type a scanned code" in the menu of a computer's card reads barcodes and QR codes with the phone's camera and types their text on the computer. The camera part has run on no phone yet: the reader and the aiming frame are the first things to look at.

- [ ] With a text editor open on the Windows PC, a barcode of a product, a parcel's label and a QR code on paper are each typed once, right to the last digit. (where: owner)
- [ ] The same on the Linux computer. (where: owner)
- [ ] With two codes side by side, the one in the frame is typed and the other is not. The phone upright and on its side. (where: owner)
- [ ] Held still on a code, it is typed once; turned away for three seconds and back, once more. (where: owner)
- [ ] A product's code from an American box (UPC) gives the same digits as a hand scanner or the number printed under it. (where: owner)
- [ ] "Then press" Enter in a spreadsheet: each code goes in a cell of its own, the next below it. (where: owner)
- [ ] "Type each code at once" off: nothing is typed before "Type it". Both choices are kept the next time. (where: owner)
- [ ] The light goes on and off, and is off after leaving the app and coming back. (where: owner)
- [ ] On GNOME or KDE Plasma (Wayland) a shop code is typed right with an English layout on, with no session; a code with other letters is refused with the reason. (where: owner)
- [ ] Another app's camera or Android's camera switch off: the page says the camera stopped, and nothing crashes. (where: owner)
- [ ] Windows locked: nothing is typed, and the phone says why. (where: power)
- [ ] GNOME or KDE Plasma locked: the same. (where: linux)
- [ ] On Windows with a program run as administrator in front, a code is refused with the reason, and no Enter follows. (where: owner)
- [ ] "Type codes scanned by phones" off in the computer app's Settings: the phone says where to turn it on. (where: owner)
- [ ] Pairing by QR code still works, as its camera page shares this one's parts. (where: owner)

## 327. Alerts about the computer on the phone

Built 2026-12-31. The computer's battery running low and a disk almost full come to its phones as notifications. No real laptop or phone has tried it yet.

- [ ] A Windows or Linux laptop unplugged under 15 %, the phone's screen off and no session open: the phone says "Battery low on <computer>" within about two minutes, once. (where: owner)
- [ ] It goes on down to 5 %: "Battery nearly empty". Plugged in and out again: nothing more until it was above 20 %. (where: owner)
- [ ] A disk of 50 GB or more filled with a large file until less than 5 GB is free: the phone says so within ten minutes, once. (where: owner)
- [ ] A phone that was away when it happened says so soon after it connects, if it is still so. (where: owner)
- [ ] "Tell my phones about this computer" off in the computer app's Settings, or "Alerts from the computer" off on the phone: nothing comes. (where: owner)

## 328. The computer's open windows on the phone

Built 2026-12-31. "Open windows" in the menu of a computer's card, and in a session's menu, lists the windows open on the computer. It ran live on a headless Sway; no real phone, Windows PC or Hyprland has tried it yet.

- [ ] On the Windows PC the list is that of Alt+Tab, minimized windows too, with no strange entries. (where: owner)
- [ ] A tap brings a window up, also one that is minimized, and also while another program is in front and being typed in. (where: owner)
- [ ] Minimize and close work on Windows; a Notepad with unsaved text asks whether to save, and the phone says it is still open. (where: owner)
- [ ] A window with its own dialog open: closing it from the phone brings the dialog up and nothing is lost. (where: owner)
- [ ] A program run as administrator: the phone says that Windows does not let it be closed. (where: owner)
- [ ] On the Linux computer with Hyprland, windows are listed the last used first; a tap goes to one on another workspace, and close closes it. (where: owner)
- [ ] In a session, the sheet closes once the window came up. (where: owner)
- [ ] The computer locked: nothing happens to a window, and the phone says why. (where: power)
- [ ] "Open windows on phones" off in the computer app's Settings: the phone says where to turn it on. (where: owner)

## 329. Saved texts

Built 2026-12-31. "Saved texts" in the menu of a computer's card, and in a session's menu. It typed live on a headless Sway; no real phone or Windows PC has tried it yet.

- [ ] Write a text of three lines and tap it with a text editor open on the Windows PC: it is typed with its lines. (where: owner)
- [ ] One with "Press Enter after" in a chat's box is sent. (where: owner)
- [ ] The texts are still there after the phone restarts. (where: owner)
- [ ] In a session, the sheet closes once the text is typed. (where: owner)
- [ ] In a session on the Linux computer, "Send text" with a few thousand characters into a browser: all of it arrives and the browser stays open. (where: owner)
- [ ] "Type texts saved on phones" off in the computer app's Settings: the phone says where to turn it on. (where: owner)

## 330. Copied on the computer

Built 2026-12-31. With "Clipboard history" above 0 in the computer app's Settings, "Copied on the computer" in the menu of a computer's card lists its last copies. It ran live on a headless Sway; no real phone or Windows PC has tried it yet.

- [ ] Copy three texts on the Windows PC, one of them with the phone's Wi-Fi off: all three are listed, the newest first. (where: owner)
- [ ] A tap copies one to the phone; it pastes in another app. (where: owner)
- [ ] The screen button puts one on the computer's clipboard; it pastes there. (where: owner)
- [ ] A password copied from a password manager is not listed. (where: owner)
- [ ] "Clipboard history" 0: the phone says where to turn it on. (where: owner)

## 331. Text of a scanned paper

Built 2026-12-31. The words of a paper scanned with the phone are put in its PDF by the computer. Made pages were read on Linux; no real scan and no Windows PC yet.

- [ ] Scan a printed letter to the Windows PC; some seconds later open the PDF and search for a word in it: it is found, marked where it is printed. (where: owner)
- [ ] Select a line in the PDF and copy it: the text is right, with its spaces. (where: owner)
- [ ] The page looks as it did before. (where: owner)
- [ ] A page scanned a little crooked, to the Windows PC: a word searched for is marked along its line. (where: owner)
- [ ] The same with the Linux computer, `tesseract` installed. (where: linux)
- [ ] A Tamil page, with Tamil among the Windows languages or `tesseract-ocr-tam` installed. (where: owner)

## 332. First steps

Built 2026-12-31. A phone with no computer shows three steps, then a card on Home with the next one. Drawn pages only; no real phone has tried it yet.

- [ ] Install the app anew (or clear its data): Home shows the three steps, and "Add computer" leads through pairing. (where: owner)
- [ ] After pairing, the card's button opens the computer's screen; back on Home that step is ticked. (where: owner)
- [ ] "Choose a file" sends one, and its step is ticked once it has arrived. (where: owner)
- [ ] "What Pocketdesk can do" opens from the card and from Settings, and Back returns to where it was opened. (where: owner)
- [ ] "Skip" puts the card away, also after the app is closed and opened again. (where: owner)
- [ ] The app updated on a phone that already has a computer: no card. (where: owner)

## 333. Recorded steps

Built 2026-12-31. A deck button does again what was done once on the computer. Recorded and replayed live on X11 with made-up keys and clicks; no real keyboard, Windows PC or Hyprland yet.

- [ ] On the Windows PC: Settings, "Deck buttons", Add button, "Do recorded steps", Record; open Notepad from the Start menu, type a line, save with Ctrl+S, press Stop. The steps read as what was done, without the click on Stop. (where: owner)
- [ ] Save, then tap the button on the phone's Deck: the same happens on the computer. (where: owner)
- [ ] Tap it again while it runs: it stops, and no key stays held. (where: owner)
- [ ] Ctrl+Shift+F9 ends a recording. (where: owner)
- [ ] A drag, a double click and a click on a second monitor land where they were. (where: owner)
- [ ] With another screen size the phone says why nothing is clicked. (where: owner)
- [ ] On the Linux computer with Hyprland, in the `input` group: the same as on Windows; without the group, Record says what to do. (where: owner)

## 334. A folder kept both ways

Built 2026-12-31. The rules were tried on made-up folders and the wire on a stand-in phone; Android's storage itself was not.

- [ ] On the phone, Settings, "Folders kept on my computer": add a small test folder, turn on "Both ways", pick the same folder again, Run now. The files are in the computer's kept folder. (where: owner)
- [ ] On the computer, change one of them and add a new one, then Run now: both come to the phone, and the older copy is in `.pocketdesk-removed` in the phone's folder. (where: owner)
- [ ] Change the same file on both sides, then Run now: both have it twice, the phone's with "(phone <date>)" in its name. (where: owner)
- [ ] Delete a file on the computer, then Run now: it stays on the phone. With "Mirror deletions" on, Run now again: it goes, into `.pocketdesk-removed`. (where: owner)
- [ ] Take the phone off the network in the middle of a run with a large file, then Run now: it goes on, and no half file is in the folder. (where: owner)
- [ ] The same with a folder on a memory card. (where: owner)
- [ ] On the Windows PC the same, with a file open in a program: nothing of it is lost. (where: owner)
- [ ] Turn "Both ways" off, change a file on the phone, Run now: only that one is sent. (where: owner)
