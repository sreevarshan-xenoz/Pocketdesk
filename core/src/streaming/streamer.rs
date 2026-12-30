//! Streaming loop orchestration
//!
//! Wires together capture → encoder → QUIC send into a single coordinated pipeline.
//! Manages lifecycle, error handling, and graceful shutdown.

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{Instrument, debug, error, info, warn};
use uuid::Uuid;

use super::audio::{AudioConfig, AudioEncoder as AudioOpusEncoder};
use super::audio_capture;
use super::bitrate::{DeliveryCeiling, LossCeiling, slow_link_fps};
use super::capture;
use super::connection::{Connection, QuinnConnection, SharedConnection};
use super::encoder::VideoEncoder;
use super::in_flight::{InFlight, MAX_VIDEO_IN_FLIGHT, in_flight_window};
use super::input_packet::{InputPacket, PRESET_AUTO, preset_bitrate_ceil};
use super::session_telemetry::{SessionOutcome, SessionRecorder};
use super::transport::{self, CertManager, StreamServer, StreamTransportConfig};
use super::{EncodedPacket, StreamingConfig, VideoCodec, VideoFrame};
use crate::protocol::permissions::{Capability, DevicePermissions};

/// How long a session may hear nothing from its client before it is ended.
/// Clients report their link every second, so this is many missed reports,
/// not a quiet desktop.
const CLIENT_SILENT_LIMIT: Duration = Duration::from_secs(30);

/// The longest one input packet may take to arrive once its stream opens.
const CLIENT_PACKET_READ: Duration = Duration::from_secs(5);

/// How often the connection monitor checks for that silence.
const SILENCE_CHECK: Duration = Duration::from_secs(5);

/// Whether a mic packet from a session stays here (PC10 review): a
/// computer's start and frames while its session is view-only. Its stop
/// always passes, so "Pocketdesk Mic" never outlives it; a phone's mic
/// goes on in a view-only session (R4 E2).
fn mic_held_back(mic_needs_control: bool, enabled: bool, view_only: bool) -> bool {
    mic_needs_control && enabled && view_only
}

/// Whether a client unheard for `silent` has abandoned its session.
fn client_went_silent(silent: Duration) -> bool {
    silent >= CLIENT_SILENT_LIMIT
}

/// What a session gate answers, eventually: the session's permissions, or
/// `None` to reject it (see [`StreamingServer::set_session_gate`]).
pub type SessionGateFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = Option<DevicePermissions>> + Send>>;
type SessionGate =
    std::sync::Arc<dyn Fn(SessionClaim) -> SessionGateFuture + Send + Sync + 'static>;

/// What a session says about itself, and what its connection proved, for
/// the session gate to judge.
#[derive(Debug, Clone)]
pub struct SessionClaim {
    /// The device id the client announced (a claim, not a proof).
    pub device_id: Option<String>,
    /// Where it connected from, for the owner's approval prompt.
    pub peer: std::net::SocketAddr,
    /// The key the connection proved it holds (device keys).
    pub peer_key: Option<super::PeerKey>,
    /// The WAN key the client says it dials with, on this session.
    pub iroh_id: Option<String>,
}

/// What a client announced in its config streams.
#[derive(Debug, Default)]
struct ClientClaim {
    device_id: Option<String>,
    iroh_id: Option<String>,
    /// The phone as a remote: no screen, no sound (T10i).
    input_only: bool,
    /// The phone shows its own screen here (T10k): input only too, as the
    /// computer sends it nothing to watch.
    cast: bool,
    /// Sound both ways and nothing else (N5).
    sound: bool,
    /// The phone's sound alone, played here (M7): no input, no picture
    /// either way, and no window.
    phone_sound: bool,
    /// A cast for this computer's camera (F6 part 2): its picture goes to a
    /// camera device, not a window. Said with [`super::client::CAST_WEBCAM_FLAG`].
    webcam: bool,
    /// A cast of app windows only (Phone apps tier 2), no screen of the
    /// phone's. Said with [`super::client::CAST_WINDOWS_FLAG`].
    windows: bool,
    /// The client needs no idle repeats of a screen that has not changed
    /// (another computer's window). Said with
    /// [`super::client::CODEC_CAP_NO_IDLE_REPEATS`], in the codec caps.
    no_idle_repeats: bool,
    /// The client draws the other computer's pointer itself. Said with
    /// [`super::client::CODEC_CAP_LOCAL_CURSOR`], in the codec caps.
    local_cursor: bool,
}

/// Tells the relay a cast ended, however its session ends (T10k).
struct CastEnded {
    tx: mpsc::Sender<super::cast::CastEvent>,
    session_id: u64,
}

impl Drop for CastEnded {
    fn drop(&mut self) {
        // A full channel loses this, and the relay then sees the session's
        // keyframe channel closed instead.
        let _ = self.tx.try_send(super::cast::CastEvent::End {
            session_id: self.session_id,
        });
    }
}

/// What a screen session's ready stream says this computer takes (E3): a
/// pen only for a phone whose input is taken (E3 review: one in view-only
/// was offered a pen whose every stroke was dropped), and whether its input
/// is taken at all (BK7: another computer's window says it is view-only),
/// and which system this computer runs (PC4: that window offers its keys),
/// and whether its microphone is played here (PC10 review: that window
/// says why nothing is heard), and whether its absolute moves land on the
/// screen it shows (PC11 on Linux: another window of that computer may
/// then take control).
fn screen_feature_byte(input: bool, mic: bool, per_screen: bool) -> u8 {
    let mut byte = super::client::SCREEN_FEATURES_SAID
        | super::client::SCREEN_FEATURE_SYSTEM_SAID
        | super::client::SCREEN_FEATURE_MIC_SAID;
    if mic {
        byte |= super::client::SCREEN_FEATURE_MIC;
    }
    if per_screen {
        byte |= super::client::SCREEN_FEATURE_PER_SCREEN;
    }
    if cfg!(windows) {
        byte |= super::client::SCREEN_FEATURE_WINDOWS;
    }
    if input {
        byte |= super::client::SCREEN_FEATURE_PEN | super::client::SCREEN_FEATURE_INPUT;
    }
    byte
}

/// The ready stream said again once a session's input is found refused (a
/// GNOME dialog answered with "Allow Remote Interaction" off): the same
/// header and feature byte as the first, with input and the pen gone, which
/// a client takes over what the first said (it keeps the last).
fn input_refused_ready(mic: bool, per_screen: bool) -> Vec<u8> {
    let header = super::transport::PacketHeader {
        sequence: 0,
        stream_kind: super::transport::STREAM_KIND_READY,
        is_keyframe: false,
        timestamp_us: 0,
    };
    let mut said = header.as_bytes().to_vec();
    said.push(screen_feature_byte(false, mic, per_screen));
    said
}

/// Wait until the capture's input is found refused, then say so to the
/// phone on a ready stream ([`input_refused_ready`]): the log said it
/// already, and a phone whose taps do nothing needs to know why. Ends with
/// the session.
async fn tell_input_refused(
    connection: SharedConnection,
    mut refused: watch::Receiver<bool>,
    mic: bool,
    per_screen: bool,
    cancel: CancellationToken,
) {
    while !*refused.borrow_and_update() {
        tokio::select! {
            _ = cancel.cancelled() => return,
            changed = refused.changed() => if changed.is_err() { return },
        }
    }
    warn!("This computer's session takes no input: telling the phone it is view-only");
    match connection.open_uni().await {
        Ok(mut ready) => {
            if let Err(e) = ready.write_all(&input_refused_ready(mic, per_screen)).await {
                debug!(error = %e, "Could not tell the phone its input is refused");
            }
            let _ = ready.finish();
        }
        Err(e) => debug!(error = %e, "Could not tell the phone its input is refused"),
    }
}

/// What a remote's ready stream says this computer offers it (G4): a laser
/// only for a phone whose input is taken, where the dot can be drawn.
fn remote_feature_byte(input: bool, laser: bool, phone_sound: bool) -> u8 {
    let mut byte = super::client::REMOTE_FEATURES_SAID;
    if input && laser {
        byte |= super::client::REMOTE_FEATURE_LASER;
    }
    // K5: a cast's sound is taken.
    if phone_sound {
        byte |= super::client::REMOTE_FEATURE_PHONE_SOUND;
    }
    byte
}

/// Whether a session without a picture drops `packet`: it is about a
/// picture, or a sound the session does not have. A remote (T10i) has no
/// sound; a sound session (N5) is the computer's mic, so it keeps the mic.
fn about_the_stream(packet: &InputPacket, sound: bool) -> bool {
    match packet {
        InputPacket::Mic { .. } => !sound,
        _ => matches!(
            packet,
            InputPacket::MouseMoveAbs { .. }
                | InputPacket::Pen(_)
                | InputPacket::Draw(_)
                | InputPacket::RequestKeyframe
                | InputPacket::WindowCrop { .. }
                | InputPacket::FullQuality { .. }
                | InputPacket::QualityPreset { .. }
        ),
    }
}

/// A rectangle as `(x, y, width, height)`.
pub type Rect = (i32, i32, u32, u32);

/// Where this computer's input backend lands an absolute move
/// (`InputPacket::MouseMoveAbs`, 0..=65535 per axis), for the session
/// showing one screen. The server's injector knows it, so the server says
/// it through [`set_absolute_space`]; Windows needs no word (its
/// `SendInput` always spans the desktop layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbsoluteSpace {
    /// Not known (an X server's enigo, or no injector yet): the move goes on
    /// as it came, over the whole desktop, and the session does not say its
    /// clicks land on its screen.
    Unknown,
    /// The move already lands on the session's screen: the desktop has one
    /// screen, or the backend injects per screen (the RemoteDesktop
    /// portal's stream).
    Screen,
    /// The backend spans `layout`, the box around every screen, and the
    /// session's screen is `monitor` in it, both in the same units (a
    /// Wayland compositor's logical pixels).
    Layout { monitor: Rect, layout: Rect },
}

/// What the server's injector says of a session's screen ([`AbsoluteSpace`]).
/// A session is bound to the output its monitor index names when it starts
/// (`bind`, to a key for that output, such as its name), as its capture is,
/// and then asks where that output is for each absolute move (`space`), so
/// a screen moved, rescaled or reordered is followed and the clicks stay on
/// the screen the picture shows. Both must answer at once, from what the
/// server already knows (never a compositor round trip): `bind` says `None`
/// while it cannot tell which output the index names, and `space` says
/// [`AbsoluteSpace::Unknown`] while a change is not yet read, or once the
/// output is gone or its name is not its own.
#[derive(Debug, Clone, Copy)]
pub struct AbsoluteSpaces {
    pub bind: fn(u32) -> Option<u32>,
    pub space: fn(u32) -> AbsoluteSpace,
}

static ABSOLUTE_SPACE: std::sync::OnceLock<AbsoluteSpaces> = std::sync::OnceLock::new();

/// Name where the server's input backend lands an absolute move (Linux:
/// the per-screen remap of a computer's screen windows, PC11). Set once at
/// start; later calls change nothing.
pub fn set_absolute_space(spaces: AbsoluteSpaces) {
    let _ = ABSOLUTE_SPACE.set(spaces);
}

/// Where a whole-monitor session's absolute pointer input has to land.
///
/// The phone normalizes such a tap over the video frame, which is one
/// monitor. Windows injects absolute moves over the whole desktop layout,
/// so with two monitors a tap in the middle of the stream landed in the
/// middle of *both* screens. A cropped (single-window) session needs no
/// remap: the phone already normalizes those over the layout box the
/// server reports. Linux's uinput absolute device and the compositor's
/// virtual pointer span the compositor's layout too, in logical pixels,
/// so the server says the session's screen there ([`AbsoluteSpace`]).
#[derive(Debug, Clone, Copy, PartialEq)]
struct PointerSpace {
    monitor: Rect,
    layout: Rect,
}

impl PointerSpace {
    /// The space for a session capturing monitor `index` on Windows (`None`
    /// when the frame already is the whole layout), from xcap's rectangles
    /// at the session's start.
    fn for_monitor(index: u32) -> Option<Self> {
        let space = Self {
            monitor: capture::monitor_rect(index)?,
            layout: capture::layout_rect()?,
        };
        (space.monitor != space.layout).then_some(space)
    }

    /// The space for what the injector said: a layout remaps
    /// unless the screen is the whole of it; a layout with no area, or a
    /// screen outside it, is not trusted.
    fn from_space(space: AbsoluteSpace) -> (Option<Self>, bool) {
        match space {
            AbsoluteSpace::Unknown => (None, false),
            AbsoluteSpace::Screen => (None, true),
            AbsoluteSpace::Layout { monitor, layout } => {
                let inside = |start: i32, len: u32, outer: i32, outer_len: u32| {
                    let end = i64::from(start) + i64::from(len);
                    len > 0
                        && i64::from(start) >= i64::from(outer)
                        && end <= i64::from(outer) + i64::from(outer_len)
                };
                if !(inside(monitor.0, monitor.2, layout.0, layout.2)
                    && inside(monitor.1, monitor.3, layout.1, layout.3))
                {
                    return (None, false);
                }
                let space = Self { monitor, layout };
                ((monitor != layout).then_some(space), true)
            }
        }
    }

    /// A frame-normalized point (0..=65535 per axis) as a layout-normalized one.
    fn remap(&self, x_norm: u16, y_norm: u16) -> (u16, u16) {
        fn axis(norm: u16, start: i32, len: u32, space_start: i32, space_len: u32) -> u16 {
            let max = f64::from(u16::MAX);
            let pixel = f64::from(start) + f64::from(norm) / max * f64::from(len);
            let scaled = (pixel - f64::from(space_start)) / f64::from(space_len.max(1)) * max;
            scaled.round().clamp(0.0, max) as u16
        }
        let (mx, my, mw, mh) = self.monitor;
        let (lx, ly, lw, lh) = self.layout;
        (axis(x_norm, mx, mw, lx, lw), axis(y_norm, my, mh, ly, lh))
    }

    /// [`Self::remap`] for a Wayland compositor (Linux; Windows keeps the
    /// formula above). Each of the 65536 values is a cell of the screen,
    /// taken at its middle and given as the nearest of the layout's values
    /// that lands on the screen (a compositor, and libinput for an absolute
    /// device, land `v` at `v / 65536` of the layout), so the frame's first
    /// and last values are the screen's first and last pixels, never one of
    /// the screen beside it.
    fn remap_cells(&self, x_norm: u16, y_norm: u16) -> (u16, u16) {
        fn axis(norm: u16, start: i32, len: u32, space_start: i32, space_len: u32) -> u16 {
            const CELLS: i64 = 65536;
            let space = i64::from(space_len.max(1));
            let pixel = f64::from(start) + (f64::from(norm) + 0.5) / CELLS as f64 * f64::from(len);
            let near = ((pixel - f64::from(space_start)) / space as f64 * CELLS as f64).round();
            // The values landing on this screen: from the first at or past
            // its start to the last before its end.
            let offset = i64::from(start) - i64::from(space_start);
            let first = (offset * CELLS + space - 1).div_euclid(space);
            let last = ((offset + i64::from(len)) * CELLS + space - 1).div_euclid(space) - 1;
            (near as i64)
                .clamp(first, last.max(first))
                .clamp(0, i64::from(u16::MAX)) as u16
        }
        let (mx, my, mw, mh) = self.monitor;
        let (lx, ly, lw, lh) = self.layout;
        (axis(x_norm, mx, mw, lx, lw), axis(y_norm, my, mh, ly, lh))
    }
}

/// Where a session's absolute moves are remapped from.
#[derive(Clone, Copy)]
enum PointerSource {
    /// Not remapped: no picture, one screen on Windows, or nothing known of
    /// the backend.
    Off,
    /// Windows: the rectangles read at the session's start, its formula.
    Fixed(PointerSpace),
    /// Linux: the output the session is bound to (its key), asked of the
    /// server's injector at each move, so a change of screens is followed;
    /// while it says nothing is known, moves go on as they came (over the
    /// whole desktop, as before), never to a screen that has moved or gone.
    /// A session that could not be bound at its start (the server had not
    /// read its screens yet) binds its index at its first move that can.
    Live {
        index: u32,
        bound: Option<u32>,
        spaces: AbsoluteSpaces,
    },
}

impl PointerSource {
    /// The source for a session showing monitor `index`, and whether its
    /// moves land on that screen now (Windows: always).
    fn start(index: u32) -> (Self, bool) {
        // The latency probe's pattern is the whole picture and its marker
        // reads the move as it came.
        if super::latency_probe::mode() {
            return (Self::Off, false);
        }
        // A window lent to another computer is not a monitor: its input is
        // placed by its own guard (`window_guard`), never remapped as a
        // monitor's, and a session that has no guard places nothing.
        if super::window_target::is_window_index(index) {
            return (Self::Off, false);
        }
        if cfg!(windows) {
            let source = PointerSpace::for_monitor(index).map_or(Self::Off, Self::Fixed);
            return (source, true);
        }
        match ABSOLUTE_SPACE.get().copied() {
            Some(spaces) => Self::live(index, spaces),
            None => (Self::Off, false),
        }
    }

    fn live(index: u32, spaces: AbsoluteSpaces) -> (Self, bool) {
        let bound = (spaces.bind)(index);
        let per_screen = bound.is_some_and(|key| PointerSpace::from_space((spaces.space)(key)).1);
        (
            Self::Live {
                index,
                bound,
                spaces,
            },
            per_screen,
        )
    }

    /// A drawn point: as a tap lands, but on Windows too never past the
    /// screen's last pixel, where the screen beside it begins.
    fn remap_drawn(&mut self, (x_norm, y_norm): (u16, u16)) -> (u16, u16) {
        match self {
            Self::Fixed(space) => space.remap_cells(x_norm, y_norm),
            _ => self.remap(x_norm, y_norm),
        }
    }

    /// `(x_norm, y_norm)` as the backend takes it now.
    fn remap(&mut self, x_norm: u16, y_norm: u16) -> (u16, u16) {
        match self {
            Self::Off => (x_norm, y_norm),
            Self::Fixed(space) => space.remap(x_norm, y_norm),
            Self::Live {
                index,
                bound,
                spaces,
            } => {
                if bound.is_none() {
                    *bound = (spaces.bind)(*index);
                }
                let Some(key) = *bound else {
                    return (x_norm, y_norm);
                };
                match PointerSpace::from_space((spaces.space)(key)).0 {
                    Some(space) => space.remap_cells(x_norm, y_norm),
                    None => (x_norm, y_norm),
                }
            }
        }
    }
}

/// R4 A3: bitrate ceiling applied while an iroh session rides a relay —
/// relay bandwidth is shared and not ours to saturate. Conservative on
/// purpose: a punched-direct path restores the configured rate.
const RELAY_BITRATE_CAP_BPS: u32 = 2_000_000;

/// An input packet with the live session it came from (roadmap N7).
pub type SessionInput = (u64, InputPacket);

