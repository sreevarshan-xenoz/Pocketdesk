//! Linux capture backends: XDG Desktop Portal + PipeWire, and direct X11
//! `GetImage`. Moved verbatim out of `capture.rs`, which keeps the
//! OS-independent backend selection; the wlroots screencopy backend lives in
//! `capture_screencopy.rs`.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use ashpd::desktop::PersistMode;
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use pipewire::stream::StreamFlags;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, trace, warn};

use super::capture::{CaptureSession, monitor_rect};
use super::capture_cursor_pw::PwCursor;
use super::capture_pw_dmabuf::{self as pw_dma, OnError, PwDma, Step, Take};
use super::cursor_feed::CursorFeed;
use super::{StreamingConfig, VideoFrame};

/// Shared state between the PipeWire thread and stream callbacks.
struct StreamUserData {
    frame_tx: crate::streaming::latest_frame::FrameSender<VideoFrame>,
    cancel: CancellationToken,
    /// Actual negotiated width (updated by param_changed callback).
    width: AtomicU32,
    /// Actual negotiated height (updated by param_changed callback).
    height: AtomicU32,
    /// Frame counter for logging.
    frame_count: AtomicU64,
    /// The pointer's metadata, read from each buffer, when the stream was
    /// asked for it (local cursor).
    cursor: Option<std::sync::Mutex<PwCursor>>,
    /// Each frame is cut to the rectangle its buffer says is the picture
    /// (`SPA_META_VideoCrop`): a lent window's stream is as big as a screen
    /// with the window in a corner of it.
    crop_meta: bool,
    /// The last rectangle a lent window's buffer named that was good, for a
    /// buffer that names none.
    last_crop: std::sync::Mutex<Option<super::capture_video_crop::Region>>,
    /// The DMA-BUF side of the capture, when the card takes some of the
    /// compositor's buffers (see `capture_pw_dmabuf`).
    dma: Option<std::sync::Arc<PwDma>>,
    /// The `Meta` params the stream was connected with, offered again with
    /// each `update_params`.
    metas: Vec<Vec<u8>>,
    /// The session's configuration, for the formats offered again.
    config: StreamingConfig,
}

/// Whether the screencast portal can leave the pointer out of the picture
/// and send it as metadata, and the session wants that: the portal offers
/// [`CursorMode::METADATA`]. When it does, the stream is asked for the
/// metadata; otherwise the capture is as it was and the viewer keeps
/// whatever pointer there is in the picture. The feed is told the picture
/// has no pointer in it only once the PipeWire capture thread holds the
/// stream ([`spawn_pipewire_capture`]), so a session that fails later, or
/// falls back to another way, never leaves it saying so.
async fn metadata_cursor(
    screencast: &Screencast,
    cursor: Option<&CursorFeed>,
) -> Option<(CursorMode, CursorFeed)> {
    let feed = cursor?;
    let modes = tokio::time::timeout(Duration::from_secs(3), screencast.available_cursor_modes())
        .await
        .ok()?
        .ok()?;
    if !modes.contains(CursorMode::METADATA) {
        info!("The screencast portal offers no cursor metadata: the pointer stays as it was");
        return None;
    }
    Some((CursorMode::METADATA, feed.clone()))
}

/// Choose the PipeWire stream for the requested monitor from
/// `(node_id, position)` pairs: exact position match against the target
/// rect's origin, else the first stream (single-share dialogs and backends
/// that don't report positions).
fn pick_stream_node(
    streams: &[(u32, Option<(i32, i32)>)],
    want: Option<(i32, i32)>,
) -> Option<u32> {
    if let Some(pos) = want
        && let Some((node_id, _)) = streams.iter().find(|(_, p)| *p == Some(pos))
    {
        return Some(*node_id);
    }
    streams.first().map(|(node_id, _)| *node_id)
}

/// Start PipeWire screen capture.
///
/// This function:
/// 1. Creates an XDG Portal screencast session
/// 2. Extracts the PipeWire node ID from the portal response
/// 3. Spawns a background PipeWire client thread that receives frames
/// 4. Sends frames through the provided newest-frame slot
/// 5. Returns a [`CaptureSession`] that manages the capture lifetime
///
/// The capture runs continuously until `cancel` is triggered or the portal
/// session ends.
pub async fn start_capture(
    config: StreamingConfig,
    frame_tx: crate::streaming::latest_frame::FrameSender<VideoFrame>,
    cancel: CancellationToken,
    screen_grant: Option<std::path::PathBuf>,
    cursor: Option<CursorFeed>,
) -> Result<CaptureSession> {
    info!(
        "Starting screen capture: {}x{}@{}fps",
        config.width, config.height, config.fps
    );
    // "Unattended on GNOME" (off by default): mutter's own D-Bus API, which
    // asks no one. If it is missing or refuses, the portal below is used, and
    // the log says so once.
    if super::gnome_unattended::session_route() == super::gnome_unattended::Route::Mutter {
        match super::capture_mutter::start_capture(
            config.clone(),
            frame_tx.clone(),
            cancel.clone(),
            crate::streaming::portal_input::wanted(),
            cursor.clone(),
        )
        .await
        {
            Ok(session) => return Ok(session),
            Err(e) if super::gnome_unattended::first_fallback() => warn!(
                "Unattended GNOME capture through mutter did not start ({e:#}): using the screen-sharing portal"
            ),
            Err(e) => debug!("Mutter capture did not start ({e:#}): using the portal"),
        }
    }
    // N8: input goes through the portal here, so the screen and the input
    // come from one RemoteDesktop session, under one grant.
    // A desktop without RemoteDesktop, or one that refused it, still gets
    // its picture (N8 review); a dialog the owner cancelled is not asked
    // again, nor one left unanswered unless a kept grant restores the screen.
    if crate::streaming::portal_input::wanted() {
        match start_remote_desktop_capture(
            config.clone(),
            frame_tx.clone(),
            cancel.clone(),
            screen_grant.clone(),
            cursor.clone(),
        )
        .await
        {
            Ok(session) => return Ok(session),
            Err(e) => {
                let screen_token_saved = screen_grant
                    .as_deref()
                    .and_then(crate::portal_grant::read)
                    .is_some();
                match after_remote_failed(&e, screen_token_saved) {
                    AfterRemote::GiveUp => return Err(e),
                    AfterRemote::ScreenAlone => {
                        warn!("No remote desktop session ({e:#}): the screen alone, with no input")
                    }
                }
            }
        }
    }

    // Step 1: Create XDG Portal screencast session (with timeout to handle missing portal backends)
    let screencast = tokio::time::timeout(Duration::from_secs(10), Screencast::new())
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "Screencast portal unavailable (timeout after 10s) — is xdg-desktop-portal running?"
            )
        })?
        .context("Failed to create Screencast portal")?;

    debug!("Creating screencast session...");
    let session = tokio::time::timeout(
        Duration::from_secs(10),
        screencast.create_session(Default::default()),
    )
    .await
    .map_err(|_| anyhow::anyhow!("Portal request timed out — is xdg-desktop-portal running?"))?
    .context("Failed to create capture session")?;

    // Steps 2 to 4, the session closed on any failure (N8 review: a dialog
    // left up, and a session nobody held once it was answered).
    let picked = async {
        // Step 2: Select sources (monitor capture)
        // Determine which monitor to capture (F2: multi-monitor).
        // ashpd screencast captures all monitors; we'll select based on config.monitor_index.
        // For now, Portal captures primary monitor by default.
        let source_types = SourceType::MONITOR;
        // N8: with the owner's choice, ask the portal to keep its grant and
        // restore it from the token it gave last; a token it refuses only means
        // the dialog again.
        let saved = screen_grant.as_deref().and_then(crate::portal_grant::read);
        let (persist, token) =
            crate::portal_grant::request(screen_grant.is_some(), saved.as_deref());
        let persist_mode = persist_mode(persist);
        let metadata = metadata_cursor(&screencast, cursor.as_ref()).await;
        let pointer = metadata.as_ref().map(|(_, feed)| feed.clone());
        tokio::time::timeout(
            Duration::from_secs(10),
            screencast.select_sources(
                &session,
                SelectSourcesOptions::default()
                    .set_sources(Some(source_types))
                    .set_multiple(Some(true))
                    .set_cursor_mode(metadata.map(|(mode, _)| mode))
                    .set_persist_mode(persist_mode)
                    .set_restore_token(token),
            ),
        )
        .await
        .map_err(|_| anyhow::anyhow!("Portal request timed out — is xdg-desktop-portal running?"))?
        .context("Failed to select sources")?;

        // Step 3: Start capture and get PipeWire node ID
        debug!("Starting capture and waiting for PipeWire stream...");
        // The owner answers the dialog here the first time: room to read it.
        let token_sent = token.is_some();
        let asked = std::time::Instant::now();
        let response = tokio::time::timeout(
            START_WAIT,
            screencast.start(&session, None, Default::default()),
        )
        .await
        .map_err(|_| anyhow::Error::new(NoAnswer))?
        .context("Failed to start capture")?;
        note_slow_restore(token_sent, asked.elapsed());

        let streams = response
            .response()
            .context("No response from capture start")?;
        // Each start answers with a new token, to restore the grant next time.
        if let (Some(dir), Some(token)) = (screen_grant.as_deref(), streams.restore_token()) {
            match crate::portal_grant::write(dir, token) {
                Ok(()) => info!("Screen-sharing grant kept for the next session"),
                Err(e) => warn!(error = %e, "Could not keep the screen-sharing grant"),
            }
        }

        // Step 4: Pick the stream for the requested monitor. The portal grants one
        // stream per monitor the desktop user shared; the position match against
        // the xcap enumeration is what makes `monitor_index` mean the same thing
        // on both sides of the wire.
        let stream_infos: Vec<_> = streams
            .streams()
            .iter()
            .map(|s| {
                let size = s.size().unwrap_or((0, 0));
                info!(
                    "Available stream: node_id={}, size={}x{}, position={:?}",
                    s.pipe_wire_node_id(),
                    size.0,
                    size.1,
                    s.position()
                );
                (s.pipe_wire_node_id(), s.position())
            })
            .collect();
        let want = monitor_rect(config.monitor_index).map(|(x, y, _, _)| (x, y));
        if want.is_some()
            && !stream_infos
                .iter()
                .any(|(_, p)| want.is_some_and(|w| *p == Some(w)))
        {
            warn!("Monitor {want:?} not among the shared streams, falling back to the first one");
        }
        let node_id = pick_stream_node(&stream_infos, want)
            .context("No PipeWire stream available from screencast session")?;
        info!(
            "Selected node_id={} for monitor_index={}",
            node_id, config.monitor_index
        );
        Ok::<(u32, Option<CursorFeed>), anyhow::Error>((node_id, pointer))
    }
    .await;
    let (node_id, pointer) = match picked {
        Ok(picked) => picked,
        Err(e) => {
            let _ = session.close().await;
            return Err(e);
        }
    };
    // Closed when the capture ends, so no session outlives it.
    let closer = cancel.clone();
    tokio::spawn(async move {
        closer.cancelled().await;
        let _ = session.close().await;
    });

    // Step 5: Spawn the PipeWire capture thread
    let zero_copy =
        spawn_pipewire_capture(node_id, config.clone(), frame_tx, cancel.clone(), pointer)?;

    Ok(CaptureSession::new(config, cancel).with_zero_copy(zero_copy))
}

