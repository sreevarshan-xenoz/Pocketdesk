//! Input through the RemoteDesktop portal (N8), for GNOME and KDE when
//! uinput cannot be opened: the capture's portal session is a RemoteDesktop
//! session that also shares the screen, so one grant covers both, and its
//! worker takes these events from the input injector.
//!
//! The events and the mapping to them are plain data, tested anywhere; the
//! registry holds the live session's sender while a capture runs.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// One thing to tell the portal, in its terms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PortalEvent {
    /// Relative pointer motion, in pixels.
    Motion { dx: f64, dy: f64 },
    /// Absolute pointer position, normalized 0..=65535 over the shared screen.
    Absolute { x_norm: u16, y_norm: u16 },
    /// A pointer button by evdev code (`BTN_LEFT` 0x110 ...).
    Button { code: i32, pressed: bool },
    /// Wheel notches: `axis` 0 vertical, 1 horizontal; positive is down,
    /// or right. How the portal is told them is [`wheel_call`]'s choice.
    Scroll { axis: u32, steps: i32 },
    /// A fine wheel turn, in 120ths of a notch (`axis` and signs as
    /// [`PortalEvent::Scroll`]): [`fine_wheel_call`] says how it goes.
    FineScroll { axis: u32, v120: i32 },
    /// A key by evdev code.
    Key { code: i32, pressed: bool },
    /// A key by X keysym, for text.
    Keysym { sym: i32, pressed: bool },
}

/// The X keysym that types `c`: Latin-1 as itself, the controls a
/// keyboard has by name, others none (N8 review: a control character as a
/// Unicode keysym is not one), anything else as a Unicode keysym.
pub fn keysym_for(c: char) -> Option<i32> {
    Some(match c {
        '\n' | '\r' => 0xff0d, // Return
        '\t' => 0xff09,        // Tab
        '\u{8}' => 0xff08,     // BackSpace
        '\u{1b}' => 0xff1b,    // Escape
        '\u{7f}' => 0xffff,    // Delete
        c if c.is_control() => return None,
        ' '..='~' | '\u{a0}'..='\u{ff}' => c as i32,
        _ => 0x0100_0000 | c as i32,
    })
}

/// `text` as key presses and releases, one keysym a character (a CRLF is
/// one Return; a control with no key is skipped).
pub fn text_events(text: &str) -> Vec<PortalEvent> {
    let normalized = text.replace("\r\n", "\n");
    normalized
        .chars()
        .filter_map(keysym_for)
        .flat_map(|sym| {
            [
                PortalEvent::Keysym { sym, pressed: true },
                PortalEvent::Keysym {
                    sym,
                    pressed: false,
                },
            ]
        })
        .collect()
}

/// One wheel notch as smooth scroll, in the axis units a compositor gets
/// from a mouse: libinput's 15 degrees a notch, which KWin hands on as 15.0,
/// and what the wlroots path (`wlr_input::NOTCH`) and a
/// uinput `REL_WHEEL` notch scroll by.
pub const SMOOTH_NOTCH: f64 = 15.0;

/// How the portal's backend has to be told a wheel notch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelStyle {
    /// `NotifyPointerAxisDiscrete` steps: GNOME (mutter makes each step a
    /// real wheel click) and the portal's own meaning of the call.
    Discrete,
    /// `NotifyPointerAxis` in pixels: KDE, whose backend hands
    /// `NotifyPointerAxisDiscrete`'s steps to KWin's fake input as pixels,
    /// so a notch scrolled by one (checked headless on Plasma 6.8.2).
    Smooth,
}

/// The style for the desktop named by `XDG_CURRENT_DESKTOP` (colon
/// separated, as `KDE` or `ubuntu:GNOME`) or, without one, by
/// `KDE_FULL_SESSION`.
pub fn wheel_style(current_desktop: Option<&str>, kde_full_session: bool) -> WheelStyle {
    let kde = match current_desktop {
        Some(names) if !names.trim().is_empty() => names
            .split(':')
            .any(|name| name.trim().eq_ignore_ascii_case("KDE")),
        _ => kde_full_session,
    };
    if kde {
        WheelStyle::Smooth
    } else {
        WheelStyle::Discrete
    }
}

/// [`wheel_style`] for this process's session.
pub fn session_wheel_style() -> WheelStyle {
    wheel_style(
        std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
        std::env::var_os("KDE_FULL_SESSION").is_some(),
    )
}

