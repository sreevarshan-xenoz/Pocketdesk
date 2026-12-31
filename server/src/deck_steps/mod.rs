//! A deck button's recorded steps, done on this computer. A phone's press
//! starts them and is answered at once; they go on without it, one button's
//! at a time, and the next press of any such button stops them. Each step
//! is whole: whatever it holds down is let go before the next, so that
//! stopping between two leaves nothing held. [`record`] makes them.

pub mod record;
#[cfg(target_os = "linux")]
mod record_evdev;
#[cfg(windows)]
mod record_windows;
#[cfg(target_os = "linux")]
mod record_x11;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pocketdesk_core::input::evdev_codes::KeyCode;
use pocketdesk_core::local::deck_steps::{Button, Place, Step, Steps, Way};
use pocketdesk_core::protocol::permissions::Capability;
use pocketdesk_core::streaming::input_packet::InputPacket;

use crate::input_injector::{InputInjector, MouseKey};

type Done = Result<(), String>;

/// Between two key presses, and while a button is down.
const KEY_GAP: Duration = Duration::from_millis(12);
const CLICK_GAP: Duration = Duration::from_millis(40);
/// Between the pointer's arrival and the button: what is under it lights up.
const ARRIVED: Duration = Duration::from_millis(30);
/// Between two steps, for the program in front to keep up.
const STEP_GAP: Duration = Duration::from_millis(80);
/// How often a wait looks whether it may go on.
const LOOK: Duration = Duration::from_millis(100);
/// How often the lock screen is asked about.
const LOCK_LOOK: Duration = Duration::from_secs(2);
/// The moves of a drag.
const DRAG_MOVES: u16 = 12;

/// The whole desktop: where its top left is, and its size, in the pixels
/// a pointer's place is given in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Desktop {
    pub origin: (i32, i32),
    pub size: (u32, u32),
}

impl Desktop {
    /// The box around screens, each its left, top, width and height.
    pub fn around(screens: impl IntoIterator<Item = (i32, i32, u32, u32)>) -> Option<Desktop> {
        let edges = screens
            .into_iter()
            .map(|(x, y, w, h)| {
                (
                    i64::from(x),
                    i64::from(y),
                    i64::from(x) + i64::from(w),
                    i64::from(y) + i64::from(h),
                )
            })
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))?;
        Some(Desktop {
            origin: (edges.0.try_into().ok()?, edges.1.try_into().ok()?),
            size: (
                u32::try_from(edges.2 - edges.0).ok().filter(|w| *w > 0)?,
                u32::try_from(edges.3 - edges.1).ok().filter(|h| *h > 0)?,
            ),
        })
    }

    /// This computer's now; `None` where it cannot be told. Blocking.
    pub fn now() -> Option<Desktop> {
        #[cfg(windows)]
        {
            record_windows::desktop()
        }
        #[cfg(target_os = "linux")]
        {
            if on_wayland() {
                Desktop::around(
                    crate::shared_input::screens_wayland::screens()?
                        .into_iter()
                        .map(|s| (s.x, s.y, s.width, s.height)),
                )
            } else {
                record_x11::desktop()
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            None
        }
    }
}

/// Whether this session's desktop is Wayland's.
#[cfg(target_os = "linux")]
fn on_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}

/// What does the steps: the computer's injector.
trait Hand {
    fn key(&mut self, key: KeyCode, down: bool) -> Done;
    fn text(&mut self, text: &str) -> Done;
    fn go(&mut self, to: Place) -> Done;
    fn button(&mut self, button: Button, down: bool) -> Done;
    fn wheel(&mut self, way: Way, notches: u32) -> Done;
    fn rest(&mut self, time: Duration);
}

/// The injector, with the desktop's size its places are of.
struct Injected<'a> {
    injector: &'a mut InputInjector,
    size: Option<(u32, u32)>,
}

fn failed(e: anyhow::Error) -> String {
    format!("the step did not go through: {e}")
}