/// The PipeWire capture thread for the stream `node_id`. A `cursor` feed
/// means the stream was asked for the pointer as metadata, which leaves it
/// out of the picture: the feed says so from the moment the thread is
/// running until it ends, however it ends, and not otherwise.
pub(super) fn spawn_pipewire_capture(
    node_id: u32,
    config: StreamingConfig,
    frame_tx: crate::streaming::latest_frame::FrameSender<VideoFrame>,
    cancel: CancellationToken,
    cursor: Option<CursorFeed>,
) -> Result<std::sync::Arc<std::sync::atomic::AtomicBool>> {
    spawn_pipewire_capture_with(node_id, config, frame_tx, cancel, cursor, false)
}

/// [`spawn_pipewire_capture`] for the stream of one window (`crop_meta`): the
/// stream is asked for the rectangle of each buffer that is the picture, and
/// each frame is cut to it.
///
/// The returned switch is the capture's DMA-BUF switch, for the session that
/// carries it to the streamer (`CaptureSession::with_zero_copy`): true while
/// the capture may hand over frames still on the card. It starts true only
/// when the encoder could take them (the in-process VA-API one: Auto or
/// VA-API), the owner has not asked for copies (`capture_copy`) and the
/// stream is not a lent window's (cut on the processor, so it copies).
pub(super) fn spawn_pipewire_capture_with(
    node_id: u32,
    config: StreamingConfig,
    frame_tx: crate::streaming::latest_frame::FrameSender<VideoFrame>,
    cancel: CancellationToken,
    cursor: Option<CursorFeed>,
    crop_meta: bool,
) -> Result<std::sync::Arc<std::sync::atomic::AtomicBool>> {
    let zero_copy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(dmabuf_allowed(
        &config,
        crop_meta,
        super::dmabuf::copy_forced(),
    )));
    let thread_zero_copy = zero_copy.clone();
    // Held by the thread: dropped when it ends, and when the spawn fails.
    let apart = cursor.as_ref().map(CursorFeed::apart);
    std::thread::Builder::new()
        .name("pipewire-capture".into())
        .spawn(move || {
            let _apart = apart;
            if let Err(e) = run_pipewire_capture(
                node_id,
                &config,
                frame_tx,
                cancel,
                cursor,
                crop_meta,
                thread_zero_copy,
            ) {
                error!("PipeWire capture thread exited with error: {e}");
            } else {
                info!("PipeWire capture thread exited normally");
            }
        })
        .context("Failed to spawn PipeWire capture thread")?;
    Ok(zero_copy)
}

/// Whether a PipeWire capture may start on DMA-BUF buffers: only the
/// in-process VA-API encoder takes one (Auto, or VA-API pinned), the owner has
/// not asked for copies, and the stream is not a lent window's, whose frames
/// are cut to the window's rectangle on the processor.
fn dmabuf_allowed(config: &StreamingConfig, crop_meta: bool, copy_forced: bool) -> bool {
    !crop_meta
        && !copy_forced
        && matches!(
            config.hardware_encoder,
            super::HardwareEncoder::Auto | super::HardwareEncoder::Vaapi
        )
}

/// How long the portal's Start may take: the first time, the owner reads
/// and answers its dialog (N8 review: 10 s failed a slow first grant).
const START_WAIT: Duration = Duration::from_secs(60);

/// The portal's dialog went unanswered for [`START_WAIT`].
#[derive(Debug)]
struct NoAnswer;

impl std::fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "No one answered the screen-sharing dialog at the computer within a minute: \
             someone there must allow it once (\"Remember the screen-sharing grant\" keeps it)",
        )
    }
}

impl std::error::Error for NoAnswer {}

/// What follows a RemoteDesktop session that did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterRemote {
    /// End the session with the error: no second dialog.
    GiveUp,
    /// Share the screen alone, with no input.
    ScreenAlone,
}

/// Whether to fall back to the screen alone after the RemoteDesktop session
/// failed with `e`. A cancelled dialog is never asked again. An unanswered
/// one (no one at the desk) falls back only when a kept ScreenCast grant
/// should restore with no dialog; without one, a second dialog would only
/// double the wait to two minutes (KDE Plasma 6.8, 2026-10-31). A desktop
/// without RemoteDesktop, or one that failed, still gets its picture.
fn after_remote_failed(e: &anyhow::Error, screen_token_saved: bool) -> AfterRemote {
    let cancelled = e.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<ashpd::Error>(),
            Some(ashpd::Error::Response(
                ashpd::desktop::ResponseError::Cancelled
            ))
        )
    });
    let unanswered = e.chain().any(|cause| cause.is::<NoAnswer>());
    if cancelled || (unanswered && !screen_token_saved) {
        AfterRemote::GiveUp
    } else {
        AfterRemote::ScreenAlone
    }
}

/// A kept grant was sent but Start took long: the portal refused the token
/// and asked at the desk instead (a revoked grant, or one kept under another
/// app id, as after the update that named the server). Said once in the log,
/// so a host that stalls with no one at it explains itself.
fn note_slow_restore(token_sent: bool, took: Duration) {
    if token_sent && took > Duration::from_secs(5) {
        warn!(
            "The kept screen-sharing grant was not taken ({}s to start): the desktop asked again",
            took.as_secs()
        );
    }
}

/// What the portal is asked to do with its grant (N8).
fn persist_mode(persist: crate::portal_grant::Persist) -> PersistMode {
    match persist {
        crate::portal_grant::Persist::No => PersistMode::DoNot,
        crate::portal_grant::Persist::UntilRevoked => PersistMode::ExplicitlyRevoked,
    }
}

