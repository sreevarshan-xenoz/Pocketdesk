//! What the keyboard and mouse do on a Wayland desktop, which tells no
//! program: read from the devices themselves, where this user may (the
//! `input` group). The pointer's place is asked of Hyprland; the others do
//! not say it, and clicks are left out there.

use std::path::Path;
use std::time::Instant;

use evdev::{Device, EventType, RelativeAxisCode};
use pocketdesk_core::input::evdev_codes::KeyCode;
use pocketdesk_core::local::deck_steps::{Button, Way};

use super::record::{Ear, Heard};
use crate::hyprland::HyprlandIpc;

/// What a device's event is, with the pointer `at` where a mouse needs it.
fn heard(
    kind: EventType,
    code: u16,
    value: i32,
    at: impl Fn() -> Option<(i32, i32)>,
) -> Option<Heard> {
    if kind == EventType::RELATIVE {
        let axis = RelativeAxisCode(code);
        let way = match (axis, value > 0) {
            (RelativeAxisCode::REL_WHEEL, true) => Way::Up,
            (RelativeAxisCode::REL_WHEEL, false) => Way::Down,
            (RelativeAxisCode::REL_HWHEEL, true) => Way::Right,
            (RelativeAxisCode::REL_HWHEEL, false) => Way::Left,
            _ => return None,
        };
        return (value != 0).then(|| Heard::Wheel(way, value.unsigned_abs(), at()));
    }
    if kind != EventType::KEY {
        return None;
    }
    let down = value != 0;
    let button = match evdev::KeyCode(code) {
        evdev::KeyCode::BTN_LEFT => Button::Left,
        evdev::KeyCode::BTN_MIDDLE => Button::Middle,
        evdev::KeyCode::BTN_RIGHT => Button::Right,
        evdev::KeyCode::BTN_SIDE | evdev::KeyCode::BTN_BACK => Button::Back,
        evdev::KeyCode::BTN_EXTRA | evdev::KeyCode::BTN_FORWARD => Button::Forward,
        // A touchpad's fingers, and other things that are no key.
        _ if (0x100..0x160).contains(&code) => return None,
        _ => return Some(Heard::Key(KeyCode(code), down)),
    };
    Some(Heard::Button(button, down, at()))
}

/// Hyprland's answer to `cursorpos`: `812, 440`.
fn place(answer: &str) -> Option<(i32, i32)> {
    let (x, y) = answer.trim().split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// Listen to every keyboard and mouse, and say whether places are known.
pub(super) fn listen(ear: Ear) -> Result<bool, String> {
    let hyprland = HyprlandIpc::from_env().ok();
    let ask = |ipc: &HyprlandIpc| place(&ipc.request_blocking("cursorpos").ok()?);
    let places = hyprland.as_ref().is_some_and(|ipc| ask(ipc).is_some());
    let mut devices = 0;
    for mut device in crate::privacy::keyboards_and_mice(Path::new("/dev/input")) {
        devices += 1;
        let (ear, hyprland) = (ear.clone(), hyprland.clone().filter(|_| places));
        std::thread::spawn(move || {
            // Until the device is gone, or nobody listens.
            while let Ok(events) = Device::fetch_events(&mut device) {
                let events: Vec<_> = events.collect();
                for event in events {
                    let at = || hyprland.as_ref().and_then(ask);
                    let heard = heard(event.event_type(), event.code(), event.value(), at);
                    if let Some(heard) = heard
                        && ear.send((Instant::now(), heard)).is_err()
                    {
                        return;
                    }
                }
            }
        });
    }
    if devices == 0 {
        return Err("Wayland lets no program see the keyboard, and this user may not read it either. Join the \"input\" group (sudo usermod -aG input $USER, then log in again), or write the steps yourself.".into());
    }
    Ok(places)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_s_events_are_told_apart() {
        let at = || Some((3, 4));
        let key = |code: u16, value| heard(EventType::KEY, code, value, at);
        assert_eq!(key(30, 1), Some(Heard::Key(KeyCode::KEY_A, true)));
        // Held: down again.
        assert_eq!(key(30, 2), Some(Heard::Key(KeyCode::KEY_A, true)));
        assert_eq!(key(30, 0), Some(Heard::Key(KeyCode::KEY_A, false)));
        assert_eq!(
            key(evdev::KeyCode::BTN_LEFT.0, 1),
            Some(Heard::Button(Button::Left, true, Some((3, 4))))
        );
        assert_eq!(key(evdev::KeyCode::BTN_TOUCH.0, 1), None);
        assert_eq!(key(evdev::KeyCode::BTN_TOOL_FINGER.0, 1), None);
        let turn = |axis: RelativeAxisCode, value| heard(EventType::RELATIVE, axis.0, value, at);
        assert_eq!(
            turn(RelativeAxisCode::REL_WHEEL, -2),
            Some(Heard::Wheel(Way::Down, 2, Some((3, 4))))
        );
        assert_eq!(turn(RelativeAxisCode::REL_X, 5), None);
        assert_eq!(turn(RelativeAxisCode::REL_WHEEL_HI_RES, 120), None);
    }

    #[test]
    fn hyprland_s_place_reads() {
        assert_eq!(place("812, 440"), Some((812, 440)));
        assert_eq!(place("-5, 0\n"), Some((-5, 0)));
        assert_eq!(place("unknown request"), None);
    }
}