/// Controls the streaming server lifecycle
pub struct StreamingServer {
    config: StreamingConfig,
    transport_config: StreamTransportConfig,
    cert_manager: std::sync::Arc<CertManager>,
    cancel: CancellationToken,
    /// Unique session ID for the lifetime of this server instance
    session_id: String,
    /// Watch channel for adaptive bitrate updates
    bitrate_tx: watch::Sender<u32>,
    /// The encoder's frame rate, which the arbiter lowers on a slow link
    /// (R6f); the session's own rate otherwise.
    fps_tx: watch::Sender<u32>,
    /// Whether a slow link may lower the frame rate (R6f,
    /// `Config::slow_link_frame_rate`). On by default.
    slow_link_frame_rate: bool,
    /// Whether a remote is offered the laser dot (G4).
    laser: bool,
    /// Whether a screen session is offered to draw over the screen.
    drawing: bool,
    /// Channel for routing input events received from client over this QUIC connection
    input_tx: Option<tokio::sync::broadcast::Sender<SessionInput>>,
    /// R4 E2: routing for client→server mic audio. `InputPacket::Mic` frames
    /// are intercepted by the monitor task (never injected, never dropped by
    /// view-only) and forwarded here; the server crate's mic relay decodes
    /// them into a PipeWire source. Bounded with drop-on-full: stale mic
    /// audio is worse than gaps. If unset, mic packets are discarded.
    mic_tx: Option<tokio::sync::mpsc::Sender<InputPacket>>,
    /// T10k: where a cast session's screen goes (the server crate's cast
    /// relay, which hands it to the desktop app). Unset, casts are refused.
    cast_tx: Option<tokio::sync::mpsc::Sender<super::cast::CastEvent>>,
    /// K5: where a cast's sound goes, its Opus packets (the server crate's
    /// player). Bounded with drop-on-full, as the mic's. Unset, a cast's
    /// sound is not taken, and the phone is told so.
    phone_sound_tx: Option<tokio::sync::mpsc::Sender<Vec<u8>>>,
    /// F6 part 2: whether this computer offers phones as a camera now (the
    /// owner's setting, read at each session). Unset, a camera cast is
    /// refused.
    webcam_offer: Option<fn() -> bool>,
    /// Optional session gate (pairing, F5 permissions and approval): called
    /// with the device id the client announced in-band (None if it sent
    /// none); `None` rejects the session before capture starts, `Some` is what
    /// it may do. See `set_session_gate`.
    session_gate: Option<SessionGate>,
    /// Record per-session outcome telemetry (R4 A2) through the sink
    /// registered in `session_telemetry`. Off by default.
    telemetry: bool,
    /// R4 D1 view-only latch (per session — a `StreamingServer` instance is
    /// built per connection). Set by `InputPacket::ViewOnly`; while true the
    /// monitor task forwards no injectable input, only control packets.
    view_only: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// R4 A3 user override of the relay bitrate floor: set by
    /// `InputPacket::FullQuality`, read by the relay-guard task.
    full_quality: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// R4 E5 link-profile preset id ([`PRESET_AUTO`]..`PRESET_ECONOMY`),
    /// set by `InputPacket::QualityPreset`. The bitrate-arbiter task folds
    /// it with the A3 relay floor into the live encoder bitrate. Per
    /// session (a `StreamingServer` is built per connection), so it resets
    /// to `Auto` on reconnect.
    preset: std::sync::Arc<AtomicU8>,
    /// R4 C1 server half of the codec negotiation: even when the client
    /// declares HEVC support, H.265 is only picked if the operator allowed
    /// it (`Config::allow_hevc` — HEVC encoder availability is the
    /// operator's box, and the fallback ladder for a failed open is C2).
    hevc_allowed: bool,
    /// R4 B3 capture backend selection: `Auto` detects + falls back, an
    /// explicit variant pins the pipeline (`Config::capture_backend`).
    capture_backend: super::CaptureBackend,
    /// Where a kept screen-sharing grant lives, when the owner chose to keep
    /// it (N8, GNOME and KDE); `None` asks the portal at every session.
    screen_grant: Option<std::path::PathBuf>,
}

impl StreamingServer {
    /// Create a new streaming server with the given configurations
    pub fn new(
        config: StreamingConfig,
        transport_config: StreamTransportConfig,
        cert_manager: std::sync::Arc<CertManager>,
    ) -> Self {
        let (bitrate_tx, _) = watch::channel(config.bitrate_bps);
        let (fps_tx, _) = watch::channel(config.fps);
        Self {
            config,
            transport_config,
            cert_manager,
            cancel: CancellationToken::new(),
            session_id: Uuid::new_v4().to_string(),
            bitrate_tx,
            fps_tx,
            slow_link_frame_rate: true,
            laser: false,
            drawing: false,
            input_tx: None,
            mic_tx: None,
            cast_tx: None,
            phone_sound_tx: None,
            webcam_offer: None,
            session_gate: None,
            telemetry: false,
            view_only: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            full_quality: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            preset: std::sync::Arc::new(AtomicU8::new(PRESET_AUTO)),
            hevc_allowed: false,
            capture_backend: super::CaptureBackend::default(),
            screen_grant: None,
        }
    }

    /// Enable per-session outcome telemetry (R4 A2). Reports are emitted
    /// through the sink registered via
    /// `session_telemetry::set_session_telemetry_callback`.
    pub fn set_session_telemetry(&mut self, enabled: bool) {
        self.telemetry = enabled;
    }

    /// Permit H.265/HEVC when the connecting client declares it can decode
    /// it (R4 C1). Off by default: sessions stay H.264.
    pub fn set_hevc_allowed(&mut self, allowed: bool) {
        self.hevc_allowed = allowed;
    }

    /// Let a slow link lower the frame rate (R6f; on by default). The phone's
    /// "Full quality" turns it off for its session, as it does the relay floor.
    pub fn set_slow_link_frame_rate(&mut self, enabled: bool) {
        self.slow_link_frame_rate = enabled;
    }

    /// Whether this computer draws a phone's laser dot (G4): the owner's
    /// setting, where the server can draw one. Off by default here.
    pub fn set_laser(&mut self, enabled: bool) {
        self.laser = enabled;
    }

    /// Whether this computer shows what a phone draws over its screen: the
    /// owner's setting, where the server can. Off by default here.
    pub fn set_drawing(&mut self, enabled: bool) {
        self.drawing = enabled;
    }

    /// Choose the capture backend (R4 B3). `Auto` (default) detects the
    /// display server and falls back; an explicit variant pins the pipeline.
    pub fn set_capture_backend(&mut self, backend: super::CaptureBackend) {
        self.capture_backend = backend;
    }

    /// Keep the screen-sharing portal's grant in `state_dir` (N8), or ask
    /// at every session (`None`).
    pub fn set_screen_grant(&mut self, state_dir: Option<std::path::PathBuf>) {
        self.screen_grant = state_dir;
    }

    /// Set a channel to receive input events from the remote client.
    ///
    /// When set, the server will parse incoming QUIC streams as binary `InputPacket`
    /// values and forward them through this channel for injection on the host system.
    pub fn set_input_channel(&mut self, tx: tokio::sync::broadcast::Sender<SessionInput>) {
        self.input_tx = Some(tx);
    }

    /// Set a channel to receive `InputPacket::Mic` frames from the client
    /// (R4 E2 reverse audio). See the `mic_tx` field docs.
    pub fn set_mic_channel(&mut self, tx: tokio::sync::mpsc::Sender<InputPacket>) {
        self.mic_tx = Some(tx);
    }

    /// Set where casts' sound goes (K5). See the `phone_sound_tx` field docs.
    pub fn set_phone_sound_channel(&mut self, tx: tokio::sync::mpsc::Sender<Vec<u8>>) {
        self.phone_sound_tx = Some(tx);
    }

    /// Set where cast sessions' screens go (T10k). See the `cast_tx` field docs.
    pub fn set_cast_channel(&mut self, tx: tokio::sync::mpsc::Sender<super::cast::CastEvent>) {
        self.cast_tx = Some(tx);
    }

    /// Say whether phones may be this computer's camera (F6 part 2), asked
    /// as each camera cast arrives. See the `webcam_offer` field docs.
    pub fn set_webcam_offer(&mut self, offered: fn() -> bool) {
        self.webcam_offer = Some(offered);
    }

    /// Decide each session before any video/input pipeline starts: `None`
    /// rejects it (not paired, or denied), `Some` is what it may do (F5). The
    /// gate is async so it can wait for the owner's approval.
    ///
    /// The gate judges the device id the client announces in-band against
    /// the key its connection proved (`SessionClaim::peer_key`: the TLS
    /// client certificate on QUIC, the endpoint key on iroh). A client that
    /// announces nothing fails the gate while one is set. The peer address
    /// is for the owner's approval prompt, not for judging the device.
    pub fn set_session_gate<F>(&mut self, gate: F)
    where
        F: Fn(SessionClaim) -> SessionGateFuture + Send + Sync + 'static,
    {
        self.session_gate = Some(std::sync::Arc::new(gate));
    }

    /// Update the target bitrate dynamically (for adaptive bitrate control)
    pub fn update_bitrate(&self, new_bitrate_bps: u32) {
        let _ = self.bitrate_tx.send_if_modified(|current| {
            if *current != new_bitrate_bps {
                *current = new_bitrate_bps;
                info!("Adaptive bitrate: {} bps", new_bitrate_bps);
                true
            } else {
                false
            }
        });
    }

    /// Get a receiver for bitrate updates
    pub fn bitrate_watcher(&self) -> watch::Receiver<u32> {
        self.bitrate_tx.subscribe()
    }

    /// Run the streaming pipeline on an existing connection.
    /// This is useful when the connection was already accepted by a unified
    /// multiplexer; `connection` is transport-agnostic (quinn today, iroh
    /// once R1 lands its endpoint impl).
    pub async fn run_on_connection(&mut self, connection: SharedConnection) -> Result<()> {
        let conn_id = Uuid::new_v4().to_string();
        let span = tracing::info_span!(
            "stream_session",
            session = %self.session_id,
            conn = %conn_id,
            proto = %crate::protocol::PROTOCOL_VERSION,
            peer = tracing::field::Empty,
            transport = "quic"
        );

        async {
            let peer = connection.remote_address();
            tracing::Span::current().record("peer", peer.to_string());
            info!(
                "Streaming client connected (v1 over v2-capable endpoint): {}",
                peer
            );

            // 3. Run the capture → encode → send pipeline
            self.run_pipeline(connection).await
        }
        .instrument(span)
        .await
    }

    /// Start the streaming server — accepts one client connection and runs the pipeline
    pub async fn run(&mut self) -> Result<()> {
        let conn_id = Uuid::new_v4().to_string();
        let span = tracing::info_span!(
            "stream_session",
            session = %self.session_id,
            conn = %conn_id,
            proto = %crate::protocol::PROTOCOL_VERSION,
            peer = tracing::field::Empty,
            transport = "quic"
        );

        use tracing::Instrument;

        async {
            info!(
                "Starting streaming server: {}x{}@{}fps, {}bps",
                self.config.width, self.config.height, self.config.fps, self.config.bitrate_bps
            );

            // 1. Create QUIC server endpoint
            let server = StreamServer::new(self.transport_config.clone(), &self.cert_manager)
                .await
                .context("Failed to create QUIC server")?;

            let local_addr = server.local_addr()?;
            info!("Streaming server listening on {}", local_addr);

            // 2. Wait for incoming connection
            let incoming = tokio::select! {
                Some(conn) = server.accept_connection() => conn,
                _ = self.cancel.cancelled() => {
                    info!("Streaming server cancelled while waiting for connection");
                    return Ok(());
                }
            };

            let connection = incoming.await.context("Failed to accept QUIC connection")?;
            let connection = QuinnConnection::shared(connection);

            let peer = connection.remote_address();
            tracing::Span::current().record("peer", peer.to_string());
            info!("Streaming client connected: {}", peer);

            // 3. Run the capture → encode → send pipeline
            self.run_pipeline(connection).await
        }
        .instrument(span)
        .await
    }

