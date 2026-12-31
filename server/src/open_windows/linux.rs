//! The windows of Hyprland and Sway, over their own sockets. Other Linux
//! desktops do not tell a program of their windows (GNOME), or only a script
//! loaded into them (KDE Plasma).

use super::{Act, OpenWindow, Trouble};
use crate::hyprland::HyprlandIpc;
use crate::sway_tree::{self, SwayWindow};

/// Neither has a window put away: their windows have places instead.
pub(super) const CAN: &[Act] = &[Act::Show, Act::Close];

fn failed(e: impl std::fmt::Display) -> Trouble {
    Trouble::Failed(format!("the desktop did not answer: {e}"))
}

pub(super) fn windows() -> Result<Vec<OpenWindow>, Trouble> {
    if let Ok(ipc) = HyprlandIpc::from_env() {
        let all = ipc.request_blocking("j/clients").map_err(failed)?;
        let active = ipc.request_blocking("j/activewindow").map_err(failed)?;
        return of_hyprland(&all, &active).map_err(failed);
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        let tree = sway_tree::tree().map_err(failed)?;
        return Ok(of_sway(sway_tree::windows(&tree)));
    }
    Err(Trouble::Unsupported)
}

/// A window in Hyprland's `j/clients`.
#[derive(serde::Deserialize)]
struct Client {
    address: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    class: String,
    #[serde(default)]
    mapped: bool,
    /// How many windows had the keyboard since: the one in front is 0.
    #[serde(default, rename = "focusHistoryID")]
    since: i64,
}

/// Hyprland's windows, the ones used last first.
fn of_hyprland(all: &str, active: &str) -> serde_json::Result<Vec<OpenWindow>> {
    let mut clients: Vec<Client> = serde_json::from_str(all)?;
    // `{}` when none has the keyboard.
    let active = serde_json::from_str::<serde_json::Value>(active)
        .ok()
        .and_then(|w| w["address"].as_str().map(str::to_string));
    clients.retain(|c| c.mapped && is_address(&c.address));
    clients.sort_by_key(|c| if c.since < 0 { i64::MAX } else { c.since });
    Ok(clients
        .into_iter()
        .map(|c| OpenWindow {
            front: active.as_ref() == Some(&c.address),
            title: titled(c.title, &c.class),
            id: c.address,
            program: c.class,
            minimized: false,
        })
        .collect())
}

fn of_sway(windows: Vec<SwayWindow>) -> Vec<OpenWindow> {
    windows
        .into_iter()
        .map(|w| OpenWindow {
            id: w.id.to_string(),
            title: titled(w.title, &w.class),
            program: w.class,
            minimized: false,
            front: w.focused,
        })
        .collect()
}

/// A window without a title goes by its program's name.
fn titled(title: String, class: &str) -> String {
    if title.trim().is_empty() {
        class.to_string()
    } else {
        title
    }
}

/// Whether `text` is a window's address as Hyprland writes one: it goes into
/// a line of Lua.
fn is_address(text: &str) -> bool {
    text.strip_prefix("0x")
        .is_some_and(|hex| !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

pub(super) fn act(act: Act, window: &OpenWindow) -> Result<(), String> {
    let said = |e: std::io::Error| e.to_string();
    if let Ok(ipc) = HyprlandIpc::from_env() {
        let [lua, older] = to_hyprland(act, &window.id).ok_or("that is not a window")?;
        let answer = ipc.request_blocking(&lua).map_err(said)?;
        if answer.trim() == "ok" {
            return Ok(());
        }
        // Before 0.55 there is no Lua, and the socket's own words work.
        let answer = ipc.request_blocking(&older).map_err(said)?;
        return match answer.trim() {
            "ok" => Ok(()),
            other => Err(format!(
                "Hyprland refused: {}",
                other.chars().take(120).collect::<String>()
            )),
        };
    }
    let command = to_sway(act, &window.id).ok_or("that is not a window")?;
    crate::virtual_screen::run(&command).map_err(said)
}

/// What Hyprland is asked: in Lua (0.55 on), and as it was before.
fn to_hyprland(act: Act, address: &str) -> Option<[String; 2]> {
    if !is_address(address) {
        return None;
    }
    let (lua, older) = match act {
        Act::Show => ("focus", "focuswindow"),
        Act::Close => ("window.close", "closewindow"),
        Act::Minimize => return None,
    };
    Some([
        format!("eval hl.dispatch(hl.dsp.{lua}({{ window = \"address:{address}\" }}))"),
        format!("dispatch {older} address:{address}"),
    ])
}

fn to_sway(act: Act, id: &str) -> Option<String> {
    let id: i64 = id.parse().ok()?;
    match act {
        Act::Show => Some(format!("[con_id={id}] focus")),
        // Sway's kill asks the window to close.
        Act::Close => Some(format!("[con_id={id}] kill")),
        Act::Minimize => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyprland_s_windows_come_the_last_used_first() {
        let all = r#"[
            {"address": "0xa1", "title": "Notes", "class": "gedit", "mapped": true, "focusHistoryID": 1},
            {"address": "0xb2", "title": "", "class": "kitty", "mapped": true, "focusHistoryID": 0},
            {"address": "0xc3", "title": "new", "class": "x", "mapped": true, "focusHistoryID": -1},
            {"address": "0xd4", "title": "gone", "class": "y", "mapped": false, "focusHistoryID": 2},
            {"address": "nonsense\" })", "title": "bad", "class": "z", "mapped": true}
        ]"#;
        let windows = of_hyprland(all, r#"{"address": "0xb2"}"#).unwrap();
        let ids: Vec<_> = windows.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["0xb2", "0xa1", "0xc3"]);
        assert_eq!(windows[0].title, "kitty", "named by its program");
        assert!(windows[0].front && !windows[1].front);
        assert!(!of_hyprland(all, "{}").unwrap()[0].front);
        assert!(of_hyprland("no", "{}").is_err());
    }

    #[test]
    fn hyprland_is_asked_by_address_alone() {
        let [lua, older] = to_hyprland(Act::Show, "0x560a77").unwrap();
        assert_eq!(
            lua,
            r#"eval hl.dispatch(hl.dsp.focus({ window = "address:0x560a77" }))"#
        );
        assert_eq!(older, "dispatch focuswindow address:0x560a77");
        let [lua, older] = to_hyprland(Act::Close, "0x560a77").unwrap();
        assert_eq!(
            lua,
            r#"eval hl.dispatch(hl.dsp.window.close({ window = "address:0x560a77" }))"#
        );
        assert_eq!(older, "dispatch closewindow address:0x560a77");
        for bad in ["", "0x", "12", "0x1\" })) os.execute(\"x", "0x1 ; exit"] {
            assert!(to_hyprland(Act::Close, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn sway_is_asked_by_number_alone() {
        assert_eq!(to_sway(Act::Show, "12").unwrap(), "[con_id=12] focus");
        assert_eq!(to_sway(Act::Close, "12").unwrap(), "[con_id=12] kill");
        assert!(to_sway(Act::Close, "12] exit").is_none());
        assert!(to_sway(Act::Minimize, "12").is_none());
    }
}