/// N8: the screen with the keyboard and pointer, through one RemoteDesktop
/// session, where the input injector has no other way in (GNOME and KDE
/// without uinput). One grant covers both, kept as the screen's is when the
/// owner chose so. A worker owns the session for the capture's life and
/// takes the injector's events ([`crate::streaming::portal_input`]).
async fn start_remote_desktop_capture(
    config: StreamingConfig,
    frame_tx: crate::streaming::latest_frame::FrameSender<VideoFrame>,
    cancel: CancellationToken,
    screen_grant: Option<std::path::PathBuf>,
    cursor: Option<CursorFeed>,
) -> Result<CaptureSession> {
    use ashpd::desktop::remote_desktop::{DeviceType, RemoteDesktop, SelectDevicesOptions};
    let unavailable =
        || anyhow::anyhow!("Portal request timed out — is xdg-desktop-portal running?");
    let remote = tokio::time::timeout(Duration::from_secs(10), RemoteDesktop::new())
        .await
        .map_err(|_| unavailable())?
        .context("Failed to create the RemoteDesktop portal")?;
    let screencast = tokio::time::timeout(Duration::from_secs(10), Screencast::new())
        .await
        .map_err(|_| unavailable())?
        .context("Failed to create Screencast portal")?;
    let session = tokio::time::timeout(
        Duration::from_secs(10),
        remote.create_session(Default::default()),
    )
    .await
    .map_err(|_| unavailable())?
    .context("Failed to create the remote desktop session")?;

    // The session closed on any failure from here (N8 review).
    let picked = async {
        let saved = screen_grant
            .as_deref()
            .and_then(crate::portal_grant::read_remote);
        let (persist, token) =
            crate::portal_grant::request(screen_grant.is_some(), saved.as_deref());
        tokio::time::timeout(
            Duration::from_secs(10),
            remote.select_devices(
                &session,
                SelectDevicesOptions::default()
                    .set_devices(DeviceType::KEYBOARD | DeviceType::POINTER)
                    .set_persist_mode(persist_mode(persist))
                    .set_restore_token(token),
            ),
        )
        .await
        .map_err(|_| unavailable())?
        .context("Failed to select the keyboard and pointer")?;
        let metadata = metadata_cursor(&screencast, cursor.as_ref()).await;
        let pointer = metadata.as_ref().map(|(_, feed)| feed.clone());
        tokio::time::timeout(
            Duration::from_secs(10),
            screencast.select_sources(
                &session,
                SelectSourcesOptions::default()
                    .set_sources(Some(SourceType::MONITOR))
                    .set_multiple(Some(true))
                    .set_cursor_mode(metadata.map(|(mode, _)| mode)),
            ),
        )
        .await
        .map_err(|_| unavailable())?
        .context("Failed to select sources")?;
        // The owner answers the dialog here the first time: room to read it.
        let token_sent = token.is_some();
        let asked = std::time::Instant::now();
        let started =
            tokio::time::timeout(START_WAIT, remote.start(&session, None, Default::default()))
                .await
                .map_err(|_| anyhow::Error::new(NoAnswer))?
                .context("Failed to start the remote desktop session")?
                .response()
                .context("No response from the remote desktop start")?;
        note_slow_restore(token_sent, asked.elapsed());
        if let (Some(dir), Some(token)) = (screen_grant.as_deref(), started.restore_token()) {
            match crate::portal_grant::write_remote(dir, token) {
                Ok(()) => info!("Screen-sharing grant kept for the next session"),
                Err(e) => warn!(error = %e, "Could not keep the screen-sharing grant"),
            }
        }

        let stream_infos: Vec<_> = started
            .streams()
            .iter()
            .map(|s| (s.pipe_wire_node_id(), s.position()))
            .collect();
        let want = monitor_rect(config.monitor_index).map(|(x, y, _, _)| (x, y));
        let node_id = pick_stream_node(&stream_infos, want)
            .context("No PipeWire stream available from the remote desktop session")?;
        let size = started
            .streams()
            .iter()
            .find(|s| s.pipe_wire_node_id() == node_id)
            .and_then(|s| s.size())
            .map(|(w, h)| (w.max(1) as u32, h.max(1) as u32))
            .unwrap_or((config.width, config.height));
        info!(
            "Remote desktop session: node_id={node_id}, {}x{}, input through the portal",
            size.0, size.1
        );
        Ok::<(u32, (u32, u32), Option<CursorFeed>), anyhow::Error>((node_id, size, pointer))
    }
    .await;
    let (node_id, size, pointer) = match picked {
        Ok(picked) => picked,
        Err(e) => {
            let _ = session.close().await;
            return Err(e);
        }
    };

    // The worker: the injector's events, in order, until the capture ends.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let registered = crate::streaming::portal_input::register(tx);
    let (refused_tx, refused_rx) = tokio::sync::watch::channel(false);
    let worker_cancel = cancel.clone();
    tokio::spawn(async move {
        let _registered = registered;
        let mut said = false;
        let wheel = crate::streaming::portal_input::session_wheel_style();
        info!(?wheel, "Portal wheel notches");
        // Fine turns not yet a whole step, where the portal takes steps.
        let mut rest = crate::streaming::wheel::Notches::default();
        loop {
            tokio::select! {
                _ = worker_cancel.cancelled() => break,
                event = rx.recv() => match event {
                    Some(told) => {
                        let done = apply_portal_event(&remote, &session, node_id, size, wheel, &mut rest, told.event).await;
                        if let Some(heard) = told.heard {
                            let _ = heard.send(done.is_ok());
                        }
                        if let Err(e) = done {
                            // Said once a session: input dead and silent
                            // is worse than one line (N8 review).
                            if !std::mem::replace(&mut said, true) {
                                warn!(error = %e, "Portal input not taken");
                            }
                            // A session closed to input (GNOME's "Allow
                            // Remote Interaction" off): the phone is told.
                            if crate::streaming::portal_input::input_refused_text(&e.to_string()) {
                                let _ = refused_tx.send(true);
                            }
                        }
                    }
                    // Only its own capture's end closes the session.
                    None => {
                        worker_cancel.cancelled().await;
                        break;
                    }
                },
            }
        }
        let _ = session.close().await;
    });

    let zero_copy =
        spawn_pipewire_capture(node_id, config.clone(), frame_tx, cancel.clone(), pointer)?;
    Ok(CaptureSession::new(config, cancel)
        .with_zero_copy(zero_copy)
        .with_input_refused(refused_rx))
}

/// Make the portal call that turns the wheel, if any. A smooth call says
/// `finish` (the end of a series, no kinetic scroll after it) for a whole
/// notch, which is a series of its own; a fine turn is one of many, so it
/// does not. xdg-desktop-portal-kde, the only backend told smooth calls
/// (`WheelStyle::Smooth`), reads no options at all (its
/// `NotifyPointerAxis` passes `dx`, `dy` to KWin's fake input and nothing
/// else), so there is no series to end there.
async fn turn_portal_wheel(
    remote: &ashpd::desktop::remote_desktop::RemoteDesktop,
    session: &ashpd::desktop::Session<ashpd::desktop::remote_desktop::RemoteDesktop>,
    call: Option<crate::streaming::portal_input::WheelCall>,
    finish: bool,
) -> ashpd::Result<()> {
    use crate::streaming::portal_input::WheelCall;
    use ashpd::desktop::remote_desktop::{Axis, NotifyPointerAxisOptions};
    match call {
        None => Ok(()),
        Some(WheelCall::Discrete { axis, steps }) => {
            let axis = if axis == 0 {
                Axis::Vertical
            } else {
                Axis::Horizontal
            };
            remote
                .notify_pointer_axis_discrete(session, axis, steps, Default::default())
                .await
        }
        Some(WheelCall::Smooth { dx, dy }) => {
            let options = NotifyPointerAxisOptions::default().set_finish(finish);
            remote.notify_pointer_axis(session, dx, dy, options).await
        }
    }
}

/// Tell the portal one input event (N8).
async fn apply_portal_event(
    remote: &ashpd::desktop::remote_desktop::RemoteDesktop,
    session: &ashpd::desktop::Session<ashpd::desktop::remote_desktop::RemoteDesktop>,
    stream: u32,
    size: (u32, u32),
    wheel: crate::streaming::portal_input::WheelStyle,
    rest: &mut crate::streaming::wheel::Notches,
    event: crate::streaming::portal_input::PortalEvent,
) -> ashpd::Result<()> {
    use crate::streaming::portal_input::{
        PortalEvent, absolute_position, fine_wheel_call, wheel_call,
    };
    use ashpd::desktop::remote_desktop::KeyState;
    let state = |pressed: bool| {
        if pressed {
            KeyState::Pressed
        } else {
            KeyState::Released
        }
    };
    match event {
        PortalEvent::Motion { dx, dy } => {
            remote
                .notify_pointer_motion(session, dx, dy, Default::default())
                .await
        }
        PortalEvent::Absolute { x_norm, y_norm } => {
            let (x, y) = absolute_position(x_norm, y_norm, size);
            remote
                .notify_pointer_motion_absolute(session, stream, x, y, Default::default())
                .await
        }
        PortalEvent::Button { code, pressed } => {
            remote
                .notify_pointer_button(session, code, state(pressed), Default::default())
                .await
        }
        PortalEvent::Scroll { axis, steps } => {
            turn_portal_wheel(remote, session, wheel_call(wheel, axis, steps), true).await
        }
        PortalEvent::FineScroll { axis, v120 } => {
            turn_portal_wheel(
                remote,
                session,
                fine_wheel_call(wheel, axis, v120, rest),
                false,
            )
            .await
        }
        PortalEvent::Key { code, pressed } => {
            remote
                .notify_keyboard_keycode(session, code, state(pressed), Default::default())
                .await
        }
        PortalEvent::Keysym { sym, pressed } => {
            remote
                .notify_keyboard_keysym(session, sym, state(pressed), Default::default())
                .await
        }
    }
}

