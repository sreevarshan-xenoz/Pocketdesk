//! The windows of the Windows desktop: those Alt+Tab shows, the minimized
//! ones too, the last used first.

use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, IsWindowEnabled, SendInput};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOTOWNER, GetAncestor, GetForegroundWindow, GetLastActivePopup, IsIconic, IsWindow,
    IsWindowVisible, PostMessageW, SW_MINIMIZE, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
    WM_CLOSE,
};

use super::{Act, OpenWindow, Trouble};

pub(super) const CAN: &[Act] = &[Act::Show, Act::Minimize, Act::Close];

pub(super) fn windows() -> Result<Vec<OpenWindow>, Trouble> {
    // A dialog in front counts as its window: the dialog is not listed.
    // SAFETY: no pointers; a window gone meanwhile is answered with none.
    let front = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) };
    Ok(crate::windows_desktop::open_windows()
        .into_iter()
        .map(|w| OpenWindow {
            id: crate::windows_desktop::address_of(w.handle),
            title: w.title,
            program: w.program,
            minimized: w.minimized,
            front: !front.is_invalid() && w.handle == front,
        })
        .collect())
}

/// The window of an `id` that [`windows`] gave.
fn handle_of(id: &str) -> Option<HWND> {
    let number = usize::from_str_radix(id.strip_prefix("0x")?, 16).ok()?;
    let handle = HWND(number as *mut _);
    // SAFETY: any value may be asked about.
    unsafe { IsWindow(Some(handle)) }
        .as_bool()
        .then_some(handle)
}

pub(super) fn act(act: Act, window: &OpenWindow) -> Result<(), String> {
    let handle = handle_of(&window.id).ok_or("that window is no longer open")?;
    match act {
        Act::Show => show(handle),
        Act::Minimize => {
            // SAFETY: a window handle; one gone meanwhile fails.
            if !unsafe { ShowWindowAsync(handle, SW_MINIMIZE) }.as_bool() {
                return Err(blocked());
            }
        }
        // A window waiting for its own dialog takes no close: the dialog is
        // brought up for a person to answer.
        // SAFETY: as above.
        Act::Close if !unsafe { IsWindowEnabled(handle) }.as_bool() => show(handle),
        Act::Close => {
            // SAFETY: as above; WM_CLOSE carries nothing.
            if let Err(e) = unsafe { PostMessageW(Some(handle), WM_CLOSE, WPARAM(0), LPARAM(0)) } {
                return Err(if e.code() == E_ACCESSDENIED {
                    blocked()
                } else {
                    e.message()
                });
            }
        }
    }
    Ok(())
}

fn blocked() -> String {
    "Windows does not let Pocketdesk touch a program run as administrator".to_string()
}

/// Bring `handle` to the front, or the dialog it waits for. Whether it came
/// is seen in the windows afterwards.
fn show(handle: HWND) {
    // SAFETY: window handles, any of which may be gone meanwhile, and one
    // INPUT that lives for the call.
    unsafe {
        if IsIconic(handle).as_bool() {
            let _ = ShowWindowAsync(handle, SW_RESTORE);
        }
        let popup = GetLastActivePopup(handle);
        let target = if !popup.is_invalid() && IsWindowVisible(popup).as_bool() {
            popup
        } else {
            handle
        };
        if SetForegroundWindow(target).as_bool() {
            return;
        }
        // Windows lets the program that sent the last input choose the
        // window in front: a pointer that moves by nothing is that input.
        let still = INPUT {
            r#type: INPUT_MOUSE,
            ..Default::default()
        };
        SendInput(&[still], std::mem::size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_open_window_s_id_is_taken() {
        for id in ["", "0x", "12", "0xzz", "0x0"] {
            assert!(handle_of(id).is_none(), "{id}");
        }
    }
}
