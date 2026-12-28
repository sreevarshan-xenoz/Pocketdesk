//! The few OS services the server needs that differ between Linux and Windows,
//! behind one function each so shared code never names an OS API.
//!
//! Plugins with a whole OS-specific backend (privacy, audio control, …) keep
//! their own split; this module is for the small, cross-cutting helpers.

use std::time::Duration;

#[cfg(windows)]
pub(crate) mod app_volume_windows;
#[cfg(windows)]
pub(crate) mod audio_windows;
// Built everywhere so its conversions are tested on every OS; only Windows
// reads and writes DIBs.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod clip_image;
#[cfg(windows)]
pub(crate) mod clipboard_windows;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::system32;
#[cfg(all(windows, test))]
pub(crate) use windows::user_value;
#[cfg(windows)]
pub(crate) use windows::{
    delete_user_key, delete_user_key_if_empty, delete_user_value, install_exception_report,
    set_user_default_value, set_user_value,
};

/// One-time process setup, before anything enumerates monitors, windows or
/// injects input.
///
/// On Windows this declares per-monitor-v2 DPI awareness: without it the
/// process is handed DPI-virtualized coordinates, so monitor rects, window
/// bounds and absolute input all drift on any display not at 100% scale.
pub fn init_process() {
    #[cfg(windows)]
    windows::init_process();
}

/// Leave the console this process was started with, so a background server
/// launched at logon shows no window. No-op off Windows.
pub fn detach_console() {
    #[cfg(windows)]
    windows::detach_console();
}

/// Show a desktop notification. Blocking; returns whether one was shown, so
/// callers can fall back to the log (the PIN, for one, must reach the user
/// somehow).
///
/// Linux: `notify-send` as "Pocketdesk", expiring after `expire`. Windows: a
/// toast under the server's own AppUserModelID (registered per user on first
/// use; Windows keeps toasts in the Action Center rather than expiring them).
///
/// Tests show none: not on the desktop they run on, and on Windows a toast
/// needs COM held for the process ([`init_process`]), which a test's is not:
/// the tests crashed in CI (0xc0000005) some seconds after one was shown.
pub fn notify(summary: &str, body: &str, expire: Duration) -> bool {
    if cfg!(test) {
        return false;
    }
    #[cfg(windows)]
    {
        let _ = expire;
        windows::notify(summary, body)
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("notify-send")
            .args(notify_send_args(summary, body, expire))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

/// `notify-send`'s arguments for a notification. Notification servers read
/// the body as markup, and the text may be a stranger's (a phone's
/// notification, N5a): escaped, and after `--`, so a body like `--wait` is
/// not taken for an option. The summary is plain text by the specification,
/// and goes as written: escaped, GNOME showed "Ann &amp; Bob". The expiry is `--expire-time`: libnotify's
/// notify-send rejects `--expire` and shows nothing.
#[cfg_attr(windows, allow(dead_code))]
pub fn notify_send_args(summary: &str, body: &str, expire: Duration) -> Vec<String> {
    vec![
        "--app-name".to_string(),
        "Pocketdesk".to_string(),
        "--expire-time".to_string(),
        expire.as_millis().to_string(),
        "--".to_string(),
        summary.to_string(),
        markup_escaped(body),
    ]
}

/// `text` with the characters freedesktop notification markup gives meaning
/// to escaped, so it is shown as written (`<b>`, a link, `&` stay text).
#[cfg_attr(windows, allow(dead_code))]
pub fn markup_escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Show a phone's notification (N5a) as a toast tagged `tag`, so
/// [`remove_tagged`] can take it back (N5c). Windows only; Linux shows and
/// closes them over D-Bus in the notification plugin.
#[cfg(windows)]
pub fn notify_tagged(
    summary: &str,
    body: &str,
    tag: &str,
    answers: Option<&crate::toast_answers::Answerable>,
    app: Option<&str>,
    pictures: &crate::toast_answers::Pictures,
) -> bool {
    windows::notify_tagged(summary, body, tag, answers, app, pictures)
}

/// How long this computer has slept or hibernated in all since it started,
/// by the clock that counts then and the one that does not; nothing where
/// they cannot be read.
pub fn asleep() -> std::time::Duration {
    #[cfg(target_os = "linux")]
    {
        let read = |clock| {
            let mut at = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            // SAFETY: writes only to `at`.
            (unsafe { libc::clock_gettime(clock, &mut at) } == 0)
                .then(|| std::time::Duration::new(at.tv_sec as u64, at.tv_nsec as u32))
        };
        // The one that stands still first: read later, the other is no less.
        match (read(libc::CLOCK_MONOTONIC), read(libc::CLOCK_BOOTTIME)) {
            (Some(awake), Some(all)) => all.saturating_sub(awake),
            _ => std::time::Duration::ZERO,
        }
    }
    #[cfg(windows)]
    return windows::asleep();
    #[cfg(not(any(windows, target_os = "linux")))]
    std::time::Duration::ZERO
}

/// Show a toast that stays, with one `button` (its name and label), and run
/// `pressed` when it is; [`remove_choice`] takes it back. One at a time.
#[cfg(windows)]
pub fn notify_choice(
    summary: &str,
    body: &str,
    button: (&str, &str),
    pressed: impl FnOnce() + Send + 'static,
) -> bool {
    !cfg!(test) && windows::notify_choice(summary, body, button, pressed)
}

/// Whether [`notify_choice`] can show one: Pocketdesk's notifications are not
/// turned off in Windows' settings.
#[cfg(windows)]
pub fn shows_choice() -> bool {
    !cfg!(test) && windows::shows_choice()
}

/// Take back the toast [`notify_choice`] showed.
#[cfg(windows)]
pub fn remove_choice() {
    windows::remove_choice();
}

/// Take back the toast [`notify_tagged`] showed with `tag`.
#[cfg(windows)]
pub fn remove_tagged(tag: &str) {
    windows::remove_tagged(tag)
}

/// Why the server is shutting down.
pub type ShutdownReason = &'static str;

/// Every way this OS can ask a running server to stop, as one channel.
///
/// Call once, at startup, and keep the receiver: it is fed by Ctrl-C on every
/// OS, by SIGTERM on Unix, and on Windows by the named event [`request_stop`]
/// signals (Windows has no SIGTERM for `pocketdesk stop` to send).
pub fn shutdown_requests() -> tokio::sync::mpsc::Receiver<ShutdownReason> {
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let ctrl_c = tx.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            let _ = ctrl_c.send("Ctrl-C").await;
        }
    });
    #[cfg(windows)]
    windows::listen_for_stop_event(tx);
    // `pocketdesk stop` sends SIGTERM; without a handler the default action
    // killed the server before its PID-file guard could run.
    #[cfg(unix)]
    tokio::spawn(async move {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                if term.recv().await.is_some() {
                    let _ = tx.send("SIGTERM").await;
                }
            }
            Err(e) => tracing::warn!("cannot listen for SIGTERM: {e}"),
        }
    });
    rx
}