    /// Run the full streaming pipeline for a single connection
    async fn run_pipeline(&mut self, connection: SharedConnection) -> Result<()> {
        // Read optional client config streams before starting the pipeline.
        let claim = read_client_config(&connection, &mut self.config, self.hevc_allowed).await;
        let device_id = claim.device_id.clone();
        // The phone as a remote (T10i): no capture, encode, video or sound.
        let input_only = claim.input_only;
        // The phone's own screen, shown here (T10k).
        let cast = claim.cast;
        // F6 part 2: its camera as this computer's camera, not in a window.
        let webcam = cast && claim.webcam;
        // Phone apps tier 2: app windows and no screen of the phone's.
        let windows_only = cast && !webcam && claim.windows;
        // The phone as this computer's speaker and mic (N5).
        let sound = claim.sound;
        // The phone's sound alone (M7): a cast's sound with no screen.
        let phone_sound_only = claim.phone_sound;
        // The phone sends its stream: a cast's screen, or its sound.
        let casting = cast || phone_sound_only;
        // No capture, encode, video or arbiter for any of those.
        let no_picture = input_only || sound;
        // Another computer's window needs no repeat of a still screen: the
        // encode task drops the capture's idle heartbeat for it.
        let no_idle_repeats = claim.no_idle_repeats && !no_picture;
        // The client draws the pointer itself: the capture is asked to take
        // it out of the picture where it can, and reports it here.
        let cursor_feed =
            (claim.local_cursor && !no_picture && !cast).then(super::cursor_feed::CursorFeed::new);

        // R4 A2 session telemetry: a shared recorder observes the connection
        // on a slow poll and an RAII guard emits the outcome report when the
        // pipeline function exits — including via `?`, which is why the
        // guard is armed before the first fallible statement below.
        let telemetry = self.telemetry.then(|| {
            (
                std::sync::Arc::new(SessionRecorder::new(
                    connection.transport_family(),
                    device_id.clone(),
                )),
                std::sync::Arc::new(AtomicU64::new(0)),
            )
        });
        let _telemetry_guard = telemetry.as_ref().map(|(r, b)| r.guard(b.clone()));

        // F5: what this session may do. No gate (pairing not required) means
        // the defaults.
        let permissions = match &self.session_gate {
            None => DevicePermissions::default(),
            Some(gate) => match {
                let judged = gate(SessionClaim {
                    device_id: device_id.clone(),
                    peer: connection.remote_address(),
                    peer_key: connection.peer_key(),
                    iroh_id: claim.iroh_id.clone(),
                });
                // A device that goes while its owner is asked takes its
                // prompt with it (PR #551 review M2): a dropped ask is no
                // longer listed, so a reconnect's new prompt is not a
                // second one beside it.
                tokio::select! {
                    judged = judged => judged,
                    () = super::connection::closed(connection.as_ref()) => {
                        info!(
                            device_id = device_id.as_deref().unwrap_or("<none announced>"),
                            "Streaming session gone while it was held"
                        );
                        return Err(anyhow::anyhow!("the device went while its session was held"));
                    }
                }
            } {
                Some(permissions) => permissions,
                None => {
                    warn!(
                        device_id = device_id.as_deref().unwrap_or("<none announced>"),
                        "Streaming session rejected: device not paired or not approved"
                    );
                    if let Some(guard) = &_telemetry_guard {
                        guard.record(SessionOutcome::Rejected);
                    }
                    connection.close(0u32, b"session refused");
                    return Err(anyhow::anyhow!(
                        "session refused: the device is not paired, or the owner did not approve it"
                    ));
                }
            },
        };
        // An index past every monitor's is a window lent to another computer
        // (window handoff, phase 5), and it is for the device it was lent to:
        // judged by the id the gate above has just held to the key its
        // connection proved, never by the index the client names. Any other
        // session, any other device and any index no window is lent under is
        // refused, whatever else it may do on this computer.
        let window_lease = if super::window_target::is_window_index(self.config.monitor_index) {
            match window_session_lease(
                self.config.monitor_index,
                self.session_gate.is_some(),
                device_id.as_deref(),
                super::window_target::lease_for,
            ) {
                Ok(lease) => Some(lease),
                Err(reason) => {
                    warn!(
                        device_id = device_id.as_deref().unwrap_or("<none announced>"),
                        index = self.config.monitor_index,
                        "Session for a lent window refused: not lent to this device"
                    );
                    if let Some(guard) = &_telemetry_guard {
                        guard.record(SessionOutcome::Rejected);
                    }
                    connection.close(0u32, reason);
                    return Err(anyhow::anyhow!(
                        "session refused: that window is not lent to this device"
                    ));
                }
            }
        } else {
            None
        };
        // Without input, the session is view-only whatever the phone asks:
        // the phone's own view-only switch can tighten this, never lift it.
        // A sound session gives no input at all (N5).
        // A window of a Linux compositor is lent to look at only unless
        // something can show input to land in it alone: on GNOME, the
        // Pocketdesk Shell extension (`window_target::takes_input`).
        let force_view_only = !permissions.allows(Capability::Input)
            || sound
            || phone_sound_only
            || window_lease.as_ref().is_some_and(|lease| {
                // Asks the Shell extension over the bus, which blocks: off
                // this task's worker thread.
                !super::gnome_windows::blocking(|| super::window_target::takes_input(lease))
            });
        let laser = self.laser;
        // A lent window is all its session has: not the screen over it.
        let drawing = self.drawing && !force_view_only && window_lease.is_none();
        // A computer's mic needs control too (PC10 review): never in a
        // session that may not drive this one.
        let mic_needs_control = permissions.mic_needs_control;
        // A lent window has no sound or mic to give: the computer's sound is
        // everything it plays, not that window's.
        let allow_mic = permissions.allows(Capability::Mic)
            && !input_only
            && window_lease.is_none()
            && !(mic_needs_control && force_view_only);
        let allow_audio =
            permissions.allows(Capability::Audio) && !input_only && window_lease.is_none();
        // A cast's sound plays here with its own permission (K5).
        let allow_phone_sound =
            casting && permissions.allows(Capability::PhoneSound) && self.phone_sound_tx.is_some();
        // The phone's sound alone needs its own permission, and a player.
        if phone_sound_only && !allow_phone_sound {
            let reason: &[u8] = if !permissions.allows(Capability::PhoneSound) {
                b"phone sound not allowed"
            } else {
                b"phone sound not played here"
            };
            warn!(
                device_id = device_id.as_deref().unwrap_or("<none announced>"),
                reason = %String::from_utf8_lossy(reason),
                "Phone sound session refused"
            );
            if let Some(guard) = &_telemetry_guard {
                guard.record(SessionOutcome::Rejected);
            }
            connection.close(0u32, reason);
            return Err(anyhow::anyhow!(
                "phone sound session refused: {}",
                String::from_utf8_lossy(reason)
            ));
        }
        // A cast needs its own permission, and somewhere to show it.
        let cast_tx = if cast {
            let refusal: Option<&[u8]> = if webcam {
                // Its own permission and the owner's setting, not the
                // screen's: a phone may show its screen without being a
                // camera, and the other way round.
                webcam_refusal(
                    permissions.allows(Capability::Webcam),
                    self.cast_tx.is_some() && self.webcam_offer.is_some_and(|offered| offered()),
                )
            } else if !permissions.allows(Capability::Cast) {
                Some(b"phone screen not allowed")
            } else if self.cast_tx.is_none() {
                Some(b"phone screen not shown here")
            } else {
                None
            };
            if let Some(reason) = refusal {
                warn!(
                    device_id = device_id.as_deref().unwrap_or("<none announced>"),
                    reason = %String::from_utf8_lossy(reason),
                    "Cast session refused"
                );
                if let Some(guard) = &_telemetry_guard {
                    guard.record(SessionOutcome::Rejected);
                }
                connection.close(0u32, reason);
                return Err(anyhow::anyhow!(
                    "cast session refused: {}",
                    String::from_utf8_lossy(reason)
                ));
            }
            self.cast_tx.clone()
        } else {
            None
        };
        // A remote that may not give input has nothing to do; a cast gives
        // none.
        if input_only && !casting && force_view_only {
            warn!(
                device_id = device_id.as_deref().unwrap_or("<none announced>"),
                "Input-only session refused: the device may not give input"
            );
            if let Some(guard) = &_telemetry_guard {
                guard.record(SessionOutcome::Rejected);
            }
            connection.close(0u32, b"input not allowed");
            return Err(anyhow::anyhow!(
                "input-only session refused: the device may not give input"
            ));
        }
        // A sound session with neither sound nor mic has nothing to do (N5).
        if sound && !allow_audio && !allow_mic {
            warn!(
                device_id = device_id.as_deref().unwrap_or("<none announced>"),
                "Sound session refused: the device may neither hear this computer nor use its mic"
            );
            if let Some(guard) = &_telemetry_guard {
                guard.record(SessionOutcome::Rejected);
            }
            connection.close(0u32, b"sound not allowed");
            return Err(anyhow::anyhow!(
                "sound session refused: the device may neither hear this computer nor use its mic"
            ));
        }
        if force_view_only || !allow_mic || !allow_audio {
            info!(
                force_view_only,
                allow_mic, allow_audio, "Session limited by device permissions"
            );
        }

        // R4 D2: publish the accepted session in the live registry so the
        // desktop can list it (`pocketdesk status`) or end it
        // (`pocketdesk kick`); the handle deregisters when this function
        // exits by any path.
        let _live_session = super::sessions::register(
            device_id.clone(),
            &connection,
            super::sessions::Streamed {
                input: !force_view_only,
                audio: allow_audio,
                mic: allow_mic,
                video: !no_picture,
                cast,
                phone_sound: allow_phone_sound,
                webcam,
            },
        );
        if !no_picture {
            _live_session.set_monitor(self.config.monitor_index);
        }
        // Where this session's absolute moves land (PC11 on Linux): read
        // before the ready stream, which says whether they land on its
        // screen.
        let (mut pointer, per_screen) = if no_picture {
            (PointerSource::Off, false)
        } else if window_lease.is_some() {
            // Placed by the window's guard, in the window's frame.
            (PointerSource::Off, true)
        } else {
            PointerSource::start(self.config.monitor_index)
        };
        // What a session of a lent window may send, and where (`window_guard`).
        // A lent GNOME window's guard works in the pixel space of
        // `gnome_windows` (its extension answers; no monitor layout is asked).
        let mut window_guard = window_lease.clone().map(|lease| {
            let layout = if lease.native.is_empty() {
                capture::layout_rect()
            } else {
                Some(super::gnome_windows::GUARD_SPACE)
            };
            super::window_guard::WindowGuard::new(lease, super::window_target::Machine, layout)
        });
        // A lent GNOME window's input does not go through the shared
        // injector: its own capture has a RemoteDesktop session for that
        // window alone (set once the capture has started).
        let window_native = window_lease.as_ref().is_some_and(|l| !l.native.is_empty());
        // An input-only session says it was admitted, so the phone shows its
        // controls only now: taps made while the owner decided are not
        // queued and injected at once later.
        if no_picture {
            match connection.open_uni().await {
                Ok(mut ready) => {
                    let header = super::transport::PacketHeader {
                        sequence: 0,
                        stream_kind: super::transport::STREAM_KIND_READY,
                        is_keyframe: false,
                        timestamp_us: 0,
                    };
                    let mut said = header.as_bytes().to_vec();
                    // A sound session hears what it may do (N5 review).
                    if sound {
                        let mut grant = super::client::SOUND_GRANT_SAID;
                        if allow_audio {
                            grant |= super::client::SOUND_GRANT_AUDIO;
                        }
                        if allow_mic {
                            grant |= super::client::SOUND_GRANT_MIC;
                        }
                        said.push(grant);
                    } else {
                        // A remote hears what it is offered (G4).
                        said.push(remote_feature_byte(
                            !force_view_only,
                            laser,
                            allow_phone_sound,
                        ));
                    }
                    if let Err(e) = ready.write_all(&said).await {
                        warn!(error = %e, "Could not say the input-only session is ready");
                    }
                    let _ = ready.finish();
                }
                Err(e) => warn!(error = %e, "Could not say the input-only session is ready"),
            }
            if sound {
                info!("Sound session: no capture or encode, sound both ways");
            } else if phone_sound_only {
                info!("Phone sound session: its sound plays here, no window");
            } else {
                info!("Input-only session: no capture, encode or sound");
            }
        } else {
            // A screen session hears what this computer takes (E3); an older
            // phone reads the ready stream and ignores its bytes.
            match connection.open_uni().await {
                Ok(mut ready) => {
                    let header = super::transport::PacketHeader {
                        sequence: 0,
                        stream_kind: super::transport::STREAM_KIND_READY,
                        is_keyframe: false,
                        timestamp_us: 0,
                    };
                    let mut said = header.as_bytes().to_vec();
                    said.push(screen_feature_byte(!force_view_only, allow_mic, per_screen));
                    if drawing {
                        said.push(super::client::SCREEN_MORE_DRAWING);
                    }
                    if let Err(e) = ready.write_all(&said).await {
                        debug!(error = %e, "Could not say what this computer takes");
                    }
                    let _ = ready.finish();
                }
                Err(e) => debug!(error = %e, "Could not say what this computer takes"),
            }
        }
        // The relay learns of the cast, with a way to ask the phone for a
        // keyframe (a viewer joined, or its decoder lost its way).
        let (cast_want_tx, cast_want_rx) = mpsc::channel::<()>(4);
        // Control for the phone (C8): batches from the relay, sent only
        // while the phone's last word was that it takes them.
        let (cast_control_tx, cast_control_rx) = mpsc::channel::<Vec<u8>>(CAST_CONTROL_QUEUE);
        let cast_control_on = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        // Phone apps tier 2: bit `n - 1` is set while app window `n` takes
        // the computer's touch and typing, as the phone said in its config.
        let cast_window_input = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
        let _cast_ended = match &cast_tx {
            Some(tx) => {
                let start = super::cast::CastEvent::Start {
                    session_id: _live_session.id(),
                    device_id: device_id.clone(),
                    want_keyframe: cast_want_tx.clone(),
                    control: cast_control_tx.clone(),
                    webcam,
                    windows_only,
                };
                if tx.send(start).await.is_err() {
                    warn!("The cast relay is gone");
                }
                if webcam {
                    info!("Cast session: the phone's camera is this computer's camera");
                } else {
                    info!("Cast session: the phone's screen is shown here");
                }
                Some(CastEnded {
                    tx: tx.clone(),
                    session_id: _live_session.id(),
                })
            }
            None => None,
        };
        // Input is tagged with this session, so the server can tell which
        // phone drives when several are connected (roadmap N7).
        let live_id = _live_session.id();

        let cancel = self.cancel.clone();
        let (frame_tx, mut frame_rx) = crate::streaming::latest_frame::channel::<VideoFrame>();
        let (packet_tx, mut packet_rx) = mpsc::channel::<EncodedPacket>(8);

        // IDR requests: raised by the monitor task when the client reports a
        // sequence gap. The encode task consumes it and forces a keyframe.
        let (keyframe_tx, mut keyframe_rx) = watch::channel(0u64);

        // Window crop: set by the monitor task from client WindowCrop packets.
        // The encode task applies the rect to each frame and rebuilds the
        // encoder at the crop resolution (so the negotiated window size
        // actually reaches the pipeline, not just the session config).
        let (crop_tx, crop_rx) = watch::channel(None::<(u32, u32, u32, u32)>);

        // R4 B2: the same packet's Hyprland window address (0 = geometry
        // crop only). The screencopy capture thread consumes it and flips
        // `window_mode` while it is actually emitting per-window frames —
        // the encode task must then skip the software crop, but only once
        // the compositor confirms (non-Hyprland servers keep the old
        // software-crop behavior with the same packet).
        let (window_tx, window_rx) = watch::channel(0u64);
        let window_mode = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        // Set wherever the encoder gives up (each `encode_cancel` below), so
        // the close says why (S2): the phone had read the plain "session
        // ended" as a dropped link.
        let encoder_failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        let mut tasks = JoinSet::new();

        // A cast's control (C8) goes to the phone a batch per stream, only
        // while it said it takes control.
        if cast {
            let control_conn = connection.clone();
            let mut control_rx = cast_control_rx;
            let control_on = cast_control_on.clone();
            let window_input = cast_window_input.clone();
            let control_cancel = cancel.clone();
            tasks.spawn(async move {
                loop {
                    tokio::select! {
                        _ = control_cancel.cancelled() => break,
                        batch = control_rx.recv() => match batch {
                            Some(batch) => {
                                if super::cast_control::passes(
                                    &batch,
                                    control_on.load(std::sync::atomic::Ordering::Acquire),
                                    window_input.load(std::sync::atomic::Ordering::Acquire),
                                ) {
                                    send_cast_control(&control_conn, &batch).await;
                                } else {
                                    debug!("Control for a phone that does not take it, dropped");
                                }
                            }
                            None => {
                                control_cancel.cancelled().await;
                                break;
                            }
                        },
                    }
                }
            });
        }

        // A cast's keyframe asks go to the phone as a header-only stream.
        if cast {
            let ask_conn = connection.clone();
            let mut want_rx = cast_want_rx;
            let ask_cancel = cancel.clone();
            // It ends with the session, never before it: the relay holds a
            // sender for as long as it likes, and dropping it ends nothing.
            tasks.spawn(async move {
                loop {
                    tokio::select! {
                        _ = ask_cancel.cancelled() => break,
                        want = want_rx.recv() => match want {
                            Some(()) => send_cast_keyframe_ask(&ask_conn).await,
                            None => {
                                ask_cancel.cancelled().await;
                                break;
                            }
                        },
                    }
                }
            });
        }

        // Task 1: Screen capture (runs on dedicated OS thread internally)
        let capture_config = self.config.clone();
        let _capture_bitrate_rx = self.bitrate_watcher();
        let capture_cancel = cancel.clone();
        // An input-only (T10i) or sound (N5) session captures nothing.
        let capture_session = if no_picture {
            None
        } else {
            let session = capture::start_capture_auto(
                capture_config,
                frame_tx,
                capture_cancel,
                window_rx.clone(),
                window_mode.clone(),
                self.capture_backend,
                self.screen_grant.clone(),
                cursor_feed.clone(),
                window_lease.clone(),
                !force_view_only,
            )
            .await
            .context("Failed to start screen capture")?;
            info!("Screen capture session started");
            // Said whether or not the capture could take the pointer out:
            // the client keeps it in the picture on a no. The sender follows
            // the feed from here, so a capture that gives the pointer up
            // later (or puts it back in a window's picture) is said too.
            if let Some(feed) = cursor_feed.clone() {
                info!(
                    separate = feed.separate(),
                    "Pointer sent apart from the picture"
                );
                tokio::spawn(run_cursor_sender(connection.clone(), feed, cancel.clone()));
            }
            // A capture that carries input itself (GNOME's and KDE's portal,
            // mutter) may find it refused only when the first event comes:
            // the phone hears then.
            if !force_view_only && let Some(refused) = session.input_refused() {
                tokio::spawn(tell_input_refused(
                    connection.clone(),
                    refused,
                    allow_mic,
                    per_screen,
                    cancel.clone(),
                ));
            }
            Some(session)
        };

        // What the video transport waited for delivery (microseconds) and got
        // onto the link (bytes), for the arbiter's delivery ceiling (R6f).
        let delivery_waited_us = std::sync::Arc::new(AtomicU64::new(0));
        let delivery_bytes = std::sync::Arc::new(AtomicU64::new(0));

        let window_input = capture_session.as_ref().and_then(|s| s.window_input());

        // Clone connection for use across multiple tasks
        let conn_for_transport = connection.clone();
        let conn_for_monitor = connection.clone();
        let _conn_for_audio = connection.clone();

        // Tasks 2 and 3, the picture: none on an input-only (T10i) or sound
        // (N5) session.
        if !no_picture {
            // Task 2: Video encoding
            // Clone config for encoder (bitrate will be updated via watch channel)
            let mut encoder_config = self.config.clone();
            let mut encoder_bitrate_rx = self.bitrate_watcher();
            let mut encoder_fps_rx = self.fps_tx.subscribe();
            let capture_fps = self.config.fps.max(1);

            // Update encoder config with current bitrate
            encoder_config.bitrate_bps = *encoder_bitrate_rx.borrow();
            // The low setting on a narrow road (Bluetooth phase 2b): the
            // picture made smaller below, and from the first frame the rate
            // and the bitrate the arbiter holds it to.
            let low_link = super::low_link::applies(connection.transport_family());
            if low_link {
                encoder_config.fps = encoder_config.fps.min(super::low_link::FPS);
                encoder_config.bitrate_bps =
                    encoder_config.bitrate_bps.min(super::low_link::BITRATE_BPS);
            }

            let mut encoder =
                VideoEncoder::new(encoder_config).context("Failed to create video encoder")?;
            // R4 C2: the rung we actually landed on after any startup fallback.
            // Resolution rebuilds clone this (not `base_config`) so a session
            // that fell back to hardware→software at startup doesn't oscillate
            // back through the failing hardware probe on every window crop.
            let mut encoder_preferred = encoder.config().clone();
            let encode_crop_rx = crop_rx.clone();
            // The capture's switch for frames still on the card (DMA-BUFs):
            // turned off for good the first time a frame cannot go as it is.
            #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
            let zero_copy_switch = capture_session.as_ref().and_then(|s| s.zero_copy_switch());
            let encode_window_rx = window_rx.clone();
            let encode_window_mode = window_mode.clone();

            // Spawn encoding task — reads frames, produces packets
            let encode_cancel = cancel.clone();
            let encode_failed = encoder_failed.clone();
            let encode_recorder = telemetry.as_ref().map(|t| t.0.clone());
            let encode_span = tracing::info_span!("video_encode");
            tasks.spawn(async move {
            info!("Encoding task started");
            let mut packets_encoded = 0u64;
            let mut frames_dropped = 0u64;
            // The encoder the record names (F10), noted when it changes.
            let mut noted_encoder: Option<&'static str> = None;
            let mut crop: Option<(u32, u32, u32, u32)> = None;
            let mut crop_rx = encode_crop_rx;
            let mut window_rx = encode_window_rx;
            // True while the capture thread is actually emitting
            // compositor-cropped per-window frames (R4 B2).
            let window_mode = encode_window_mode;
            // C2 supervisor state: the encode task used to log an Err and
            // keep looping forever against a dead encoder. Now consecutive
            // failures (or frames consumed with no output for STALL_WINDOW)
            // rebuild the encoder one rung down; the bottom rung gets a
            // hard failure budget before the session ends.
            let mut encode_errs = 0u64;
            let mut frames_since_packet = 0u64;
            let mut last_packet_at = Instant::now();
            let mut used_fallback_rung = false;
            // R6f: when the encoder runs slower than the capture, frames are
            // passed on at its rate. The newest one too early is held and
            // fed when its turn comes, so the last frame of a burst (the
            // capture sends only on change) is not left for the next 1 s
            // heartbeat.
            let mut last_fed: Option<Instant> = None;
            let mut held: Option<VideoFrame> = None;
            let mut held_due: Option<tokio::time::Instant> = None;
            const ERR_REBUILD_AT: u64 = 5;
            const ERR_END_AT: u64 = 90;
            const STALL_FRAMES: u64 = 30;
            const STALL_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);
            // A still screen sends nothing to a client that needs no idle
            // repeats; a fresh picture owed to it goes through (`idle_repeats`).
            let mut repeat_gate = super::idle_repeats::RepeatGate::new(no_idle_repeats);

            loop {
                tokio::select! {
                    biased;

                    _ = encode_cancel.cancelled() => {
                        info!("Encoding task cancelled");
                        break;
                    }

                    // Immediate-IDR requests (transport fell behind / client gap)
                    Ok(()) = keyframe_rx.changed() => {
                        info!("Forcing IDR on encoder");
                        encoder.request_keyframe();
                        repeat_gate.refresh();
                    }

                    // Window crop changes. Size changes are handled by the
                    // frame path (encoder must match incoming frame dims);
                    // same-size rect moves only need a fresh IDR.
                    Ok(()) = crop_rx.changed() => {
                        let new = *crop_rx.borrow_and_update();
                        if new != crop {
                            info!(?new, "Window crop updated");
                            if matches!(
                                (new, crop),
                                (Some((_, _, w, h)), Some((_, _, w2, h2))) if w == w2 && h == h2
                            ) {
                                encoder.request_keyframe();
                            }
                            crop = new;
                            repeat_gate.refresh();
                        }
                    }

                    // R4 B2: a new window handle switches the capture
                    // thread to compositor-side window capture. Force an
                    // IDR so the client reseeds against the different
                    // frame source; the software crop is skipped while
                    // `window_mode` reports it is live.
                    Ok(()) = window_rx.changed() => {
                        let addr = *window_rx.borrow_and_update();
                        info!(addr, "Window capture target changed");
                        encoder.request_keyframe();
                        repeat_gate.refresh();
                    }

                    // Bitrate changes (R4 A3 relay floor / E5 HUD preset)
                    // are baked into the encoder's FFmpeg command (rate
                    // control + VBV + GOP), so applying one means a rebuild.
                    // Reuse the sticky preferred config so a rebuild never
                    // re-probes a hardware rung that already failed (C2), and
                    // keep the current frame resolution — only the rate moves.
                    Ok(()) = encoder_bitrate_rx.changed() => {
                        let new_bitrate = *encoder_bitrate_rx.borrow_and_update();
                        // BG8: an encoder that changes its rate in place needs
                        // no rebuild, no keyframe and no pause; a frame rate
                        // sent with it still rebuilds.
                        let same_fps = *encoder_fps_rx.borrow() == encoder.config().fps;
                        if new_bitrate != encoder.config().bitrate_bps
                            && same_fps
                            && encoder.set_bitrate(new_bitrate)
                        {
                            encoder_preferred.bitrate_bps = new_bitrate;
                            info!(
                                bitrate_bps = new_bitrate,
                                backend = encoder.backend_name(),
                                "Encoder bitrate changed in place"
                            );
                        } else if new_bitrate != encoder.config().bitrate_bps {
                            let mut cfg = encoder_preferred.clone();
                            cfg.bitrate_bps = new_bitrate;
                            // A frame rate sent with it is taken in the same
                            // rebuild (each one starts on a keyframe).
                            cfg.fps = *encoder_fps_rx.borrow();
                            // AH2: the rebuild's own time, apart from the frames' encodes.
                            let rebuild_started = Instant::now();
                            let rebuilt = match VideoEncoder::new(cfg.clone()) {
                                Ok(e) => Ok(e),
                                Err(e) => {
                                    error!(
                                        error = %e,
                                        "Bitrate rebuild failed; degrading to software"
                                    );
                                    VideoEncoder::new_software(cfg)
                                }
                            };
                            match rebuilt {
                                Ok(e) => {
                                    if let Some(recorder) = &encode_recorder {
                                        recorder.record_rebuild(rebuild_started.elapsed());
                                    }
                                    info!(
                                        bitrate_bps = new_bitrate,
                                        backend = e.backend_name(),
                                        "Encoder rebuilt for new bitrate"
                                    );
                                    encoder_preferred = e.config().clone();
                                    encoder = e;
                                    encode_errs = 0;
                                    frames_since_packet = 0;
                                    last_packet_at = Instant::now();
                                }
                                Err(e) => {
                                    error!(error = %e, "Bitrate rebuild failed; ending session");
                                    encode_failed.store(true, Ordering::Relaxed);
                                    encode_cancel.cancel();
                                    break;
                                }
                            }
                        } else {
                            debug!("Bitrate unchanged ({} bps)", new_bitrate);
                        }
                    }

                    // R6f: the arbiter's frame rate for a slow link, and back.
                    Ok(()) = encoder_fps_rx.changed() => {
                        let new_fps = (*encoder_fps_rx.borrow_and_update()).max(1);
                        if new_fps == encoder.config().fps {
                            continue;
                        }
                        let mut cfg = encoder_preferred.clone();
                        cfg.fps = new_fps;
                        cfg.bitrate_bps = *encoder_bitrate_rx.borrow();
                        // AH2: the rebuild's own time, apart from the frames' encodes.
                        let rebuild_started = Instant::now();
                        let rebuilt = match VideoEncoder::new(cfg.clone()) {
                            Ok(e) => Ok(e),
                            Err(e) => {
                                error!(error = %e, "Frame-rate rebuild failed; degrading to software");
                                VideoEncoder::new_software(cfg)
                            }
                        };
                        match rebuilt {
                            Ok(e) => {
                                if let Some(recorder) = &encode_recorder {
                                    recorder.record_rebuild(rebuild_started.elapsed());
                                }
                                info!(
                                    fps = new_fps,
                                    backend = e.backend_name(),
                                    "Encoder rebuilt for a new frame rate"
                                );
                                encoder_preferred = e.config().clone();
                                encoder = e;
                                encode_errs = 0;
                                frames_since_packet = 0;
                                last_packet_at = Instant::now();
                            }
                            Err(e) => {
                                error!(error = %e, "Frame-rate rebuild failed; ending session");
                                encode_failed.store(true, Ordering::Relaxed);
                                encode_cancel.cancel();
                                break;
                            }
                        }
                    }

                    // Process next frame: from the capture, or the one held
                    // back by pacing once its turn comes.
                    Some(mut frame) = async {
                        match held_due {
                            Some(due) => tokio::select! {
                                biased;
                                frame = frame_rx.recv() => frame,
                                _ = tokio::time::sleep_until(due) => held.take(),
                            },
                            None => frame_rx.recv().await,
                        }
                    } => {
                        let from_hold = held.is_none() && held_due.is_some();
                        // The capture's idle heartbeat, for a client that
                        // needs none: dropped before the encoder, so the
                        // picture chain and its sequence numbers go on whole.
                        // One that replaced a waiting frame stands for it.
                        if !from_hold {
                            let replaced = frame_rx.last_replaced();
                            let held = encoder.held_frames();
                            if !repeat_gate.admit(frame.repeat, replaced, held) {
                                continue;
                            }
                        }
                        // R6f: at a lower frame rate than the capture's, pass
                        // frames on at the encoder's rate, holding the newest
                        // early one.
                        let target_fps = encoder.config().fps.max(1);
                        if !from_hold && target_fps < capture_fps {
                            let period = Duration::from_micros(1_000_000 / u64::from(target_fps));
                            if let Some(fed) = last_fed
                                && fed.elapsed() < period.mul_f64(0.9)
                            {
                                held = Some(frame);
                                if held_due.is_none() {
                                    held_due = Some(tokio::time::Instant::from_std(fed + period));
                                }
                                continue;
                            }
                        }
                        held = None;
                        held_due = None;
                        last_fed = Some(Instant::now());
                        // In compositor-side window mode the frames already
                        // are exactly the window — the software crop would
                        // cut into it a second time.
                        let software_crop = !window_mode.load(Ordering::Relaxed);
                        // A frame still on the card (Linux's DMA-BUF
                        // capture) goes to the in-process VA-API encoder as
                        // it is. Any other encoder, a crop and an odd size
                        // need the pixels, so the capture goes back to copies
                        // for good, and the few frames already on their way
                        // are dropped (a tiled buffer is not read back).
                        // Decided here for the encoder that is open, a crop
                        // and an odd size, and again once the encoder is
                        // rebuilt for the frame's size (below): a frame
                        // never reaches an encoder that cannot take it on
                        // the card.
                        #[cfg(target_os = "linux")]
                        macro_rules! pixels_if_needed {
                            () => {
                                if frame.gpu.is_some()
                                    && super::dmabuf::needs_pixels(
                                        // The low setting shrinks the picture
                                        // in memory: a tiled buffer on the card
                                        // cannot be read back there, so the
                                        // capture goes back to copies.
                                        encoder.takes_dmabuf() && !low_link,
                                        software_crop && crop.is_some(),
                                        frame.width,
                                        frame.height,
                                    )
                                {
                                    if let Some(switch) = &zero_copy_switch
                                        && switch.swap(false, Ordering::Relaxed)
                                    {
                                        info!(
                                            backend = encoder.backend_name(),
                                            cropped = software_crop && crop.is_some(),
                                            "Capture back to copies through memory: the picture needs its pixels"
                                        );
                                    }
                                    match frame.downloaded() {
                                        Ok(Some(cpu)) => frame = cpu,
                                        Ok(None) => {}
                                        Err(e) => {
                                            debug!("A frame on the card dropped: {e:#}");
                                            frames_dropped += 1;
                                            continue;
                                        }
                                    }
                                }
                            };
                        }
                        #[cfg(target_os = "linux")]
                        pixels_if_needed!();
                        if software_crop
                            && let Some((cx, cy, cw, ch)) = crop
                            && !frame.crop_region(cx, cy, cw, ch)
                        {
                            // Crop rect lies outside the captured frame
                            // (stale window geometry) — drop, don't show
                            // the wrong region.
                            frames_dropped += 1;
                            continue;
                        }
                        // A window's own frames may be odd-sized (AI1): even,
                        // as the software crop makes them, so a crop is one
                        // rebuild and the stream stays 4:2:0.
                        frame.to_even();
                        if low_link {
                            let factor = super::low_link::factor(frame.height);
                            if factor > 1 && !frame.downscale(factor) {
                                debug!(
                                    width = frame.width,
                                    height = frame.height,
                                    "A frame went at its own size: it could not be made smaller"
                                );
                            }
                        }

                        // Adopt the frame resolution into the encoder: the
                        // crop size (or the real capture size) must be what
                        // FFmpeg was configured with, not the session default.
                        if frame.width != encoder.config().width
                            || frame.height != encoder.config().height
                        {
                            let mut cfg = encoder_preferred.clone();
                            cfg.width = frame.width;
                            cfg.height = frame.height;
                            cfg.bitrate_bps = *encoder_bitrate_rx.borrow_and_update();
                            // AH2: the rebuild's own time, apart from the frames' encodes.
                            let rebuild_started = Instant::now();
                            let rebuilt = match VideoEncoder::new(cfg.clone()) {
                                Ok(e) => Ok(e),
                                Err(e) => {
                                    // C2: a resolution rebuild that can't open
                                    // its preferred rung degrades one rung
                                    // rather than killing the session.
                                    error!(
                                        error = %e,
                                        "Preferred-rung rebuild failed; degrading to software"
                                    );
                                    VideoEncoder::new_software(cfg)
                                }
                            };
                            match rebuilt {
                                Ok(e) => {
                                    if let Some(recorder) = &encode_recorder {
                                        recorder.record_rebuild(rebuild_started.elapsed());
                                    }
                                    // AE1: the codec too, so a crop that
                                    // kept HEVC (R4 C1) can be seen.
                                    info!(
                                        width = frame.width,
                                        height = frame.height,
                                        backend = e.backend_name(),
                                        codec = e.config().codec.display_name(),
                                        "Encoder rebuilt at frame resolution"
                                    );
                                    encoder_preferred = e.config().clone();
                                    encoder = e;
                                    encode_errs = 0;
                                    frames_since_packet = 0;
                                    last_packet_at = Instant::now();
                                }
                                Err(e) => {
                                    error!(error = %e, "Failed to rebuild encoder; ending session");
                                    encode_failed.store(true, Ordering::Relaxed);
                                    encode_cancel.cancel();
                                    break;
                                }
                            }
                            // The rebuilt encoder may be one that cannot take
                            // a frame on the card (the rung below).
                            #[cfg(target_os = "linux")]
                            pixels_if_needed!();
                        }

                        // C2: rebuild one rung down after repeated failures
                        // or a sustained no-output stall. Returns false when
                        // the encoder is already on the bottom rung and has
                        // spent its budget — caller must end the session.
                        macro_rules! fallback_rung {
                            ($reason:expr) => {{
                                if used_fallback_rung {
                                    error!(reason = $reason, "Encoder bottom rung exhausted; ending session");
                                    encode_failed.store(true, Ordering::Relaxed);
                                    encode_cancel.cancel();
                                    break;
                                }
                                let mut cfg = encoder_preferred.clone();
                                cfg.width = encoder.config().width;
                                cfg.height = encoder.config().height;
                                cfg.bitrate_bps = *encoder_bitrate_rx.borrow();
                                // AH2 review: the C2 rung's rebuild is a stall too.
                                let rebuild_started = Instant::now();
                                match VideoEncoder::new_software(cfg) {
                                    Ok(e) => {
                                        if let Some(recorder) = &encode_recorder {
                                            recorder.record_rebuild(rebuild_started.elapsed());
                                        }
                                        warn!(
                                            reason = $reason,
                                            backend = e.backend_name(),
                                            "Rebuilt encoder on software rung (C2)"
                                        );
                                        used_fallback_rung = true;
                                        encoder_preferred = e.config().clone();
                                        encoder = e;
                                        encode_errs = 0;
                                        frames_since_packet = 0;
                                        last_packet_at = Instant::now();
                                    }
                                    Err(e) => {
                                        error!(
                                            error = %e,
                                            "Software-rung rebuild failed; ending session"
                                        );
                                        encode_failed.store(true, Ordering::Relaxed);
                                        encode_cancel.cancel();
                                        break;
                                    }
                                }
                            }};
                        }

                        // Only successful encodes are sampled: a failed one tells
                        // the C2 ladder's story, not the frame-pacing story.
                        let encode_started = Instant::now();
                        super::latency_trace::encoder_in(frame.timestamp);
                        match encoder.encode_frame(&frame) {
                            Ok(packets) if !packets.is_empty() => {
                                if let Some(recorder) = &encode_recorder {
                                    recorder.record_encode(encode_started.elapsed());
                                    let name = encoder.backend_name();
                                    if noted_encoder != Some(name) {
                                        recorder.note_encoder(name);
                                        noted_encoder = Some(name);
                                    }
                                }
                                packets_encoded += packets.len() as u64;
                                encode_errs = 0;
                                frames_since_packet = 0;
                                last_packet_at = Instant::now();
                                let mut receiver_gone = false;
                                for packet in packets {
                                    if packet.is_keyframe {
                                        debug!("Keyframe encoded (seq={}, size={} bytes)", packet.sequence, packet.data.len());
                                        // The fresh picture a client asked for is out.
                                        repeat_gate.keyframe_sent();
                                    }
                                    trace_packet_stats(&packet);
                                    super::latency_trace::encoder_out(
                                        packet.timestamp,
                                        packet.sequence,
                                        packet.data.len(),
                                        packet.is_keyframe,
                                    );

                                    // Send packet to transport
                                    if packet_tx.send(packet).await.is_err() {
                                        receiver_gone = true;
                                        break;
                                    }
                                }
                                if receiver_gone {
                                    warn!("Packet receiver dropped, stopping encoder");
                                    break;
                                }
                                // Let the transport task that the send just
                                // woke run now. Encoding blocks this thread,
                                // and when a frame's encode time nears the
                                // frame period the loop is back in the next
                                // encode before the woken task was polled:
                                // the packet then waited (14 ms at the 95th
                                // percentile for 1080p60 H.264 VA-API). Only
                                // the order of tasks changes, never what is
                                // sent or when a frame is taken.
                                tokio::task::yield_now().await;
                            }
                            Ok(_) => {
                                // Encoder has no output yet (latency/drain phase)
                                frames_dropped += 1;
                                frames_since_packet += 1;
                                if frames_dropped.is_multiple_of(30) {
                                    debug!("Encoder latency: {} frames waiting for output", frames_dropped);
                                }
                                if frames_since_packet >= STALL_FRAMES
                                    && last_packet_at.elapsed() >= STALL_WINDOW
                                {
                                    fallback_rung!("no output for 2s while consuming frames");
                                }
                            }
                            Err(e) => {
                                encode_errs += 1;
                                error!(error = %e, errs = encode_errs, "Encoding failure");
                                if encode_errs >= ERR_END_AT {
                                    error!("Encoder unrecoverable after {ERR_END_AT} failures; ending session");
                                    encode_failed.store(true, Ordering::Relaxed);
                                    encode_cancel.cancel();
                                    break;
                                }
                                if encode_errs >= ERR_REBUILD_AT && !used_fallback_rung {
                                    fallback_rung!("repeated encode failures");
                                }
                            }
                        }
                    }
                }
            }

            // Drain remaining packets
            match encoder.drain() {
                Ok(packets) => {
                    let count = packets.len();
                    for packet in packets {
                        if packet_tx.send(packet).await.is_err() {
                            break;
                        }
                    }
                    info!(count, "Drained remaining packets from encoder");
                }
                Err(e) => {
                    warn!(error = %e, "Error draining encoder");
                }
            }

            if let Some(recorder) = &encode_recorder {
                recorder.set_capture_replaced(frame_rx.replaced());
            }
            info!(
                packets_encoded,
                frames_dropped,
                repeats_skipped = repeat_gate.skipped(),
                capture_replaced = frame_rx.replaced(),
                "Encoding task complete"
            );
        }.instrument(encode_span));

            // Task 3: Packet transport — sends packets over QUIC (newest-only),
            // at most `MAX_VIDEO_IN_FLIGHT` frames on the wire at once
            let telemetry_bytes_tx = telemetry.as_ref().map(|t| t.1.clone());
            let transport_waited_us = delivery_waited_us.clone();
            let transport_bytes = delivery_bytes.clone();
            let transport_cancel = cancel.clone();
            let transport_fps_rx = self.fps_tx.subscribe();
            let transport_recorder = telemetry.as_ref().map(|t| t.0.clone());
            let transport_span = tracing::info_span!("video_transport");
            tasks.spawn(async move {
            info!("Transport task started");
            let mut packets_sent = 0u64;
            let mut bytes_sent = 0u64;
            let mut packets_dropped = 0u64;
            let mut connection_closed = false;
            let mut in_flight = InFlight::new(MAX_VIDEO_IN_FLIGHT);
            // BG3: the wire numbers frames once per session, so a rebuilt
            // encoder (which numbers from 0 again) does not read on the
            // phone as frames from the past.
            let mut wire_sequence: u64 = 0;

            loop {
                tokio::select! {
                    biased;

                    _ = transport_cancel.cancelled() => {
                        info!("Transport task cancelled");
                        break;
                    }

                    // Send the newest frames. When the encoder/queue runs
                    // ahead of what we can push out, drop anything older than
                    // the most recent keyframe so the client renders live
                    // frames instead of a stale backlog.
                    Some(first) = packet_rx.recv() => {
                        // A round trip's worth of frames on the wire.
                        in_flight.set_max(in_flight_window(
                            *transport_fps_rx.borrow(),
                            conn_for_transport.stats().rtt,
                        ));
                        let mut batch = vec![first];
                        while let Ok(next) = packet_rx.try_recv() {
                            batch.push(next);
                        }

                        // Resume point: the newest keyframe in the backlog, so
                        // the frames we send form a self-contained decodable
                        // group. If there is no keyframe we can only keep the
                        // whole delta chain (correct) or, if we're badly backed
                        // up, drop it and ask the encoder for an IDR.
                        let start = batch
                            .iter()
                            .rposition(|p| p.is_keyframe)
                            .unwrap_or(0);

                        if start > 0 {
                            // We're trimming to a keyframe boundary — fine.
                            packets_dropped += start as u64;
                            if let Some(recorder) = &transport_recorder {
                                recorder.record_trimmed(start as u64);
                            }
                            debug!(
                                dropped = start,
                                backlog = batch.len(),
                                "Transport trimmed stale backlog before keyframe"
                            );
                        } else if batch.len() > 1 {
                            // Backed up with no keyframe to cut at: dropping any
                            // delta would break the chain, so send them all.
                            // (Gap-driven IDR requests handle genuine loss.)
                            debug!(backlog = batch.len(), "Transport backlog has no keyframe; sending full delta chain");
                        }

                        for packet in &batch[start..] {
                            if connection_closed {
                                packets_dropped += 1;
                                continue;
                            }

                            // A slow link holds the next frame here, in the
                            // queue the next batch trims, not in the
                            // connection's send buffer. How long it is held,
                            // with the writes below, is the delivery ceiling's
                            // signal (R6f).
                            let send_started = Instant::now();
                            // BG3: a keyframe restarts the picture, so the
                            // frames still on the wire are moot: reset, no
                            // time spent resending them, and room at once.
                            if packet.is_keyframe {
                                let reset = in_flight.moot(transport::VIDEO_MOOT);
                                if reset > 0 {
                                    debug!(reset, seq = packet.sequence, "Reset frames a keyframe made moot");
                                }
                            }
                            if !in_flight.admit(&transport_cancel).await {
                                connection_closed = true;
                                packets_dropped += 1;
                                continue;
                            }

                            // Open a unidirectional stream for this packet
                            match conn_for_transport.open_uni().await {
                                Ok(mut send_stream) => {
                                    // Build and send header
                                    let header = transport::PacketHeader {
                                        sequence: wire_sequence,
                                        stream_kind: transport::STREAM_KIND_VIDEO,
                                        is_keyframe: packet.is_keyframe,
                                        timestamp_us: packet.timestamp.elapsed().as_micros() as u64,
                                    };

                                    if let Err(e) = send_stream.write_all(&header.as_bytes()).await {
                                        error!(error = %e, seq = packet.sequence, "Failed to send packet header");
                                        connection_closed = true;
                                        packets_dropped += 1;
                                        continue;
                                    }

                                    let data_len = packet.data.len();
                                    if let Err(e) = send_stream.write_all(&packet.data).await {
                                        error!(error = %e, seq = packet.sequence, "Failed to send packet data");
                                        connection_closed = true;
                                        packets_dropped += 1;
                                        continue;
                                    }

                                    if let Err(e) = send_stream.finish() {
                                        error!(error = %e, seq = packet.sequence, "Failed to finish stream");
                                        connection_closed = true;
                                        packets_dropped += 1;
                                        continue;
                                    }
                                    in_flight.push_stream(send_stream);
                                    wire_sequence += 1;
                                    super::latency_trace::written(packet.sequence);

                                    packets_sent += 1;
                                    bytes_sent += data_len as u64;
                                    transport_waited_us.fetch_add(
                                        send_started.elapsed().as_micros() as u64,
                                        Ordering::Relaxed,
                                    );
                                    transport_bytes.fetch_add(data_len as u64, Ordering::Relaxed);
                                    if let Some(counter) = &telemetry_bytes_tx {
                                        counter.fetch_add(data_len as u64, Ordering::Relaxed);
                                    }

                                    if packets_sent.is_multiple_of(60) {
                                        debug!(
                                            sent = packets_sent,
                                            bytes = bytes_sent,
                                            dropped = packets_dropped,
                                            mbps = %format!("{:.1}", (bytes_sent as f64 * 8.0) / 1_000_000.0),
                                            "Transport stats"
                                        );
                                    }
                                }
                                Err(e) => {
                                    error!(error = %e, "Failed to open QUIC stream");
                                    connection_closed = true;
                                    packets_dropped += 1;
                                }
                            }
                        }
                    }

                    // Connection closed
                    else => {
                        info!("All packet senders finished, transport task ending");
                        break;
                    }
                }
            }

            info!(
                packets_sent,
                bytes_sent,
                packets_dropped,
                "Transport task complete"
            );
        }.instrument(transport_span));
        }

