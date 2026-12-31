//! What the keyboard and mouse do on an X11 desktop: XInput 2's raw events,
//! which any program of the session gets, whichever window has the keys.

use std::time::Instant;

use pocketdesk_core::input::evdev_codes::KeyCode;
use pocketdesk_core::local::deck_steps::{Button, Way};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{ConnectionExt as _, Device, EventMask, XIEventMask};
use x11rb::protocol::xproto::{ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

use super::Desktop;
use super::record::{Ear, Heard};

/// X numbers its keys eight above the kernel's.
const FIRST_KEY: u32 = 8;

fn connect() -> Option<(RustConnection, Window)> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    Some((conn, root))
}

/// The root window, as large as all screens.
pub(super) fn desktop() -> Option<Desktop> {
    let (conn, root) = connect()?;
    let root = conn.get_geometry(root).ok()?.reply().ok()?;
    Desktop::around([(0, 0, u32::from(root.width), u32::from(root.height))])
}

/// The mouse button X calls `detail`; its wheel is four more buttons.
fn button(detail: u32) -> Option<Button> {
    match detail {
        1 => Some(Button::Left),
        2 => Some(Button::Middle),
        3 => Some(Button::Right),
        8 => Some(Button::Back),
        9 => Some(Button::Forward),
        _ => None,
    }
}

fn wheel(detail: u32) -> Option<Way> {
    match detail {
        4 => Some(Way::Up),
        5 => Some(Way::Down),
        6 => Some(Way::Left),
        7 => Some(Way::Right),
        _ => None,
    }
}

pub(super) fn listen(ear: Ear) -> Result<(), String> {
    let no = || "this desktop does not let Pocketdesk see its keyboard and mouse".to_string();
    let (conn, root) = connect().ok_or_else(no)?;
    let version = conn
        .xinput_xi_query_version(2, 2)
        .ok()
        .and_then(|c| c.reply().ok())
        .ok_or_else(no)?;
    if version.major_version < 2 {
        return Err(no());
    }
    let mask = EventMask {
        deviceid: u16::from(Device::ALL_MASTER),
        mask: vec![
            XIEventMask::RAW_KEY_PRESS
                | XIEventMask::RAW_KEY_RELEASE
                | XIEventMask::RAW_BUTTON_PRESS
                | XIEventMask::RAW_BUTTON_RELEASE,
        ],
    };
    conn.xinput_xi_select_events(root, &[mask])
        .ok()
        .and_then(|c| c.check().ok())
        .ok_or_else(no)?;
    std::thread::spawn(move || {
        let at = || {
            let reply = conn.query_pointer(root).ok()?.reply().ok()?;
            Some((i32::from(reply.root_x), i32::from(reply.root_y)))
        };
        let key = |detail: u32| KeyCode(detail.saturating_sub(FIRST_KEY) as u16);
        while let Ok(event) = conn.wait_for_event() {
            let heard = match event {
                Event::XinputRawKeyPress(e) => Heard::Key(key(e.detail), true),
                Event::XinputRawKeyRelease(e) => Heard::Key(key(e.detail), false),
                Event::XinputRawButtonPress(e) => match (button(e.detail), wheel(e.detail)) {
                    (Some(button), _) => Heard::Button(button, true, at()),
                    (_, Some(way)) => Heard::Wheel(way, 1, at()),
                    _ => continue,
                },
                Event::XinputRawButtonRelease(e) => match button(e.detail) {
                    Some(button) => Heard::Button(button, false, at()),
                    None => continue,
                },
                _ => continue,
            };
            if ear.send((Instant::now(), heard)).is_err() {
                return;
            }
        }
    });
    Ok(())
}
