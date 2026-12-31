//! A deck button's recorded steps: keys, clicks, drags, scrolls and waits
//! done one after the other. They are kept as text, one step a line, so
//! their owner can read and change them:
//!
//! ```text
//! screen 1920x1080
//! click left 48.21 12.5
//! keys h e l l o enter
//! wait 1.5
//! keys ctrl+s
//! ```
//!
//! A place is in percent of the whole desktop, from its top left. This
//! module reads and writes that text, and makes it from what a keyboard and
//! mouse did ([`Recorder`]); the server listens to them and does the steps.

use super::deck::{key_name, parse_keys};
use crate::input::evdev_codes::KeyCode;

/// The most lines.
pub const MAX_LINES: usize = 500;
/// The longest text of steps, in bytes.
pub const MAX_BYTES: usize = 20_000;
/// The longest one `wait`, in milliseconds.
pub const MAX_WAIT_MS: u32 = 60_000;
/// The longest all waits together.
pub const MAX_WAITS_MS: u32 = 300_000;
/// The most times one combination, or the wheel, goes in one step.
const MAX_TIMES: u32 = 100;
/// The most key presses in all.
const MAX_PRESSES: u32 = 5_000;
/// The longest text of one `type` step, in characters.
const MAX_TYPED: usize = 1_000;

/// A place on the desktop: how far across and down, of 65536.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub x: u16,
    pub y: u16,
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    Back,
    Forward,
}

const BUTTONS: [(Button, &str); 5] = [
    (Button::Left, "left"),
    (Button::Middle, "middle"),
    (Button::Right, "right"),
    (Button::Back, "back"),
    (Button::Forward, "forward"),
];

/// Which way a wheel turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Left,
    Right,
}

const WAYS: [(Way, &str); 4] = [
    (Way::Up, "up"),
    (Way::Down, "down"),
    (Way::Left, "left"),
    (Way::Right, "right"),
];

/// A combination, its last key tapped `times` with the others held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Press {
    pub keys: Vec<KeyCode>,
    pub times: u32,
}

/// One step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Keys(Vec<Press>),
    Type(String),
    /// `held` are the keys held meanwhile.
    Click {
        held: Vec<KeyCode>,
        button: Button,
        at: Place,
        times: u32,
    },
    Drag {
        held: Vec<KeyCode>,
        button: Button,
        from: Place,
        to: Place,
    },
    Scroll {
        held: Vec<KeyCode>,
        way: Way,
        notches: u32,
        /// Where the pointer goes first; where it is without one.
        at: Option<Place>,
    },
    Wait(u32),
}

impl Step {
    /// Whether it needs a place on the desktop.
    pub fn is_placed(&self) -> bool {
        matches!(
            self,
            Step::Click { .. } | Step::Drag { .. } | Step::Scroll { at: Some(_), .. }
        )
    }
}

/// A button's steps, read and checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Steps {
    /// The desktop's size as they were recorded: clicks at another size
    /// would land elsewhere. `None` when their owner does not say.
    pub screen: Option<(u32, u32)>,
    pub steps: Vec<Step>,
}

impl Steps {
    /// Read `text`, or say what is wrong and in which line.
    pub fn parse(text: &str) -> Result<Steps, String> {
        if text.len() > MAX_BYTES {
            return Err(format!("the steps are at most {MAX_BYTES} bytes"));
        }
        let mut read = Steps::default();
        let (mut waits, mut presses) = (0u32, 0u32);
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if i >= MAX_LINES {
                return Err(format!("at most {MAX_LINES} lines"));
            }
            let wrong = |why: String| format!("line {}: {why}", i + 1);
            let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if word == "screen" {
                read.screen = Some(size(rest.trim()).map_err(wrong)?);
                continue;
            }
            let step = step(word, rest.trim()).map_err(wrong)?;
            match &step {
                Step::Wait(ms) => waits = waits.saturating_add(*ms),
                Step::Keys(all) => {
                    presses = all.iter().fold(presses, |n, p| n.saturating_add(p.times));
                }
                _ => {}
            }
            read.steps.push(step);
        }
        if read.steps.is_empty() {
            return Err("there are no steps yet".into());
        }
        if waits > MAX_WAITS_MS {
            return Err(format!(
                "the waits are at most {} minutes together",
                MAX_WAITS_MS / 60_000
            ));
        }
        if presses > MAX_PRESSES {
            return Err(format!("at most {MAX_PRESSES} key presses"));
        }
        Ok(read)
    }

    /// The steps as text, which [`Steps::parse`] reads back.
    pub fn text(&self) -> String {
        let mut out = String::new();
        if let Some((w, h)) = self.screen {
            out.push_str(&format!("screen {w}x{h}\n"));
        }
        for step in &self.steps {
            out.push_str(&line(step));
            out.push('\n');
        }
        out
    }
}

