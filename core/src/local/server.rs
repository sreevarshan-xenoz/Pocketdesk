//! Is the server running? `<state>/server.pid` names its process; a pid file
//! left by a crash names a dead (or reused) pid, so the process is checked.

use std::path::Path;

use super::paths::PID_FILE;

/// The pid recorded in `<state_dir>/server.pid`, if any.
pub fn server_pid(state_dir: &Path) -> Option<u32> {
    std::fs::read_to_string(state_dir.join(PID_FILE))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// What Linux adds to the path of a running program whose file was replaced
/// or removed (`/proc/<pid>/exe`, and so `current_exe`).
#[cfg(target_os = "linux")]
const DELETED: &str = " (deleted)";

/// The path a running program was started from, without the mark Linux adds
/// once an update has put a new file in its place. A file whose own name
/// ends in the mark keeps it.
#[cfg(target_os = "linux")]
fn unmarked(exe: std::path::PathBuf) -> std::path::PathBuf {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    match exe.as_os_str().as_bytes().strip_suffix(DELETED.as_bytes()) {
        Some(path) if !exe.exists() => std::ffi::OsString::from_vec(path.to_vec()).into(),
        _ => exe,
    }
}

/// This program's path, to name in a file or start again: `current_exe`,
/// which on Linux names no file once an update has replaced it.
pub fn own_exe() -> std::io::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    let exe = unmarked(exe);
    Ok(exe)
}

/// Whether the server is running: the pid file names a live process whose
/// executable is `pocketdesk`, also after an update has replaced its file. On an OS where the image cannot be read, the
/// pid file alone answers.
pub fn is_running(state_dir: &Path) -> bool {
    server_pid(state_dir).is_some_and(process_is_server)
}

/// The names the server runs under: the `pocketdesk` command and its short
/// form `pd`. The desktop app (`pocketdesk-app`) is not one of them.
pub const SERVER_PROGRAMS: [&str; 2] = ["pocketdesk", "pd"];

/// Whether an executable's file name is the server's, with or without
/// `.exe`, in any case.
pub fn is_server_image(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    SERVER_PROGRAMS.contains(&stem)
}

#[cfg(windows)]
fn process_is_server(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let named = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    let _ = unsafe { CloseHandle(handle) };
    if named.is_err() {
        return false;
    }
    let image = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&image)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(is_server_image)
}

#[cfg(target_os = "linux")]
fn process_is_server(pid: u32) -> bool {
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .map(unmarked)
        .and_then(|exe| exe.file_name()?.to_str().map(is_server_image))
        .unwrap_or(false)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn process_is_server(_pid: u32) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::paths::PID_FILE;

    #[test]
    fn the_server_runs_as_pocketdesk_or_pd_and_nothing_else() {
        for name in [
            "pocketdesk",
            "pocketdesk.exe",
            "POCKETDESK.EXE",
            "pd",
            "pd.exe",
            "PD.EXE",
        ] {
            assert!(is_server_image(name), "{name}");
        }
        for name in [
            "pocketdesk-app",
            "pocketdesk-app.exe",
            "pdf.exe",
            "explorer.exe",
            "",
        ] {
            assert!(!is_server_image(name), "{name}");
        }
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-srv-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_pid_file_naming_no_live_process_is_not_running() {
        let dir = temp_dir("dead");
        std::fs::write(dir.join(PID_FILE), "4294967").unwrap();
        assert_eq!(server_pid(&dir), Some(4294967));
        assert!(!is_running(&dir));
    }

    #[test]
    fn a_live_process_that_is_not_the_server_is_not_running() {
        // This test binary is alive, but it is not `pocketdesk`: a reused pid.
        let dir = temp_dir("reused");
        std::fs::write(dir.join(PID_FILE), std::process::id().to_string()).unwrap();
        assert!(!is_running(&dir));
    }

    /// An update replaces the program while the server runs: Linux then
    /// names it "pocketdesk (deleted)". Read as another program, the server
    /// looked stopped and a second one started beside it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_server_whose_program_was_replaced_is_still_running() {
        let dir = temp_dir("replaced");
        let program = dir.join("pocketdesk");
        // A program that waits, under the server's name: the shell, since
        // Ubuntu 26.04's `sleep` refuses to run under another. Copied by
        // another process, so none of ours holds it open for writing as it
        // starts.
        let put = || {
            let done = std::process::Command::new("cp")
                .args(["/bin/sh".as_ref(), program.as_os_str()])
                .status();
            assert!(done.unwrap().success());
        };
        put();
        let mut child = std::process::Command::new(&program)
            .args(["-c", "read line"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::fs::write(dir.join(PID_FILE), child.id().to_string()).unwrap();
        let before = is_running(&dir);
        std::fs::remove_file(&program).unwrap();
        let removed = is_running(&dir);
        put();
        let replaced = is_running(&dir);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!((before, removed, replaced), (true, true, true));
        assert!(!is_running(&dir), "ended");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_mark_of_a_replaced_program_is_taken_off() {
        let dir = temp_dir("mark");
        let named = dir.join("pocketdesk (deleted)");
        assert_eq!(unmarked(named.clone()), dir.join("pocketdesk"));
        assert_eq!(unmarked(dir.join("pocketdesk")), dir.join("pocketdesk"));
        // A file really called that.
        std::fs::write(&named, "").unwrap();
        assert_eq!(unmarked(named.clone()), named);
    }

    #[test]
    fn no_pid_file_is_not_running() {
        let dir = temp_dir("none");
        assert_eq!(server_pid(&dir), None);
        assert!(!is_running(&dir));
    }
}