/// A portal call that turns the wheel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelCall {
    /// `NotifyPointerAxisDiscrete(axis, steps)`.
    Discrete { axis: u32, steps: i32 },
    /// `NotifyPointerAxis(dx, dy)` with `finish` set: one notch is a whole
    /// scroll, so nothing kinetic carries on after it.
    Smooth { dx: f64, dy: f64 },
}

/// `steps` notches on `axis` (0 vertical, 1 horizontal; positive is down,
/// or right) as the call `style` takes, none for no notches.
///
/// KDE's backend turns `NotifyPointerAxis`'s `dy` over before KWin sees it
/// (it sends `-dy` as the vertical axis value, and `dx` as it is), so a
/// notch down is a negative `dy` there and its axis value comes out as
/// [`SMOOTH_NOTCH`] down, as a mouse's would.
pub fn wheel_call(style: WheelStyle, axis: u32, steps: i32) -> Option<WheelCall> {
    if steps == 0 {
        return None;
    }
    Some(match style {
        WheelStyle::Discrete => WheelCall::Discrete { axis, steps },
        WheelStyle::Smooth => smooth_call(axis, f64::from(steps) * SMOOTH_NOTCH),
    })
}

/// `pixels` down (or right) on `axis` as `NotifyPointerAxis` takes them on
/// KDE, whose backend turns `dy` over.
fn smooth_call(axis: u32, pixels: f64) -> WheelCall {
    if axis == 0 {
        WheelCall::Smooth {
            dx: 0.0,
            dy: -pixels,
        }
    } else {
        WheelCall::Smooth {
            dx: pixels,
            dy: 0.0,
        }
    }
}

/// A fine turn of `v120` 120ths of a notch on `axis` (signs as
/// [`wheel_call`]) as the call `style` takes, if any.
///
/// KDE takes it as it comes, in pixels ([`SMOOTH_NOTCH`] a notch), so a
/// touchpad scrolls as finely there as it does here. GNOME is told whole
/// steps: what is not yet a notch waits in `rest` until it is, so slow
/// scrolling adds up instead of being lost (mutter makes each step a real
/// wheel click; its smooth call's scale was not checked headless).
pub fn fine_wheel_call(
    style: WheelStyle,
    axis: u32,
    v120: i32,
    rest: &mut crate::streaming::wheel::Notches,
) -> Option<WheelCall> {
    if v120 == 0 {
        return None;
    }
    match style {
        WheelStyle::Smooth => Some(smooth_call(axis, crate::streaming::wheel::pixels(v120))),
        WheelStyle::Discrete => {
            let steps = if axis == 0 {
                rest.add(0, v120).1
            } else {
                rest.add(v120, 0).0
            };
            wheel_call(style, axis, steps)
        }
    }
}

/// Whether the text of a failed input call says the session may not take
/// input at all: GNOME's "Allow Remote Interaction" left off in its dialog
/// ("Session is not allowed to call NotifyPointer methods"). Any other
/// failure is a call that went wrong, not a session that is closed to input.
pub fn input_refused_text(message: &str) -> bool {
    message.to_ascii_lowercase().contains("not allowed")
}

/// Where a normalized position falls on a stream of `size`, in its pixels.
pub fn absolute_position(x_norm: u16, y_norm: u16, size: (u32, u32)) -> (f64, f64) {
    let scale = |n: u16, len: u32| f64::from(n) / 65535.0 * f64::from(len.saturating_sub(1));
    (scale(x_norm, size.0), scale(y_norm, size.1))
}

/// The input injector found no other way in and asks the capture for a
/// RemoteDesktop session.
static WANTED: AtomicBool = AtomicBool::new(false);

/// Ask for (or stop asking for) input through the portal.
pub fn want(on: bool) {
    WANTED.store(on, Ordering::Release);
}

/// Whether the capture should open a RemoteDesktop session.
pub fn wanted() -> bool {
    WANTED.load(Ordering::Acquire)
}

/// An event for a session's worker, which says in `heard` whether the
/// desktop took it.
#[derive(Debug)]
pub struct Told {
    pub event: PortalEvent,
    pub heard: Option<tokio::sync::oneshot::Sender<bool>>,
}

impl From<PortalEvent> for Told {
    fn from(event: PortalEvent) -> Self {
        Self { event, heard: None }
    }
}

type Sender = tokio::sync::mpsc::UnboundedSender<Told>;

/// A session's worker while its capture holds it.
struct Worker {
    id: u64,
    tx: Sender,
    /// It has been told [`WARM_UP`].
    warm: bool,
}

