//! `pocketdesk record-steps`: writes down what the keyboard and mouse do on
//! this computer as a deck button's steps. The desktop app runs it while its
//! Record button is on; nothing else does, and it listens only that long.
//!
//! It says one JSON object a line: `{"recording": true, "places": …}` once
//! it listens (`places`: whether clicks can be kept), or `{"failed": why}`;
//! and at the end `{"steps": text, "left_out": n, "full": …}`. It ends when
//! its input closes or says a line, at Ctrl+Shift+F9, or after five minutes.
//! What it hears goes nowhere else, and never in a log.

use std::io::{BufRead, Write};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use pocketdesk_core::input::evdev_codes::KeyCode;
use pocketdesk_core::local::deck_steps::{Button, Recorded, Recorder, Way};
use serde_json::{Value, json};

use super::Desktop;

/// The longest recording.
const LONGEST: Duration = Duration::from_secs(300);

/// What was heard. Places are the pointer's, in the desktop's own pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Heard {
    Key(KeyCode, bool),
    Button(Button, bool, Option<(i32, i32)>),
    Wheel(Way, u32, Option<(i32, i32)>),
    /// The app's Stop button, or the app is gone.
    Stop,
}

/// Something heard, and when.
pub(super) type Ear = Sender<(Instant, Heard)>;

/// Start to listen, and say whether places are known.
fn listen(ear: Ear) -> Result<bool, String> {
    #[cfg(windows)]
    {
        super::record_windows::listen(ear).map(|()| true)
    }
    #[cfg(target_os = "linux")]
    {
        if super::on_wayland() {
            super::record_evdev::listen(ear)
        } else {
            super::record_x11::listen(ear).map(|()| true)
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = ear;
        Err("this computer cannot record".into())
    }
}

/// Make steps of what `next` hears until it ends.
fn write_down(
    desktop: Option<Desktop>,
    start: Instant,
    mut next: impl FnMut() -> Option<(Instant, Heard)>,
    now: impl FnOnce() -> Instant,
) -> Recorded {
    let mut recorder = Recorder::new(desktop.map(|d| d.size));
    let origin = desktop.map_or((0, 0), |d| d.origin);
    let here = |at: Option<(i32, i32)>| at.map(|(x, y)| (x - origin.0, y - origin.1));
    let ms = |at: Instant| at.saturating_duration_since(start).as_millis() as u64;
    while let Some((at, heard)) = next() {
        match heard {
            Heard::Key(key, down) => {
                if recorder.key(ms(at), key, down) {
                    return recorder.finish(ms(at), false);
                }
            }
            Heard::Button(button, down, place) => {
                recorder.button(ms(at), button, down, here(place));
            }
            Heard::Wheel(way, notches, place) => {
                recorder.wheel(ms(at), way, notches, here(place));
            }
            Heard::Stop => return recorder.finish(ms(at), true),
        }
    }
    recorder.finish(ms(now()), false)
}

fn say(what: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{what}");
    let _ = out.flush();
}

/// The `record-steps` command; its exit code.
pub fn run_cli() -> i32 {
    let (ear, heard) = mpsc::channel();
    let stop = ear.clone();
    let desktop = Desktop::now();
    let places = match listen(ear) {
        Ok(places) => places && desktop.is_some(),
        Err(why) => {
            say(&json!({ "failed": why }));
            return 1;
        }
    };
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        let _ = stop.send((Instant::now(), Heard::Stop));
    });
    say(&json!({ "recording": true, "places": places }));
    let start = Instant::now();
    let made = write_down(
        desktop.filter(|_| places),
        start,
        // Nothing more once it has gone on long enough.
        || {
            heard
                .recv_timeout(LONGEST.saturating_sub(start.elapsed()))
                .ok()
        },
        Instant::now,
    );
    say(&json!({ "steps": made.text, "left_out": made.left_out, "full": made.full }));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_heard_becomes_steps_until_it_stops() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let desktop = Desktop {
            origin: (-1000, 0),
            size: (2000, 1000),
        };
        let mut heard = vec![
            (at(0), Heard::Key(KeyCode::KEY_A, true)),
            (at(20), Heard::Key(KeyCode::KEY_A, false)),
            // The middle of the desktop, whose left screen is left of 0.
            (at(100), Heard::Button(Button::Right, true, Some((0, 500)))),
            (at(150), Heard::Button(Button::Right, false, Some((0, 500)))),
            (at(200), Heard::Stop),
            (at(300), Heard::Key(KeyCode::KEY_B, true)),
        ]
        .into_iter();
        let made = write_down(Some(desktop), start, || heard.next(), || at(400));
        assert_eq!(
            made.text,
            "screen 2000x1000\nkeys a\nclick right 50.024 50.049\n"
        );
        assert_eq!(heard.len(), 1, "nothing is taken after the stop");
    }

    #[test]
    fn its_end_and_its_key_end_it_too() {
        let start = Instant::now();
        let keys = [
            Heard::Key(KeyCode::KEY_LEFTCTRL, true),
            Heard::Key(KeyCode::KEY_LEFTSHIFT, true),
            Heard::Key(KeyCode::KEY_F9, true),
            Heard::Key(KeyCode::KEY_X, true),
        ];
        let mut heard = keys.into_iter().map(|k| (start, k));
        let made = write_down(None, start, || heard.next(), || start);
        assert_eq!(made.text, "");
        assert_eq!(heard.len(), 1);
        let made = write_down(None, start, || None, || start);
        assert_eq!(made.text, "");
    }
}