/// Run the PipeWire capture loop in a dedicated thread.
fn run_pipewire_capture(
    node_id: u32,
    config: &StreamingConfig,
    frame_tx: crate::streaming::latest_frame::FrameSender<VideoFrame>,
    cancel: CancellationToken,
    cursor: Option<CursorFeed>,
    crop_meta: bool,
    zero_copy: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<()> {
    info!("PipeWire capture thread started, connecting to node {node_id}");

    // Before the probe: it runs the card's EGL and VA-API on this thread, and
    // a session that ended meanwhile need not pay for it.
    if cancel.is_cancelled() {
        return Ok(());
    }

    // The card's side of the DMA-BUF capture (what it takes, found before the
    // stream offers anything); none when this session copies.
    let dma = PwDma::open(config, &zero_copy);

    // Initialize PipeWire
    pipewire::init();

    // Create the main loop (event loop)
    let mainloop = pipewire::main_loop::MainLoopBox::new(None)
        .context("Failed to create PipeWire main loop")?;

    // Create the context
    let context = pipewire::context::ContextBox::new(mainloop.loop_(), None)
        .context("Failed to create PipeWire context")?;

    // Connect to the PipeWire daemon
    let core = context
        .connect(None)
        .context("Failed to connect to PipeWire daemon")?;

    // Create stream properties for video capture. The formats are offered
    // to connect() below; the one chosen comes in param_changed.
    let stream_props = pipewire::properties::properties! {
        *pipewire::keys::MEDIA_TYPE => "Video",
        *pipewire::keys::MEDIA_CATEGORY => "Capture",
        *pipewire::keys::MEDIA_ROLE => "Screen",
    };

    // Create the stream
    let stream = pipewire::stream::StreamBox::new(&core, "pocketdesk-capture", stream_props)
        .context("Failed to create PipeWire stream")?;

    // The `Meta` params: with the pointer as metadata (local cursor) the
    // buffers are asked to carry its record, and a lent window's to say which
    // part of them is the window. Offered again with each `update_params`.
    let mut metas: Vec<Vec<u8>> = Vec::new();
    if cursor.is_some() {
        metas.push(super::capture_cursor_pw::meta_param_pod()?);
    }
    if crop_meta {
        metas.push(super::capture_video_crop::meta_param_pod()?);
    }

    // Set up shared state for callbacks
    let user_data = StreamUserData {
        frame_tx,
        cancel: cancel.clone(),
        width: AtomicU32::new(config.width),
        height: AtomicU32::new(config.height),
        frame_count: AtomicU64::new(0),
        cursor: cursor.map(|feed| std::sync::Mutex::new(PwCursor::new(feed))),
        crop_meta,
        last_crop: std::sync::Mutex::new(None),
        dma: dma.clone(),
        metas: metas.clone(),
        config: config.clone(),
    };

    // Create local listener with param_changed and process callbacks
    let _listener = stream
        .add_local_listener_with_user_data(user_data)
        .param_changed(|stream, ud, id, param| {
            on_param_changed(stream, id, param, ud);
        })
        .add_buffer(|_stream, ud, buffer| {
            if let Some(dma) = &ud.dma {
                dma.buffer_added(buffer);
            }
        })
        .remove_buffer(|_stream, ud, buffer| {
            if let Some(dma) = &ud.dma {
                dma.buffer_removed(buffer);
            }
        })
        .state_changed(|_stream, ud, _old, new| {
            if let Some(why) = stream_failed(&new) {
                // With DMA-BUF offered the failure may be DMA-BUF's (a
                // `Buffers` param nobody can satisfy, a link that breaks
                // after the DMA-BUF-only format, a buffer that cannot be
                // mapped): the main loop connects the stream again with the
                // memory format, once.
                if let Some(dma) = &ud.dma
                    && dma.stream_error(&why) == OnError::Reconnect
                {
                    return;
                }
                // A link that cannot agree a format (a portal offering none of
                // the formats) or that breaks: said, and the capture ends,
                // rather than an active stream with no frame (review N2).
                error!("{why}");
                ud.cancel.cancel();
            }
        })
        .process(|stream, ud| {
            on_process(stream, ud);
        })
        .register()
        .context("Failed to register stream listener")?;

    // Connect the stream to the specific PipeWire node, offering the formats
    // the encoder takes. A stream that offers none is never given one: the
    // link stays unnegotiated and no frame ever comes (seen on KDE Plasma
    // 6.8, 2026-10-31). Memory buffers, as no modifier is offered; the
    // format chosen is learned in the param_changed callback.
    // With DMA-BUF buffers possible, the format with the modifiers the card
    // takes comes first and the memory format after it.
    let dma_format = match &dma {
        Some(dma) => Some(video_format_pod_with(config, dma.modifiers())?),
        None => None,
    };
    let dma_format = dma_format
        .as_deref()
        .map(|bytes| {
            libspa::pod::Pod::from_bytes(bytes)
                .context("The capture's DMA-BUF video format is not a pod")
        })
        .transpose()?;
    let format = video_format_pod(config)?;
    let format =
        libspa::pod::Pod::from_bytes(&format).context("The capture's video format is not a pod")?;
    let meta_pods = pods_of(&metas)?;
    let mut params: Vec<&libspa::pod::Pod> = dma_format.into_iter().collect();
    params.push(format);
    params.extend(meta_pods);
    stream
        .connect(
            libspa::utils::Direction::Input,
            Some(node_id),
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .with_context(|| format!("Failed to connect stream to node {node_id}"))?;

    // Activate the stream to start receiving frames
    stream
        .set_active(true)
        .context("Failed to activate stream")?;

    info!("PipeWire stream connected and active, entering main loop");

    // A frame still on the card holds its stream buffer until the encoder is
    // done with it, and gives it back from another thread: a descriptor that
    // wakes this loop is how the buffer gets back to the stream's own thread.
    let _wake = match &dma {
        Some(dma) => Some(mainloop.loop_().add_io(
            std::fs::File::from(dma.wake_fd()?),
            libspa::support::system::IoFlags::IN,
            |wake| {
                use std::io::Read;
                // Reading clears the counter; nothing is lost if it is empty.
                let _ = wake.read(&mut [0u8; 8]);
            },
        )),
        None => None,
    };

    // Run the main loop until cancellation
    loop {
        mainloop
            .loop_()
            .iterate(pipewire::loop_::Timeout::Finite(Duration::from_millis(100)));
        if let Some(dma) = &dma {
            for buffer in dma.returned() {
                // SAFETY: a buffer of this stream that no frame holds any
                // more and that the stream has not freed (`returned` names
                // only live ones), queued back on the stream's own thread.
                unsafe { stream.queue_raw_buffer(buffer) };
            }
            if dma.reconnect_wanted()
                && let Err(e) = reconnect_for_memory(&stream, node_id, config, &metas)
            {
                error!("The PipeWire stream did not connect again on memory buffers: {e:#}");
                cancel.cancel();
            }
            if dma.plain_wanted() {
                ask_for_memory(&stream, config, &metas);
            }
            if dma.memory_ignored() {
                // Asked for memory buffers and still sent DMA-BUF ones: a
                // frozen picture is worse than an ended capture that says why.
                error!(
                    "The compositor keeps sending DMA-BUF buffers after being asked for memory ones; the capture ends"
                );
                cancel.cancel();
            }
        }
        if cancel.is_cancelled() {
            info!("Cancellation received, exiting PipeWire main loop");
            break;
        }
    }

    info!("PipeWire capture thread shutting down");
    if let Some(dma) = &dma {
        // Frames that outlive the stream give nothing back to it.
        dma.close();
    }

    // Clean up
    let _ = stream.set_active(false);
    let _ = stream.disconnect();

    Ok(())
}

/// The `EnumFormat` the capture offers: raw video in the byte orders the
/// encoder reads as `bgra` (BGRx first, as compositors share no alpha), any
/// size, any rate up to 1000 fps, preferring the configured ones.
fn video_format_pod(config: &StreamingConfig) -> Result<Vec<u8>> {
    video_format_pod_with(config, &[])
}

/// [`video_format_pod`] for DMA-BUF buffers when `modifiers` is not empty: the
/// same format and size and rate, with the modifiers the card takes (tiled
/// first) as a choice the compositor picks from. The modifier is mandatory
/// and left unfixed (`DONT_FIXATE`), the way compositors expect a consumer
/// that has a GPU of its own to offer it: the one allocating chooses.
fn video_format_pod_with(config: &StreamingConfig, modifiers: &[u64]) -> Result<Vec<u8>> {
    use libspa::param::format::{FormatProperties, MediaSubtype, MediaType};
    use libspa::param::video::VideoFormat;
    use libspa::utils::{Fraction, Rectangle};
    let mut object = libspa::pod::object!(
        libspa::utils::SpaTypes::ObjectParamFormat,
        libspa::param::ParamType::EnumFormat,
        libspa::pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        libspa::pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        libspa::pod::property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA
        ),
        libspa::pod::property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle {
                width: config.width.max(1),
                height: config.height.max(1)
            },
            Rectangle {
                width: 1,
                height: 1
            },
            Rectangle {
                width: 16384,
                height: 16384
            }
        ),
        libspa::pod::property!(
            FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            Fraction {
                num: config.fps.max(1),
                denom: 1
            },
            Fraction { num: 0, denom: 1 },
            Fraction {
                num: 1000,
                denom: 1
            }
        ),
    );
    if !modifiers.is_empty() {
        use libspa::pod::{ChoiceValue, Property, PropertyFlags, Value};
        use libspa::utils::{Choice, ChoiceEnum, ChoiceFlags};
        let all: Vec<i64> = modifiers.iter().map(|&m| m as i64).collect();
        let modifier = Property {
            key: FormatProperties::VideoModifier.as_raw(),
            flags: PropertyFlags::MANDATORY | PropertyFlags::DONT_FIXATE,
            value: Value::Choice(ChoiceValue::Long(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Enum {
                    default: all[0],
                    alternatives: all,
                },
            ))),
        };
        // After the format, before the size: the order of the keys.
        let at = object
            .properties
            .iter()
            .position(|p| p.key == FormatProperties::VideoSize.as_raw())
            .unwrap_or(object.properties.len());
        object.properties.insert(at, modifier);
    }
    let (cursor, _) = libspa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &libspa::pod::Value::Object(object),
    )
    .map_err(|e| anyhow::anyhow!("The capture's video format did not serialize: {e:?}"))?;
    Ok(cursor.into_inner())
}