impl Worker {
    fn warm_up(&mut self) {
        if !std::mem::replace(&mut self.warm, true) {
            for event in WARM_UP {
                let _ = self.tx.send(event.into());
            }
        }
    }
}

/// The sessions' workers while their captures hold them, oldest first.
/// Input goes to the newest; an older one is kept until its capture ends,
/// since dropping its sender would end its worker and close the portal
/// session another phone still watches (N8 review).
struct Workers(Vec<Worker>);

impl Workers {
    fn add(&mut self, id: u64, tx: Sender) {
        self.0.push(Worker {
            id,
            tx,
            warm: false,
        });
    }

    fn driven(&mut self) {
        self.0.iter_mut().for_each(Worker::warm_up);
    }

    fn running(&self) -> bool {
        self.0.last().is_some_and(|worker| !worker.tx.is_closed())
    }

    fn send(&mut self, told: Told) -> bool {
        self.0.last_mut().is_some_and(|worker| {
            worker.warm_up();
            worker.tx.send(told).is_ok()
        })
    }
}

static SESSIONS: Mutex<Workers> = Mutex::new(Workers(Vec::new()));

fn sessions() -> std::sync::MutexGuard<'static, Workers> {
    SESSIONS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tell the newest session `event`; false when there is none.
pub fn send(event: PortalEvent) -> bool {
    sessions().send(event.into())
}

/// Type `text`, a character only once the desktop took the one before it.
/// False when it did not take one, or not all of them by `within`: the rest
/// is not typed then.
pub async fn type_whole(text: &str, within: std::time::Duration) -> bool {
    let tell = |event| {
        let (tx, heard) = tokio::sync::oneshot::channel();
        let told = Told {
            event,
            heard: Some(tx),
        };
        sessions().send(told).then_some(heard)
    };
    type_told(text, within, tell).await
}

/// [`type_whole`] through `tell`, which has none to wait for when no session
/// runs.
async fn type_told(
    text: &str,
    within: std::time::Duration,
    mut tell: impl FnMut(PortalEvent) -> Option<tokio::sync::oneshot::Receiver<bool>>,
) -> bool {
    let by = tokio::time::Instant::now() + within;
    for event in text_events(text) {
        let Some(heard) = tell(event) else {
            return false;
        };
        if matches!(tokio::time::timeout_at(by, heard).await, Ok(Ok(true))) {
            continue;
        }
        // A key that may be down is let go.
        if let PortalEvent::Keysym { sym, pressed: true } = event {
            let pressed = false;
            tell(PortalEvent::Keysym { sym, pressed });
        }
        return false;
    }
    true
}

/// Whether a session runs that [`send`] would tell.
pub fn running() -> bool {
    sessions().running()
}

/// A device that may give input has started a session: have the desktop make
/// the pointer and keyboard of each capture's session now, before the first
/// tap.
pub fn driven() {
    sessions().driven();
}

/// A capture's session, registered while it lives; the newest wins, and
/// dropping it clears only its own.
pub struct Registered(u64);

/// What a session does first: a move of nothing, and a key that types
/// nothing (`KEY_UNKNOWN`). On a computer with no mouse or keyboard of its
/// own the desktop has a pointer and a keyboard only from the session's
/// first event of each, and a program hears nothing until it has taken them:
/// GNOME lost every session's first tap and first key. It also tells at once
/// of a session that takes no input. Only where a device that may give input
/// is in a session: one that may only look must not wake the screen.
const WARM_UP: [PortalEvent; 3] = [
    PortalEvent::Motion { dx: 0.0, dy: 0.0 },
    PortalEvent::Key {
        code: 240,
        pressed: true,
    },
    PortalEvent::Key {
        code: 240,
        pressed: false,
    },
];

/// Register `tx` as the live session's worker, with [`WARM_UP`] to do first
/// if a device now in a session may give input.
pub fn register(tx: Sender) -> Registered {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    sessions().add(id, tx);
    // Asked after it is added: a device that joins later says so itself.
    if super::sessions::one_may_drive() {
        driven();
    }
    Registered(id)
}