impl Hand for Injected<'_> {
    fn key(&mut self, key: KeyCode, down: bool) -> Done {
        self.injector
            .handle_input_packet(&InputPacket::KeyEvent {
                key: key.0,
                pressed: down,
            })
            .map_err(failed)
    }

    fn text(&mut self, text: &str) -> Done {
        self.injector.text_whole(text)
    }

    fn go(&mut self, to: Place) -> Done {
        self.injector
            .move_mouse_over(to.x, to.y, self.size)
            .map_err(failed)
    }

    fn button(&mut self, button: Button, down: bool) -> Done {
        let button = match button {
            Button::Left => MouseKey::Left,
            Button::Middle => MouseKey::Middle,
            Button::Right => MouseKey::Right,
            Button::Back => MouseKey::Button4,
            Button::Forward => MouseKey::Button5,
        };
        self.injector.mouse_button(button, down).map_err(failed)
    }

    fn wheel(&mut self, way: Way, notches: u32) -> Done {
        let n = i32::try_from(notches).unwrap_or(1);
        let (x, y) = match way {
            Way::Up => (0, n),
            Way::Down => (0, -n),
            Way::Left => (-n, 0),
            Way::Right => (n, 0),
        };
        self.injector.scroll(x, y).map_err(failed)
    }

    fn rest(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// Do `what` with `held` down, and let go of all that went down, also when
/// something failed.
fn holding(
    hand: &mut dyn Hand,
    held: &[KeyCode],
    what: impl FnOnce(&mut dyn Hand) -> Done,
) -> Done {
    let mut down = Vec::with_capacity(held.len());
    let mut done = Ok(());
    for key in held {
        done = hand.key(*key, true);
        if done.is_err() {
            break;
        }
        down.push(*key);
    }
    if done.is_ok() {
        if !held.is_empty() {
            hand.rest(KEY_GAP);
        }
        done = what(hand);
    }
    for key in down.iter().rev() {
        let up = hand.key(*key, false);
        done = done.and(up);
    }
    done
}

/// Tap `button` where the pointer is.
fn tap(hand: &mut dyn Hand, button: Button) -> Done {
    let down = hand.button(button, true);
    if down.is_ok() {
        hand.rest(CLICK_GAP);
    }
    // Also after a failed press: it may have gone through all the same.
    down.and(hand.button(button, false))
}

/// Do one step; a wait is its caller's.
fn act(hand: &mut dyn Hand, step: &Step) -> Done {
    match step {
        Step::Keys(all) => {
            for press in all {
                let Some((key, held)) = press.keys.split_last() else {
                    continue;
                };
                holding(hand, held, |hand| {
                    for _ in 0..press.times {
                        let down = hand.key(*key, true);
                        hand.rest(KEY_GAP);
                        down.and(hand.key(*key, false))?;
                        hand.rest(KEY_GAP);
                    }
                    Ok(())
                })?;
                hand.rest(KEY_GAP);
            }
            Ok(())
        }
        Step::Type(text) => hand.text(text),
        Step::Click {
            held,
            button,
            at,
            times,
        } => {
            hand.go(*at)?;
            hand.rest(ARRIVED);
            holding(hand, held, |hand| {
                for i in 0..*times {
                    if i > 0 {
                        hand.rest(CLICK_GAP);
                    }
                    tap(hand, *button)?;
                }
                Ok(())
            })
        }
        Step::Drag {
            held,
            button,
            from,
            to,
        } => {
            hand.go(*from)?;
            hand.rest(ARRIVED);
            holding(hand, held, |hand| {
                let mut done = hand.button(*button, true);
                if done.is_ok() {
                    hand.rest(CLICK_GAP);
                    for i in 1..=DRAG_MOVES {
                        let part = |a: u16, b: u16| {
                            let (a, b) = (i32::from(a), i32::from(b));
                            (a + (b - a) * i32::from(i) / i32::from(DRAG_MOVES)) as u16
                        };
                        done = hand.go(Place {
                            x: part(from.x, to.x),
                            y: part(from.y, to.y),
                        });
                        if done.is_err() {
                            break;
                        }
                        hand.rest(KEY_GAP);
                    }
                    hand.rest(CLICK_GAP);
                }
                done.and(hand.button(*button, false))
            })
        }
        Step::Scroll {
            held,
            way,
            notches,
            at,
        } => {
            if let Some(at) = at {
                hand.go(*at)?;
                hand.rest(ARRIVED);
            }
            holding(hand, held, |hand| {
                for _ in 0..*notches {
                    hand.wheel(*way, 1)?;
                    hand.rest(KEY_GAP);
                }
                Ok(())
            })
        }
        Step::Wait(_) => Ok(()),
    }
}

/// Do `steps` in turn. `may` says before each, and during a wait, why they
/// end there, if they do; `each` does one.
fn run(
    steps: &[Step],
    may: &mut dyn FnMut() -> Done,
    each: &mut dyn FnMut(&Step) -> Done,
    rest: &mut dyn FnMut(Duration),
) -> Done {
    for step in steps {
        may()?;
        if let Step::Wait(ms) = step {
            let mut left = Duration::from_millis(u64::from(*ms));
            while !left.is_zero() {
                let part = left.min(LOOK);
                rest(part);
                left -= part;
                may()?;
            }
        } else {
            each(step)?;
            rest(STEP_GAP);
        }
    }
    Ok(())
}

/// Why clicks recorded on a desktop of `recorded` would miss on one of
/// `now`, if they would.
fn moved(steps: &Steps, now: Option<(u32, u32)>) -> Option<String> {
    if !steps.steps.iter().any(Step::is_placed) {
        return None;
    }
    let (w, h) = steps.screen?;
    match now {
        Some(now) if now == (w, h) => None,
        Some((nw, nh)) => Some(format!(
            "the screens are not as when it was recorded ({w}x{h}, now {nw}x{nh}): its clicks would miss"
        )),
        None => Some("the computer cannot tell its screens' size, and its clicks may miss".into()),
    }
}

/// The steps going on, by their stop flag.
static RUNNING: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn running() -> std::sync::MutexGuard<'static, Option<Arc<AtomicBool>>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Frees [`RUNNING`] once the steps ended, however they did.
struct Turn(Arc<AtomicBool>);

impl Turn {
    /// The turn, or `None` once those going on were told to stop.
    fn take() -> Option<Turn> {
        let mut slot = running();
        if let Some(stop) = slot.as_ref() {
            stop.store(true, Ordering::Relaxed);
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        *slot = Some(stop.clone());
        Some(Turn(stop))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *running() = None;
    }
}

/// What a press did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    /// They go on now.
    Started,
    /// Those that went on end.
    Stopped,
}

/// Start `steps` for `device`, or stop those going on.
pub async fn press(device: &str, steps: &Steps) -> Result<Pressed, String> {
    let Some(turn) = Turn::take() else {
        return Ok(Pressed::Stopped);
    };
    if crate::privacy::locked_hint().await == Some(true) {
        return Err("the computer is locked".into());
    }
    let (device, steps) = (device.to_string(), steps.clone());
    let (told, first) = tokio::sync::oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let size = Desktop::now().map(|d| d.size);
        let ready = match moved(&steps, size) {
            Some(why) => Err(why),
            None => crate::plugins::deck::with_injector(|injector| injector.ready()),
        };
        let go = ready.is_ok();
        let _ = told.send(ready);
        if !go {
            return;
        }
        let runtime = tokio::runtime::Handle::current();
        let mut looked = Instant::now();
        let mut may = || {
            if turn.0.load(Ordering::Relaxed) {
                return Err("stopped by a press".to_string());
            }
            if !crate::plugins::pair::allows(&device, Capability::Input) {
                return Err("the phone may no longer control the mouse and keyboard".to_string());
            }
            if !crate::driving::may_drive(&device) {
                return Err("another phone is driving the computer".to_string());
            }
            if looked.elapsed() >= LOCK_LOOK {
                looked = Instant::now();
                if runtime.block_on(crate::privacy::locked_hint()) == Some(true) {
                    return Err("the computer was locked".to_string());
                }
            }
            Ok(())
        };
        // The injector is taken for each step alone: another button's keys
        // go between two, not after them all.
        let mut each = |step: &Step| {
            crate::plugins::deck::with_injector(|injector| {
                act(&mut Injected { injector, size }, step)
            })
        };
        match run(&steps.steps, &mut may, &mut each, &mut std::thread::sleep) {
            Ok(()) => tracing::info!("A deck button's {} steps are done", steps.steps.len()),
            Err(why) => tracing::info!("A deck button's steps ended early: {why}"),
        }
    });
    first
        .await
        .map_err(|_| "the steps did not start".to_string())?
        .map(|()| Pressed::Started)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes down what it is asked, and fails at `fail`.
    #[derive(Default)]
    struct Paper {
        did: Vec<String>,
        fail: Option<String>,
    }

    impl Paper {
        fn note(&mut self, what: String) -> Done {
            let fails = self.fail.as_ref() == Some(&what);
            self.did.push(what);
            if fails { Err("no".into()) } else { Ok(()) }
        }
    }

    impl Hand for Paper {
        fn key(&mut self, key: KeyCode, down: bool) -> Done {
            let name = pocketdesk_core::local::deck::key_name(key).unwrap();
            self.note(format!("{}{name}", if down { '+' } else { '-' }))
        }
        fn text(&mut self, text: &str) -> Done {
            self.note(format!("text {text}"))
        }
        fn go(&mut self, to: Place) -> Done {
            self.note(format!("go {} {}", to.x, to.y))
        }
        fn button(&mut self, button: Button, down: bool) -> Done {
            self.note(format!("{}{button:?}", if down { '+' } else { '-' }))
        }
        fn wheel(&mut self, way: Way, notches: u32) -> Done {
            self.note(format!("wheel {way:?} {notches}"))
        }
        fn rest(&mut self, _: Duration) {}
    }

    fn does(text: &str, fail: Option<&str>) -> (String, bool) {
        let mut paper = Paper {
            fail: fail.map(str::to_string),
            ..Default::default()
        };
        let steps = Steps::parse(text).unwrap().steps;
        let mut ok = true;
        for step in &steps {
            ok = act(&mut paper, step).is_ok();
            if !ok {
                break;
            }
        }
        (paper.did.join(" "), ok)
    }

    #[test]
    fn each_step_does_what_it_says() {
        for (text, wanted) in [
            ("keys a ctrl+s", "+a -a +ctrl +s -s -ctrl"),
            ("keys alt+tab*2", "+alt +tab -tab +tab -tab -alt"),
            ("type Hi there", "text Hi there"),
            ("click left 50 25", "go 32768 16384 +Left -Left"),
            (
                "click ctrl+right 50 25 *2",
                "go 32768 16384 +ctrl +Right -Right +Right -Right -ctrl",
            ),
            ("scroll down 2", "wheel Down 1 wheel Down 1"),
            ("scroll ctrl+up 1 at 0 0", "go 0 0 +ctrl wheel Up 1 -ctrl"),
        ] {
            assert_eq!(does(text, None), (wanted.to_string(), true), "{text}");
        }
        let (drag, ok) = does("drag shift+left 0 50 to 50 0", None);
        assert!(ok);
        assert!(
            drag.starts_with("go 0 32768 +shift +Left go 2730 "),
            "{drag}"
        );
        assert!(drag.ends_with("go 32768 0 -Left -shift"), "{drag}");
    }

    #[test]
    fn a_step_that_fails_leaves_nothing_held() {
        for (text, fail, wanted) in [
            ("keys ctrl+shift+s", "+s", "+ctrl +shift +s -s -shift -ctrl"),
            ("keys ctrl+shift+s", "+shift", "+ctrl +shift -ctrl"),
            (
                "click ctrl+left 0 0",
                "+Left",
                "go 0 0 +ctrl +Left -Left -ctrl",
            ),
            ("click ctrl+left 0 0", "go 0 0", "go 0 0"),
            (
                "drag left 0 0 to 50 0",
                "go 2730 0",
                "go 0 0 +Left go 2730 0 -Left",
            ),
        ] {
            assert_eq!(
                does(text, Some(fail)),
                (wanted.to_string(), false),
                "{text}"
            );
        }
    }

    #[test]
    fn steps_end_where_they_may_not_go_on() {
        let steps = Steps::parse("keys a\nwait 0.35\nkeys b\nkeys c").unwrap();
        let go = |stop_at: usize| {
            let (mut asked, mut did, mut rested) = (0, 0, Duration::ZERO);
            let done = run(
                &steps.steps,
                &mut || {
                    asked += 1;
                    if asked > stop_at {
                        Err("stop".into())
                    } else {
                        Ok(())
                    }
                },
                &mut |_| {
                    did += 1;
                    Ok(())
                },
                &mut |time| rested += time,
            );
            (done.is_ok(), did, rested)
        };
        assert_eq!(go(100), (true, 3, Duration::from_millis(350 + 3 * 80)));
        // Asked for a, for the wait, and once a part of it.
        assert_eq!(go(3), (false, 1, Duration::from_millis(80 + 200)));
        assert_eq!(go(0), (false, 0, Duration::ZERO));
    }

    #[test]
    fn clicks_need_the_screens_they_were_recorded_on() {
        let placed = Steps::parse("screen 1920x1080\nclick left 1 1").unwrap();
        assert_eq!(moved(&placed, Some((1920, 1080))), None);
        assert!(
            moved(&placed, Some((2560, 1440)))
                .unwrap()
                .contains("2560x1440")
        );
        assert!(moved(&placed, None).is_some());
        // Keys alone go anywhere, and so do clicks their owner wrote.
        let keys = Steps::parse("screen 1920x1080\nkeys a").unwrap();
        assert_eq!(moved(&keys, None), None);
        let own = Steps::parse("click left 1 1").unwrap();
        assert_eq!(moved(&own, None), None);
    }

    #[test]
    fn the_desktop_is_the_box_around_its_screens() {
        let around = Desktop::around([(-1920, 0, 1920, 1080), (0, -200, 2560, 1440)]);
        assert_eq!(
            around,
            Some(Desktop {
                origin: (-1920, -200),
                size: (4480, 1440)
            })
        );
        assert_eq!(Desktop::around([]), None);
        assert_eq!(Desktop::around([(0, 0, 0, 0)]), None);
    }

    #[test]
    fn a_second_press_stops_the_first_and_the_turn_is_free_after() {
        let first = Turn::take().unwrap();
        assert!(!first.0.load(Ordering::Relaxed));
        assert!(Turn::take().is_none());
        assert!(first.0.load(Ordering::Relaxed));
        drop(first);
        assert!(Turn::take().is_some());
    }
}