/// The format the capture settled on with the DMA-BUF `modifier` fixed: what
/// it answers a compositor that left the modifier for the consumer to pick.
fn fixed_format_pod(
    config: &StreamingConfig,
    format: libspa::param::video::VideoFormat,
    size: libspa::utils::Rectangle,
    modifier: u64,
) -> Result<Vec<u8>> {
    use libspa::param::format::{FormatProperties, MediaSubtype, MediaType};
    use libspa::pod::{Property, PropertyFlags, Value};
    use libspa::utils::Fraction;
    let mut modifier = Property::new(
        FormatProperties::VideoModifier.as_raw(),
        Value::Long(modifier as i64),
    );
    modifier.flags = PropertyFlags::MANDATORY;
    let mut object = libspa::pod::object!(
        libspa::utils::SpaTypes::ObjectParamFormat,
        libspa::param::ParamType::EnumFormat,
        libspa::pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        libspa::pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        libspa::pod::property!(FormatProperties::VideoFormat, Id, format),
        libspa::pod::property!(FormatProperties::VideoSize, Rectangle, size),
        libspa::pod::property!(
            FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            Fraction {
                num: config.fps.max(1),
                denom: 1
            },
            Fraction { num: 0, denom: 1 },
            Fraction {
                num: 1000,
                denom: 1
            }
        ),
    );
    object.properties.insert(3, modifier);
    let (cursor, _) = libspa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &libspa::pod::Value::Object(object),
    )
    .map_err(|e| anyhow::anyhow!("The capture's fixed video format did not serialize: {e:?}"))?;
    Ok(cursor.into_inner())
}

/// `bytes` as pods.
fn pods_of(bytes: &[Vec<u8>]) -> Result<Vec<&libspa::pod::Pod>> {
    bytes
        .iter()
        .map(|b| libspa::pod::Pod::from_bytes(b).context("A param of the capture is not a pod"))
        .collect()
}

/// Send the stream's params: `first` then the `Meta` params. A failure is
/// said and the stream goes on as it was.
fn update(stream: &pipewire::stream::Stream, first: &[Vec<u8>], metas: &[Vec<u8>]) {
    let all: Vec<Vec<u8>> = first.iter().chain(metas).cloned().collect();
    match pods_of(&all) {
        Ok(mut pods) => {
            if let Err(e) = stream.update_params(&mut pods) {
                warn!("The PipeWire stream did not take its new params: {e}");
            }
        }
        Err(e) => warn!("{e:#}"),
    }
}

/// DMA-BUF is given up: the stream is offered the memory format only and
/// memory buffers, so the compositor settles on those.
fn ask_for_memory(stream: &pipewire::stream::Stream, config: &StreamingConfig, metas: &[Vec<u8>]) {
    let (Ok(format), Ok(buffers)) = (
        video_format_pod(config),
        pw_dma::buffers_param_pod(pw_dma::Kind::Memory),
    ) else {
        return;
    };
    update(stream, &[format, buffers], metas);
}

/// The stream failed with DMA-BUF offered: disconnect it and connect it
/// again with the memory format only (no `Buffers` param is left over from
/// the first connection to ask for DMA-BUFs).
fn reconnect_for_memory(
    stream: &pipewire::stream::Stream,
    node_id: u32,
    config: &StreamingConfig,
    metas: &[Vec<u8>],
) -> Result<()> {
    let _ = stream.disconnect();
    let format = video_format_pod(config)?;
    let format =
        libspa::pod::Pod::from_bytes(&format).context("The capture's video format is not a pod")?;
    let meta_pods = pods_of(metas)?;
    let mut params: Vec<&libspa::pod::Pod> = vec![format];
    params.extend(meta_pods);
    stream
        .connect(
            libspa::utils::Direction::Input,
            Some(node_id),
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .with_context(|| format!("Failed to connect stream to node {node_id} again"))?;
    stream
        .set_active(true)
        .context("Failed to activate stream again")?;
    info!("The PipeWire stream is connected again, memory buffers only");
    Ok(())
}

/// What to say when the stream reached `state` and failed.
fn stream_failed(state: &pipewire::stream::StreamState) -> Option<String> {
    match state {
        pipewire::stream::StreamState::Error(why) => {
            Some(format!("The screen's PipeWire stream failed ({why})"))
        }
        _ => None,
    }
}

/// Handle the param_changed callback to learn the negotiated video format.
fn on_param_changed(
    stream: &pipewire::stream::Stream,
    id: u32,
    param: Option<&libspa::pod::Pod>,
    user_data: &StreamUserData,
) {
    if id != libspa::param::ParamType::Format.as_raw() {
        return;
    }

    let Some(param) = param else {
        debug!("param_changed: format removed");
        return;
    };

    let Some(video_info) = negotiated(id, param) else {
        warn!("Failed to parse video format from param_changed");
        return;
    };
    let format = video_info.format();
    let size = video_info.size();
    let framerate = video_info.framerate();

    info!(
        "Negotiated video format: {:?}, {}x{}@{}/{}fps",
        format, size.width, size.height, framerate.num, framerate.denom
    );

    // Update the actual dimensions for frame capture
    user_data.width.store(size.width, Ordering::Relaxed);
    user_data.height.store(size.height, Ordering::Relaxed);

    // DMA-BUF: a format with a modifier asks for more than a memory one.
    let Some(dma) = &user_data.dma else {
        return;
    };
    match dma.step(pw_dma::modifier_prop(param).as_ref()) {
        Step::Memory => debug!("The PipeWire stream settled on memory buffers"),
        // The modifier was left open for the consumer to pick: fix it, and
        // the compositor answers with the fixed format (below).
        Step::Fixate(modifier) => match fixed_format_pod(&user_data.config, format, size, modifier)
        {
            Ok(fixed) => {
                debug!("Fixing the PipeWire stream's DMA-BUF modifier to {modifier:#x}");
                update(stream, &[fixed], &user_data.metas);
            }
            Err(e) => warn!("{e:#}"),
        },
        // The format is fixed and the card takes it: ask for DMA-BUF buffers.
        Step::Ready(modifier) => match pw_dma::buffers_param_pod(pw_dma::Kind::DmaBuf) {
            Ok(buffers) => {
                info!(
                    "The PipeWire stream settled on DMA-BUF buffers (modifier {modifier:#x}), {}x{}",
                    size.width, size.height
                );
                update(stream, &[buffers], &user_data.metas);
            }
            Err(e) => warn!("{e:#}"),
        },
        // Said when it was decided; the main loop sends the memory format.
        Step::GiveUp(_) => {}
    }
}

/// The video format a `param_changed` of `id` settled on, when it is the
/// stream's Format (`SPA_PARAM_Format`, 4; this was checked against 0,
/// `SPA_PARAM_Invalid`, so the frames kept the configured size whatever the
/// compositor sent, 2026-10-31).
fn negotiated(id: u32, param: &libspa::pod::Pod) -> Option<libspa::param::video::VideoInfoRaw> {
    if id != libspa::param::ParamType::Format.as_raw() {
        return None;
    }
    let mut video_info = libspa::param::video::VideoInfoRaw::new();
    video_info.parse(param).ok()?;
    Some(video_info)
}

/// Where a chunk's pixels lie in its mapped data of `map_len` bytes, and
/// their rows' stride: from the chunk's offset, at most its size; none for
/// a chunk marked corrupted or empty. A stride of zero or below (bottom-up
/// rows) is read as tightly packed rows of `width` 4-byte pixels.
fn chunk_pixels(
    map_len: usize,
    offset: u32,
    size: u32,
    stride: i32,
    width: u32,
    corrupted: bool,
) -> Option<(std::ops::Range<usize>, u32)> {
    if corrupted || size == 0 {
        return None;
    }
    let start = offset as usize;
    let end = start.checked_add(size as usize)?.min(map_len);
    if start >= end {
        return None;
    }
    let stride = u32::try_from(stride)
        .ok()
        .filter(|&s| s > 0)
        .unwrap_or_else(|| width.saturating_mul(4));
    Some((start..end, stride))
}

/// A buffer taken from the stream, handed back as it is dropped. The safe
/// `pipewire::buffer::Buffer` does the same but shows no metadata, which
/// the pointer's record (local cursor) is.
struct Dequeued<'s> {
    stream: &'s pipewire::stream::Stream,
    raw: *mut pipewire::sys::pw_buffer,
}