        // Task 4: Monitor connection state and handle input streams from client
        let monitor_cancel = cancel.clone();
        let input_tx = self.input_tx.clone();
        let keyframe_req_tx = keyframe_tx.clone();
        let monitor_crop_tx = crop_tx;
        let monitor_window_tx = window_tx;
        let monitor_view_only = self.view_only.clone();
        let monitor_full_quality = self.full_quality.clone();
        let monitor_preset = self.preset.clone();
        let monitor_mic_tx = self.mic_tx.clone();
        let monitor_phone_sound_tx = self.phone_sound_tx.clone();
        let monitor_allow_phone_sound = allow_phone_sound;
        let monitor_cast_tx = cast_tx.clone();
        let monitor_cast_want = cast_want_tx;
        let monitor_cast_control_on = cast_control_on;
        let monitor_window_input = cast_window_input;
        let monitor_cursor = cursor_feed;
        let mut cast_chain = super::cast::CastChain::default();
        // Each app window is its own decode chain (Phone apps tier 2).
        let mut window_chains: [super::cast::CastChain; super::cast::MAX_WINDOWS as usize] =
            Default::default();
        // A cast's frames are far larger than input packets.
        let client_stream_max = if casting {
            super::cast::MAX_CAST_STREAM
        } else {
            64 * 1024
        };
        match pointer {
            PointerSource::Fixed(space) => info!(
                ?space,
                "Absolute input is remapped from the monitor onto the desktop layout"
            ),
            PointerSource::Live { .. } => info!(
                per_screen,
                "Absolute input follows this screen's place in the compositor's layout"
            ),
            PointerSource::Off => {}
        }
        // The client's own measurements land in the session record, so the
        // monitor needs the recorder the encode task shares.
        let monitor_recorder = telemetry.as_ref().map(|t| t.0.clone());
        let monitor_span = tracing::info_span!("connection_monitor");
        tasks.spawn(async move {
            info!("Connection monitor started");
            // A cropped session's taps arrive layout-normalized already.
            let mut cropped = false;
            // Every client reports its link once a second, so a session that
            // hears nothing for a while has been abandoned, even if its
            // connection is kept open (R2).
            let mut last_heard = tokio::time::Instant::now();
            let mut silence_check = tokio::time::interval(SILENCE_CHECK);
            let mut lease_changes = super::window_target::changes();

            loop {
                // Biased: a client stream already waiting is heard before the
                // silence check judges, so a slow iteration cannot make a
                // healthy session look silent.
                tokio::select! {
                    biased;
                    _ = monitor_cancel.cancelled() => {
                        info!("Connection monitor cancelled");
                        break;
                    }

                    // Accept unidirectional streams from client (input events, acks)
                    result = conn_for_monitor.accept_uni() => {
                        match result {
                            Ok(mut stream) => {
                                debug!("Accepted client stream");
                                // Read the entire payload (max 64KB per input packet)
                                // Bounded: a stream opened and never finished
                                // must not hold the monitor, and with it all
                                // input and the silence check.
                                let data = match tokio::time::timeout(
                                    CLIENT_PACKET_READ,
                                    stream.read_to_end(client_stream_max),
                                )
                                .await
                                {
                                    Ok(read) => read,
                                    Err(_) => Err(super::connection::ConnectionError::Other(
                                        "a client packet took too long to arrive".into(),
                                    )),
                                };
                                last_heard = tokio::time::Instant::now();
                                match data {
                                    Ok(data) if !data.is_empty() => {
                                        debug!(size = data.len(), "Received client data");

                                        // The phone's screen (T10k), to the relay.
                                        if casting && data[0] == super::cast::CAST_PREFIX {
                                            let Some(payload) = super::cast::parse(&data) else {
                                                debug!("Ignored a malformed cast stream");
                                                continue;
                                            };
                                            let now = Instant::now();
                                            let ask = match &payload {
                                                super::cast::CastPayload::Config { width, height } => {
                                                    info!(width, height, "The phone's cast started its encoder");
                                                    cast_chain.restart();
                                                    false
                                                }
                                                super::cast::CastPayload::Frame { keyframe, seq, .. } => {
                                                    cast_chain.on_frame(*keyframe, *seq, now)
                                                }
                                                super::cast::CastPayload::ControlState { on } => {
                                                    info!(on, "The phone says whether it takes control");
                                                    monitor_cast_control_on
                                                        .store(*on, std::sync::atomic::Ordering::Release);
                                                    false
                                                }
                                                super::cast::CastPayload::WindowConfig { window, width, height, input } => {
                                                    info!(window, width, height, input, "The phone's cast started an app window");
                                                    let slot = usize::from(*window) - 1;
                                                    window_chains[slot].restart();
                                                    let bit = 1u8 << slot;
                                                    if *input {
                                                        monitor_window_input
                                                            .fetch_or(bit, std::sync::atomic::Ordering::AcqRel);
                                                    } else {
                                                        monitor_window_input
                                                            .fetch_and(!bit, std::sync::atomic::Ordering::AcqRel);
                                                    }
                                                    false
                                                }
                                                super::cast::CastPayload::WindowFrame { window, keyframe, seq, .. } => {
                                                    window_chains[usize::from(*window) - 1]
                                                        .on_frame(*keyframe, *seq, now)
                                                }
                                                super::cast::CastPayload::WindowClosed { window } => {
                                                    info!(window, "The phone's cast ended an app window");
                                                    let slot = usize::from(*window) - 1;
                                                    window_chains[slot].restart();
                                                    monitor_window_input
                                                        .fetch_and(!(1u8 << slot), std::sync::atomic::Ordering::AcqRel);
                                                    false
                                                }
                                                // Its sound (K5): to the player, never
                                                // the viewer; stale sound is worse than
                                                // a gap, so a full channel drops it.
                                                super::cast::CastPayload::Audio { opus } => {
                                                    if monitor_allow_phone_sound
                                                        && let Some(tx) = &monitor_phone_sound_tx
                                                    {
                                                        let _ = tx.try_send(opus.clone());
                                                    }
                                                    continue;
                                                }
                                            };
                                            let payload_window = match &payload {
                                                super::cast::CastPayload::WindowConfig { window, .. }
                                                | super::cast::CastPayload::WindowFrame { window, .. }
                                                | super::cast::CastPayload::WindowClosed { window } => Some(*window),
                                                _ => None,
                                            };
                                            let delivered = monitor_cast_tx.as_ref().is_some_and(|tx| {
                                                tx.try_send(super::cast::CastEvent::Payload {
                                                    session_id: live_id,
                                                    payload,
                                                })
                                                .is_ok()
                                            });
                                            // A window frame that missed the viewer breaks that window's
            // chain, not the screen's (asked lazily: asking costs the pace).
            if ask
                || (!delivered
                    && match payload_window {
                        Some(window) => window_chains[usize::from(window) - 1].lost(now),
                        None => cast_chain.lost(now),
                    })
            {
                                                let _ = monitor_cast_want.try_send(());
                                            }
                                            continue;
                                        }

                                        // Parse as binary InputPacket
                                        match InputPacket::decode(&data) {
                                            Ok(packet) => {
                                                if let InputPacket::MouseMoveAbs { x_norm, .. } =
                                                    &packet
                                                {
                                                    super::latency_trace::input(*x_norm);
                                                }
                                                // The client's measurements are
                                                // control-plane: they never reach
                                                // the injector and are not blocked
                                                // by view-only, so a watched-only
                                                // session still reports.
                                                if record_client_measurement(
                                                    monitor_recorder.as_deref(),
                                                    &packet,
                                                ) {
                                                    continue;
                                                }
                                                // No picture or sound to steer,
                                                // and no picture to point at.
                                                if no_picture && about_the_stream(&packet, sound) {
                                                    continue;
                                                }
                                                // A cast shows the phone here;
                                                // it does not drive the computer.
                                                if cast {
                                                    continue;
                                                }
                                                // IDR requests are control-plane:
                                                // signal the encoder, don't inject input.
                                                if matches!(packet, InputPacket::RequestKeyframe) {
                                                    debug!("Client requested IDR (sequence gap)");
                                                    keyframe_req_tx
                                                        .send_modify(|n| *n = n.wrapping_add(1));
                                                    continue;
                                                }
                                                // Window crop is control-plane too:
                                                // drive the capture-region/encoder
                                                // resolution, don't inject input.
                                                if matches!(packet, InputPacket::WindowCrop { .. }) {
                                                    // A lent window is the picture: the
                                                    // client's own pick does not change it.
                                                    if window_guard.is_some() {
                                                        continue;
                                                    }
                                                    let rect = packet.crop_rect();
                                                    let addr = packet.window_handle().unwrap_or(0);
                                                    info!(?rect, addr, "Client set window crop");
                                                    cropped = rect.is_some();
                                                    let _ = monitor_crop_tx.send(rect);
                                                    let _ = monitor_window_tx.send(addr);
                                                    continue;
                                                }
                                                // The viewer asks for the pointer's
                                                // places (local cursor): control-
                                                // plane, never injected.
                                                if let InputPacket::CursorTrack { on } = packet {
                                                    if let Some(feed) = &monitor_cursor {
                                                        feed.set_tracking(on);
                                                    }
                                                    continue;
                                                }
                                                // View-only is server-enforced input
                                                // lockdown (R4 D1): latch the flag;
                                                // nothing is injected either way.
                                                if let InputPacket::ViewOnly { enabled } = packet {
                                                    monitor_view_only
                                                        .store(enabled, Ordering::Relaxed);
                                                    info!(enabled, "View-only mode changed");
                                                    continue;
                                                }
                                                // Quality override is control-plane too
                                                // (R4 A3): steer the relay guard, never
                                                // injected, and survives view-only.
                                                if let InputPacket::FullQuality { enabled } = packet
                                                {
                                                    monitor_full_quality
                                                        .store(enabled, Ordering::Relaxed);
                                                    info!(enabled, "Relay quality override changed");
                                                    continue;
                                                }
                                                // Link-profile preset (R4 E5) is
                                                // control-plane too: latch the id
                                                // for the bitrate arbiter, never
                                                // injected, survives view-only.
                                                if let InputPacket::QualityPreset { preset } =
                                                    packet
                                                {
                                                    monitor_preset.store(preset, Ordering::Relaxed);
                                                    info!(preset, "Link-profile preset changed");
                                                    continue;
                                                }
                                                // Mic audio (R4 E2) is session
                                                // media, not injected input — a
                                                // phone's flows to the relay even
                                                // while view-only is latched. A
                                                // computer's start and frames do
                                                // not (PC10 review); its stop
                                                // always passes.
                                                if let InputPacket::Mic { enabled, .. } = &packet {
                                                    let held_back = mic_held_back(
                                                        mic_needs_control,
                                                        *enabled,
                                                        monitor_view_only.load(Ordering::Relaxed),
                                                    );
                                                    // F5: no mic permission, no relay; a
                                                    // lent window has no mic to give.
                                                    if allow_mic
                                                        && window_guard.is_none()
                                                        && !held_back
                                                        && let Some(tx) = &monitor_mic_tx
                                                        && tx.try_send(packet).is_err()
                                                    {
                                                        debug!("Mic relay full: dropping frame");
                                                    }
                                                    continue;
                                                }
                                                // A phone that turns to only viewing
                                                // still takes its drawing away.
                                                let clears = matches!(
                                                    packet,
                                                    InputPacket::Draw(super::drawing::DrawStep::Clear)
                                                );
                                                if force_view_only
                                                    || monitor_view_only.load(Ordering::Relaxed)
                                                        && !clears
                                                {
                                                    debug!("View-only: dropping input packet");
                                                    continue;
                                                }
                                                // A session of a window lent to another
                                                // computer sends only what lands in that
                                                // window, while it is lent to this device
                                                // (`window_guard`); nothing is remapped
                                                // as a monitor's input is.
                                                if let Some(guard) = window_guard.as_mut() {
                                                    // A GNOME window's guard asks the Shell
                                                    // extension over the bus (several calls
                                                    // a click), which blocks: off this
                                                    // task's worker thread.
                                                    let out = if window_native {
                                                        super::gnome_windows::blocking(|| {
                                                            guard.admit(packet, Instant::now())
                                                        })
                                                    } else {
                                                        guard.admit(packet, Instant::now())
                                                    };
                                                    if window_native {
                                                        // Into this window's own session,
                                                        // never the shared injector; with
                                                        // none, nothing is sent.
                                                        if let Some(tx) = &window_input {
                                                            for packet in out.send {
                                                                let _ = tx.send(packet);
                                                            }
                                                        }
                                                    } else if let Some(tx) = &input_tx {
                                                        for packet in out.send {
                                                            let _ = tx.send((live_id, packet));
                                                        }
                                                    }
                                                    if out.end {
                                                        info!("The lent window is not lent to this session any more; ending it");
                                                        conn_for_monitor.close(0u32, b"window no longer lent");
                                                        break;
                                                    }
                                                    continue;
                                                }
                                                let packet = match packet {
                                                    InputPacket::Draw(_) if !drawing => {
                                                        debug!("Drawing is not offered: dropped");
                                                        continue;
                                                    }
                                                    // Where a tap would land.
                                                    InputPacket::Draw(step) if !cropped => {
                                                        InputPacket::Draw(
                                                            step.placed(|p| pointer.remap_drawn(p)),
                                                        )
                                                    }
                                                    InputPacket::MouseMoveAbs { x_norm, y_norm }
                                                        if !cropped =>
                                                    {
                                                        let (x_norm, y_norm) =
                                                            pointer.remap(x_norm, y_norm);
                                                        InputPacket::MouseMoveAbs { x_norm, y_norm }
                                                    }
                                                    // A pen lands where a tap would (E3).
                                                    InputPacket::Pen(mut pen) if !cropped => {
                                                        (pen.x_norm, pen.y_norm) =
                                                            pointer.remap(pen.x_norm, pen.y_norm);
                                                        InputPacket::Pen(pen)
                                                    }
                                                    packet => packet,
                                                };
                                                // Forward to input injector via channel
                                                if let Some(ref tx) = input_tx {
                                                   // Use send() without await (broadcast is sync).
                                                   // If there are no receivers, it returns an error which we can ignore.
                                                   let _ = tx.send((live_id, packet));
                                                }
                                            }
                                            Err(e) => {
                                                warn!(error = %e, "Failed to parse input packet");
                                            }
                                        }
                                    }
                                    Ok(_) => {
                                        debug!("Client stream closed gracefully");
                                    }
                                    Err(e) => {
                                        warn!(error = %e, "Error reading client stream");
                                    }
                                }
                            }
                            Err(super::connection::ConnectionError::Closed) => {
                                info!("Client disconnected via application close");
                                break;
                            }
                            Err(e) => {
                                warn!(error = %e, "Connection error in monitor");
                                break;
                            }
                        }
                    }

                    // A window lent to this session given back, closed or lent
                    // again: the registry says so as it changes, and the
                    // session ends at once.
                    _ = lease_changes.changed(), if window_guard.is_some() => {
                        if let Some(guard) = window_guard.as_mut()
                            && !guard.still_lent()
                        {
                            info!("The lent window is not lent to this session any more; ending it");
                            conn_for_monitor.close(0u32, b"window no longer lent");
                            break;
                        }
                    }

                    _ = silence_check.tick() => {
                        // Looked at on the slow tick too, whatever the registry said.
                        if let Some(guard) = window_guard.as_mut()
                            && !guard.still_lent()
                        {
                            info!("The lent window is not lent to this session any more; ending it");
                            conn_for_monitor.close(0u32, b"window no longer lent");
                            break;
                        }
                        if client_went_silent(last_heard.elapsed()) {
                            warn!(
                                silent_s = last_heard.elapsed().as_secs(),
                                "The client sent nothing for too long; ending the session"
                            );
                            conn_for_monitor.close(0u32, b"phone went silent");
                            break;
                        }
                    }
                }
            }
            // Whatever the session held down (a key, a button, the pen) is let
            // go as it ends, so nothing is left pressed in the owner's desktop.
            if let Some(guard) = window_guard.as_mut() {
                let letting_go = guard.finish();
                if window_native {
                    if let Some(tx) = &window_input {
                        for packet in letting_go {
                            let _ = tx.send(packet);
                        }
                    }
                } else if let Some(tx) = &input_tx {
                    for packet in letting_go {
                        let _ = tx.send((live_id, packet));
                    }
                }
            }
        }.instrument(monitor_span));

