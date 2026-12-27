//! The program that reads and writes the clipboard on Linux (T2): Wayland's
//! `wl-paste`/`wl-copy`, else X11's `xclip` (Mint and other desktops still
//! start in X11).
//!
//! Only the command lines live here, so they are tested on every platform;
//! the server runs them.

use std::ffi::OsStr;

/// Which clipboard the desktop has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// `wl-clipboard`: `WAYLAND_DISPLAY` is set.
    Wayland,
    /// `xclip`: any other session (X11's `DISPLAY`), and GNOME's Wayland
    /// one where it is installed ([`Tool::from_env`]).
    X11,
}

/// What the choice is made from: this session's variables.
#[derive(Debug, Clone, Copy, Default)]
pub struct Session<'a> {
    pub wayland_display: Option<&'a OsStr>,
    pub display: Option<&'a OsStr>,
    /// `XDG_CURRENT_DESKTOP`.
    pub desktop: Option<&'a str>,
}

impl Session<'_> {
    fn wayland(&self) -> bool {
        self.wayland_display.is_some_and(|v| !v.is_empty())
    }

    fn x11(&self) -> bool {
        self.display.is_some_and(|v| !v.is_empty())
    }

    /// GNOME's Wayland session. It gives no program the clipboard but the
    /// one with the focus, so `wl-paste` and `wl-copy` open a window to
    /// take it: the owner's own window loses it for a moment at each read.
    /// GNOME keeps X11's clipboard the same as Wayland's both ways, and
    /// that one is read and watched with no window.
    fn gnome_wayland(&self) -> bool {
        self.wayland() && crate::streaming::gnome_unattended::is_gnome(self.desktop)
    }

    /// How the clipboard's changes are heard.
    pub fn watch(&self) -> Watch {
        if self.gnome_wayland() {
            if self.x11() { Watch::X11 } else { Watch::Never }
        } else if !self.wayland() && self.x11() {
            Watch::X11
        } else {
            Watch::WlPaste
        }
    }
}

/// How the clipboard's changes are heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watch {
    /// `wl-paste --watch`, or a read every tick where that cannot run.
    WlPaste,
    /// XFixes, on the X display (GNOME's Wayland session has one).
    X11,
    /// Not at all: GNOME with no X display, where each read on a timer
    /// would take the focus from the owner's window.
    Never,
}

/// The names of this session's variables, read once a call.
fn with_session<T>(f: impl FnOnce(Session) -> T) -> T {
    let wayland_display = std::env::var_os("WAYLAND_DISPLAY");
    let display = std::env::var_os("DISPLAY");
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    f(Session {
        wayland_display: wayland_display.as_deref(),
        display: display.as_deref(),
        desktop: desktop.as_deref(),
    })
}

/// How this session's clipboard changes are heard.
pub fn watch() -> Watch {
    with_session(|s| s.watch())
}

/// Whether `xclip` is installed.
fn has_xclip() -> bool {
    std::env::var_os("PATH").is_some_and(|path| runs_from(&path, "xclip"))
}