impl<'s> Dequeued<'s> {
    fn take(stream: &'s pipewire::stream::Stream) -> Option<Self> {
        // SAFETY: the pointer is checked for null, and handed back to the
        // same stream exactly once, by `Drop`.
        let raw = unsafe { stream.dequeue_raw_buffer() };
        (!raw.is_null()).then_some(Self { stream, raw })
    }

    fn spa(&self) -> *mut libspa::sys::spa_buffer {
        // SAFETY: `raw` is a valid `pw_buffer` until it is queued again.
        unsafe { (*self.raw).buffer }
    }

    fn datas_mut(&mut self) -> &mut [libspa::buffer::Data] {
        let buffer = self.spa();
        // SAFETY: the same reading of the `spa_buffer` as
        // `pipewire::buffer::Buffer::datas_mut` makes: `Data` is a
        // transparent wrapper of `spa_data`.
        unsafe {
            if !buffer.is_null() && (*buffer).n_datas > 0 && !(*buffer).datas.is_null() {
                std::slice::from_raw_parts_mut(
                    (*buffer).datas as *mut libspa::buffer::Data,
                    (*buffer).n_datas as usize,
                )
            } else {
                &mut []
            }
        }
    }

    /// The raw buffer, which a frame now holds: it is not queued back when
    /// `self` is dropped (a lease gives it back later).
    fn keep(self) -> *mut pipewire::sys::pw_buffer {
        let this = std::mem::ManuallyDrop::new(self);
        this.raw
    }

    /// The pointer's record in this buffer, if it carries one.
    fn cursor_record(&self) -> Option<&[u8]> {
        // SAFETY: the buffer is valid and not queued while `self` lives.
        unsafe { super::capture_cursor_pw::cursor_meta(self.spa()) }
    }

    /// The rectangle of this buffer that is the picture, if it carries a record
    /// (an empty one is returned as it is: [`part`](super::capture_video_crop::part) drops it).
    fn crop_record(&self) -> Option<(i32, i32, i32, i32)> {
        // SAFETY: the buffer is valid and not queued while `self` lives.
        unsafe { super::capture_video_crop::crop_meta(self.spa()) }
            .and_then(super::capture_video_crop::parse)
    }
}

impl Drop for Dequeued<'_> {
    fn drop(&mut self) {
        // SAFETY: `raw` came from this stream's `dequeue_raw_buffer`.
        unsafe { self.stream.queue_raw_buffer(self.raw) };
    }
}

/// Handle the process callback -- dequeue frames and send them through the channel.
fn on_process(stream: &pipewire::stream::Stream, user_data: &StreamUserData) {
    // Dequeue an available buffer
    let Some(mut buffer) = Dequeued::take(stream) else {
        trace!("No buffer available in process callback");
        return;
    };

    // The pointer's record comes before the picture is looked at: a buffer
    // that only moved the pointer carries no picture (local cursor).
    if let Some(cursor) = &user_data.cursor
        && let Some(record) = buffer.cursor_record()
    {
        let width = user_data.width.load(Ordering::Relaxed);
        let height = user_data.height.load(Ordering::Relaxed);
        cursor
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .update(record, width, height);
    }

    // A DMA-BUF buffer (the card imports it where it is) becomes a frame that
    // holds the stream's buffer; anything else is copied out below.
    if let Some(dma) = &user_data.dma {
        let width = user_data.width.load(Ordering::Relaxed);
        let height = user_data.height.load(Ordering::Relaxed);
        match dma.take(buffer.raw, width, height) {
            Take::Copy => {}
            Take::Nothing | Take::Drop => return,
            Take::Frame(gpu) => {
                buffer.keep();
                let count = user_data.frame_count.fetch_add(1, Ordering::Relaxed);
                if count.is_multiple_of(30) {
                    debug!("Captured DMA-BUF frame #{count}: {width}x{height}");
                }
                send_frame(
                    user_data,
                    VideoFrame {
                        data: Vec::new(),
                        width,
                        height,
                        stride: width * 4,
                        timestamp: Instant::now(),
                        gpu: Some(gpu),
                        repeat: false,
                    },
                );
                return;
            }
        }
    }

    // The part of the buffer that is the picture, copied out before the
    // buffer's data is borrowed.
    let crop = if user_data.crop_meta {
        buffer.crop_record()
    } else {
        None
    };

    // Access the buffer data
    let datas = buffer.datas_mut();
    if datas.is_empty() {
        warn!("Buffer has no data planes");
        return;
    }

    let data = &mut datas[0];

    // Get chunk info first (where the pixels are, and the rows' stride)
    let (offset, size, stride, corrupted) = {
        let chunk = data.chunk();
        (
            chunk.offset(),
            chunk.size(),
            chunk.stride(),
            chunk
                .flags()
                .contains(libspa::buffer::ChunkFlags::CORRUPTED),
        )
    };

    // Then get the data slice
    let Some(data_slice) = data.data() else {
        trace!("Buffer data pointer is null");
        return;
    };

    // Get the actual negotiated dimensions
    let width = user_data.width.load(Ordering::Relaxed);
    let height = user_data.height.load(Ordering::Relaxed);

    let Some((range, stride)) =
        chunk_pixels(data_slice.len(), offset, size, stride, width, corrupted)
    else {
        return;
    };
    let size = range.len();
    let frame_data = data_slice[range].to_vec();

    // Update frame counter
    let count = user_data.frame_count.fetch_add(1, Ordering::Relaxed);

    if count.is_multiple_of(30) {
        debug!("Captured frame #{count}: size={size}B, {width}x{height}, stride={stride}");
    }

    let mut frame = VideoFrame {
        data: frame_data,
        width,
        height,
        stride,
        timestamp: Instant::now(),
        gpu: None,
        repeat: false,
    };
    // A lent window: only the part the stream says is the window, and when
    // that cannot be told, nothing (the stream is a screen's size with the
    // window in a corner).
    if user_data.crop_meta {
        use super::capture_video_crop::{Part, part};
        let mut last = user_data
            .last_crop
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match part(width, height, crop, *last) {
            Part::Whole => *last = None,
            Part::Cut((x, y, w, h)) => {
                if !frame.crop_region(x, y, w, h) {
                    debug!("A lent window's frame could not be cut: dropped");
                    return;
                }
                *last = Some((x, y, w, h));
            }
            Part::Drop => {
                debug!("A lent window's frame is not shown to be the window: dropped");
                return;
            }
        }
    }
    send_frame(user_data, frame);
}

/// Send the frame through the channel.
fn send_frame(user_data: &StreamUserData, frame: VideoFrame) {
    // Use try_send to implement Latest-Frame-Wins by dropping the newest frame if full.
    match user_data.frame_tx.try_send(frame) {
        Ok(_) => {}
        Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
            // Ignore Full error to drop the frame if encoder is busy
        }
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
            // Channel closed -- receiver dropped, stop capturing.
            debug!("Frame channel closed, stopping capture");
            user_data.cancel.cancel();
        }
    }
}

/// Quick check whether PipeWire portal is available (lightweight probe).
pub(super) async fn try_portal_available() -> bool {
    // Try creating a screencast session — if it fails, portal isn't available
    match Screencast::new().await {
        Ok(screencast) => match screencast.create_session(Default::default()).await {
            Ok(_session) => true,
            Err(e) => {
                debug!("Portal session creation failed: {e}");
                false
            }
        },
        Err(e) => {
            debug!("Portal unavailable: {e}");
            false
        }
    }
}

/// Quick check whether X11 display is accessible.
pub(super) fn check_x11_available() -> bool {
    use x11rb::rust_connection::RustConnection;

    match RustConnection::connect(None) {
        Ok((_conn, _screen_num)) => true,
        Err(e) => {
            debug!("X11 connection failed: {e}");
            false
        }
    }
}

// ---------------------------------------------------------------------------
// X11 screen capture (fallback when PipeWire portal isn't available)
// ---------------------------------------------------------------------------