fn step(word: &str, rest: &str) -> Result<Step, String> {
    match word {
        "keys" => {
            let all: Vec<Press> = rest
                .split_whitespace()
                .map(press)
                .collect::<Result<_, _>>()?;
            if all.is_empty() {
                return Err("keys needs a key, such as ctrl+s".into());
            }
            Ok(Step::Keys(all))
        }
        "type" => {
            if rest.is_empty() {
                return Err("type needs a text".into());
            }
            if rest.chars().count() > MAX_TYPED {
                return Err(format!("a text is at most {MAX_TYPED} characters"));
            }
            if rest.chars().any(char::is_control) {
                return Err("a text cannot hold control characters".into());
            }
            Ok(Step::Type(rest.to_string()))
        }
        "click" => {
            let words: Vec<&str> = rest.split_whitespace().collect();
            let (which, x, y, count) = match words[..] {
                [which, x, y] => (which, x, y, 1),
                [which, x, y, count] => (which, x, y, times(count)?),
                _ => return Err("click needs a button and a place: click left 50 20".into()),
            };
            if count > 3 {
                return Err("a click is at most *3".into());
            }
            let (held, button) = held_button(which)?;
            Ok(Step::Click {
                held,
                button,
                at: place(x, y)?,
                times: count,
            })
        }
        "drag" => {
            let words: Vec<&str> = rest.split_whitespace().collect();
            let [which, x, y, "to", x2, y2] = words[..] else {
                return Err("drag needs a button and two places: drag left 10 20 to 30 20".into());
            };
            let (held, button) = held_button(which)?;
            Ok(Step::Drag {
                held,
                button,
                from: place(x, y)?,
                to: place(x2, y2)?,
            })
        }
        "scroll" => {
            let words: Vec<&str> = rest.split_whitespace().collect();
            let (which, notches, at) = match words[..] {
                [which, n] => (which, n, None),
                [which, n, "at", x, y] => (which, n, Some(place(x, y)?)),
                _ => return Err("scroll needs a way and how far: scroll down 3".into()),
            };
            let (held, way) = held_word(which, &WAYS, "up, down, left or right")?;
            let notches = notches
                .parse()
                .ok()
                .filter(|n| (1..=MAX_TIMES).contains(n))
                .ok_or_else(|| format!("a scroll is 1 to {MAX_TIMES}"))?;
            Ok(Step::Scroll {
                held,
                way,
                notches,
                at,
            })
        }
        "wait" => {
            let seconds = rest
                .parse::<f64>()
                .ok()
                .filter(|s| *s > 0.0 && *s <= f64::from(MAX_WAIT_MS) / 1000.0)
                .ok_or_else(|| format!("a wait is seconds, at most {}", MAX_WAIT_MS / 1000))?;
            Ok(Step::Wait(((seconds * 1000.0).round() as u32).max(1)))
        }
        other => Err(format!(
            "\"{other}\" is no step: keys, type, click, drag, scroll or wait"
        )),
    }
}

/// `1920x1080`.
fn size(text: &str) -> Result<(u32, u32), String> {
    text.split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .ok_or_else(|| "screen is its size, such as 1920x1080".to_string())
}

/// `ctrl+s`, or `alt+tab*3`.
fn press(word: &str) -> Result<Press, String> {
    let (combo, count) = match word.split_once('*') {
        Some((combo, n)) => (combo, times(&format!("*{n}"))?),
        None => (word, 1),
    };
    Ok(Press {
        keys: parse_keys(combo)?,
        times: count,
    })
}

/// `*3`.
fn times(word: &str) -> Result<u32, String> {
    word.strip_prefix('*')
        .and_then(|n| n.parse().ok())
        .filter(|n| (1..=MAX_TIMES).contains(n))
        .ok_or_else(|| format!("\"{word}\" is not how many times: *2 to *{MAX_TIMES}"))
}

/// `left`, or `ctrl+left`: the keys held, and the button.
fn held_button(word: &str) -> Result<(Vec<KeyCode>, Button), String> {
    held_word(word, &BUTTONS, "left, middle, right, back or forward")
}

