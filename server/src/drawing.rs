//! What phones draw over this computer's screen in their sessions: lines
//! and arrows on a clear sheet above every window, which takes no press.
//! What is drawn is kept by [`pocketdesk_core::streaming::drawing`]; here is
//! the thread that shows it, on Wayland by the core's `drawing_sheet` and on
//! Windows by `drawing_windows`. It goes when its phone clears it, when its
//! session ends, when a screen changes, when the setting is turned off, and
//! when the session drew nothing for [`IDLE`].

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use pocketdesk_core::streaming::drawing::{DrawStep, Drawing};

#[cfg(windows)]
use crate::drawing_windows::Sheets;
#[cfg(target_os = "linux")]
use pocketdesk_core::streaming::drawing_sheet::Sheets;

/// A session's drawing it added nothing to this long goes by itself.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// How often the ends of sessions are looked for, and a sheet's own events.
const LOOK: Duration = Duration::from_millis(500);

/// Whether this computer can show one: Windows, or a Wayland compositor
/// with the layer shell. With several screens there, only where a session's
/// taps land on its own ([`crate::pointer_space`]): elsewhere a stroke could
/// come out on another.
pub fn available() -> bool {
    #[cfg(target_os = "linux")]
    {
        use crate::input_injector::{AbsoluteKind, absolute_kind};
        match crate::laser::screens_drawn_on() {
            0 => false,
            1 => true,
            _ => absolute_kind() == AbsoluteKind::Layout,
        }
    }
    #[cfg(not(target_os = "linux"))]
    cfg!(windows)
}

type Step = (u64, DrawStep);

/// The most steps shown at once.
const MOST: usize = 256;

/// The thread's end, started at the first step; `None` when it could not be.
static STEPS: LazyLock<Option<Mutex<Sender<Step>>>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel();
    let started = std::thread::Builder::new()
        .name("drawing".into())
        .spawn(move || run(&rx));
    started.is_ok().then(|| Mutex::new(tx))
});

/// `session`'s step: queued for the thread.
pub fn handle(session: u64, step: DrawStep) {
    if let Some(steps) = &*STEPS {
        let steps = steps.lock().unwrap_or_else(|e| e.into_inner());
        let _ = steps.send((session, step));
    }
}

fn run(steps: &Receiver<Step>) {
    let mut drawing = Drawing::default();
    let mut sheets: Option<Sheets> = None;
    // When each session last drew.
    let mut drawn: HashMap<u64, Instant> = HashMap::new();
    let mut warned = false;
    loop {
        // With nothing drawn there is nothing to look after.
        let first = if drawing.is_empty() {
            steps.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            steps.recv_timeout(LOOK)
        };
        // Its points are over the screens as they were: over others they
        // would be somewhere else.
        if sheets.as_mut().is_some_and(|sheets| !sheets.stand()) {
            drawing = Drawing::default();
            sheets = None;
        }
        let mut changed = Vec::new();
        match first {
            Ok(first) => {
                // Those that waited are shown with it, not one by one.
                for (session, step) in std::iter::once(first).chain(steps.try_iter().take(MOST)) {
                    drawn.insert(session, Instant::now());
                    changed.extend(drawing.step(session, step));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let mut live: Vec<u64> = Vec::new();
        if crate::events::current_config().draw_on_screen {
            live.extend(crate::driving::live_refs().into_iter().map(|(id, _)| id));
        }
        drawn.retain(|session, at| live.contains(session) && at.elapsed() < IDLE);
        live.retain(|session| drawn.contains_key(session));
        changed.extend(drawing.keep(&live));
        if drawing.is_empty() {
            sheets = None;
            continue;
        }
        if sheets.is_none() {
            sheets = Sheets::open();
        }
        if !sheets.as_mut().is_some_and(|s| s.show(&drawing, &changed)) {
            drawing = Drawing::default();
            sheets = None;
            if !std::mem::replace(&mut warned, true) {
                tracing::warn!("A phone's drawing could not be shown here");
            }
        }
    }
}