        // Task 6: Audio capture + Opus encoding + QUIC send (F1: Audio Streaming).
        // F5: a device without the audio permission gets no desktop sound.
        if allow_audio {
            let audio_cancel = cancel.clone();
            let audio_conn = connection.clone();
            tasks.spawn(
                until_cancelled(
                    async move {
                        if let Err(e) = run_audio_pipeline(audio_conn, audio_cancel.clone()).await {
                            error!(error = %e, "Audio pipeline failed");
                        }
                    },
                    cancel.clone(),
                )
                .instrument(tracing::info_span!("audio_pipeline")),
            );
        }

        // Task 7: session telemetry poll (R4 A2) — samples path + RTT every
        // 5 s so the end-of-session report reflects what the link actually
        // did (punching can complete mid-session), not how it started.
        if let Some(shared) = telemetry.as_ref() {
            let recorder = shared.0.clone();
            let poll_cancel = cancel.clone();
            let poll_conn = connection.clone();
            tasks.spawn(async move {
                loop {
                    tokio::select! {
                        _ = poll_cancel.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                    }
                    recorder.sample(&poll_conn);
                }
            });
        }

        // Task 7b: live bitrate arbiter (R4 A3 + E5, roadmap 2053). One task
        // owns every link-driven bitrate change so they never fight: it folds
        // the A3 relay floor, the E5 HUD preset ceiling and the loss response
        // together against the session's configured rate and pushes the result
        // to the encoder whenever the effective value changes.
        //
        //   effective = configured
        //                 .min(relay_cap)        // 2 Mbit/s while relayed
        //                 .min(preset_ceil)      // HUD profile, relative to native
        //                 .min(loss_cap)         // 20 % off per congested tick
        //                 .min(delivery_cap)     // under what a slow link carried
        //
        // Unlike the other two, `loss_cap` has memory: it is a controller
        // reading the transport's counters once per tick, and it walks back up
        // on its own when the link goes clean.
        //
        // `FullQuality` clears the relay floor (explicit override). The
        // relay term is inert on quinn (LAN / Tailscale never report a
        // relayed path) and on iroh before punching, so this task runs for
        // every transport — that is what lets a LAN session pick a preset.
        // An input-only (T10i) or sound (N5) session has no encoder to steer.
        if !no_picture {
            let arb_conn = connection.clone();
            let arb_bitrate_tx = self.bitrate_tx.clone();
            let configured_bitrate = self.config.bitrate_bps;
            let arb_cancel = cancel.clone();
            let arb_full_quality = self.full_quality.clone();
            let arb_preset = self.preset.clone();
            let (arb_waited_us, arb_bytes) = (delivery_waited_us.clone(), delivery_bytes.clone());
            let arb_fps_tx = self.fps_tx.clone();
            let configured_fps = self.config.fps.max(1);
            let slow_link_frame_rate = self.slow_link_frame_rate;
            // The low setting (Bluetooth phase 2b): decided at once, not
            // after the first tick, so a narrow road is not flooded first.
            let low_link = super::low_link::applies(connection.transport_family());
            tasks.spawn(async move {
                // Seed with the configured rate; the first tick reconciles.
                let mut applied = configured_bitrate;
                let mut loss = LossCeiling::new(configured_bitrate);
                let mut delivery = DeliveryCeiling::new(configured_bitrate);
                let mut last_tick = Instant::now();
                let mut applied_fps = configured_fps;
                let mut wait = if low_link {
                    Duration::ZERO
                } else {
                    Duration::from_secs(2)
                };
                loop {
                    tokio::select! {
                        _ = arb_cancel.cancelled() => break,
                        _ = tokio::time::sleep(wait) => {}
                    }
                    wait = Duration::from_secs(2);
                    let stats = arb_conn.stats();
                    loss.sample(stats.lost_packets, stats.datagrams_sent);
                    let loss_cap = loss.ceiling();
                    delivery.sample(
                        arb_waited_us.load(Ordering::Relaxed),
                        arb_bytes.load(Ordering::Relaxed),
                        std::mem::replace(&mut last_tick, Instant::now()).elapsed(),
                    );
                    let delivery_cap = delivery.ceiling();
                    let relayed = stats.relayed && !arb_full_quality.load(Ordering::Relaxed);
                    let relay_cap = if relayed {
                        RELAY_BITRATE_CAP_BPS
                    } else {
                        u32::MAX
                    };
                    let preset_ceil =
                        preset_bitrate_ceil(arb_preset.load(Ordering::Relaxed), configured_bitrate);
                    let low_cap = if low_link {
                        super::low_link::BITRATE_BPS
                    } else {
                        u32::MAX
                    };
                    let effective = configured_bitrate
                        .min(relay_cap)
                        .min(preset_ceil)
                        .min(loss_cap)
                        .min(delivery_cap)
                        .min(low_cap);
                    // R6f: fewer frames when the rate cannot give each one
                    // enough bits; "Full quality" keeps the session's own.
                    let fps = if slow_link_frame_rate && !arb_full_quality.load(Ordering::Relaxed) {
                        slow_link_fps(configured_fps, applied_fps, effective)
                    } else {
                        configured_fps
                    };
                    // The low setting holds even "Full quality" to its rate.
                    let fps = if low_link {
                        fps.min(super::low_link::FPS)
                    } else {
                        fps
                    };
                    if fps == applied_fps && effective == applied {
                        continue;
                    }
                    if fps != applied_fps {
                        info!(
                            fps,
                            configured_fps,
                            effective_bps = effective,
                            "Encoder frame rate target changed"
                        );
                        applied_fps = fps;
                        // Sent before the bitrate, so a rebuild for the
                        // bitrate takes both.
                        let _ = arb_fps_tx.send(fps);
                    }
                    if effective == applied {
                        continue;
                    }
                    info!(
                        effective_bps = effective,
                        configured_bps = configured_bitrate,
                        relayed,
                        preset = arb_preset.load(Ordering::Relaxed),
                        loss_cap = (loss_cap != u32::MAX).then_some(loss_cap),
                        delivery_cap = (delivery_cap != u32::MAX).then_some(delivery_cap),
                        "Encoder bitrate target changed"
                    );
                    let _ = arb_bitrate_tx.send(effective);
                    applied = effective;
                }
            });
        }

        // Wait for all tasks to complete or connection to close
        let result = tasks.join_next().await;
        if let Some(guard) = &_telemetry_guard {
            guard.mark_completed();
        }

        // 4. Shutdown & Cleanup (Mandate 7.1)
        info!("Initiating pipeline shutdown...");
        cancel.cancel();