fn held_word<T: Copy>(
    word: &str,
    known: &[(T, &str)],
    are: &str,
) -> Result<(Vec<KeyCode>, T), String> {
    let (held, last) = match word.rsplit_once('+') {
        Some((held, last)) => (parse_keys(held)?, last),
        None => (Vec::new(), word),
    };
    known
        .iter()
        .find(|(_, name)| *name == last)
        .map(|(it, _)| (held, *it))
        .ok_or_else(|| format!("\"{last}\" is not {are}"))
}

/// `48.21`, or `48.21%`, as a part of 65536.
fn part_of(word: &str) -> Option<u16> {
    word.trim_end_matches('%')
        .parse::<f64>()
        .ok()
        .filter(|p| (0.0..=100.0).contains(p))
        .map(|p| (p / 100.0 * 65536.0).round().min(65535.0) as u16)
}

/// Two numbers of 0 to 100.
fn place(x: &str, y: &str) -> Result<Place, String> {
    let part = |word: &str| {
        part_of(word)
            .ok_or_else(|| format!("\"{word}\" is not a place: 0 to 100, across and then down"))
    };
    Ok(Place {
        x: part(x)?,
        y: part(y)?,
    })
}

fn line(step: &Step) -> String {
    let combo = |keys: &[KeyCode]| {
        keys.iter()
            .map(|k| key_name(*k).unwrap_or_default())
            .collect::<Vec<_>>()
            .join("+")
    };
    let with = |held: &[KeyCode], word: &str| {
        if held.is_empty() {
            word.to_string()
        } else {
            format!("{}+{word}", combo(held))
        }
    };
    // The shortest that reads back as the same place.
    let part = |p: u16| {
        let percent = f64::from(p) / 65536.0 * 100.0;
        (0..3)
            .map(|digits| format!("{percent:.digits$}"))
            .find(|text| part_of(text) == Some(p))
            .unwrap_or_else(|| format!("{percent:.3}"))
    };
    let at = |p: &Place| format!("{} {}", part(p.x), part(p.y));
    let count = |n: u32| {
        if n > 1 {
            format!("*{n}")
        } else {
            String::new()
        }
    };
    match step {
        Step::Keys(all) => {
            let words: Vec<String> = all
                .iter()
                .map(|p| format!("{}{}", combo(&p.keys), count(p.times)))
                .collect();
            format!("keys {}", words.join(" "))
        }
        Step::Type(text) => format!("type {text}"),
        Step::Click {
            held,
            button,
            at: place,
            times,
        } => {
            let line = format!(
                "click {} {}",
                with(held, word_of(&BUTTONS, *button)),
                at(place)
            );
            if *times > 1 {
                format!("{line} {}", count(*times))
            } else {
                line
            }
        }
        Step::Drag {
            held,
            button,
            from,
            to,
        } => format!(
            "drag {} {} to {}",
            with(held, word_of(&BUTTONS, *button)),
            at(from),
            at(to)
        ),
        Step::Scroll {
            held,
            way,
            notches,
            at: place,
        } => {
            let line = format!("scroll {} {notches}", with(held, word_of(&WAYS, *way)));
            match place {
                Some(place) => format!("{line} at {}", at(place)),
                None => line,
            }
        }
        Step::Wait(ms) => format!("wait {}", f64::from(*ms) / 1000.0),
    }
}

