//! Windows' processes.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, FILETIME, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Security::{
    GetLengthSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::System::Threading::{
    GetProcessTimes, IsProcessCritical, OpenProcess, OpenProcessToken, PROCESS_ACCESS_RIGHTS,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsHungAppWindow, IsWindowVisible,
    PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PWSTR};

use super::Process;

/// An open process, closed with this.
struct Open(HANDLE);

impl Open {
    fn new(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Option<Self> {
        // SAFETY: a number and rights; the handle is this one's to close.
        unsafe { OpenProcess(rights, false, pid) }.ok().map(Self)
    }

    /// When it started and the CPU time it has had, in 100 ns.
    fn times(&self) -> Option<(u64, u64)> {
        let mut times = [FILETIME::default(); 4];
        let [made, ended, kernel, user] = &mut times;
        // SAFETY: an open handle, and four times that outlive the call.
        unsafe { GetProcessTimes(self.0, made, ended, kernel, user) }.ok()?;
        let of = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        let [made, _, kernel, user] = &times;
        Some((of(made), of(kernel) + of(user)))
    }

    fn path(&self) -> Option<String> {
        let mut name = [0u16; 1024];
        let mut length = name.len() as u32;
        // SAFETY: an open handle, and a buffer of the length it is told.
        unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(name.as_mut_ptr()),
                &mut length,
            )
        }
        .ok()?;
        Some(String::from_utf16_lossy(&name[..length as usize]))
    }

    /// The memory that is its own, or where that is not told what it has in
    /// use.
    fn memory(&self) -> u64 {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let to = (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>();
        // SAFETY: an open handle, and a block of the size it is told.
        let read = unsafe { K32GetProcessMemoryInfo(self.0, to, size) };
        match (read.as_bool(), counters.PrivateUsage) {
            (false, _) => 0,
            (true, 0) => counters.WorkingSetSize as u64,
            (true, own) => own as u64,
        }
    }

    /// The user it runs as: their security id's bytes.
    fn user(&self) -> Option<Vec<u8>> {
        let mut token = HANDLE::default();
        // SAFETY: an open handle; the token is closed by `Open`.
        unsafe { OpenProcessToken(self.0, TOKEN_QUERY, &mut token) }.ok()?;
        let token = Open(token);
        let mut size = 0;
        // SAFETY: asked for the size alone.
        let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut size) };
        if (size as usize) < size_of::<TOKEN_USER>() {
            return None;
        }
        // Numbers of eight bytes, so that it lies as TOKEN_USER must.
        let mut said = vec![0u64; (size as usize).div_ceil(8)];
        let to = said.as_mut_ptr().cast();
        // SAFETY: a buffer of at least the size it is told.
        unsafe { GetTokenInformation(token.0, TokenUser, Some(to), size, &mut size) }.ok()?;
        // SAFETY: filled with a TOKEN_USER above, whose id lies in the same
        // buffer, as long as it says.
        unsafe {
            let id = (*said.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            let length = GetLengthSid(id) as usize;
            Some(std::slice::from_raw_parts(id.0.cast::<u8>(), length).to_vec())
        }
    }

    /// Windows stops when it ends.
    fn critical(&self) -> bool {
        let mut critical = BOOL(0);
        // SAFETY: an open handle; the answer outlives the call.
        let asked = unsafe { IsProcessCritical(self.0, &mut critical) };
        asked.is_err() || critical.as_bool()
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened by `new`, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The windows a person sees as a program's own, by process, and whether
/// one of them does not respond.
fn windows_by_process() -> HashMap<u32, (Vec<HWND>, bool)> {
    unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the list passed below, alive for the whole call.
        let all = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        all.push(window);
        BOOL(1)
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `collect` as Windows asks, and the list it is given.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
    let mut by: HashMap<u32, (Vec<HWND>, bool)> = HashMap::new();
    for window in all {
        // SAFETY: questions about a window, which may be gone meanwhile.
        unsafe {
            let owned = GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
            if !IsWindowVisible(window).as_bool() || owned {
                continue;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            let its = by.entry(pid).or_default();
            its.0.push(window);
            its.1 |= IsHungAppWindow(window).as_bool();
        }
    }
    by
}

/// Each process' number, parent and file name.
fn snapshot() -> Vec<(u32, u32, String)> {
    // SAFETY: no pointers; the handle is closed by `Open`.
    let Ok(taken) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let taken = Open(taken);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut all = Vec::new();
    // SAFETY: an open snapshot, and an entry of the size it says.
    let mut more = unsafe { Process32FirstW(taken.0, &mut entry) };
    while more.is_ok() {
        let end = entry.szExeFile.iter().position(|c| *c == 0);
        let file = String::from_utf16_lossy(&entry.szExeFile[..end.unwrap_or(0)]);
        all.push((entry.th32ProcessID, entry.th32ParentProcessID, file));
        // SAFETY: as above.
        more = unsafe { Process32NextW(taken.0, &mut entry) };
    }
    all
}

fn session_of(pid: u32) -> Option<u32> {
    let mut session = 0;
    // SAFETY: a number, and an answer that outlives the call.
    unsafe { ProcessIdToSessionId(pid, &mut session) }.ok()?;
    Some(session)
}

/// Windows' own folder, in lower case, with a separator at its end.
fn windows_folder() -> String {
    let mut path = [0u16; 260];
    // SAFETY: a buffer whose length the call takes from it.
    let length = unsafe { GetWindowsDirectoryW(Some(&mut path)) } as usize;
    let path = String::from_utf16_lossy(&path[..length.min(path.len())]);
    format!("{}\\", path.trim_end_matches('\\')).to_lowercase()
}

/// Whether a program in Windows' own folder may be ended: only what a
/// person opened there (Notepad), which has a window.
fn may_end_windows_own(path: &str, folder: &str, has_window: bool) -> bool {
    let path = path.to_lowercase();
    !path.starts_with(folder) || (has_window && !path.starts_with(&format!("{folder}systemapps\\")))
}

/// `own` and what it was started by, up to the first: a terminal this server
/// runs in would end it. A parent's number may be another's since, one that
/// `started` later.
fn line(own: u32, parents: &HashMap<u32, u32>, started: fn(u32) -> Option<u64>) -> HashSet<u32> {
    let mut line = HashSet::from([own]);
    let mut at = own;
    while let Some(up) = parents.get(&at).copied()
        && let (Some(before), Some(after)) = (started(up), started(at))
        && before <= after
        && line.insert(up)
    {
        at = up;
    }
    line
}

fn started(pid: u32) -> Option<u64> {
    let open = Open::new(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    Some(open.times()?.0)
}

/// This user's processes of this session that may be ended: not the
/// desktop's, not Pocketdesk's nor what it runs for itself, not what started
/// it, and none that Windows needs or does not let this user end.
pub(super) fn processes() -> Vec<Process> {
    let own = std::process::id();
    let user = Open::new(own, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|open| open.user());
    let (Some(session), Some(user)) = (session_of(own), user) else {
        return Vec::new();
    };
    let all = snapshot();
    let parents = all.iter().map(|(pid, parent, _)| (*pid, *parent)).collect();
    let line = line(own, &parents, started);
    let ours: HashSet<u32> = all
        .iter()
        .filter(|(_, _, file)| file.to_lowercase().starts_with("pocketdesk"))
        .map(|(pid, _, _)| *pid)
        .chain([own])
        .collect();
    let windows = windows_by_process();
    let folder = windows_folder();
    let may = all
        .into_iter()
        .filter(|(pid, parent, file)| {
            let name = &super::plain(file);
            *pid > 4
                && !ours.contains(pid)
                && !line.contains(pid)
                && !super::is_for_slides(*pid, *parent)
                && !(ours.contains(parent) && super::is_a_helper(name))
                && !super::is_the_desktops(name)
                && session_of(*pid) == Some(session)
        })
        .filter_map(|(pid, parent, _)| {
            let process = Open::new(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION)?;
            let (started, cpu) = process.times()?;
            let path = process.path()?;
            let its = windows.get(&pid);
            // One that may do all could end other users' programs too.
            if process.user().as_ref() != Some(&user)
                || process.critical()
                || !may_end_windows_own(&path, &folder, its.is_some())
            {
                return None;
            }
            Some(Process {
                pid,
                parent,
                started,
                runs: runs(path, pid),
                cpu: Duration::from_nanos(cpu.saturating_mul(100)),
                memory: process.memory(),
                stuck: its.is_some_and(|(_, stuck)| *stuck),
            })
        })
        .collect();
    // One whose program may not be ended may not either.
    let mut may = super::joined(may, serves);
    may.retain(|p| !is_the_web_view(p));
    may
}

/// What a process of the program at `path` runs: for what runs others
/// (Python, Java) that very process, since what it runs is not told.
fn runs(path: String, pid: u32) -> String {
    const RUNNERS: &[&str] = &[
        "cscript",
        "electron",
        "java",
        "javaw",
        "node",
        "perl",
        "powershell",
        "pwsh",
        "py",
        "python",
        "pythonw",
        "pyw",
        "ruby",
        "rubyw",
        "wscript",
    ];
    if RUNNERS.contains(&super::plain(file_of(&path)).as_str()) {
        format!("{path}\0{pid}")
    } else {
        path
    }
}

/// The path in what [`runs`] says, and its file's name.
fn path_of(runs: &str) -> &str {
    runs.split('\0').next().unwrap_or(runs)
}

fn file_of(runs: &str) -> &str {
    let path = path_of(runs);
    path.rsplit('\\').next().unwrap_or(path)
}

/// Whether `child` is more of its parent: Edge's engine, one of Electron's
/// own processes, or the Python that a virtual environment's stands for. One
/// Python begun by another is else a program of its own.
fn serves(child: &Process, parent: &Process) -> bool {
    let (file, of) = (file_of(&child.runs), path_of(&parent.runs));
    let same_file = file.eq_ignore_ascii_case(file_of(of));
    let same_path = path_of(&child.runs).eq_ignore_ascii_case(of);
    let electron = super::plain(file) == "electron" && same_path;
    let folder = of.rsplit('\\').nth(1).unwrap_or_default();
    let stands_for = same_file && !same_path && folder.eq_ignore_ascii_case("scripts");
    is_the_web_view(child) || electron || stands_for
}

/// Edge's engine, which many programs show their pages with.
fn is_the_web_view(process: &Process) -> bool {
    file_of(&process.runs).eq_ignore_ascii_case("msedgewebview2.exe")
}

/// What to call the program that `runs`: what its file says it is, or its
/// file's name; with the number of one that runs others, to tell it by.
pub(super) fn name(runs: &str) -> String {
    let name = crate::platform::app_volume_windows::name_of(path_of(runs))
        .and_then(|name| crate::audio_control::shown(&name))
        .unwrap_or_else(|| "A program".to_string());
    match runs.split_once('\0') {
        Some((_, pid)) => format!("{name} ({pid})"),
        None => name,
    }
}

/// `process`, open with `rights`, if its number is still its own.
fn open(process: &Process, rights: PROCESS_ACCESS_RIGHTS) -> Option<Open> {
    let open = Open::new(process.pid, rights | PROCESS_QUERY_LIMITED_INFORMATION)?;
    (open.times()?.0 == process.started).then_some(open)
}

pub(super) fn runs_still(process: &Process) -> bool {
    // One that has ended keeps its number while somebody has it open.
    open(process, PROCESS_SYNCHRONIZE)
        // SAFETY: an open handle, not waited for.
        .is_some_and(|open| unsafe { WaitForSingleObject(open.0, 0) } != WAIT_OBJECT_0)
}

/// Close each of their windows, as its own cross does. One without a window
/// cannot be asked.
pub(super) fn ask_to_close(heads: &[&Process]) {
    let windows = windows_by_process();
    for process in heads.iter().filter(|p| runs_still(p)) {
        for window in windows.get(&process.pid).into_iter().flat_map(|w| &w.0) {
            // SAFETY: a message with no pointers, to a window that may be gone.
            let _ = unsafe { PostMessageW(Some(*window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub(super) fn kill(process: &Process) {
    if let Some(open) = open(process, PROCESS_TERMINATE) {
        // SAFETY: an open handle of the very process.
        let _ = unsafe { TerminateProcess(open.0, 1) };
    }
}

#[cfg(test)]
mod tests {
    use super::super::is_the_desktops;
    use super::*;

    #[test]
    fn windows_own_programs_are_left_out_unless_a_person_opened_them() {
        let folder = "c:\\windows\\";
        let may = |path: &str, window| may_end_windows_own(path, folder, window);
        assert!(may("C:\\Program Files\\App\\app.exe", false));
        assert!(may("C:\\Windows\\System32\\notepad.exe", true));
        assert!(!may("C:\\Windows\\System32\\spoolsv.exe", false));
        assert!(!may("C:\\Windows\\SystemApps\\Shell\\shell.exe", true));
        assert!(may("C:\\WindowsGames\\game.exe", false));
    }

    #[test]
    fn what_started_this_server_is_no_program_to_end() {
        let parents = HashMap::from([(9, 8), (8, 7), (7, 6), (6, 5)]);
        // 6 was the number of another when 7 started.
        let of = |pid: u32| {
            let all = [(9, 90), (8, 80), (7, 70), (6, 75), (5, 1)];
            all.into_iter().find(|(p, _)| *p == pid).map(|(_, at)| at)
        };
        assert_eq!(line(9, &parents, of), HashSet::from([9, 8, 7]));
        assert_eq!(line(5, &parents, of), HashSet::from([5]));
    }

    #[test]
    fn a_process_of_this_user_s_says_so() {
        let of = |pid| {
            Open::new(pid, PROCESS_QUERY_LIMITED_INFORMATION)
                .unwrap()
                .user()
        };
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 20 127.0.0.1 >nul"])
            .spawn()
            .unwrap();
        let (mine, its) = (of(std::process::id()), of(child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(mine.as_ref().is_some_and(|id| id.len() >= 8));
        assert_eq!(mine, its);
    }

    #[test]
    fn what_runs_others_is_one_program_for_each_tree() {
        let of = |pid, parent, path: &str| Process {
            pid,
            parent,
            started: 1,
            runs: runs(path.into(), pid),
            cpu: Duration::ZERO,
            memory: 0,
            stuck: false,
        };
        let (venv, python) = ("C:\\me\\Scripts\\python.exe", "C:\\Python\\Python.exe");
        let all = vec![
            of(10, 1, venv),
            of(11, 10, python),
            of(20, 1, python),
            of(30, 20, "C:\\me\\tool.exe"),
            of(31, 20, "C:\\Edge\\msedgewebview2.exe"),
            // Begun by another script, and no part of it.
            of(40, 20, python),
            of(41, 10, venv),
            of(50, 1, "C:\\dev\\electron.exe"),
            of(51, 50, "C:\\dev\\electron.exe"),
        ];
        let runs: Vec<String> = super::super::joined(all, serves)
            .into_iter()
            .map(|p| p.runs)
            .collect();
        let by = |path: &str, pid: u32| format!("{path}\0{pid}");
        let (first, second) = (by(venv, 10), by(python, 20));
        let (third, fourth) = (by(python, 40), by(venv, 41));
        let app = by("C:\\dev\\electron.exe", 50);
        let tool = "C:\\me\\tool.exe".to_string();
        let said = [
            &first, &first, &second, &tool, &second, &third, &fourth, &app, &app,
        ];
        assert_eq!(runs.iter().collect::<Vec<_>>(), said);
    }

    #[test]
    fn neither_this_test_nor_the_desktop_is_listed() {
        let own = std::process::id();
        for process in processes() {
            assert_ne!(process.pid, own);
            let file = file_of(&process.runs);
            assert!(!is_the_desktops(&super::super::plain(file)), "{file}");
        }
    }

    /// A process of this test's own, known by its start time, and ended.
    #[test]
    fn only_the_very_process_is_ended() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 60 127.0.0.1 >nul"])
            .spawn()
            .unwrap();
        let rights = PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
        let open = Open::new(child.id(), rights).unwrap();
        // One only just started has none yet.
        let has_some = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            open.memory() > 0
        });
        assert!(has_some, "its memory is told with these rights");
        let started = open.times().unwrap().0;
        drop(open);
        let mut process = Process {
            pid: child.id(),
            parent: 0,
            started: started + 1,
            runs: String::new(),
            cpu: Duration::ZERO,
            memory: 0,
            stuck: false,
        };
        assert!(!runs_still(&process));
        kill(&process);
        std::thread::sleep(Duration::from_millis(200));
        assert!(child.try_wait().unwrap().is_none(), "left alone");
        process.started = started;
        assert!(runs_still(&process));
        kill(&process);
        child.wait().unwrap();
        assert!(!runs_still(&process));
    }
}