        // Drop capture session explicitly to trigger immediate PipeWire resource cleanup
        drop(capture_session);

        // Explicitly drain remaining tasks to prevent zombies
        let mut cleanup_count = 0;
        while let Some(res) = tasks.join_next().await {
            cleanup_count += 1;
            if let Err(e) = res {
                warn!(error = %e, "Cleanup: task panicked during shutdown");
            }
        }

        info!(
            tasks_drained = cleanup_count,
            "Streaming pipeline shut down complete"
        );
        // Said on the wire, so the phone learns at once that the session is
        // over: a clone of the connection held elsewhere kept it open on the
        // phone's own keep-alives, and a remote (T10i) has no frames whose
        // absence would tell it.
        connection.close(0u32, end_reason(encoder_failed.load(Ordering::Relaxed)));

        match result {
            Some(Ok(_)) => Ok(()),
            Some(Err(e)) => Err(anyhow::anyhow!("Task failed: {}", e)),
            None => Ok(()),
        }
    }

    /// Signal the server to stop accepting new connections and shut down
    pub fn stop(&self) {
        info!("Stopping streaming server...");
        self.cancel.cancel();
    }

    /// Check if the server is still running
    pub fn is_running(&self) -> bool {
        !self.cancel.is_cancelled()
    }
}

/// Fold the client's own measurements into the session record, and report
/// whether `packet` was one of them. These frames are reporting rather than
/// injection, so the monitor consumes them before the input relay and before
/// the view-only filter: a watched-only session still has to produce a record.
fn record_client_measurement(recorder: Option<&SessionRecorder>, packet: &InputPacket) -> bool {
    match packet {
        InputPacket::LinkFeedback { rtt, lost_packets } => {
            match recorder {
                Some(recorder) => recorder.record_client_link(*rtt, *lost_packets),
                None => debug!("Telemetry off: dropping client link feedback"),
            }
            true
        }
        InputPacket::ClientSamples { kind, values } => {
            match recorder {
                Some(recorder) if recorder.record_client_samples(*kind, values) => {}
                Some(_) => debug!(kind = *kind, "Unknown client sample kind"),
                None => debug!(kind = *kind, "Telemetry off: dropping client samples"),
            }
            true
        }
        _ => false,
    }
}

/// Log packet statistics for monitoring
fn trace_packet_stats(packet: &EncodedPacket) {
    debug!(
        "Packet: seq={}, keyframe={}, size={} bytes, age={}ms",
        packet.sequence,
        packet.is_keyframe,
        packet.data.len(),
        packet.timestamp.elapsed().as_millis()
    );
}

/// Read the client's pre-pipeline config streams from the QUIC connection.
///
/// The client may send up to four small uni-streams immediately after
/// connecting: a monitor-index config (`[0xFF, 0x00] + u32 LE`), a device
/// identity (`[0xFE, 0x00] + len u8 + utf8`, see `client::DEVICE_ID_MARKER`),
/// its WAN key (`[0xFC, 0x00] + len u8 + utf8`, device keys) and codec
/// capabilities (`[0xFD, 0x00] + u8`, R4 C1). Each read is bounded
/// by a short timeout so the pipeline is not blocked when a stream (or the
/// whole handshake, for older clients) is absent.
/// Returns what the client announced about itself.
async fn read_client_config(
    connection: &SharedConnection,
    config: &mut StreamingConfig,
    hevc_allowed: bool,
) -> ClientClaim {
    use super::client::{
        CAST_WEBCAM_FLAG, CAST_WINDOWS_FLAG, CODEC_CAPS_MARKER, DEVICE_ID_MARKER, IROH_KEY_MARKER,
        MONITOR_CONFIG_MARKER, SESSION_MODE_CAST, SESSION_MODE_INPUT_ONLY, SESSION_MODE_MARKER,
        SESSION_MODE_PHONE_SOUND, SESSION_MODE_SOUND,
    };

    let mut claim = ClientClaim::default();
    for _ in 0..4 {
        let stream = tokio::select! {
            biased;
            result = connection.accept_uni() => result,
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                debug!("No further client config streams within 200ms");
                break;
            }
        };
        let Ok(mut stream) = stream else { break };

        let mut marker = [0u8; 2];
        if !read_with_timeout(&mut *stream, &mut marker).await {
            break;
        }
        if marker == MONITOR_CONFIG_MARKER {
            let mut buf = [0u8; 4];
            if !read_with_timeout(&mut *stream, &mut buf).await {
                break;
            }
            let monitor_index = u32::from_le_bytes(buf);
            config.monitor_index = monitor_index;
            info!("Client config: monitor_index={}", monitor_index);
        } else if marker == DEVICE_ID_MARKER {
            let mut len = [0u8; 1];
            if !read_with_timeout(&mut *stream, &mut len).await {
                break;
            }
            let mut id = vec![0u8; len[0] as usize];
            if !read_with_timeout(&mut *stream, &mut id).await {
                break;
            }
            match String::from_utf8(id) {
                Ok(id) if crate::protocol::kdeconnect::valid_device_id(&id) => {
                    info!("Client identity: deviceId={}", id);
                    claim.device_id = Some(id);
                }
                // Control characters would reach logs, notifications and the
                // owner's approval prompt: no id, which the gate refuses.
                Ok(id) => warn!(
                    "Ignored an invalid device id: {:?}",
                    id.chars().take(40).collect::<String>()
                ),
                Err(e) => debug!("Malformed device identity stream: {e}"),
            }
        } else if marker == IROH_KEY_MARKER {
            let mut len = [0u8; 1];
            if !read_with_timeout(&mut *stream, &mut len).await {
                break;
            }
            let mut id = vec![0u8; len[0] as usize];
            if !read_with_timeout(&mut *stream, &mut id).await {
                break;
            }
            match String::from_utf8(id) {
                Ok(id) => claim.iroh_id = Some(id),
                Err(e) => debug!("Malformed WAN key stream: {e}"),
            }
        } else if marker == CODEC_CAPS_MARKER {
            let mut caps = [0u8; 1];
            if !read_with_timeout(&mut *stream, &mut caps).await {
                break;
            }
            if let Some(codec) = negotiate_codec(caps[0], hevc_allowed, config.codec) {
                config.codec = codec;
            }
            claim.no_idle_repeats = wants_no_idle_repeats(caps[0]);
            claim.local_cursor = wants_local_cursor(caps[0]);
            info!(
                caps = caps[0],
                codec = config.codec.display_name(),
                no_idle_repeats = claim.no_idle_repeats,
                local_cursor = claim.local_cursor,
                "Client codec caps negotiated"
            );
        } else if marker == SESSION_MODE_MARKER {
            let mut mode = [0u8; 1];
            if !read_with_timeout(&mut *stream, &mut mode).await {
                break;
            }
            claim.input_only = matches!(
                mode[0],
                SESSION_MODE_INPUT_ONLY | SESSION_MODE_CAST | SESSION_MODE_PHONE_SOUND
            );
            claim.cast = mode[0] == SESSION_MODE_CAST;
            claim.sound = mode[0] == SESSION_MODE_SOUND;
            claim.phone_sound = mode[0] == SESSION_MODE_PHONE_SOUND;
            info!(mode = mode[0], "Client session mode");
            // F6 part 2: a camera cast's flag follows its mode; a mode
            // stream that ends there (any other session) says nothing more.
            if claim.cast {
                let mut flag = [0u8; 1];
                if read_with_timeout(&mut *stream, &mut flag).await {
                    if flag[0] == CAST_WEBCAM_FLAG {
                        claim.webcam = true;
                        info!("Client cast is for this computer's camera");
                    } else if flag[0] == CAST_WINDOWS_FLAG {
                        claim.windows = true;
                        info!("Client cast is for app windows only");
                    }
                }
            }
        } else {
            debug!("Unknown config marker: {:02X?}", &marker);
        }
    }
    claim
}

/// Why a camera cast (F6 part 2) is refused, or `None` when it may go:
/// the phone needs its Webcam permission, and the computer must offer
/// phones as a camera (its setting, and somewhere for the picture to go).
fn webcam_refusal(allowed: bool, offered: bool) -> Option<&'static [u8]> {
    if !allowed {
        Some(b"phone camera not allowed")
    } else if !offered {
        Some(b"phone camera not offered here")
    } else {
        None
    }
}

/// The lease a session may hold on the window lent under `index` (window
/// handoff, phase 5), or the reason it is refused. The window is for the
/// device it was lent to alone: `device` is the id the session gate judged
/// (so `gated` must be true: with no gate it is only a claim), and the lookup
/// (`window_target::lease_for`) compares it with the device in the
/// registration. Every refusal says the same words, so a device learns
/// nothing of windows lent to others.
fn window_session_lease(
    index: u32,
    gated: bool,
    device: Option<&str>,
    lookup: impl Fn(
        u32,
        Option<&str>,
    ) -> Result<super::window_target::Lease, super::window_target::Refusal>,
) -> Result<super::window_target::Lease, &'static [u8]> {
    const REFUSED: &[u8] = b"that window is not lent to this device";
    if !gated {
        return Err(REFUSED);
    }
    lookup(index, device).map_err(|_| REFUSED)
}

/// Whether the client's capability bits say it needs no idle repeats of a
/// screen that has not changed (another computer's window). Bits an older
/// client never sets read as no, so a phone gets the repeats as before.
fn wants_no_idle_repeats(caps: u8) -> bool {
    caps & super::client::CODEC_CAP_NO_IDLE_REPEATS != 0
}

/// Whether the client's capability bits say it draws the other computer's
/// pointer itself (local cursor). Bits an older client never sets read as
/// no, so a phone keeps the pointer in the picture.
fn wants_local_cursor(caps: u8) -> bool {
    caps & super::client::CODEC_CAP_LOCAL_CURSOR != 0
}

/// R4 C1: pick the session codec from the client's capability bits and the
/// server's policy. Pure so the negotiation is unit-testable without a
/// pipeline. Returns `None` to keep the current config codec (H.264 default).
fn negotiate_codec(caps: u8, hevc_allowed: bool, current: VideoCodec) -> Option<VideoCodec> {
    use super::client::CODEC_CAP_HEVC;
    if hevc_allowed && caps & CODEC_CAP_HEVC != 0 && current == VideoCodec::H264 {
        Some(VideoCodec::H265)
    } else {
        None
    }
}

/// Ask a cast's phone for a keyframe (T10k): a header-only stream.
/// Control batches waiting for the phone (C8); more are dropped.
const CAST_CONTROL_QUEUE: usize = 64;

/// One control batch to the phone (C8): its header, then the batch.
async fn send_cast_control(connection: &SharedConnection, batch: &[u8]) {
    let header = super::transport::PacketHeader {
        sequence: 0,
        stream_kind: super::transport::STREAM_KIND_CAST_CONTROL,
        is_keyframe: false,
        timestamp_us: 0,
    };
    match connection.open_uni().await {
        Ok(mut stream) => {
            let sent = async {
                stream.write_all(&header.as_bytes()).await?;
                stream.write_all(batch).await
            }
            .await;
            if let Err(e) = sent {
                debug!(error = %e, "Could not send control to the phone");
            }
            let _ = stream.finish();
        }
        Err(e) => debug!(error = %e, "Could not send control to the phone"),
    }
}

/// How a pointer message went.
enum CursorSent {
    Yes,
    /// The stream opened but the write failed: the viewer may not have it.
    Failed,
    /// The connection is gone.
    Gone,
}

/// One pointer message on a stream of its own (local cursor): the header
/// numbers it, so the viewer drops one that arrives after a newer.
async fn send_cursor_message(
    connection: &SharedConnection,
    sequence: u64,
    message: &crate::protocol::cursor::CursorMessage,
) -> CursorSent {
    let header = super::transport::PacketHeader {
        sequence,
        stream_kind: super::transport::STREAM_KIND_CURSOR,
        is_keyframe: false,
        timestamp_us: 0,
    };
    let Ok(mut stream) = connection.open_uni().await else {
        return CursorSent::Gone;
    };
    let sent = async {
        stream.write_all(&header.as_bytes()).await?;
        stream.write_all(&message.encode()).await
    }
    .await;
    let _ = stream.finish();
    match sent {
        Ok(()) => CursorSent::Yes,
        Err(e) => {
            debug!(error = %e, "Could not send the pointer to the viewer");
            CursorSent::Failed
        }
    }
}

/// The pointer to a viewer that draws it (local cursor): the mode first
/// (whether the picture has the pointer taken out), then, while it has, the
/// shape, whether it shows, and, while the viewer asked, where it is, each
/// as it changes. A mode that changes later (the capture lost the pointer
/// capture, a window's picture has it drawn in) is said at once. A message
/// may be lost, so the whole of it is said again every
/// [`REFRESH_EVERY`](super::cursor_feed::REFRESH_EVERY) once it was ever
/// apart, and at once after a write that failed. Ends with the session.
async fn run_cursor_sender(
    connection: SharedConnection,
    feed: super::cursor_feed::CursorFeed,
    cancel: CancellationToken,
) {
    use super::cursor_feed::{PLACE_EVERY, REFRESH_EVERY, RETRY_AFTER, Sender};
    use crate::protocol::cursor::CursorMessage;
    let mut sender = Sender::default();
    let mut refresh_at = tokio::time::Instant::now() + REFRESH_EVERY;
    loop {
        let now = tokio::time::Instant::now();
        let refresh = now >= refresh_at;
        if refresh {
            refresh_at = now + REFRESH_EVERY;
        }
        let mut moved = false;
        for (sequence, message) in sender.step(&feed, refresh) {
            moved |= matches!(message, CursorMessage::Move { .. });
            match send_cursor_message(&connection, sequence, &message).await {
                CursorSent::Yes => {}
                CursorSent::Failed => {
                    sender.lost();
                    refresh_at = refresh_at.min(tokio::time::Instant::now() + RETRY_AFTER);
                }
                CursorSent::Gone => return,
            }
        }
        if moved {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(PLACE_EVERY) => {}
            }
        }
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = feed.changed() => {}
            _ = tokio::time::sleep_until(refresh_at) => {}
        }
    }
}

async fn send_cast_keyframe_ask(connection: &SharedConnection) {
    let header = super::transport::PacketHeader {
        sequence: 0,
        stream_kind: super::transport::STREAM_KIND_CAST_KEYFRAME,
        is_keyframe: false,
        timestamp_us: 0,
    };
    match connection.open_uni().await {
        Ok(mut stream) => {
            if let Err(e) = stream.write_all(&header.as_bytes()).await {
                debug!(error = %e, "Could not ask the cast for a keyframe");
            }
            let _ = stream.finish();
        }
        Err(e) => debug!(error = %e, "Could not ask the cast for a keyframe"),
    }
}

/// Run `task`, then wait for `cancel`: a task whose ending must not end the
/// session (the first task of the session's set to finish ends it). Audio
/// ends at once on a computer with no audio capture, and the session then
/// went with it.
async fn until_cancelled(task: impl std::future::Future<Output = ()>, cancel: CancellationToken) {
    task.await;
    cancel.cancelled().await;
}

/// `read_exact` bounded by a short timeout; false on timeout or error.
async fn read_with_timeout(stream: &mut dyn super::connection::InStream, buf: &mut [u8]) -> bool {
    matches!(
        tokio::time::timeout(Duration::from_millis(500), stream.read_exact(buf)).await,
        Ok(Ok(()))
    )
}

/// Audio pipeline: PipeWire loopback capture → Opus encode → QUIC send.
///
/// No capture means no audio for this session, and the task then ends rather
/// than filling the wire: the old fallback synthesized silence at 50 packets/s,
/// which carries nothing, costs the client a demux slot per packet, and is what
/// turned a phone with no audio playout into a stalled picture (see
/// `client::try_deliver_audio`). Runs until cancelled or the connection closes.
async fn run_audio_pipeline(connection: SharedConnection, cancel: CancellationToken) -> Result<()> {
    info!("Audio task started");

    let audio_config = AudioConfig {
        sample_rate: 48000,
        channels: 2,
        bitrate_bps: 64_000,
        frame_duration_ms: 20,
    };

    let mut encoder =
        AudioOpusEncoder::new(audio_config).context("Failed to create Opus encoder")?;

    // Try PipeWire audio loopback capture. The capture session's Drop
    // cancels the token it holds, so it gets a child of the pipeline's:
    // capture that stops (no PipeWire daemon: it "starts", then its thread
    // fails) ends the sound, never the session's picture and input.
    let (pcm_tx, mut pcm_rx) = mpsc::channel::<audio_capture::PcmBuffer>(8);
    let pw_cancel = cancel.child_token();
    let _pw_session =
        match audio_capture::start_audio_capture(48000, 2, 20, pcm_tx, pw_cancel).await {
            Ok(session) => {
                info!("PipeWire audio loopback active");
                Some(session)
            }
            Err(e) => {
                info!(error = %e, "PipeWire audio capture unavailable, sending no audio");
                None
            }
        };
    let Some(_pw_session) = _pw_session else {
        return Ok(());
    };

    let mut packet_seq = 0u64;
    let mut packets_sent = 0u64;
    let mut connection_closed = false;
    let mut refusal_said = false;

    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                info!(packets = packets_sent, "Audio task cancelled");
                break;
            }
            pcm = pcm_rx.recv() => {
                let Some(pcm) = pcm else {
                    info!("Audio capture source closed");
                    break;
                };
                if connection_closed { break; }

                let packet = match encoder.encode(&pcm.data) {
                    Ok(Some(p)) => p,
                    Ok(None) => continue,
                    Err(e) => {
                        // Every frame refused is a session with no sound.
                        if !std::mem::replace(&mut refusal_said, true) {
                            warn!(error = %e, samples = pcm.data.len(), "Opus did not take a frame of sound");
                        }
                        continue;
                    }
                };

                if let Err(e) = send_audio_packet(
                    &*connection, packet, packet_seq, &mut connection_closed,
                ).await {
                    warn!(error = %e, "Audio transport failed");
                    connection_closed = true;
                    continue;
                }

                packets_sent += 1;
                packet_seq += 1;

                if packets_sent.is_multiple_of(600) {
                    debug!(sent = packets_sent, "Audio streaming healthy");
                }
            }
        }
    }

    info!(packets_sent, "Audio task complete");
    Ok(())
}

/// Helper: send an encoded audio packet over the connection.
async fn send_audio_packet(
    conn: &dyn Connection,
    packet: super::AudioPacket,
    sequence: u64,
    connection_closed: &mut bool,
) -> Result<()> {
    match conn.open_uni().await {
        Ok(mut send_stream) => {
            let header = transport::PacketHeader {
                sequence,
                stream_kind: transport::STREAM_KIND_AUDIO,
                is_keyframe: false,
                timestamp_us: packet.timestamp.elapsed().as_micros() as u64,
            };
            send_stream.write_all(&header.as_bytes()).await?;
            send_stream.write_all(&packet.data).await?;
            send_stream.finish()?;
            Ok(())
        }
        Err(e) => {
            *connection_closed = true;
            Err(anyhow::anyhow!("Failed to open audio stream: {e}"))
        }
    }
}