fn word_of<T: PartialEq>(known: &[(T, &'static str)], it: T) -> &'static str {
    known
        .iter()
        .find(|(k, _)| *k == it)
        .map(|(_, name)| *name)
        .unwrap_or_default()
}

/// The key that ends a recording, with Ctrl and Shift.
pub const STOP_KEY: KeyCode = KeyCode::KEY_F9;
/// The same in words.
pub const STOP_WORDS: &str = "Ctrl+Shift+F9";

/// A pause this long between steps is kept as a wait.
const PAUSE_MS: u64 = 300;
/// Between plain keys, typing: only one this long.
const TYPING_PAUSE_MS: u64 = 1_000;
/// The longest wait a recording makes of a pause.
const LONGEST_PAUSE_MS: u64 = 10_000;
/// Two clicks within this, at one place, are a double click.
const DOUBLE_MS: u64 = 500;
/// A button let go further than this from where it was pressed is a drag,
/// in pixels.
const DRAG_PX: i32 = 8;
/// Combinations on one `keys` line.
const KEYS_A_LINE: usize = 24;
/// A click this soon before the recording is stopped from the app is the
/// one on its Stop button.
const STOP_CLICK_MS: u64 = 2_000;

const MODIFIERS: [KeyCode; 8] = [
    KeyCode::KEY_LEFTCTRL,
    KeyCode::KEY_RIGHTCTRL,
    KeyCode::KEY_LEFTSHIFT,
    KeyCode::KEY_RIGHTSHIFT,
    KeyCode::KEY_LEFTALT,
    KeyCode::KEY_RIGHTALT,
    KeyCode::KEY_LEFTMETA,
    KeyCode::KEY_RIGHTMETA,
];

/// A button that is down.
#[derive(Debug)]
struct Down {
    button: Button,
    at: (i32, i32),
    held: Vec<KeyCode>,
    ms: u64,
}

/// Makes steps from what a keyboard and mouse do. Times are milliseconds
/// from any one moment, places are pixels from the desktop's top left.
#[derive(Debug)]
pub struct Recorder {
    screen: Option<(u32, u32)>,
    steps: Vec<Step>,
    /// The modifiers down, in the order pressed.
    held: Vec<KeyCode>,
    /// The other keys down.
    down: Vec<KeyCode>,
    /// The modifiers down did something: not a tap of their own.
    used: bool,
    /// The last key press was made with the modifiers as they are now.
    same_hold: bool,
    /// Buttons down.
    pressed: Vec<Down>,
    /// When the last step ended.
    last_ms: Option<u64>,
    /// The last step was a click then, for a double click.
    clicked: Option<(u64, (i32, i32))>,
    /// Keys, clicks and scrolls it could not keep.
    left_out: u32,
    /// Enough: later input is not kept.
    full: bool,
}

/// What a recording made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub text: String,
    /// Keys without a name here, and clicks with no known place.
    pub left_out: u32,
    /// It was too long, and its end is missing.
    pub full: bool,
}

impl Recorder {
    /// With the desktop's size where it is known; without one no click has
    /// a place, and none is kept.
    pub fn new(screen: Option<(u32, u32)>) -> Recorder {
        Recorder {
            screen: screen.filter(|(w, h)| *w > 0 && *h > 0),
            steps: Vec::new(),
            held: Vec::new(),
            down: Vec::new(),
            used: false,
            same_hold: false,
            pressed: Vec::new(),
            last_ms: None,
            clicked: None,
            left_out: 0,
            full: false,
        }
    }

    fn place(&self, (x, y): (i32, i32)) -> Option<Place> {
        let (w, h) = self.screen?;
        let part = |at: i32, len: u32| {
            // The pixel's middle: read back, it is the same pixel.
            let at = i64::from(at).clamp(0, i64::from(len) - 1) * 2 + 1;
            (at * 32768 / i64::from(len)).clamp(0, 65535) as u16
        };
        Some(Place {
            x: part(x, w),
            y: part(y, h),
        })
    }

    /// Add `step`, begun at `ms`, after the pause before it.
    fn push(&mut self, step: Step, ms: u64, typing: bool) {
        // Each step may bring a wait with it, and `screen` is a line too.
        if self.full || self.steps.len() + 3 > MAX_LINES || self.text_len() > MAX_BYTES - 1_000 {
            self.full = true;
            return;
        }
        if let Some(last) = self.last_ms {
            let pause = ms.saturating_sub(last);
            let least = if typing { TYPING_PAUSE_MS } else { PAUSE_MS };
            if pause >= least {
                let tenths = pause.min(LONGEST_PAUSE_MS) / 100 * 100;
                self.steps.push(Step::Wait(tenths as u32));
            }
        }
        self.steps.push(step);
        self.last_ms = Some(ms);
        self.clicked = None;
    }

    /// About how long the text is: a cheap upper guess.
    fn text_len(&self) -> usize {
        self.steps
            .iter()
            .map(|s| match s {
                Step::Keys(all) => 8 + all.iter().map(|p| 5 + 12 * p.keys.len()).sum::<usize>(),
                _ => 60,
            })
            .sum()
    }

    /// Add a press of `keys`, to the line of keys before it where it can.
    fn press(&mut self, keys: Vec<KeyCode>, ms: u64) {
        let bare = keys.len() == 1;
        let pause = self.last_ms.map_or(0, |last| ms.saturating_sub(last));
        if !self.full
            && let Some(Step::Keys(all)) = self.steps.last_mut()
        {
            let same_hold = self.same_hold && !bare;
            if let Some(last) = all.last_mut()
                && last.keys == keys
                && last.times < MAX_TIMES
                && (same_hold || (bare && pause < TYPING_PAUSE_MS))
            {
                last.times += 1;
                self.last_ms = Some(ms);
                return;
            }
            if pause < TYPING_PAUSE_MS && all.len() < KEYS_A_LINE {
                all.push(Press { keys, times: 1 });
                self.last_ms = Some(ms);
                return;
            }
        }
        let typing = matches!(self.steps.last(), Some(Step::Keys(_)));
        self.push(Step::Keys(vec![Press { keys, times: 1 }]), ms, typing);
    }

    /// A key went down (again and again while it is held) or up. True when
    /// it is the one that ends the recording.
    pub fn key(&mut self, ms: u64, key: KeyCode, down: bool) -> bool {
        if MODIFIERS.contains(&key) {
            if down {
                if !self.held.contains(&key) {
                    self.held.push(key);
                    self.used = false;
                    self.same_hold = false;
                }
            } else if let Some(at) = self.held.iter().position(|k| *k == key) {
                if !self.used {
                    // Tapped on their own, as Win, or Alt+Shift.
                    let keys = self.held.clone();
                    self.press(keys, ms);
                    self.used = true;
                }
                self.held.remove(at);
                self.same_hold = false;
            }
            return false;
        }
        if !down {
            self.down.retain(|k| *k != key);
            return false;
        }
        let holds = |a, b| self.held.contains(&a) || self.held.contains(&b);
        if key == STOP_KEY
            && holds(KeyCode::KEY_LEFTCTRL, KeyCode::KEY_RIGHTCTRL)
            && holds(KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_RIGHTSHIFT)
        {
            self.used = true;
            return true;
        }
        self.used = true;
        let mut keys = self.held.clone();
        keys.push(key);
        if key_name(key).is_none() || keys.len() > super::deck::MAX_KEYS {
            self.left_out += 1;
            return false;
        }
        if !self.down.contains(&key) {
            self.down.push(key);
        }
        self.press(keys, ms);
        self.same_hold = true;
        false
    }

    /// A mouse button went down or up, with the pointer `at` where known.
    pub fn button(&mut self, ms: u64, button: Button, down: bool, at: Option<(i32, i32)>) {
        self.used = true;
        self.same_hold = false;
        if down {
            match at.filter(|_| self.screen.is_some()) {
                Some(at) => self.pressed.push(Down {
                    button,
                    at,
                    held: self.held.clone(),
                    ms,
                }),
                None => self.left_out += 1,
            }
            return;
        }
        let Some(i) = self.pressed.iter().position(|d| d.button == button) else {
            return;
        };
        let was = self.pressed.remove(i);
        let to = at.unwrap_or(was.at);
        let (Some(from), Some(end)) = (self.place(was.at), self.place(to)) else {
            return;
        };
        let near = |a: (i32, i32), b: (i32, i32)| {
            a.0.abs_diff(b.0) <= DRAG_PX as u32 && a.1.abs_diff(b.1) <= DRAG_PX as u32
        };
        if !near(was.at, to) {
            self.push(
                Step::Drag {
                    held: was.held,
                    button,
                    from,
                    to: end,
                },
                was.ms,
                false,
            );
            self.last_ms = Some(ms);
            return;
        }
        if let Some((then, there)) = self.clicked
            && was.ms.saturating_sub(then) <= DOUBLE_MS
            && near(there, was.at)
            && let Some(Step::Click {
                held,
                button: before,
                times,
                ..
            }) = self.steps.last_mut()
            && *before == button
            && *held == was.held
            && *times < 3
        {
            *times += 1;
        } else {
            self.push(
                Step::Click {
                    held: was.held,
                    button,
                    at: from,
                    times: 1,
                },
                was.ms,
                false,
            );
            if self.full {
                return;
            }
        }
        self.last_ms = Some(ms);
        self.clicked = Some((was.ms, was.at));
    }

    /// The wheel turned `notches` one way, with the pointer `at`.
    pub fn wheel(&mut self, ms: u64, way: Way, notches: u32, at: Option<(i32, i32)>) {
        if notches == 0 {
            return;
        }
        self.used = true;
        self.same_hold = false;
        let place = at.and_then(|at| self.place(at));
        let pause = self.last_ms.map_or(0, |last| ms.saturating_sub(last));
        if pause < PAUSE_MS
            && let Some(Step::Scroll {
                held,
                way: before,
                notches: so_far,
                ..
            }) = self.steps.last_mut()
            && *before == way
            && *held == self.held
            && *so_far + notches <= MAX_TIMES
        {
            *so_far += notches;
            self.last_ms = Some(ms);
            return;
        }
        let step = Step::Scroll {
            held: self.held.clone(),
            way,
            notches: notches.min(MAX_TIMES),
            at: place,
        };
        self.push(step, ms, false);
    }

    /// The steps, stopped at `ms`; `in_app` when by the app's Stop button,
    /// whose click is not one of them.
    pub fn finish(mut self, ms: u64, in_app: bool) -> Recorded {
        if in_app
            && matches!(self.steps.last(), Some(Step::Click { button: Button::Left, times: 1, held, .. }) if held.is_empty())
            && self
                .last_ms
                .is_some_and(|last| ms.saturating_sub(last) <= STOP_CLICK_MS)
        {
            self.steps.pop();
        }
        while matches!(self.steps.last(), Some(Step::Wait(_))) {
            self.steps.pop();
        }
        let placed = self.steps.iter().any(Step::is_placed);
        let text = if self.steps.is_empty() {
            String::new()
        } else {
            Steps {
                screen: self.screen.filter(|_| placed),
                steps: self.steps,
            }
            .text()
        };
        Recorded {
            text,
            left_out: self.left_out,
            full: self.full,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: KeyCode = KeyCode::KEY_LEFTCTRL;
    const SHIFT: KeyCode = KeyCode::KEY_LEFTSHIFT;
    const ALT: KeyCode = KeyCode::KEY_LEFTALT;

    fn tap(r: &mut Recorder, ms: u64, key: KeyCode) {
        assert!(!r.key(ms, key, true));
        assert!(!r.key(ms + 20, key, false));
    }

    fn click(r: &mut Recorder, ms: u64, at: (i32, i32)) {
        r.button(ms, Button::Left, true, Some(at));
        r.button(ms + 50, Button::Left, false, Some(at));
    }

    #[test]
    fn steps_read_and_write_back_the_same() {
        let text = "screen 1920x1080\n\
                    click left 48.21 12.5\n\
                    click ctrl+left 10 20 *2\n\
                    keys h e l l o enter\n\
                    keys alt+tab*3 ctrl+shift+m\n\
                    wait 1.5\n\
                    drag left 10 20 to 30 40.5\n\
                    scroll down 3\n\
                    scroll ctrl+up 2 at 50 50\n\
                    type Hello, world  twice\n";
        let read = Steps::parse(text).unwrap();
        assert_eq!(read.screen, Some((1920, 1080)));
        assert_eq!(read.steps.len(), 9);
        assert_eq!(read.text(), text);
        assert_eq!(Steps::parse(&read.text()).unwrap(), read);
    }

    #[test]
    fn a_note_and_an_empty_line_are_no_steps() {
        let read = Steps::parse("# save it\n\n  keys ctrl+s  \n").unwrap();
        assert_eq!(read.steps.len(), 1);
        assert_eq!(read.screen, None);
    }

    #[test]
    fn what_is_wrong_is_said_with_its_line() {
        for (text, says) in [
            ("", "no steps"),
            ("# only a note", "no steps"),
            ("keys ctrl+s\njump", "line 2: \"jump\""),
            ("keys", "needs a key"),
            ("keys ctrl+banana", "banana"),
            ("keys a*0", "how many times"),
            ("keys a*101", "how many times"),
            ("type", "needs a text"),
            ("click left", "a button and a place"),
            ("click middel 1 2", "middel"),
            ("click left 101 2", "101"),
            ("click left -1 2", "-1"),
            ("click left nan 2", "nan"),
            ("click left 1 2 *4", "at most *3"),
            ("drag left 1 2 3 4", "two places"),
            ("scroll down", "how far"),
            ("scroll down 0", "1 to 100"),
            ("scroll in 2", "\"in\""),
            ("wait", "seconds"),
            ("wait 0", "seconds"),
            ("wait 61", "at most 60"),
            ("wait nan", "seconds"),
            ("screen big", "1920x1080"),
            ("screen 0x5", "1920x1080"),
        ] {
            let why = Steps::parse(text).unwrap_err();
            assert!(why.contains(says), "{text:?} said {why:?}");
        }
    }

    #[test]
    fn steps_are_held_to_their_limits() {
        assert!(Steps::parse(&"wait 60\n".repeat(5)).is_ok());
        assert!(
            Steps::parse(&"wait 60\n".repeat(6))
                .unwrap_err()
                .contains("5 minutes")
        );
        assert!(
            Steps::parse(&"keys a\n".repeat(MAX_LINES + 1))
                .unwrap_err()
                .contains("500 lines")
        );
        assert!(
            Steps::parse(&"keys a*100\n".repeat(51))
                .unwrap_err()
                .contains("key presses")
        );
        assert!(
            Steps::parse(&"x".repeat(MAX_BYTES + 1))
                .unwrap_err()
                .contains("bytes")
        );
    }

    #[test]
    fn every_pixel_comes_back_as_itself() {
        for (w, h) in [(1366u32, 768u32), (3840, 2160), (7680, 1080)] {
            let r = Recorder::new(Some((w, h)));
            for x in (0..w as i32).step_by(7).chain([w as i32 - 1]) {
                let at = r.place((x, h as i32 - 1)).unwrap();
                let written = line(&Step::Click {
                    held: vec![],
                    button: Button::Left,
                    at,
                    times: 1,
                });
                let read = Steps::parse(&written).unwrap();
                let Step::Click { at, .. } = read.steps[0] else {
                    panic!("{written}")
                };
                assert_eq!(i64::from(at.x) * i64::from(w) / 65536, i64::from(x));
                assert_eq!(i64::from(at.y) * i64::from(h) / 65536, i64::from(h) - 1);
            }
        }
    }

    #[test]
    fn typing_becomes_one_line_of_keys() {
        let mut r = Recorder::new(None);
        for (i, key) in [
            KeyCode::KEY_H,
            KeyCode::KEY_E,
            KeyCode::KEY_L,
            KeyCode::KEY_L,
            KeyCode::KEY_O,
        ]
        .into_iter()
        .enumerate()
        {
            // Half a second apart is slow typing, not a pause.
            tap(&mut r, i as u64 * 500, key);
        }
        assert_eq!(r.finish(3_000, false).text, "keys h e l*2 o\n");
    }

    #[test]
    fn modifiers_go_with_the_key_they_were_held_for() {
        let mut r = Recorder::new(None);
        r.key(0, CTRL, true);
        tap(&mut r, 50, KeyCode::KEY_C);
        r.key(100, CTRL, false);
        r.key(200, CTRL, true);
        r.key(220, SHIFT, true);
        tap(&mut r, 250, KeyCode::KEY_V);
        r.key(300, SHIFT, false);
        r.key(320, CTRL, false);
        assert_eq!(r.finish(900, false).text, "keys ctrl+c ctrl+shift+v\n");
    }

    #[test]
    fn a_modifier_alone_is_a_tap_of_its_own() {
        let mut r = Recorder::new(None);
        tap(&mut r, 0, KeyCode::KEY_LEFTMETA);
        r.key(100, ALT, true);
        r.key(110, SHIFT, true);
        r.key(120, ALT, false);
        r.key(130, SHIFT, false);
        assert_eq!(r.finish(900, false).text, "keys win alt+shift\n");
    }

    #[test]
    fn alt_held_over_several_tabs_stays_one_hold() {
        let mut r = Recorder::new(None);
        r.key(0, ALT, true);
        for ms in [100, 900, 2_500] {
            tap(&mut r, ms, KeyCode::KEY_TAB);
        }
        r.key(3_000, ALT, false);
        r.key(3_200, ALT, true);
        tap(&mut r, 3_300, KeyCode::KEY_TAB);
        r.key(3_400, ALT, false);
        assert_eq!(r.finish(9_000, false).text, "keys alt+tab*3 alt+tab\n");
    }

    #[test]
    fn a_key_held_down_repeats() {
        let mut r = Recorder::new(None);
        for i in 0..12 {
            r.key(i * 30, KeyCode::KEY_DOWN, true);
        }
        r.key(400, KeyCode::KEY_DOWN, false);
        assert_eq!(r.finish(900, false).text, "keys down*12\n");
    }

    #[test]
    fn clicks_double_clicks_and_drags_are_told_apart() {
        let mut r = Recorder::new(Some((1000, 500)));
        click(&mut r, 0, (100, 100));
        click(&mut r, 200, (101, 100));
        click(&mut r, 2_000, (100, 100));
        r.key(2_100, CTRL, true);
        click(&mut r, 2_150, (300, 100));
        r.key(2_300, CTRL, false);
        r.button(2_400, Button::Left, true, Some((10, 10)));
        r.button(3_000, Button::Left, false, Some((210, 10)));
        let text = r.finish(9_000, false).text;
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "screen 1000x500");
        assert!(
            lines[1].starts_with("click left 10.0") && lines[1].ends_with(" *2"),
            "{text}"
        );
        assert_eq!(lines[2], "wait 1.7");
        assert!(lines[3].starts_with("click left 10.0"), "{text}");
        assert!(lines[4].starts_with("click ctrl+left 30.0"), "{text}");
        assert!(
            lines[5].starts_with("drag left 1.0") && lines[5].contains(" to 21.0"),
            "{text}"
        );
        assert_eq!(lines.len(), 6, "{text}");
        assert!(!text.contains("keys"), "Ctrl was held for a click: {text}");
    }

    #[test]
    fn the_wheel_adds_up() {
        let mut r = Recorder::new(Some((1000, 1000)));
        for i in 0..5 {
            r.wheel(i * 50, Way::Down, 1, Some((500, 500)));
        }
        r.wheel(300, Way::Up, 2, None);
        let text = r.finish(900, false).text;
        assert!(text.contains("scroll down 5 at 50.0"), "{text}");
        assert!(text.ends_with("scroll up 2\n"), "{text}");
    }

    #[test]
    fn a_long_pause_is_kept_but_not_for_ever() {
        let mut r = Recorder::new(None);
        tap(&mut r, 0, KeyCode::KEY_A);
        tap(&mut r, 1_250, KeyCode::KEY_B);
        tap(&mut r, 90_000, KeyCode::KEY_C);
        assert_eq!(
            r.finish(200_000, false).text,
            "keys a\nwait 1.2\nkeys b\nwait 10\nkeys c\n"
        );
    }

    #[test]
    fn the_key_that_stops_it_is_not_a_step() {
        let mut r = Recorder::new(None);
        tap(&mut r, 0, KeyCode::KEY_A);
        r.key(100, CTRL, true);
        r.key(120, SHIFT, true);
        assert!(r.key(150, STOP_KEY, true));
        assert_eq!(r.finish(160, false).text, "keys a\n");
        // F9 without them is any key.
        let mut r = Recorder::new(None);
        assert!(!r.key(0, STOP_KEY, true));
        assert_eq!(r.finish(10, false).text, "keys f9\n");
    }

    #[test]
    fn the_click_on_stop_is_left_out() {
        let record = || {
            let mut r = Recorder::new(Some((100, 100)));
            tap(&mut r, 0, KeyCode::KEY_A);
            click(&mut r, 5_000, (50, 50));
            r
        };
        assert_eq!(record().finish(5_200, true).text, "keys a\n");
        assert!(record().finish(5_200, false).text.contains("click"));
        assert!(record().finish(60_000, true).text.contains("click"));
        assert_eq!(Recorder::new(None).finish(0, true).text, "");
    }

    #[test]
    fn what_has_no_name_or_place_is_counted() {
        let mut r = Recorder::new(None);
        click(&mut r, 0, (5, 5));
        r.key(100, KeyCode(0x2fe), true);
        r.key(110, KeyCode(0x2fe), false);
        tap(&mut r, 200, KeyCode::KEY_A);
        let made = r.finish(300, false);
        assert_eq!(made.text, "keys a\n");
        assert_eq!(made.left_out, 2);
    }

    #[test]
    fn a_recording_that_never_ends_still_reads() {
        let mut r = Recorder::new(Some((1000, 1000)));
        for i in 0..5_000u64 {
            r.key(i * 2_000, CTRL, true);
            r.key(i * 2_000 + 1, SHIFT, true);
            tap(&mut r, i * 2_000 + 2, KeyCode::KEY_K);
            r.key(i * 2_000 + 30, SHIFT, false);
            r.key(i * 2_000 + 31, CTRL, false);
            click(&mut r, i * 2_000 + 1_000, (5, 5));
        }
        let made = r.finish(20_000_000, false);
        assert!(made.full);
        assert!(made.text.len() <= MAX_BYTES);
        assert!(made.text.lines().count() <= MAX_LINES);
        // Its waits may be too long together: that is said, not hidden.
        let read = Steps::parse(&made.text);
        assert!(read.is_ok() || read.unwrap_err().contains("minutes"));
    }
}