/// Start X11 screen capture using X GetImage for screen capture.
///
/// This is a fallback when PipeWire/Portal isn't available (e.g., bare X11
/// sessions without a working portal). For Wayland, use the PipeWire path via
/// `start_capture()`.
pub(super) async fn start_x11_capture(
    config: StreamingConfig,
    frame_tx: crate::streaming::latest_frame::FrameSender<VideoFrame>,
    cancel: CancellationToken,
) -> Result<CaptureSession> {
    use x11rb::connection::Connection;
    use x11rb::rust_connection::RustConnection;

    info!("Starting X11 screen capture");

    let (conn, screen_num) =
        RustConnection::connect(None).context("Failed to connect to X11 display")?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;

    // Get the actual screen dimensions
    let screen_width = screen.width_in_pixels as u32;
    let screen_height = screen.height_in_pixels as u32;
    info!("X11 screen: {}x{}", screen_width, screen_height);

    // Per-monitor capture (F2: multi-monitor): grab the xcap-enumerated rect
    // for `config.monitor_index`; frames then reach the encoder through the
    // same size-rebuild path as window crops. Out-of-range or a failed
    // enumeration keeps the legacy whole-root grab clamped to the config size.
    let whole_screen = || CaptureRegion {
        x: 0,
        y: 0,
        width: config.width.min(screen_width),
        height: config.height.min(screen_height),
    };
    let region = match monitor_rect(config.monitor_index) {
        Some((x, y, width, height)) => match (i16::try_from(x), i16::try_from(y)) {
            (Ok(x), Ok(y)) => {
                info!(
                    "X11 capture target: monitor {} at ({x},{y}) {width}x{height}",
                    config.monitor_index
                );
                CaptureRegion {
                    x,
                    y,
                    width,
                    height,
                }
            }
            _ => {
                warn!("Monitor offset {x},{y} outside i16 GetImage range, capturing whole screen");
                whole_screen()
            }
        },
        None => whole_screen(),
    };

    // Spawn the capture loop on a blocking thread
    let cap_cancel = cancel.clone();
    std::thread::Builder::new()
        .name("x11-capture".into())
        .spawn(move || {
            if let Err(e) =
                run_x11_capture_loop(conn, root, region, config.fps, frame_tx, cap_cancel)
            {
                error!("X11 capture thread exited with error: {e}");
            }
        })
        .context("Failed to spawn X11 capture thread")?;

    Ok(CaptureSession::new(config, cancel))
}

/// Rectangle of the virtual screen to grab each frame (monitor-local on
/// multi-monitor setups, whole-root as the legacy fallback).
#[derive(Clone, Copy)]
struct CaptureRegion {
    x: i16,
    y: i16,
    width: u32,
    height: u32,
}