/// What a session's close says once its pipeline is done: why, when it was
/// the encoder that gave up (S2), for the phone's words.
fn end_reason(encoder_failed: bool) -> &'static [u8] {
    if encoder_failed {
        b"encoder failed"
    } else {
        b"session ended"
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    /// S2: the phone tells a session whose encoder gave up from one ended.
    #[test]
    fn a_session_whose_encoder_gave_up_says_so_as_it_closes() {
        assert_eq!(end_reason(true), b"encoder failed");
        assert_eq!(end_reason(false), b"session ended");
    }

    #[tokio::test]
    async fn an_audio_task_that_ends_at_once_does_not_end_the_session() {
        let cancel = CancellationToken::new();
        let mut tasks = JoinSet::new();
        // No audio capture: the audio task's own work ends at once.
        tasks.spawn(until_cancelled(async {}, cancel.clone()));
        let early = tokio::time::timeout(Duration::from_millis(100), tasks.join_next()).await;
        assert!(
            early.is_err(),
            "the session's task set must not end with audio"
        );
        cancel.cancel();
        assert!(tasks.join_next().await.is_some());
    }
    use crate::streaming::{EncoderPreset, H264Profile, HardwareEncoder, VideoCodec};

    /// R2: a session whose client stopped reporting is ended, but a few
    /// missed reports (a busy phone, a lost packet) are not silence.
    #[test]
    fn a_client_silent_for_half_a_minute_has_left() {
        assert!(!client_went_silent(Duration::from_secs(3)));
        assert!(!client_went_silent(Duration::from_secs(29)));
        assert!(client_went_silent(Duration::from_secs(30)));
    }

    /// PC10 review: a computer's mic plays only while its session may
    /// drive this one; its stop always passes; a phone's goes on in a
    /// view-only session (R4 E2).
    #[test]
    fn a_computers_mic_stays_out_of_a_view_only_session() {
        assert!(
            mic_held_back(true, true, true),
            "a computer's frames, view-only"
        );
        assert!(!mic_held_back(true, false, true), "its stop passes");
        assert!(!mic_held_back(true, true, false), "while it controls");
        assert!(!mic_held_back(false, true, true), "a phone's");
    }

    /// This PC's layout: a 2560x1080 primary at the origin and a 2048x1152
    /// screen to its right, 91 px higher.
    const TWO_SCREENS: PointerSpace = PointerSpace {
        monitor: (0, 0, 2560, 1080),
        layout: (0, -91, 4608, 1171),
    };

    fn to_pixel(norm: (u16, u16), layout: (i32, i32, u32, u32)) -> (i32, i32) {
        let (lx, ly, lw, lh) = layout;
        let px = |n: u16, start: i32, len: u32| {
            start + (f64::from(n) / 65535.0 * f64::from(len)).round() as i32
        };
        (px(norm.0, lx, lw), px(norm.1, ly, lh))
    }

    #[test]
    fn a_frame_point_lands_on_the_same_pixel_of_the_captured_monitor() {
        // The tap that missed on the device: the middle of the stream went to
        // (2560, 281) instead of the monitor's own middle.
        let centre = TWO_SCREENS.remap(32768, 32768);
        let (x, y) = to_pixel(centre, TWO_SCREENS.layout);
        assert!((x - 1280).abs() <= 1 && (y - 540).abs() <= 1, "{x},{y}");
        // The frame's corners are the monitor's corners, not the layout's.
        assert_eq!(
            to_pixel(TWO_SCREENS.remap(0, 0), TWO_SCREENS.layout),
            (0, 0)
        );
        let (x, y) = to_pixel(TWO_SCREENS.remap(65535, 65535), TWO_SCREENS.layout);
        assert!((x - 2560).abs() <= 1 && (y - 1080).abs() <= 1, "{x},{y}");
    }

    #[test]
    fn a_monitor_right_of_the_primary_maps_inside_its_own_rect() {
        let right = PointerSpace {
            monitor: (2560, -91, 2048, 1152),
            ..TWO_SCREENS
        };
        let (x, y) = to_pixel(right.remap(0, 0), right.layout);
        assert_eq!((x, y), (2560, -91));
        let (x, y) = to_pixel(right.remap(65535, 65535), right.layout);
        assert!((x - 4608).abs() <= 1 && (y - 1061).abs() <= 1, "{x},{y}");
    }

    /// Where `norm` lands as a compositor maps it: `v / 65536` of the
    /// layout, the pixel holding that point (wlroots' and Hyprland's
    /// virtual pointer, and an absolute device spanning the layout).
    fn landed(norm: (u16, u16), layout: Rect) -> (i32, i32) {
        let (lx, ly, lw, lh) = layout;
        let px = |n: u16, start: i32, len: u32| {
            start + (f64::from(n) / 65536.0 * f64::from(len)).floor() as i32
        };
        (px(norm.0, lx, lw), px(norm.1, ly, lh))
    }

    /// Each corner of the frame, as `(norm, the screen's pixel)`.
    fn corners(screen: Rect) -> [((u16, u16), (i32, i32)); 4] {
        let (x, y, w, h) = screen;
        let (right, bottom) = (x + w as i32 - 1, y + h as i32 - 1);
        [
            ((0, 0), (x, y)),
            ((65535, 0), (right, y)),
            ((0, 65535), (x, bottom)),
            ((65535, 65535), (right, bottom)),
        ]
    }

    fn bounds(screens: &[Rect]) -> Rect {
        let left = screens.iter().map(|s| s.0).min().unwrap();
        let top = screens.iter().map(|s| s.1).min().unwrap();
        let right = screens.iter().map(|s| s.0 + s.2 as i32).max().unwrap();
        let bottom = screens.iter().map(|s| s.1 + s.3 as i32).max().unwrap();
        (left, top, (right - left) as u32, (bottom - top) as u32)
    }

    /// Every corner of every screen lands on that screen's own corner
    /// pixel: none spills onto the screen beside it.
    fn assert_corners(screens: &[Rect]) {
        let layout = bounds(screens);
        for &monitor in screens {
            let (space, per_screen) =
                PointerSpace::from_space(AbsoluteSpace::Layout { monitor, layout });
            assert!(per_screen, "{monitor:?}");
            let space = space.expect("several screens remap");
            for (norm, want) in corners(monitor) {
                assert_eq!(
                    landed(space.remap_cells(norm.0, norm.1), layout),
                    want,
                    "{monitor:?} at {norm:?}"
                );
            }
        }
    }

    #[test]
    fn two_screens_side_by_side_each_take_their_own_corners() {
        assert_corners(&[(0, 0, 1920, 1080), (1920, 0, 1280, 1024)]);
    }

    /// Fractional scaling: a 2880x1800 panel at 1.5 is 1920x1200 logical
    /// beside a 2560x1440 one at 1.25 (2048x1152), as both Hyprland and
    /// sway lay them out; the layout and the screen are in the same
    /// logical units, so the corners hold.
    #[test]
    fn fractional_scales_land_in_logical_pixels() {
        assert_corners(&[(0, 0, 1920, 1200), (1920, 0, 2048, 1152)]);
        // A scale that leaves a ragged size (1920 / 1.33 is 1443.6, said
        // as 1444).
        assert_corners(&[(0, 0, 1444, 812), (1444, 100, 1920, 1080)]);
    }

    /// A monitor left of and above the primary: negative origins.
    #[test]
    fn a_screen_left_of_or_above_the_primary_has_a_negative_origin() {
        assert_corners(&[(-1280, 0, 1280, 1024), (0, 0, 1920, 1080)]);
        assert_corners(&[(0, -1080, 1920, 1080), (0, 0, 1920, 1080)]);
        assert_corners(&[
            (-1920, -300, 1920, 1080),
            (0, 0, 1536, 864),
            (1536, 0, 1080, 1920),
        ]);
    }

    #[test]
    fn the_middle_of_the_frame_is_the_middle_of_its_screen() {
        let screens = [(-1280, 0, 1280, 1024), (0, 0, 1920, 1080)];
        let layout = bounds(&screens);
        let (space, _) = PointerSpace::from_space(AbsoluteSpace::Layout {
            monitor: screens[0],
            layout,
        });
        let (x, y) = landed(space.unwrap().remap_cells(32768, 32768), layout);
        assert!((x - -640).abs() <= 1 && (y - 512).abs() <= 1, "{x},{y}");
    }

    /// One screen, the portal's per-stream moves, or no word: nothing is
    /// remapped, so a single screen behaves as before; only an unknown
    /// space leaves the session not saying its clicks land on its screen.
    #[test]
    fn a_point_drawn_at_the_edge_stays_on_its_own_screen() {
        use crate::streaming::drawing::Place;
        let layout = (0, 0, 3840, 1080);
        for (monitor, x) in [((0, 0, 1920, 1080), 65535), ((1920, 0, 1920, 1080), 0)] {
            let mut pointer = PointerSource::Fixed(PointerSpace { monitor, layout });
            let place = Place {
                layout,
                screen: monitor,
            };
            assert!(place.has(pointer.remap_drawn((x, 65535))));
        }
    }

    #[test]
    fn one_screen_or_an_unknown_space_is_not_remapped() {
        let one = (0, 0, 1920, 1080);
        assert_eq!(
            PointerSpace::from_space(AbsoluteSpace::Layout {
                monitor: one,
                layout: one
            }),
            (None, true)
        );
        assert_eq!(
            PointerSpace::from_space(AbsoluteSpace::Screen),
            (None, true)
        );
        assert_eq!(
            PointerSpace::from_space(AbsoluteSpace::Unknown),
            (None, false)
        );
        // A screen outside the layout said, or one with no area, is not
        // trusted.
        for monitor in [(1920, 0, 1920, 1080), (0, 0, 0, 1080), (-1, 0, 100, 100)] {
            assert_eq!(
                PointerSpace::from_space(AbsoluteSpace::Layout {
                    monitor,
                    layout: (0, 0, 1920, 1080)
                }),
                (None, false),
                "{monitor:?}"
            );
        }
    }

    /// The stand-in server's state: 0 screen B (key 7) beside screen A
    /// (key 3), B at index 1; 1 B moved left of A; 2 a change not yet read;
    /// 3 the outputs reordered (index 1 now names A); 4 B gone.
    static LIVE_SPACE: AtomicU8 = AtomicU8::new(0);

    fn live_bind(index: u32) -> Option<u32> {
        match (LIVE_SPACE.load(Ordering::SeqCst), index) {
            (2, _) => None,
            (3, 0) => Some(7),
            (3, 1) => Some(3),
            (_, 0) => Some(3),
            (_, 1) => Some(7),
            _ => None,
        }
    }

    fn live_space(key: u32) -> AbsoluteSpace {
        let a = (0, 0, 1920, 1080);
        let b = |x| (x, 0, 1280, 1024);
        let beside = (0, 0, 3200, 1080);
        match (LIVE_SPACE.load(Ordering::SeqCst), key) {
            (0 | 3, 3) => AbsoluteSpace::Layout {
                monitor: a,
                layout: beside,
            },
            (0 | 3, 7) => AbsoluteSpace::Layout {
                monitor: b(1920),
                layout: beside,
            },
            (1, 7) => AbsoluteSpace::Layout {
                monitor: b(-1280),
                layout: (-1280, 0, 3200, 1080),
            },
            _ => AbsoluteSpace::Unknown,
        }
    }

    const LIVE: AbsoluteSpaces = AbsoluteSpaces {
        bind: live_bind,
        space: live_space,
    };

    /// Review I1, I4: the mapping follows the bound screen through a move,
    /// and through a reorder that gives its index to another screen (the
    /// picture stays on the screen the session started on); while a change
    /// is not yet read, or once the screen is gone, moves go on as they
    /// came (the old whole-desktop behaviour), never to where it was.
    #[test]
    fn a_live_source_follows_its_screen_through_moves_and_reorders() {
        let beside = (0, 0, 3200, 1080);
        LIVE_SPACE.store(0, Ordering::SeqCst);
        let (mut source, per_screen) = PointerSource::live(1, LIVE);
        assert!(per_screen);
        assert_eq!(landed(source.remap(0, 0), beside), (1920, 0));
        LIVE_SPACE.store(2, Ordering::SeqCst);
        assert_eq!(source.remap(0, 0), (0, 0), "unread: as it came");
        assert_eq!(source.remap(40000, 50), (40000, 50));
        LIVE_SPACE.store(1, Ordering::SeqCst);
        let left = (-1280, 0, 3200, 1080);
        assert_eq!(landed(source.remap(0, 0), left), (-1280, 0));
        assert_eq!(landed(source.remap(65535, 65535), left), (-1, 1023));
        // Reordered: index 1 names A now, but the session still shows B.
        LIVE_SPACE.store(3, Ordering::SeqCst);
        assert_eq!(landed(source.remap(0, 0), beside), (1920, 0), "still B");
        // B gone: as it came, not onto whatever has its index.
        LIVE_SPACE.store(4, Ordering::SeqCst);
        assert_eq!(source.remap(0, 0), (0, 0));
        // A session started before anything was known says no bit, and
        // binds at its first move that can.
        LIVE_SPACE.store(2, Ordering::SeqCst);
        let (mut late, per_screen) = PointerSource::live(1, LIVE);
        assert!(!per_screen);
        assert_eq!(late.remap(9, 9), (9, 9));
        LIVE_SPACE.store(0, Ordering::SeqCst);
        assert_eq!(landed(late.remap(0, 0), beside), (1920, 0));
    }

    /// The ready byte says whether a session's moves land on its screen.
    #[test]
    fn the_ready_byte_says_whether_moves_land_on_the_screen() {
        use super::super::client::{screen_features, screen_input_per_screen};
        let said = |per_screen| {
            screen_input_per_screen(screen_features(&[screen_feature_byte(
                true, false, per_screen,
            )]))
        };
        assert_eq!(said(true), Some(true));
        // Windows always does (PC4's bit counts for a computer before it).
        assert_eq!(said(false), Some(cfg!(windows)));
        assert_eq!(screen_input_per_screen(0), None, "nothing said");
    }

    #[test]
    fn test_streaming_server_creation() {
        let config = StreamingConfig::default();
        let transport_config = StreamTransportConfig::default();
        let cert_manager =
            std::sync::Arc::new(CertManager::new().expect("Failed to create CertManager"));
        let server = StreamingServer::new(config, transport_config, cert_manager);

        assert!(server.is_running());
    }

    /// The monitor used to recognise the client's stats frame by its length,
    /// which silently swallowed every 16-byte control frame. Dispatch is by tag
    /// again, and what it dispatches must land in the record rather than the
    /// input channel.
    #[test]
    fn client_measurements_are_recorded_and_never_treated_as_input() {
        use crate::streaming::TransportFamily;
        use crate::streaming::input_packet::{SAMPLE_DECODE, SAMPLE_E2E};
        use std::time::Duration;

        let recorder = SessionRecorder::new(TransportFamily::Quinn, None);
        assert!(record_client_measurement(
            Some(&recorder),
            &InputPacket::LinkFeedback {
                rtt: Duration::from_millis(28),
                lost_packets: 4,
            }
        ));
        assert!(record_client_measurement(
            Some(&recorder),
            &InputPacket::ClientSamples {
                kind: SAMPLE_DECODE,
                values: vec![3_000, 9_000],
            }
        ));
        assert!(record_client_measurement(
            Some(&recorder),
            &InputPacket::ClientSamples {
                kind: SAMPLE_E2E,
                values: vec![40_000],
            }
        ));
        assert!(
            !record_client_measurement(
                Some(&recorder),
                &InputPacket::MouseClick {
                    button: 0,
                    pressed: true,
                }
            ),
            "an input event is not a measurement; the relay must keep filtering it"
        );

        let report = recorder.finish(SessionOutcome::Completed, 0);
        assert_eq!(report.decode_tail.map(|s| s.count), Some(2));
        assert_eq!(report.render_tail.map(|s| s.count), None);
        assert_eq!(report.e2e_tail.map(|s| s.count), Some(1));
        // A recorder that was never handed a connection says so, rather than
        // reporting a link built out of the client's numbers alone.
        assert!(report.link.is_none());
    }

    #[test]
    fn test_bitrate_update() {
        let config = StreamingConfig::default();
        let transport_config = StreamTransportConfig::default();
        let cert_manager =
            std::sync::Arc::new(CertManager::new().expect("Failed to create CertManager"));
        let server = StreamingServer::new(config.clone(), transport_config, cert_manager);

        let new_bitrate = 4_000_000;
        server.update_bitrate(new_bitrate);

        let rx = server.bitrate_watcher();
        assert_eq!(*rx.borrow(), new_bitrate);
    }

    #[test]
    fn test_streaming_config_variants() {
        // Low quality config
        let low = StreamingConfig {
            width: 1280,
            height: 720,
            fps: 30,
            bitrate_bps: 2_000_000,
            codec: VideoCodec::H264,
            profile: H264Profile::Baseline,
            preset: EncoderPreset::UltraFast,
            hardware_encoder: HardwareEncoder::Auto,
            monitor_index: 0,
        };
        assert_eq!(low.bitrate_bps, 2_000_000);

        // High quality config
        let high = StreamingConfig {
            width: 3840,
            height: 2160,
            fps: 60,
            bitrate_bps: 20_000_000,
            codec: VideoCodec::H264,
            profile: H264Profile::High,
            preset: EncoderPreset::Medium,
            hardware_encoder: HardwareEncoder::Auto,
            monitor_index: 0,
        };
        assert_eq!(high.bitrate_bps, 20_000_000);
    }

    #[test]
    fn test_packet_header_export() {
        // Verify PacketHeader is accessible from transport module
        use super::transport::{PacketHeader, STREAM_KIND_VIDEO};

        let header = PacketHeader {
            sequence: 42,
            stream_kind: STREAM_KIND_VIDEO,
            is_keyframe: true,
            timestamp_us: 1_000_000,
        };

        let bytes = header.as_bytes();
        assert_eq!(bytes.len(), 18);
    }

    /// R4 C1 wire round-trip: a real `StreamingClient::connect` with a
    /// monitor index, device id and HEVC capability must land in
    /// `read_client_config` as a negotiated H.265 session.
    #[tokio::test]
    async fn client_config_streams_negotiate_codec_over_loopback() {
        // reqwest (aws-lc-rs) and quinn (ring) link two rustls providers;
        // pick ring explicitly, same as the connection trait test does.
        let _ = rustls::crypto::ring::default_provider().install_default();
        use super::super::client::{CODEC_CAP_HEVC, StreamingClient};

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });

        let (_client, _frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            Some(2),
            Some("device-c1"),
            Some("phone-endpoint"),
            Some(CODEC_CAP_HEVC),
            super::super::client::SessionMode::Screen,
        )
        .await
        .expect("connect");

        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        let claim = read_client_config(&server_conn, &mut config, true).await;

        assert_eq!(claim.device_id.as_deref(), Some("device-c1"));
        assert_eq!(
            claim.iroh_id.as_deref(),
            Some("phone-endpoint"),
            "device keys: the WAN key it announces"
        );
        assert_eq!(config.monitor_index, 2);
        assert_eq!(config.codec, VideoCodec::H265);
        assert!(!claim.input_only);
        assert!(!claim.no_idle_repeats, "a phone's caps: repeats go on");
    }

    /// Another computer's window says it needs no idle repeats in its codec
    /// caps, with no stream of its own; the host reads it beside HEVC.
    #[tokio::test]
    async fn a_computers_window_says_it_needs_no_idle_repeats_over_loopback() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use super::super::client::{CODEC_CAP_HEVC, CODEC_CAP_NO_IDLE_REPEATS, StreamingClient};

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });

        let (_client, _frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            Some(0),
            Some("device-pc"),
            None,
            Some(CODEC_CAP_HEVC | CODEC_CAP_NO_IDLE_REPEATS),
            super::super::client::SessionMode::Screen,
        )
        .await
        .expect("connect");

        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        let claim = read_client_config(&server_conn, &mut config, true).await;

        assert!(claim.no_idle_repeats);
        assert_eq!(config.codec, VideoCodec::H265, "HEVC read beside it");
        assert!(!claim.input_only);
    }

    /// Local cursor: a viewer that draws the other computer's pointer says
    /// so in its codec caps; the host sends the pointer's messages on
    /// streams of their own and the viewer's inbox takes them in order, with
    /// the picture's receive loop never taking them for a frame.
    #[tokio::test]
    async fn a_viewer_that_draws_the_pointer_is_sent_it_apart_from_the_picture() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use super::super::client::{CODEC_CAP_LOCAL_CURSOR, StreamingClient};
        use super::super::cursor_feed::CursorFeed;
        use crate::protocol::cursor::{CursorMessage, CursorShape, CursorState};

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });
        let (mut client, mut frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            Some(0),
            Some("device-pc"),
            None,
            Some(CODEC_CAP_LOCAL_CURSOR),
            super::super::client::SessionMode::Screen,
        )
        .await
        .expect("connect");
        let inbox = client.remote().cursor;
        assert!(inbox.wanted());
        tokio::spawn(async move { client.start().await });

        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        let claim = read_client_config(&server_conn, &mut config, true).await;
        assert!(claim.local_cursor);

        let feed = CursorFeed::new();
        feed.set_separate(true);
        feed.set_shape(CursorShape::new(2, 2, 1, 1, vec![9; 16]).unwrap());
        let cancel = CancellationToken::new();
        tokio::spawn(run_cursor_sender(
            server_conn.clone(),
            feed.clone(),
            cancel.clone(),
        ));
        let mut got = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while got.len() < 3 && tokio::time::Instant::now() < deadline {
            let _ = tokio::time::timeout(Duration::from_millis(200), inbox.arrived()).await;
            got.extend(inbox.drain());
        }
        assert_eq!(got[0], CursorMessage::Mode { separate: true }, "first");
        assert!(
            got.iter()
                .any(|m| matches!(m, CursorMessage::Shape(s) if s.hot_x == 1))
        );
        assert!(got.contains(&CursorMessage::Visible(true)));
        assert!(
            !got.iter().any(|m| matches!(m, CursorMessage::Move { .. })),
            "no places unasked"
        );

        // Asked for places, the newest comes; the picture's stream saw none
        // of it.
        feed.set_tracking(true);
        feed.set_place(100, 200);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut moved = false;
        while !moved && tokio::time::Instant::now() < deadline {
            let _ = tokio::time::timeout(Duration::from_millis(200), inbox.arrived()).await;
            moved = inbox
                .drain()
                .contains(&CursorMessage::Move { x: 100, y: 200 });
        }
        assert!(moved, "a place, once asked for");
        assert!(
            frames.try_recv().is_err(),
            "a pointer message is never a frame"
        );

        // Nothing changes, and the host still says the whole pointer again
        // (a message may have been lost on the way): the mode, the shape
        // that is current, whether it shows.
        inbox.drain();
        let mut again = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
        while again.len() < 3 && tokio::time::Instant::now() < deadline {
            let _ = tokio::time::timeout(Duration::from_millis(200), inbox.arrived()).await;
            again.extend(inbox.drain());
        }
        assert_eq!(again.first(), Some(&CursorMessage::Mode { separate: true }));
        assert!(
            again
                .iter()
                .any(|m| matches!(m, CursorMessage::Shape(s) if s.hot_x == 1)),
            "the shape whole again: {again:?}"
        );
        assert!(again.contains(&CursorMessage::Visible(true)));

        // The capture gives the pointer up: the viewer is told at once,
        // and forgets what it held.
        feed.set_separate(false);
        let mut state = CursorState::default();
        state.apply(CursorMessage::Mode { separate: true });
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut told = false;
        while !told && tokio::time::Instant::now() < deadline {
            let _ = tokio::time::timeout(Duration::from_millis(200), inbox.arrived()).await;
            for message in inbox.drain() {
                told |= message == (CursorMessage::Mode { separate: false });
                state.apply(message);
            }
        }
        assert!(told, "the mode of no, said at once");
        assert!(!state.separate && state.shape.is_none());
        cancel.cancel();
    }

    /// A host that cannot take the pointer out of the picture still answers
    /// a viewer that asked: `separate: false`, so it hides nothing.
    #[tokio::test]
    async fn a_host_that_keeps_the_pointer_in_the_picture_says_so_and_sends_no_more() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use super::super::client::{CODEC_CAP_LOCAL_CURSOR, StreamingClient};
        use super::super::cursor_feed::CursorFeed;
        use crate::protocol::cursor::{CursorMessage, CursorState};

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });
        let (mut client, _frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            Some(0),
            Some("device-pc"),
            None,
            Some(CODEC_CAP_LOCAL_CURSOR),
            super::super::client::SessionMode::Screen,
        )
        .await
        .expect("connect");
        let inbox = client.remote().cursor;
        tokio::spawn(async move { client.start().await });
        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        read_client_config(&server_conn, &mut config, true).await;

        let feed = CursorFeed::new();
        let cancel = CancellationToken::new();
        tokio::spawn(run_cursor_sender(server_conn.clone(), feed, cancel.clone()));
        let mut state = CursorState::default();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut said = false;
        while !said && tokio::time::Instant::now() < deadline {
            let _ = tokio::time::timeout(Duration::from_millis(200), inbox.arrived()).await;
            for message in inbox.drain() {
                said |= message == (CursorMessage::Mode { separate: false });
                state.apply(message);
            }
        }
        assert!(said, "the answer");
        assert!(!state.separate, "the viewer hides and draws nothing");
        cancel.cancel();
    }

    /// A viewer that never said it draws the pointer does not read pointer
    /// streams, and a host never sends them (old viewers keep the pointer in
    /// the picture they always had).
    #[test]
    fn the_local_cursor_bit_is_a_bit_of_its_own_and_an_old_viewer_never_sets_it() {
        use super::super::client::{
            CODEC_CAP_HEVC, CODEC_CAP_LOCAL_CURSOR, CODEC_CAP_NO_IDLE_REPEATS,
        };
        assert!(!wants_local_cursor(0));
        assert!(!wants_local_cursor(
            CODEC_CAP_HEVC | CODEC_CAP_NO_IDLE_REPEATS
        ));
        assert!(wants_local_cursor(CODEC_CAP_LOCAL_CURSOR));
        assert!(wants_local_cursor(CODEC_CAP_LOCAL_CURSOR | CODEC_CAP_HEVC));
        assert_eq!(
            CODEC_CAP_LOCAL_CURSOR & (CODEC_CAP_HEVC | CODEC_CAP_NO_IDLE_REPEATS),
            0
        );
        // Not a codec, and not the idle repeats: the other negotiations
        // ignore it.
        assert_eq!(
            negotiate_codec(CODEC_CAP_LOCAL_CURSOR, true, VideoCodec::H264),
            None
        );
        assert!(!wants_no_idle_repeats(CODEC_CAP_LOCAL_CURSOR));
    }

    /// T10i: a remote says it is input only, and sends neither a monitor
    /// nor codec caps (there is no picture).
    #[tokio::test]
    async fn an_input_only_client_says_so_and_asks_for_no_picture() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use super::super::client::{CODEC_CAP_HEVC, StreamingClient};

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });

        let (client, _frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            Some(2),
            Some("device-r1"),
            Some("phone-endpoint"),
            Some(CODEC_CAP_HEVC),
            super::super::client::SessionMode::InputOnly,
        )
        .await
        .expect("connect");
        assert!(client.remote().input_only);

        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        let claim = read_client_config(&server_conn, &mut config, true).await;
        assert!(claim.input_only);
        assert!(!claim.cast);
        assert_eq!(claim.device_id.as_deref(), Some("device-r1"));
        assert_eq!(config.monitor_index, 0, "no monitor asked for");
        assert_eq!(config.codec, VideoCodec::H264, "no codec caps sent");
    }

    /// N5: a sound session says so, and is not an input-only one: the
    /// server sends it sound and no picture.
    #[tokio::test]
    async fn a_sound_client_says_so_and_asks_for_no_picture() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use super::super::client::StreamingClient;

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });

        let (client, _frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            None,
            Some("device-n5"),
            None,
            None,
            super::super::client::SessionMode::Sound,
        )
        .await
        .expect("connect");
        assert!(client.remote().sound);
        assert!(client.remote().input_only, "no picture to the phone");

        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        let claim = read_client_config(&server_conn, &mut config, true).await;
        assert!(claim.sound);
        assert!(!claim.input_only && !claim.cast);
    }

    /// M7: the phone's sound alone says so: input only to the server, no
    /// cast and no sound session.
    #[tokio::test]
    async fn a_phone_sound_client_says_so() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use super::super::client::StreamingClient;

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });

        let (client, _frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            None,
            Some("device-m7"),
            None,
            None,
            super::super::client::SessionMode::PhoneSound,
        )
        .await
        .expect("connect");
        assert!(client.remote().phone_sound && client.remote().cast);
        assert!(!client.remote().sound);

        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        let claim = read_client_config(&server_conn, &mut config, true).await;
        assert!(claim.phone_sound && claim.input_only);
        assert!(!claim.cast && !claim.sound);
    }

    /// T10k: a cast says so, and is input only to the server: it is sent
    /// no picture.
    #[tokio::test]
    async fn a_cast_client_says_so_and_asks_for_no_picture() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use super::super::client::StreamingClient;

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });

        let (client, _frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            None,
            Some("device-c1"),
            None,
            None,
            super::super::client::SessionMode::Cast,
        )
        .await
        .expect("connect");
        assert!(client.remote().cast);

        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        let claim = read_client_config(&server_conn, &mut config, true).await;
        assert!(claim.cast);
        assert!(claim.input_only, "a cast is sent no picture");
        assert_eq!(claim.device_id.as_deref(), Some("device-c1"));
    }

    /// F6 part 2: a camera cast is a cast that says so after its mode.
    #[tokio::test]
    async fn a_camera_cast_says_so_after_its_mode() {
        use super::super::client::StreamingClient;

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });
        let (client, _frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            None,
            Some("device-w1"),
            None,
            None,
            super::super::client::SessionMode::Webcam,
        )
        .await
        .expect("connect");
        assert!(client.remote().cast);
        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        let claim = read_client_config(&server_conn, &mut config, true).await;
        assert!(claim.cast && claim.webcam && claim.input_only);
        assert_eq!(claim.device_id.as_deref(), Some("device-w1"));
    }

    /// Phone apps tier 2: a cast of app windows only says so after its mode,
    /// and is neither the camera nor an ordinary screen cast.
    #[tokio::test]
    async fn a_windows_cast_says_so_after_its_mode() {
        use super::super::client::StreamingClient;

        let certs = std::sync::Arc::new(CertManager::new().expect("certs"));
        let alpn = vec![StreamTransportConfig::default().alpn];
        let server_endpoint = quinn::Endpoint::server(
            certs.server_config(alpn.clone()).expect("server config"),
            "127.0.0.1:0".parse().unwrap(),
        )
        .expect("bind");
        let addr = server_endpoint.local_addr().unwrap();
        let accept = tokio::spawn(async move {
            let incoming = server_endpoint.accept().await.expect("incoming");
            QuinnConnection::shared(incoming.await.expect("accept"))
        });
        let (client, _frames, _audio) = StreamingClient::connect(
            &addr.to_string(),
            certs,
            None,
            Some("device-w2"),
            None,
            None,
            super::super::client::SessionMode::Windows,
        )
        .await
        .expect("connect");
        assert!(client.remote().cast);
        let server_conn = accept.await.expect("accept task");
        let mut config = StreamingConfig::default();
        let claim = read_client_config(&server_conn, &mut config, true).await;
        assert!(claim.cast && claim.windows && claim.input_only);
        assert!(!claim.webcam, "app windows are not the camera");
        assert_eq!(claim.device_id.as_deref(), Some("device-w2"));
    }

    #[test]
    fn a_camera_cast_needs_its_permission_and_the_owners_offer() {
        assert_eq!(
            webcam_refusal(false, true),
            Some(&b"phone camera not allowed"[..])
        );
        assert_eq!(
            webcam_refusal(true, false),
            Some(&b"phone camera not offered here"[..])
        );
        assert_eq!(
            webcam_refusal(false, false),
            Some(&b"phone camera not allowed"[..])
        );
        assert_eq!(webcam_refusal(true, true), None);
    }

    #[test]
    fn a_lent_window_is_for_the_device_it_was_lent_to_and_no_other() {
        use super::super::window_target::{self, Identity};
        let device = "window-session-owner";
        let (lease, _) = window_target::register(0x7F01, device, Identity { pid: 5, tid: 6 }, None)
            .expect("a free index");
        let ask = |gated: bool, who: Option<&str>| {
            window_session_lease(lease.index, gated, who, window_target::lease_for)
        };
        assert_eq!(ask(true, Some(device)), Ok(lease.clone()));
        let refused = Err(&b"that window is not lent to this device"[..]);
        // Another device, a device not known, and a server with no gate (the
        // id is then a claim, nothing proved it).
        assert_eq!(ask(true, Some("window-session-other")), refused);
        assert_eq!(ask(true, None), refused);
        assert_eq!(ask(true, Some("")), refused);
        assert_eq!(ask(false, Some(device)), refused);
        // After the window is given back nobody has it, the device it was lent
        // to included, and the words are the same.
        window_target::unregister(&lease);
        assert_eq!(ask(true, Some(device)), refused);
    }

    #[test]
    fn a_session_for_a_lent_window_places_nothing_as_a_monitors_input_is() {
        let (mut source, lands) = PointerSource::start(super::super::window_target::FIRST_INDEX);
        assert!(!lands);
        assert_eq!(source.remap(7, 9), (7, 9), "never remapped as a monitor");
    }

    #[test]
    fn a_pen_is_offered_only_to_a_phone_whose_input_is_taken() {
        use super::super::client::{SCREEN_FEATURE_PEN, screen_features};
        assert_eq!(
            screen_features(&[screen_feature_byte(true, true, true)]) & SCREEN_FEATURE_PEN,
            SCREEN_FEATURE_PEN
        );
        assert_eq!(
            screen_features(&[screen_feature_byte(false, false, true)]) & SCREEN_FEATURE_PEN,
            0,
            "said, and no pen"
        );
    }

    /// BK7: a screen session hears whether its input is taken, so another
    /// computer's window can say it is view-only.
    #[test]
    fn a_screen_session_hears_whether_its_input_is_taken() {
        use super::super::client::{SCREEN_FEATURE_INPUT, screen_features};
        assert_eq!(
            screen_features(&[screen_feature_byte(true, true, true)]) & SCREEN_FEATURE_INPUT,
            SCREEN_FEATURE_INPUT
        );
        assert_eq!(
            screen_features(&[screen_feature_byte(false, false, true)]) & SCREEN_FEATURE_INPUT,
            0,
            "said, and view-only"
        );
    }

    /// A session whose input is found refused says the ready stream again,
    /// view-only, with everything else it said before.
    #[test]
    fn a_refused_session_says_ready_again_view_only_and_nothing_else_changed() {
        use super::super::client::{
            screen_features, screen_input_per_screen, screen_takes_input, screen_takes_mic,
        };
        use super::super::transport::{PacketHeader, STREAM_KIND_READY};
        for (mic, per_screen) in [(true, true), (false, true), (true, false)] {
            let said = input_refused_ready(mic, per_screen);
            let header = PacketHeader::from_bytes(said[..18].try_into().unwrap()).unwrap();
            assert_eq!(header.stream_kind, STREAM_KIND_READY);
            let features = screen_features(&said[18..]);
            assert_eq!(screen_takes_input(features), Some(false), "view-only");
            assert_eq!(screen_takes_mic(features), Some(mic), "the mic as it was");
            // A Windows computer is always per screen, whatever the bit says.
            assert_eq!(
                screen_input_per_screen(features),
                Some(per_screen || cfg!(windows)),
                "the screen as it was"
            );
            assert_eq!(said.len(), 19, "a header and one byte, as the first");
        }
    }

    /// PC4: a screen session hears which system this computer runs.
    #[test]
    fn a_screen_session_hears_this_computers_system() {
        use super::super::client::{screen_features, screen_runs_windows};
        for input in [true, false] {
            assert_eq!(
                screen_runs_windows(screen_features(&[screen_feature_byte(input, input, true)])),
                Some(cfg!(windows))
            );
        }
    }

    /// PC10 review: a screen session hears whether its microphone is
    /// played here.
    #[test]
    fn a_screen_session_hears_whether_its_mic_is_played() {
        use super::super::client::{screen_features, screen_takes_mic};
        for mic in [true, false] {
            assert_eq!(
                screen_takes_mic(screen_features(&[screen_feature_byte(true, mic, true)])),
                Some(mic)
            );
        }
    }

    #[test]
    fn a_remote_is_offered_the_laser_only_with_input_where_it_is_drawn() {
        use super::super::client::{REMOTE_FEATURE_LASER, remote_features};
        let laser = |input, drawn| {
            remote_features(&[remote_feature_byte(input, drawn, false)]) & REMOTE_FEATURE_LASER
        };
        assert_eq!(laser(true, true), REMOTE_FEATURE_LASER);
        assert_eq!(
            laser(false, true),
            0,
            "view-only: its every move would be dropped"
        );
        assert_eq!(laser(true, false), 0, "no dot here");
        assert_ne!(
            remote_features(&[remote_feature_byte(false, false, false)]),
            u8::MAX,
            "said either way"
        );
    }

    /// K5: a cast hears whether its sound is taken.
    #[test]
    fn a_cast_is_told_whether_its_sound_is_taken() {
        use super::super::client::{REMOTE_FEATURE_PHONE_SOUND, remote_features};
        assert_eq!(
            remote_features(&[remote_feature_byte(false, false, true)])
                & REMOTE_FEATURE_PHONE_SOUND,
            REMOTE_FEATURE_PHONE_SOUND
        );
        assert_eq!(
            remote_features(&[remote_feature_byte(false, false, false)])
                & REMOTE_FEATURE_PHONE_SOUND,
            0
        );
    }

    #[test]
    fn a_remote_keeps_the_laser() {
        let laser = InputPacket::Laser {
            dx: 1,
            dy: 1,
            show: true,
        };
        assert!(
            !about_the_stream(&laser, false),
            "a remote's laser is not about a picture"
        );
        let draw = InputPacket::Draw(crate::streaming::drawing::DrawStep::Clear);
        assert!(
            about_the_stream(&draw, false),
            "it has no screen to draw on"
        );
    }

    #[test]
    fn an_input_only_session_drops_what_is_about_the_picture() {
        assert!(about_the_stream(
            &InputPacket::MouseMoveAbs {
                x_norm: 1,
                y_norm: 1
            },
            false
        ));
        assert!(about_the_stream(&InputPacket::RequestKeyframe, false));
        assert!(!about_the_stream(
            &InputPacket::MouseMove { dx: 1, dy: 1 },
            false
        ));
        // A pen draws on the picture there is not (E3).
        assert!(about_the_stream(
            &InputPacket::Pen(crate::streaming::input_packet::PenSample::default()),
            false
        ));
    }

    #[test]
    fn a_sound_session_keeps_the_mic_and_drops_the_picture() {
        let mic = InputPacket::Mic {
            enabled: true,
            opus: vec![1, 2, 3],
        };
        // A remote has no sound: its mic frames go nowhere.
        assert!(about_the_stream(&mic, false));
        // A sound session (N5) is the computer's mic.
        assert!(!about_the_stream(&mic, true));
        assert!(about_the_stream(&InputPacket::RequestKeyframe, true));
        assert!(about_the_stream(
            &InputPacket::MouseMoveAbs {
                x_norm: 1,
                y_norm: 1
            },
            true
        ));
    }

    #[test]
    fn codec_negotiation_matrix() {
        use super::super::client::CODEC_CAP_HEVC;
        // Absent/zero caps or a server that did not allow HEVC stay H.264.
        assert_eq!(negotiate_codec(0, true, VideoCodec::H264), None);
        assert_eq!(
            negotiate_codec(CODEC_CAP_HEVC, false, VideoCodec::H264),
            None
        );
        // Both ends agree → HEVC.
        assert_eq!(
            negotiate_codec(CODEC_CAP_HEVC, true, VideoCodec::H264),
            Some(VideoCodec::H265)
        );
        // A server already configured for H.265 is untouched; unknown future
        // capability bits alone must not change anything.
        assert_eq!(negotiate_codec(0b1000, true, VideoCodec::H265), None);
        assert_eq!(negotiate_codec(0b1000, true, VideoCodec::H264), None);
    }

    /// The no-idle-repeats bit rides beside the HEVC bit without changing
    /// the codec negotiated, and an absent bit is the old behaviour.
    #[test]
    fn the_no_idle_repeats_bit_is_read_beside_the_codec_bits() {
        use super::super::client::{CODEC_CAP_HEVC, CODEC_CAP_NO_IDLE_REPEATS};
        let still = CODEC_CAP_NO_IDLE_REPEATS;
        let both = CODEC_CAP_HEVC | still;
        assert_ne!(CODEC_CAP_HEVC, still, "a bit of its own");
        assert!(!wants_no_idle_repeats(0), "absent: the repeats go on");
        assert!(!wants_no_idle_repeats(CODEC_CAP_HEVC), "a phone's caps");
        assert!(wants_no_idle_repeats(still));
        assert!(wants_no_idle_repeats(both));
        // Not a codec: the negotiation ignores it.
        assert_eq!(negotiate_codec(still, true, VideoCodec::H264), None);
        assert_eq!(
            negotiate_codec(both, true, VideoCodec::H264),
            Some(VideoCodec::H265)
        );
    }
}