/// Terminate the server running as `pid` when it cannot be asked: Windows
/// only, and only if `pid` really is this program. `Ok(false)` means refused.
#[cfg(windows)]
pub fn force_stop(pid: u32) -> std::io::Result<bool> {
    windows::force_stop(pid)
}

/// Wait at most `within` for process `pid` to end; `true` once it has.
/// A stopped server's PID file goes as its loop ends, a moment before the
/// process does, and only then are its ports and (on Windows) its
/// executable free. Elsewhere than on the two the PID file answers
/// alone.
pub fn wait_for_exit(pid: u32, within: std::time::Duration) -> bool {
    #[cfg(windows)]
    {
        windows::wait_for_exit(pid, within)
    }
    #[cfg(target_os = "linux")]
    {
        wait_for_exit_linux(pid, within)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (pid, within);
        true
    }
}

/// Through a pidfd, which tells once every thread of the process has ended
/// (a parent that has not read its end yet does not matter). A kernel
/// without them (before 5.3) leaves the answer to the PID file, as before.
#[cfg(target_os = "linux")]
fn wait_for_exit_linux(pid: u32, within: std::time::Duration) -> bool {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return true;
    };
    // SAFETY: pidfd_open takes a pid and flags, and returns a new
    // descriptor or -1.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    let Ok(fd) = i32::try_from(fd) else {
        return true;
    };
    if fd < 0 {
        // No such process: gone already.
        return true;
    }
    // SAFETY: `fd` was just made and nothing else holds it.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let deadline = std::time::Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let mut asked = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let millis = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one pollfd, alive for the call.
        match unsafe { libc::poll(&mut asked, 1, millis) } {
            0 => return false,
            n if n > 0 => return true,
            _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
            _ => return true,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod exit_tests {
    use super::wait_for_exit;
    use std::time::Duration;

    #[test]
    fn a_running_process_is_waited_for_and_an_ended_one_is_gone() {
        let mut child = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let pid = child.id();
        let running = wait_for_exit(pid, Duration::from_millis(50));
        child.kill().unwrap();
        // Not waited on by its parent yet, and gone all the same.
        let ended = wait_for_exit(pid, Duration::from_secs(10));
        child.wait().unwrap();
        assert!(!running, "a running process was said to be gone");
        assert!(ended, "an ended process was not seen");
        assert!(wait_for_exit(pid, Duration::ZERO), "no such process");
    }
}

/// Ask the server running as `pid` to shut down gracefully. Returns `false`
/// when no graceful path exists, so the caller can fall back to force.
pub async fn request_stop(pid: u32) -> std::io::Result<bool> {
    #[cfg(windows)]
    {
        Ok(windows::signal_stop_event(pid))
    }
    #[cfg(not(windows))]
    {
        let status = tokio::process::Command::new("kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .status()
            .await?;
        Ok(status.success())
    }
}

#[cfg(test)]
mod markup_tests {
    /// libnotify's notify-send (0.8 on Ubuntu 24.04) knows `--expire-time`
    /// and rejects `--expire`, which made every Linux notification fail.
    #[test]
    fn notify_send_is_given_options_it_knows() {
        let args =
            super::notify_send_args("Ann & Bob", "--wait <b>", std::time::Duration::from_secs(8));
        assert_eq!(
            args,
            [
                "--app-name",
                "Pocketdesk",
                "--expire-time",
                "8000",
                "--",
                // Plain text, as the specification has it.
                "Ann & Bob",
                "--wait &lt;b&gt;"
            ]
        );
    }

    #[test]
    fn markup_in_a_notification_is_shown_as_text() {
        assert_eq!(
            super::markup_escaped("<a href=\"x\">pay</a> & <b>now</b>"),
            "&lt;a href=\"x\"&gt;pay&lt;/a&gt; &amp; &lt;b&gt;now&lt;/b&gt;"
        );
    }
}