/// Run the X11 capture loop, sending frames through the channel.
///
/// Frame pacing is variable-rate: an unchanged grab is not forwarded to the
/// encoder at all, and once the screen goes static the loop backs its polling
/// off to `IDLE_FPS` so a still desktop costs ~10 GetImage round-trips per
/// second instead of 60 encodes. The Wayland/PipeWire path is already
/// damage-driven; this mirrors that behaviour for X11.
fn run_x11_capture_loop(
    conn: x11rb::rust_connection::RustConnection,
    root: u32,
    region: CaptureRegion,
    fps: u32,
    frame_tx: crate::streaming::latest_frame::FrameSender<VideoFrame>,
    cancel: CancellationToken,
) -> Result<()> {
    use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};

    /// Poll rate for a static screen — matches the "5–15 fps when idle" target.
    const IDLE_FPS: u64 = 10;

    let frame_interval = Duration::from_micros(1_000_000 / fps as u64);
    let idle_interval = Duration::from_micros(1_000_000 / IDLE_FPS.min(fps as u64));
    let mut frame_count = 0u64;
    let mut idle = false;
    let mut prev_frame: Option<Vec<u8>> = None;

    loop {
        if cancel.is_cancelled() {
            info!("X11 capture cancelled");
            break;
        }

        let frame_start = Instant::now();

        // Capture the screen using GetImage
        let result = conn.get_image(
            ImageFormat::Z_PIXMAP,
            root,
            region.x, // monitor x in the virtual screen
            region.y, // monitor y in the virtual screen
            region.width as u16,
            region.height as u16,
            !0, // plane mask (all planes)
        );

        match result {
            Ok(cookie) => match cookie.reply() {
                Ok(reply) => {
                    let frame_data = reply.data.to_vec();
                    let stride = region.width * 4;

                    // Change detection: only forward (and stay at full fps) when
                    // pixels actually moved. A cheap byte compare vs. encoding a
                    // whole frame.
                    if prev_frame.as_ref() != Some(&frame_data) {
                        if idle {
                            debug!("X11 capture: screen active, resuming {fps} fps pacing");
                            idle = false;
                        }
                        frame_count += 1;
                        if frame_count.is_multiple_of(30) {
                            debug!(
                                "X11 capture: frame #{}, {}x{}",
                                frame_count, region.width, region.height
                            );
                        }

                        let frame = VideoFrame {
                            data: frame_data.clone(),
                            width: region.width,
                            height: region.height,
                            stride,
                            timestamp: Instant::now(),
                            gpu: None,
                            repeat: false,
                        };
                        // Send frame to pipeline. prev_frame only advances when
                        // the frame actually reached the pipeline — if the
                        // encoder backlog forced a drop, the next poll must
                        // still see it as a change and retry.
                        match frame_tx.try_send(frame) {
                            Ok(_) => prev_frame = Some(frame_data),
                            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {}
                            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                debug!("Frame channel closed, stopping capture");
                                break;
                            }
                        }
                    } else if !idle {
                        info!("X11 capture: screen static, dropping to {IDLE_FPS} fps idle pacing");
                        idle = true;
                    }

                    // Pace: full rate while frames are being forwarded, idle
                    // rate once the screen is static.
                    let target = if idle { idle_interval } else { frame_interval };
                    let elapsed = frame_start.elapsed();
                    if elapsed < target {
                        std::thread::sleep(target - elapsed);
                    }
                }
                Err(e) => {
                    error!("X11 GetImage reply error: {e}");
                    std::thread::sleep(Duration::from_millis(100));
                }
            },
            Err(e) => {
                error!("X11 GetImage request error: {e}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    info!("X11 capture thread shut down after {} frames", frame_count);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_capture_offers_raw_bgr_video_at_the_configured_size_and_rate() {
        use libspa::param::format::{FormatProperties, MediaSubtype, MediaType};
        use libspa::param::video::VideoFormat;
        use libspa::pod::{ChoiceValue, Value};
        use libspa::utils::{Choice, ChoiceEnum, Fraction, Id, Rectangle};
        let config = StreamingConfig {
            width: 1280,
            height: 720,
            fps: 30,
            ..StreamingConfig::default()
        };
        let bytes = video_format_pod(&config).unwrap();
        let (_, value) =
            libspa::pod::deserialize::PodDeserializer::deserialize_any_from(&bytes).unwrap();
        let Value::Object(object) = value else {
            panic!("not an object: {value:?}");
        };
        assert_eq!(object.id, libspa::param::ParamType::EnumFormat.as_raw());
        let find = |key: FormatProperties| {
            object
                .properties
                .iter()
                .find(|p| p.key == key.as_raw())
                .map(|p| p.value.clone())
                .unwrap_or_else(|| panic!("no {key:?}"))
        };
        assert_eq!(
            find(FormatProperties::MediaType),
            Value::Id(Id(MediaType::Video.as_raw()))
        );
        assert_eq!(
            find(FormatProperties::MediaSubtype),
            Value::Id(Id(MediaSubtype::Raw.as_raw()))
        );
        let Value::Choice(ChoiceValue::Id(Choice(
            _,
            ChoiceEnum::Enum {
                default,
                alternatives,
            },
        ))) = find(FormatProperties::VideoFormat)
        else {
            panic!("the formats are not an enum");
        };
        assert_eq!(default, Id(VideoFormat::BGRx.as_raw()));
        assert!(alternatives.contains(&Id(VideoFormat::BGRA.as_raw())));
        let Value::Choice(ChoiceValue::Rectangle(Choice(_, ChoiceEnum::Range { default, .. }))) =
            find(FormatProperties::VideoSize)
        else {
            panic!("the size is not a range");
        };
        assert_eq!(
            default,
            Rectangle {
                width: 1280,
                height: 720
            }
        );
        let Value::Choice(ChoiceValue::Fraction(Choice(_, ChoiceEnum::Range { default, min, .. }))) =
            find(FormatProperties::VideoFramerate)
        else {
            panic!("the rate is not a range");
        };
        assert_eq!(default, Fraction { num: 30, denom: 1 });
        assert_eq!(min, Fraction { num: 0, denom: 1 });
    }

    #[test]
    fn dma_buf_buffers_are_for_the_in_process_vaapi_encoder_and_whole_screens_only() {
        use crate::streaming::HardwareEncoder;
        let with = |hardware_encoder| StreamingConfig {
            hardware_encoder,
            ..StreamingConfig::default()
        };
        assert!(dmabuf_allowed(&with(HardwareEncoder::Auto), false, false));
        assert!(dmabuf_allowed(&with(HardwareEncoder::Vaapi), false, false));
        assert!(!dmabuf_allowed(&with(HardwareEncoder::Nvenc), false, false));
        assert!(!dmabuf_allowed(
            &with(HardwareEncoder::Software),
            false,
            false
        ));
        // The owner's setting, and a lent window's stream (cut on the processor).
        assert!(!dmabuf_allowed(&with(HardwareEncoder::Auto), false, true));
        assert!(!dmabuf_allowed(&with(HardwareEncoder::Auto), true, false));
    }

    #[test]
    fn the_dma_buf_format_offers_the_modifiers_unfixed_and_the_memory_one_has_none() {
        use libspa::param::format::FormatProperties;
        use libspa::pod::{PropertyFlags, Value};
        let config = StreamingConfig::default();
        let tiled = 0x0100_0000_0000_0002u64;
        let bytes = video_format_pod_with(&config, &[tiled, 0]).unwrap();
        let (_, value) =
            libspa::pod::deserialize::PodDeserializer::deserialize_any_from(&bytes).unwrap();
        let Value::Object(object) = value else {
            panic!("not an object");
        };
        // The keys stay in order: format, modifier, size, rate.
        let keys: Vec<u32> = object.properties.iter().map(|p| p.key).collect();
        let at = |k: FormatProperties| keys.iter().position(|&x| x == k.as_raw()).unwrap();
        assert!(at(FormatProperties::VideoFormat) < at(FormatProperties::VideoModifier));
        assert!(at(FormatProperties::VideoModifier) < at(FormatProperties::VideoSize));
        let prop = &object.properties[at(FormatProperties::VideoModifier)];
        assert!(prop.flags.contains(PropertyFlags::MANDATORY));
        assert!(prop.flags.contains(PropertyFlags::DONT_FIXATE));
        // Read back as the capture reads a compositor's: ours, tiled first.
        let pod = libspa::pod::Pod::from_bytes(&bytes).unwrap();
        assert_eq!(
            pw_dma::modifier_prop(pod),
            Some(pw_dma::ModifierProp::Open(vec![tiled, 0]))
        );
        // The memory format has no modifier at all.
        let plain = video_format_pod(&config).unwrap();
        let pod = libspa::pod::Pod::from_bytes(&plain).unwrap();
        assert_eq!(pw_dma::modifier_prop(pod), None);
    }

    #[test]
    fn the_fixed_format_names_one_modifier_and_keeps_the_negotiated_size() {
        use libspa::param::format::FormatProperties;
        use libspa::param::video::VideoFormat;
        use libspa::pod::Value;
        use libspa::utils::Rectangle;
        let config = StreamingConfig::default();
        let size = Rectangle {
            width: 1920,
            height: 1080,
        };
        let modifier = 0x0100_0000_0000_0001u64;
        let bytes = fixed_format_pod(&config, VideoFormat::BGRx, size, modifier).unwrap();
        let pod = libspa::pod::Pod::from_bytes(&bytes).unwrap();
        assert_eq!(
            pw_dma::modifier_prop(pod),
            Some(pw_dma::ModifierProp::Fixed(modifier))
        );
        let (_, value) =
            libspa::pod::deserialize::PodDeserializer::deserialize_any_from(&bytes).unwrap();
        let Value::Object(object) = value else {
            panic!("not an object");
        };
        let size_prop = object
            .properties
            .iter()
            .find(|p| p.key == FormatProperties::VideoSize.as_raw())
            .unwrap();
        assert_eq!(size_prop.value, Value::Rectangle(size));
        // The settled format parses as a video format the capture reads.
        let info = negotiated(libspa::param::ParamType::Format.as_raw(), pod).unwrap();
        assert_eq!(info.format(), VideoFormat::BGRx);
        assert_eq!(info.size().width, 1920);
    }

    #[test]
    fn the_size_the_compositor_settled_on_is_read_from_the_format_param() {
        use libspa::param::ParamType;
        use libspa::param::format::{FormatProperties, MediaSubtype, MediaType};
        use libspa::param::video::VideoFormat;
        use libspa::utils::{Fraction, Rectangle};
        let object = libspa::pod::object!(
            libspa::utils::SpaTypes::ObjectParamFormat,
            ParamType::Format,
            libspa::pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
            libspa::pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
            libspa::pod::property!(FormatProperties::VideoFormat, Id, VideoFormat::BGRx),
            libspa::pod::property!(
                FormatProperties::VideoSize,
                Rectangle,
                Rectangle {
                    width: 1280,
                    height: 720
                }
            ),
            libspa::pod::property!(
                FormatProperties::VideoFramerate,
                Fraction,
                Fraction { num: 0, denom: 1 }
            ),
        );
        let (cursor, _) = libspa::pod::serialize::PodSerializer::serialize(
            std::io::Cursor::new(Vec::new()),
            &libspa::pod::Value::Object(object),
        )
        .unwrap();
        let bytes = cursor.into_inner();
        let pod = libspa::pod::Pod::from_bytes(&bytes).unwrap();

        let info = negotiated(ParamType::Format.as_raw(), pod).expect("the format");
        assert_eq!(
            info.size(),
            Rectangle {
                width: 1280,
                height: 720
            }
        );
        assert_eq!(info.format(), VideoFormat::BGRx);
        // Only the Format param is the one settled on.
        assert!(negotiated(ParamType::EnumFormat.as_raw(), pod).is_none());
        assert!(negotiated(0, pod).is_none());
    }

    #[test]
    fn after_a_failed_remote_session_the_screen_alone_only_when_it_asks_no_one() {
        use AfterRemote::{GiveUp, ScreenAlone};
        let unanswered = anyhow::Error::new(NoAnswer).context("Failed to start");
        // No one at the desk and no kept screen grant: a second dialog
        // would only double the wait.
        assert_eq!(after_remote_failed(&unanswered, false), GiveUp);
        // A kept ScreenCast grant restores with no dialog: the picture.
        assert_eq!(after_remote_failed(&unanswered, true), ScreenAlone);
        // The owner cancelled: never asked again, kept grant or not.
        let cancelled = anyhow::Error::new(ashpd::Error::Response(
            ashpd::desktop::ResponseError::Cancelled,
        ))
        .context("Failed to start");
        assert_eq!(after_remote_failed(&cancelled, false), GiveUp);
        assert_eq!(after_remote_failed(&cancelled, true), GiveUp);
        // No RemoteDesktop portal, or one that failed: the screen alone.
        let failed =
            anyhow::Error::new(ashpd::Error::Response(ashpd::desktop::ResponseError::Other));
        assert_eq!(after_remote_failed(&failed, false), ScreenAlone);
        let timed_out = anyhow::anyhow!("Portal request timed out");
        assert_eq!(after_remote_failed(&timed_out, false), ScreenAlone);
    }

    #[test]
    fn a_chunks_pixels_start_at_its_offset_and_a_bad_stride_is_packed_rows() {
        // Offset and size inside the map, stride as given.
        assert_eq!(
            chunk_pixels(10_000, 64, 4096, 512, 128, false),
            Some((64..4160, 512))
        );
        // A size past the map's end is cut at the end.
        assert_eq!(
            chunk_pixels(1000, 100, 4096, 512, 128, false),
            Some((100..1000, 512))
        );
        // Zero or negative (bottom-up) stride: packed rows of the width.
        assert_eq!(
            chunk_pixels(4096, 0, 4096, 0, 128, false),
            Some((0..4096, 512))
        );
        assert_eq!(
            chunk_pixels(4096, 0, 4096, -512, 128, false),
            Some((0..4096, 512))
        );
        // Corrupted, empty, or an offset past the map: no frame.
        assert_eq!(chunk_pixels(4096, 0, 4096, 512, 128, true), None);
        assert_eq!(chunk_pixels(4096, 0, 0, 512, 128, false), None);
        assert_eq!(chunk_pixels(4096, 5000, 10, 512, 128, false), None);
    }

    #[test]
    fn a_failed_stream_is_said_and_others_are_not() {
        use pipewire::stream::StreamState;
        let why = stream_failed(&StreamState::Error("no more input formats".into()))
            .expect("an error is said");
        assert!(why.contains("no more input formats"));
        assert_eq!(stream_failed(&StreamState::Streaming), None);
        assert_eq!(stream_failed(&StreamState::Paused), None);
    }

    #[test]
    fn pick_stream_matches_position() {
        let streams = [(10u32, Some((0, 0))), (20, Some((1920, 0)))];
        assert_eq!(pick_stream_node(&streams, Some((1920, 0))), Some(20));
        assert_eq!(pick_stream_node(&streams, Some((0, 0))), Some(10));
    }

    #[test]
    fn pick_stream_falls_back_to_first() {
        let streams = [(10u32, Some((0, 0))), (20, Some((1920, 0)))];
        // Unknown target position → first stream.
        assert_eq!(pick_stream_node(&streams, Some((3840, 0))), Some(10));
        // No target (enumeration failed / index out of range) → first stream.
        assert_eq!(pick_stream_node(&streams, None), Some(10));
        // Backend that reports no positions → first stream.
        let unpositioned = [(7u32, None), (8, None)];
        assert_eq!(pick_stream_node(&unpositioned, Some((0, 0))), Some(7));
        assert_eq!(pick_stream_node(&[], Some((0, 0))), None);
    }
}