impl Drop for Registered {
    fn drop(&mut self) {
        sessions().0.retain(|worker| worker.id != self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_becomes_keysym_presses() {
        assert_eq!(
            text_events("aÉ"),
            [
                PortalEvent::Keysym {
                    sym: 0x61,
                    pressed: true
                },
                PortalEvent::Keysym {
                    sym: 0x61,
                    pressed: false
                },
                PortalEvent::Keysym {
                    sym: 0xc9,
                    pressed: true
                },
                PortalEvent::Keysym {
                    sym: 0xc9,
                    pressed: false
                },
            ]
        );
        assert_eq!(
            keysym_for('€'),
            Some(0x0100_20ac),
            "outside Latin-1: Unicode keysym"
        );
        assert_eq!(keysym_for('\n'), Some(0xff0d));
        assert_eq!(keysym_for('\u{1b}'), Some(0xff1b), "Escape");
        assert_eq!(keysym_for('\u{7f}'), Some(0xffff), "Delete");
        assert_eq!(keysym_for('\u{7}'), None, "a bell types nothing");
        assert_eq!(text_events("a\u{7}").len(), 2, "skipped");
        assert_eq!(text_events("a\r\nb").len(), 6, "a CRLF is one Return");
    }

    #[test]
    fn a_session_closed_to_input_is_told_from_a_call_that_failed() {
        assert!(input_refused_text(
            "Session is not allowed to call NotifyPointer methods"
        ));
        assert!(input_refused_text(
            "org.freedesktop.portal.Error.NotAllowed: Method not allowed"
        ));
        assert!(!input_refused_text("org.freedesktop.DBus.Error.NoReply"));
        assert!(!input_refused_text("timed out"));
    }

    #[test]
    fn a_normalized_position_lands_on_the_stream() {
        assert_eq!(absolute_position(0, 0, (1920, 1080)), (0.0, 0.0));
        assert_eq!(
            absolute_position(65535, 65535, (1920, 1080)),
            (1919.0, 1079.0)
        );
        let (x, _) = absolute_position(32768, 0, (1920, 1080));
        assert!((x - 959.5).abs() < 0.1);
    }

    fn heard(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Told>) -> Vec<PortalEvent> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .map(|told| told.event)
            .collect()
    }

    /// A text through a desktop that takes the first `takes` events: whether
    /// all of it went, and what the desktop was told.
    async fn typed(text: &str, takes: usize) -> (bool, Vec<PortalEvent>) {
        let mut told = Vec::new();
        let whole = type_told(text, std::time::Duration::from_secs(5), |event| {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let _ = tx.send(told.len() < takes);
            told.push(event);
            Some(rx)
        });
        (whole.await, told)
    }

    #[tokio::test]
    async fn a_text_stops_at_the_first_character_the_desktop_does_not_take() {
        assert_eq!(typed("ab", 4).await, (true, text_events("ab")));
        // The second letter's press is refused: let go, and no third.
        assert_eq!(typed("abc", 2).await, (false, text_events("ab")));
        assert_eq!(typed("abc", 0).await, (false, text_events("a")));
        let none = type_told("a", std::time::Duration::from_secs(5), |_| None);
        assert!(!none.await, "no session");
    }

    #[tokio::test]
    async fn a_desktop_that_says_nothing_has_not_taken_a_text() {
        let mut kept = Vec::new();
        let whole = type_told("ab", std::time::Duration::from_millis(20), |_| {
            let (tx, rx) = tokio::sync::oneshot::channel();
            kept.push(tx);
            Some(rx)
        });
        assert!(!whole.await);
        assert_eq!(kept.len(), 2, "a press and its release");
    }

    #[test]
    fn events_reach_the_newest_session_and_stop_with_it() {
        let (old_tx, mut old_rx) = tokio::sync::mpsc::unbounded_channel();
        let (new_tx, mut new_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut workers = Workers(Vec::new());
        workers.add(1, old_tx);
        workers.add(2, new_tx);
        workers.driven();
        // Each starts by having the desktop make its pointer and keyboard.
        assert_eq!(heard(&mut old_rx), WARM_UP);
        assert_eq!(heard(&mut new_rx), WARM_UP);
        let key = PortalEvent::Key {
            code: 30,
            pressed: true,
        };
        assert!(workers.send(key.into()));
        assert_eq!(heard(&mut new_rx), [key]);
        assert_eq!(
            old_rx.try_recv().err(),
            Some(tokio::sync::mpsc::error::TryRecvError::Empty),
            "the newest wins, and the older one's worker is not ended by it (N8 review)"
        );
        workers.0.retain(|worker| worker.id != 1);
        assert!(workers.send(key.into()), "an older one's end leaves it");
        assert!(workers.running());
        drop(new_rx);
        assert!(!workers.running(), "its worker has ended");
        workers.0.clear();
        assert!(!workers.running() && !workers.send(key.into()), "none left");
    }

    /// A phone that may only look presses and moves nothing by starting.
    #[test]
    fn a_session_no_one_drives_is_told_nothing_until_someone_does() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut workers = Workers(Vec::new());
        workers.add(1, tx);
        assert_eq!(heard(&mut rx), []);
        workers.driven();
        assert_eq!(heard(&mut rx), WARM_UP);
        workers.driven();
        assert_eq!(heard(&mut rx), [], "once");
    }

    #[test]
    fn kde_scrolls_smooth_and_the_rest_by_steps() {
        assert_eq!(wheel_style(Some("KDE"), false), WheelStyle::Smooth);
        assert_eq!(wheel_style(Some("kde"), false), WheelStyle::Smooth);
        assert_eq!(
            wheel_style(Some("X-Generic:KDE"), false),
            WheelStyle::Smooth
        );
        assert_eq!(wheel_style(Some("GNOME"), false), WheelStyle::Discrete);
        assert_eq!(
            wheel_style(Some("ubuntu:GNOME"), false),
            WheelStyle::Discrete
        );
        assert_eq!(
            wheel_style(Some("KDEish"), false),
            WheelStyle::Discrete,
            "a whole name only"
        );
        assert_eq!(
            wheel_style(Some("GNOME"), true),
            WheelStyle::Discrete,
            "the named desktop wins"
        );
        assert_eq!(
            wheel_style(None, true),
            WheelStyle::Smooth,
            "no name: KDE's own"
        );
        assert_eq!(wheel_style(Some(""), true), WheelStyle::Smooth);
        assert_eq!(
            wheel_style(None, false),
            WheelStyle::Discrete,
            "the spec's call"
        );
    }

    #[test]
    fn a_fine_turn_is_pixels_on_kde_and_added_up_steps_elsewhere() {
        use crate::streaming::wheel::Notches;
        let mut rest = Notches::default();
        // KDE: every turn, in its signs; a quarter notch down is 3.75 px.
        assert_eq!(
            fine_wheel_call(WheelStyle::Smooth, 0, 30, &mut rest),
            Some(WheelCall::Smooth { dx: 0.0, dy: -3.75 })
        );
        assert_eq!(
            fine_wheel_call(WheelStyle::Smooth, 1, -60, &mut rest),
            Some(WheelCall::Smooth { dx: -7.5, dy: 0.0 })
        );
        assert_eq!(rest, Notches::default(), "KDE keeps nothing back");
        assert_eq!(fine_wheel_call(WheelStyle::Smooth, 0, 0, &mut rest), None);
        // GNOME: a step once the turns make a notch, on each axis apart.
        let calls: Vec<_> = (0..4)
            .map(|_| fine_wheel_call(WheelStyle::Discrete, 0, 40, &mut rest))
            .collect();
        assert_eq!(
            calls,
            [
                None,
                None,
                Some(WheelCall::Discrete { axis: 0, steps: 1 }),
                None
            ]
        );
        assert_eq!(
            fine_wheel_call(WheelStyle::Discrete, 1, -250, &mut rest),
            Some(WheelCall::Discrete { axis: 1, steps: -2 })
        );
        assert_eq!(rest.rest(), (-10, 40));
    }

    #[test]
    fn a_notch_is_one_step_or_fifteen_pixels_in_kdes_signs() {
        assert_eq!(wheel_call(WheelStyle::Discrete, 0, 0), None);
        assert_eq!(wheel_call(WheelStyle::Smooth, 1, 0), None);
        assert_eq!(
            wheel_call(WheelStyle::Discrete, 0, -2),
            Some(WheelCall::Discrete { axis: 0, steps: -2 }),
            "steps pass as they are"
        );
        assert_eq!(
            wheel_call(WheelStyle::Discrete, 1, 3),
            Some(WheelCall::Discrete { axis: 1, steps: 3 })
        );
        // KDE sends -dy to KWin: a notch down is dy -15, an axis value of 15.
        assert_eq!(
            wheel_call(WheelStyle::Smooth, 0, 1),
            Some(WheelCall::Smooth { dx: 0.0, dy: -15.0 }),
            "down"
        );
        assert_eq!(
            wheel_call(WheelStyle::Smooth, 0, -2),
            Some(WheelCall::Smooth { dx: 0.0, dy: 30.0 }),
            "two up"
        );
        assert_eq!(
            wheel_call(WheelStyle::Smooth, 1, 1),
            Some(WheelCall::Smooth { dx: 15.0, dy: 0.0 }),
            "right, as it is"
        );
        assert_eq!(
            wheel_call(WheelStyle::Smooth, 1, -1),
            Some(WheelCall::Smooth { dx: -15.0, dy: 0.0 }),
            "left"
        );
    }
}