/// Whether one of the folders in `path` has a `program` that can be run.
fn runs_from(path: &OsStr, program: &str) -> bool {
    std::env::split_paths(path).any(|dir| {
        std::fs::metadata(dir.join(program)).is_ok_and(|file| {
            #[cfg(unix)]
            let runs = std::os::unix::fs::PermissionsExt::mode(&file.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let runs = true;
            file.is_file() && runs
        })
    })
}

/// A program and its arguments.
pub type Command = (&'static str, Vec<String>);

/// The text targets an X11 copy offers, best first: UTF-8 before Latin-1.
const X11_TEXT: [&str; 5] = [
    "UTF8_STRING",
    "text/plain;charset=utf-8",
    "text/plain",
    "STRING",
    "TEXT",
];

impl Tool {
    /// From the session's variables: X11 when there is an X display and no
    /// Wayland one, or on GNOME's Wayland session where `xclip` is
    /// installed ([`Session::gnome_wayland`]). With neither display (a
    /// server started from a unit or over ssh), Wayland, as before T2:
    /// `wl-paste` finds `wayland-0` by itself (T2 review).
    pub fn from_env(session: Session, has_xclip: impl FnOnce() -> bool) -> Self {
        if session.x11() && (!session.wayland() || (session.gnome_wayland() && has_xclip())) {
            Self::X11
        } else {
            Self::Wayland
        }
    }

    /// This session's.
    pub fn current() -> Self {
        with_session(|s| Self::from_env(s, has_xclip))
    }

    /// The types the clipboard's copy offers, one a line (X11's targets).
    pub fn list_types(self) -> Command {
        match self {
            Self::Wayland => ("wl-paste", args(&["--list-types"])),
            Self::X11 => (
                "xclip",
                args(&["-selection", "clipboard", "-o", "-t", "TARGETS"]),
            ),
        }
    }

    /// The copy's text, as offered among `types` ([`Self::list_types`]'s
    /// output), or `None` when it offers none. `wl-paste` picks the text
    /// type itself and adds no newline; `xclip` is told which target.
    pub fn read_text(self, types: &str) -> Option<Command> {
        let offered: Vec<&str> = types.lines().map(str::trim).collect();
        match self {
            // The types the server read as text before T2.
            Self::Wayland => offered
                .iter()
                .any(|t| {
                    ["text/plain", "UTF8_STRING", "TEXT", "STRING"]
                        .iter()
                        .any(|p| t.starts_with(p))
                })
                .then(|| ("wl-paste", args(&["--no-newline", "--type", "text"]))),
            Self::X11 => X11_TEXT
                .iter()
                .find(|t| offered.contains(t))
                .map(|t| self.read(t)),
        }
    }

    /// The copy as `mime` (an image's `image/png`).
    pub fn read(self, mime: &str) -> Command {
        match self {
            Self::Wayland => ("wl-paste", args(&["--type", mime])),
            Self::X11 => (
                "xclip",
                args(&["-selection", "clipboard", "-o", "-t", mime]),
            ),
        }
    }

    /// Put what is on the program's input on the clipboard, as `mime` when
    /// given (text otherwise: UTF-8, which an older `xclip` does not assume;
    /// T2 review). Both stay in the background to serve it.
    pub fn write(self, mime: Option<&str>) -> Command {
        let mut command = match self {
            Self::Wayland => ("wl-copy", Vec::new()),
            Self::X11 => ("xclip", args(&["-selection", "clipboard", "-i"])),
        };
        let mime = match (self, mime) {
            (Self::X11, None) => Some("UTF8_STRING"),
            (_, mime) => mime,
        };
        if let Some(mime) = mime {
            let flag = match self {
                Self::Wayland => "--type",
                Self::X11 => "-t",
            };
            command.1.extend(args(&[flag, mime]));
        }
        command
    }
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| a.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session<'a>(wayland: Option<&'a str>, x: Option<&'a str>, desktop: &'a str) -> Session<'a> {
        Session {
            wayland_display: wayland.map(OsStr::new),
            display: x.map(OsStr::new),
            desktop: Some(desktop),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_cannot_be_run_is_not_there() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pd-clip-tool-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("xclip");
        let path = std::env::join_paths(["/nowhere".into(), dir.clone()]).unwrap();
        assert!(!runs_from(&path, "xclip"), "no such file");
        std::fs::write(&file, "").unwrap();
        for (mode, runs) in [(0o600, false), (0o700, true)] {
            std::fs::set_permissions(&file, PermissionsExt::from_mode(mode)).unwrap();
            assert_eq!(runs_from(&path, "xclip"), runs, "{mode:o}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn x11_only_with_an_x_display_and_no_wayland_one() {
        let tool = |wayland, x| Tool::from_env(session(wayland, x, "sway"), || true);
        assert_eq!(tool(Some("wayland-0"), Some(":0")), Tool::Wayland);
        assert_eq!(tool(Some("wayland-0"), None), Tool::Wayland);
        assert_eq!(tool(None, Some(":0")), Tool::X11);
        assert_eq!(tool(Some(""), Some(":1")), Tool::X11);
        // Neither (a unit, ssh): as before, wl-paste finds wayland-0 itself.
        assert_eq!(tool(None, None), Tool::Wayland);
        assert_eq!(tool(None, Some("")), Tool::Wayland);
    }

    /// GNOME's `wl-paste` takes the focus from the owner's window: its X11
    /// side is used instead, and no timer reads where there is none.
    #[test]
    fn gnome_is_read_and_watched_on_its_x11_side() {
        let gnome = session(Some("wayland-0"), Some(":0"), "ubuntu:GNOME");
        assert_eq!(Tool::from_env(gnome, || true), Tool::X11);
        assert_eq!(gnome.watch(), Watch::X11);
        // No xclip: read with wl-paste, only when the copy changed.
        assert_eq!(Tool::from_env(gnome, || false), Tool::Wayland);
        // No X display.
        let bare = session(Some("wayland-0"), None, "GNOME");
        assert_eq!(Tool::from_env(bare, || true), Tool::Wayland);
        assert_eq!(bare.watch(), Watch::Never);
        // GNOME on X11, KDE and Sway, as before.
        assert_eq!(session(None, Some(":0"), "GNOME").watch(), Watch::X11);
        let kde = session(Some("wayland-0"), Some(":0"), "KDE");
        assert_eq!(Tool::from_env(kde, || true), Tool::Wayland);
        assert_eq!(kde.watch(), Watch::WlPaste);
        assert_eq!(session(None, None, "").watch(), Watch::WlPaste);
    }

    #[test]
    fn x11_reads_the_best_text_target_offered() {
        let utf8 = "TIMESTAMP\nTARGETS\nSTRING\nUTF8_STRING\ntext/plain\n";
        assert_eq!(
            Tool::X11.read_text(utf8),
            Some((
                "xclip",
                args(&["-selection", "clipboard", "-o", "-t", "UTF8_STRING"])
            ))
        );
        let latin = "TARGETS\nSTRING\n";
        assert_eq!(
            Tool::X11.read_text(latin).unwrap().1.last().unwrap(),
            "STRING"
        );
        assert_eq!(
            Tool::X11.read_text("TARGETS\nimage/png\n"),
            None,
            "an image"
        );
        assert_eq!(Tool::X11.read_text(""), None, "empty");
    }

    #[test]
    fn wayland_reads_text_as_it_did() {
        assert_eq!(
            Tool::Wayland.read_text("text/plain;charset=utf-8\n"),
            Some(("wl-paste", args(&["--no-newline", "--type", "text"])))
        );
        assert_eq!(Tool::Wayland.read_text("image/png\n"), None);
    }

    #[test]
    fn types_images_and_writes() {
        assert_eq!(Tool::Wayland.list_types().1, args(&["--list-types"]));
        assert_eq!(
            Tool::X11.list_types().1,
            args(&["-selection", "clipboard", "-o", "-t", "TARGETS"])
        );
        assert_eq!(
            Tool::X11.read("image/png").1,
            args(&["-selection", "clipboard", "-o", "-t", "image/png"])
        );
        assert_eq!(Tool::Wayland.write(None), ("wl-copy", Vec::new()));
        assert_eq!(
            Tool::Wayland.write(Some("image/png")).1,
            args(&["--type", "image/png"])
        );
        assert_eq!(
            Tool::X11.write(None),
            (
                "xclip",
                args(&["-selection", "clipboard", "-i", "-t", "UTF8_STRING"])
            )
        );
        assert_eq!(
            Tool::X11.write(Some("image/png")).1,
            args(&["-selection", "clipboard", "-i", "-t", "image/png"])
        );
    }
}
