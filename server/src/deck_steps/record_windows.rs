//! What the keyboard and mouse do on Windows: low-level hooks, which see
//! every key and click but those in a program run as administrator, and
//! pass each on as it was. What programs send (the phone's too) is not
//! recorded.

use std::sync::{Mutex, mpsc};
use std::time::Instant;

use pocketdesk_core::input::evdev_codes::KeyCode;
use pocketdesk_core::input::windows_scan::evdev_from_scan;
use pocketdesk_core::local::deck_steps::{Button, Way};
use pocketdesk_core::streaming::wheel::Notches;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, GetSystemMetrics, HC_ACTION, KBDLLHOOKSTRUCT,
    LLKHF_EXTENDED, LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetWindowsHookExW, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_XBUTTONDOWN,
    WM_XBUTTONUP,
};

use super::Desktop;
use super::record::{Ear, Heard};

/// What the hooks tell, and the parts of a notch turned so far.
struct Listener {
    ear: Ear,
    turned: Notches,
}

static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

/// The virtual screen in its real pixels.
pub(super) fn desktop() -> Option<Desktop> {
    // SAFETY: plain calls; the thread's own awareness is put back.
    unsafe {
        let before = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let get = |what| GetSystemMetrics(what);
        let (x, y) = (get(SM_XVIRTUALSCREEN), get(SM_YVIRTUALSCREEN));
        let (w, h) = (get(SM_CXVIRTUALSCREEN), get(SM_CYVIRTUALSCREEN));
        if !before.is_invalid() {
            SetThreadDpiAwarenessContext(before);
        }
        Desktop::around([(x, y, u32::try_from(w).ok()?, u32::try_from(h).ok()?)])
    }
}

fn tell(heard: Heard) {
    let slot = LISTENER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(listener) = slot.as_ref() {
        let _ = listener.ear.send((Instant::now(), heard));
    }
}

/// The key the hook named, or `None` for what is no key of its own: the
/// Ctrl that Windows makes up before AltGr, and the shifts around the
/// arrows.
fn key(scan: u32, extended: bool) -> Option<KeyCode> {
    const ALTGR_CTRL: u32 = 0x21D;
    if scan == ALTGR_CTRL || (extended && matches!(scan, 0x2A | 0x36)) {
        return None;
    }
    // One without a code here is counted as left out.
    let code = u16::try_from(scan)
        .ok()
        .and_then(|scan| evdev_from_scan(scan, extended));
    Some(code.map_or(KeyCode(u16::MAX), KeyCode))
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points at a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.flags.0 & LLKHF_INJECTED.0 == 0
            && let Some(key) = key(info.scanCode, info.flags.0 & LLKHF_EXTENDED.0 != 0)
        {
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            tell(Heard::Key(key, down));
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Which button, and down or up, for a mouse message.
fn button(message: u32, data: u32) -> Option<(Button, bool)> {
    let side = || match data >> 16 {
        1 => Some(Button::Back),
        2 => Some(Button::Forward),
        _ => None,
    };
    Some(match message {
        WM_LBUTTONDOWN => (Button::Left, true),
        WM_LBUTTONUP => (Button::Left, false),
        WM_MBUTTONDOWN => (Button::Middle, true),
        WM_MBUTTONUP => (Button::Middle, false),
        WM_RBUTTONDOWN => (Button::Right, true),
        WM_RBUTTONUP => (Button::Right, false),
        WM_XBUTTONDOWN => (side()?, true),
        WM_XBUTTONUP => (side()?, false),
        _ => return None,
    })
}

/// The whole notches a wheel's turn makes with the parts before it.
fn wheel(message: u32, data: u32) -> Option<(Way, u32)> {
    let turn = i32::from((data >> 16) as u16 as i16);
    let across = message == WM_MOUSEHWHEEL;
    if !across && message != WM_MOUSEWHEEL {
        return None;
    }
    let (x, y) = {
        let mut slot = LISTENER.lock().unwrap_or_else(|e| e.into_inner());
        let turned = &mut slot.as_mut()?.turned;
        if across {
            turned.add(turn, 0)
        } else {
            turned.add(0, turn)
        }
    };
    let (n, more, less) = if across {
        (x, Way::Right, Way::Left)
    } else {
        (y, Way::Up, Way::Down)
    };
    (n != 0).then(|| (if n > 0 { more } else { less }, n.unsigned_abs()))
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points at an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if info.flags & LLMHF_INJECTED == 0 {
            let at = Some((info.pt.x, info.pt.y));
            let message = wparam.0 as u32;
            if let Some((button, down)) = button(message, info.mouseData) {
                tell(Heard::Button(button, down, at));
            } else if let Some((way, notches)) = wheel(message, info.mouseData) {
                tell(Heard::Wheel(way, notches, at));
            }
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Hook the keyboard and mouse until this process ends: the command that
/// records does nothing else.
pub(super) fn listen(ear: Ear) -> Result<(), String> {
    *LISTENER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Listener {
        ear,
        turned: Notches::default(),
    });
    let (ready, is_ready) = mpsc::channel::<Result<(), String>>();
    std::thread::spawn(move || {
        // SAFETY: plain Win32 calls on this thread's own state; the hooks
        // are this module's, and go with the process.
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let hooked = GetModuleHandleW(None).and_then(|module| {
                let module: HINSTANCE = module.into();
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), Some(module), 0)?;
                SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), Some(module), 0)
            });
            if let Err(e) = hooked {
                let _ = ready.send(Err(format!(
                    "Windows does not let Pocketdesk see the keyboard and mouse: {e}"
                )));
                return;
            }
            let _ = ready.send(Ok(()));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        }
    });
    is_ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap_or_else(|_| Err("Windows did not answer".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_named_and_a_made_up_one_is_none() {
        assert_eq!(key(0x1E, false), Some(KeyCode::KEY_A));
        assert_eq!(key(0x38, true), Some(KeyCode::KEY_RIGHTALT));
        assert_eq!(key(0x21D, false), None);
        assert_eq!(key(0x2A, true), None);
        assert_eq!(key(0x2A, false), Some(KeyCode::KEY_LEFTSHIFT));
        assert_eq!(key(0x7F7F, false), Some(KeyCode(u16::MAX)));
    }

    #[test]
    fn a_mouse_message_is_its_button() {
        assert_eq!(button(WM_LBUTTONDOWN, 0), Some((Button::Left, true)));
        assert_eq!(
            button(WM_XBUTTONUP, 2 << 16),
            Some((Button::Forward, false))
        );
        assert_eq!(button(WM_XBUTTONUP, 3 << 16), None);
        assert_eq!(button(WM_MOUSEWHEEL, 0), None);
    }
}
