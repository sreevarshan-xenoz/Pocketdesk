//! Linux's processes, from `/proc`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use super::Process;

/// One process as `/proc` tells of it.
struct Seen {
    process: Process,
    uid: u32,
    /// Its executable's file name, as [`super::plain`] has it.
    file: String,
}

impl Seen {
    /// Its file's name, and that of the script it runs.
    fn names(&self) -> Vec<String> {
        let script = self.process.runs.split('\0').nth(1).map(file_of);
        let names = script.into_iter().filter(|s| !s.is_empty());
        names.map(super::plain).chain([self.file.clone()]).collect()
    }
}

/// The user's own processes that may be ended: not the desktop's, not
/// Pocketdesk's nor what it runs for itself, not what started it, and no
/// shell at a prompt (its end closes the terminal with all in it).
pub(super) fn processes() -> Vec<Process> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let all: Vec<Seen> = entries
        .flatten()
        .filter_map(|entry| seen(entry.file_name().to_str()?.parse().ok()?))
        .filter(|s| !super::is_for_slides(s.process.pid, s.process.parent))
        .collect();
    // SAFETY: no arguments, and it cannot fail.
    let me = unsafe { libc::geteuid() };
    may_end(all, me, std::process::id())
}

fn may_end(all: Vec<Seen>, uid: u32, own: u32) -> Vec<Process> {
    let parents: HashMap<u32, u32> = all
        .iter()
        .map(|s| (s.process.pid, s.process.parent))
        .collect();
    // This server and the session, and what they were started by, up to the
    // first.
    let mut line = HashSet::new();
    let session = all
        .iter()
        .filter(|s| s.uid == uid && s.names().iter().any(|n| super::is_the_session(n)))
        .map(|s| s.process.pid);
    for pid in session.chain([own]) {
        let mut at = Some(pid);
        while let Some(pid) = at
            && line.insert(pid)
        {
            at = parents.get(&pid).copied();
        }
    }
    let ours: HashSet<u32> = all
        .iter()
        .filter(|s| s.file.starts_with("pocketdesk"))
        .map(|s| s.process.pid)
        .chain([own])
        .collect();
    let may = all
        .into_iter()
        .filter(|s| {
            s.uid == uid
                && !line.contains(&s.process.pid)
                && !(ours.contains(&s.process.parent) && super::is_a_helper(&s.file))
                && !s.process.runs.is_empty()
                // What a Flatpak stands in: the program is there by itself.
                && s.file != "bwrap"
                && !s.names().iter().any(|name| super::is_the_desktops(name))
        })
        .map(|s| s.process)
        .collect();
    super::joined(may, serves)
}

/// Whether `child` is more of its parent, of what runs others: Electron's
/// own processes name no program.
fn serves(child: &Process, parent: &Process) -> bool {
    let (child, its) = without_flatpak(&child.runs);
    let (parent, of) = without_flatpak(&parent.runs);
    runs_others(&super::plain(file_of(child)))
        && parent.split('\0').next() == Some(child)
        && its == of
}

/// What [`flatpak`] puts before the name.
const FLATPAK: &str = "\0\0\0";

/// `runs` without the Flatpak it is of, and that.
fn without_flatpak(runs: &str) -> (&str, &str) {
    runs.split_once(FLATPAK).unwrap_or((runs, ""))
}

fn seen(pid: u32) -> Option<Seen> {
    let dir = format!("/proc/{pid}");
    let uid = std::fs::metadata(&dir).ok()?.uid();
    // Another user's, and the kernel's own, cannot be read.
    let exe = std::fs::read_link(format!("{dir}/exe")).ok()?;
    let exe = exe.to_string_lossy();
    // Updated while it runs.
    let exe = exe.strip_suffix(" (deleted)").unwrap_or(&exe);
    let stat = parse_stat(&std::fs::read_to_string(format!("{dir}/stat")).ok()?)?;
    let arguments: Vec<String> = std::fs::read(format!("{dir}/cmdline"))
        .ok()?
        .split(|b| *b == 0)
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    let file = super::plain(file_of(exe));
    // SAFETY: plain questions to the system.
    let (ticks, page) = unsafe {
        (
            libc::sysconf(libc::_SC_CLK_TCK).max(1) as u64,
            libc::sysconf(libc::_SC_PAGESIZE).max(1) as u64,
        )
    };
    let pages = std::fs::read_to_string(format!("{dir}/statm"))
        .ok()
        .and_then(|text| own_pages(&text))
        .unwrap_or(0);
    Some(Seen {
        uid,
        process: Process {
            pid,
            parent: stat.parent,
            started: stat.started,
            runs: placed(runs(exe, &arguments), || folder_of(pid, stat.started))
                + &flatpak(&dir, exe),
            cpu: Duration::from_millis(stat.ticks.saturating_mul(1_000) / ticks),
            memory: pages * page,
            stuck: false,
        },
        file,
    })
}

/// Which Flatpak `exe` is of: each has its files at the same place.
fn flatpak(dir: &str, exe: &str) -> String {
    let said = exe
        .starts_with("/app/")
        .then(|| std::fs::read_to_string(format!("{dir}/root/.flatpak-info")).ok())
        .flatten();
    let name = said.as_deref().and_then(|text| {
        let line = text.lines().find(|line| line.starts_with("name="))?;
        Some(format!("{FLATPAK}{line}"))
    });
    name.unwrap_or_default()
}

struct Stat {
    parent: u32,
    ticks: u64,
    started: u64,
}

/// `/proc/<pid>/stat`; its second field is a name that may hold spaces and
/// brackets. A process that has ended and only waits to be collected is
/// none.
fn parse_stat(text: &str) -> Option<Stat> {
    let after = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = after.split_whitespace().collect();
    // From the third field, the state.
    if matches!(*fields.first()?, "Z" | "X") {
        return None;
    }
    let number = |n: usize| fields.get(n - 3)?.parse::<u64>().ok();
    Some(Stat {
        parent: u32::try_from(number(4)?).ok()?,
        ticks: number(14)? + number(15)?,
        started: number(22)?,
    })
}

/// The pages in memory that are its own, from `/proc/<pid>/statm`.
fn own_pages(text: &str) -> Option<u64> {
    let mut fields = text.split_whitespace().skip(1).map(str::parse::<u64>);
    let resident = fields.next()?.ok()?;
    Some(resident.saturating_sub(fields.next()?.ok()?))
}

fn file_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Whether the program `file` runs others that are each one of its own.
fn runs_others(file: &str) -> bool {
    const RUNNERS: &[&str] = &["electron", "java", "node", "perl", "python", "ruby", "wine"];
    RUNNERS.iter().any(|runner| file.starts_with(runner))
}

/// What a process of `exe` runs: `exe`, or for what runs others the script
/// or program after it, each one of its own. Empty for a shell that runs
/// none, or only a line of commands: what those start is there by itself.
fn runs(exe: &str, arguments: &[String]) -> String {
    const SHELLS: &[&str] = &["bash", "dash", "fish", "ksh", "sh", "zsh", "busybox"];
    // Options whose value is the argument after them.
    const JAVAS: &[&str] = &[
        "-cp",
        "-classpath",
        "--class-path",
        "-p",
        "--module-path",
        "--add-opens",
        "--add-exports",
        "--add-modules",
    ];
    const OTHERS: &[&str] = &["-W", "-X", "-r", "--require"];
    // The program itself comes after these.
    const LINES: &[&str] = &["-c", "-e", "--eval"];
    let file = file_of(exe).to_lowercase();
    let shell = SHELLS.contains(&file.as_str());
    if !shell && !runs_others(&file) {
        return exe.to_string();
    }
    let with_value = if file.starts_with("java") {
        JAVAS
    } else {
        OTHERS
    };
    // Wine puts the program where the runner's own name stands elsewhere.
    let own = |argument: &str| {
        let name = file_of(argument).trim_start_matches('-').to_lowercase();
        SHELLS.contains(&name.as_str()) || runs_others(&name)
    };
    let mut rest = arguments.iter().map(String::as_str).enumerate();
    while let Some((n, argument)) = rest.next() {
        if with_value.contains(&argument) {
            rest.next();
        } else if LINES.contains(&argument) {
            // Its text is no name, but tells it from the others.
            return match rest.next() {
                Some((_, line)) if !shell => format!("{exe}\0\0{line}"),
                _ => String::new(),
            };
        } else if !argument.is_empty() && !argument.starts_with('-') && !(n == 0 && own(argument)) {
            return format!("{exe}\0{argument}");
        }
    }
    if shell {
        String::new()
    } else {
        exe.to_string()
    }
}

/// The folder a process was in when first looked at: it may go to another,
/// and is the same program then.
fn folder_of(pid: u32, started: u64) -> Option<String> {
    static FIRST: Mutex<BTreeMap<(u32, u64), String>> = Mutex::new(BTreeMap::new());
    let mut first = FIRST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(folder) = first.get(&(pid, started)) {
        return Some(folder.clone());
    }
    let folder = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    let folder = folder.to_string_lossy().into_owned();
    // Those that have ended are of no use.
    first.retain(|(pid, _), _| Path::new(&format!("/proc/{pid}")).exists());
    first.insert((pid, started), folder.clone());
    Some(folder)
}

/// `runs` with its script by its whole path, from the `folder` it is run in:
/// the `main.py` of two folders are two programs.
fn placed(runs: String, folder: impl Fn() -> Option<String>) -> String {
    match runs.split_once('\0') {
        // A line of commands, a path already whole, or Windows' own.
        Some((_, script)) if script.starts_with(['\0', '/']) || script.contains('\\') => runs,
        Some((exe, script)) => match folder() {
            Some(folder) if script == "." => format!("{exe}\0{folder}"),
            Some(folder) => {
                let script = script.trim_start_matches("./");
                format!("{exe}\0{}/{script}", folder.trim_end_matches('/'))
            }
            None => runs,
        },
        None => runs,
    }
}

/// What to call the program that `runs`: its file's name.
pub(super) fn name(runs: &str) -> String {
    let name = |path: &str| file_of(path).to_string();
    let (runs, _) = without_flatpak(runs);
    let words = match runs.split_once('\0') {
        Some((exe, line)) if line.starts_with('\0') => name(exe),
        Some((exe, program)) => format!("{} ({})", name(program), name(exe)),
        None => name(runs),
    };
    crate::audio_control::shown(&words).unwrap_or_else(|| "A program".to_string())
}

pub(super) fn runs_still(process: &Process) -> bool {
    let stat = std::fs::read_to_string(
        Path::new("/proc")
            .join(process.pid.to_string())
            .join("stat"),
    );
    stat.ok()
        .and_then(|text| parse_stat(&text))
        .is_some_and(|stat| stat.started == process.started)
}

pub(super) fn ask_to_close(heads: &[&Process]) {
    for process in heads {
        signal(process, libc::SIGTERM);
    }
}

pub(super) fn kill(process: &Process) {
    signal(process, libc::SIGKILL);
}

/// Through a handle on the process, looked at once more after it is held:
/// its number may have gone to another meanwhile.
fn signal(process: &Process, signal: libc::c_int) {
    let Ok(pid) = libc::pid_t::try_from(process.pid) else {
        return;
    };
    // SAFETY: a number and no flags; the handle is closed below.
    let handle = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) } as libc::c_int;
    if handle < 0 {
        // A kernel before 5.3, or it is gone.
        if runs_still(process) {
            // SAFETY: a process of this user's.
            unsafe { libc::kill(pid, signal) };
        }
        return;
    }
    if runs_still(process) {
        // SAFETY: the handle is open, and no more is told with the signal.
        unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                handle,
                signal,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
    }
    // SAFETY: opened above, used no more.
    unsafe { libc::close(handle) };
}

#[cfg(test)]
mod tests {
    use super::super::{Ended, Those, end, id_of};
    use super::*;

    #[test]
    fn a_stat_is_read_whatever_the_name() {
        let line = "42 (a) b (c) S 7 42 42 0 -1 4194304 1 2 3 4 150 50 0 0 20 0 1 0 98765 1 2 3";
        let stat = parse_stat(line).unwrap();
        assert_eq!((stat.parent, stat.ticks, stat.started), (7, 200, 98_765));
        assert!(parse_stat(&line.replace(" S ", " Z ")).is_none(), "ended");
        assert!(parse_stat("nonsense").is_none());
        assert_eq!(own_pages("900 300 100 1 0 200 0"), Some(200));
    }

    fn said(arguments: &[&str]) -> Vec<String> {
        arguments.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn what_runs_others_is_known_by_what_it_runs() {
        let of = |exe: &str, arguments: &[&str]| runs(exe, &said(arguments));
        assert_eq!(of("/usr/bin/vlc", &["vlc", "film.mkv"]), "/usr/bin/vlc");
        let script = of(
            "/usr/bin/python3.12",
            &["python3", "-u", "/home/me/train.py"],
        );
        assert_eq!(name(&script), "train.py (python3.12)");
        let game = of(
            "/usr/bin/wine64-preloader",
            &["C:\\Games\\Chess\\chess.exe", "-w"],
        );
        assert_eq!(name(&game), "chess.exe (wine64-preloader)");
        assert_eq!(of("/usr/bin/bash", &["-bash"]), "", "at a prompt");
        assert_eq!(of("/usr/bin/bash", &["bash", ""]), "");
        let backup = of("/usr/bin/bash", &["/bin/bash", "/home/me/backup.sh"]);
        assert_eq!(name(&backup), "backup.sh (bash)");
        assert_eq!(of("/usr/bin/bash", &["sh", "-c", "make; echo"]), "");
        let server = of(
            "/opt/jdk/bin/java",
            &[
                "java",
                "-Xmx2g",
                "-cp",
                "/opt/lib/a.jar",
                "org.example.Main",
            ],
        );
        assert_eq!(name(&server), "org.example.Main (java)");
        let jar = of("/opt/jdk/bin/java", &["java", "-jar", "/opt/game.jar"]);
        assert_eq!(name(&jar), "game.jar (java)");
        let line = of("/usr/bin/python3", &["python3", "-c", "while 1: pass"]);
        assert_eq!(name(&line), "python3");
        assert_ne!(line, of("/usr/bin/python3", &["python3", "-c", "pass"]));
    }

    fn one(pid: u32, parent: u32, uid: u32, exe: &str) -> Seen {
        Seen {
            uid,
            file: super::super::plain(file_of(exe)),
            process: Process {
                pid,
                parent,
                started: 1,
                runs: runs(exe, &said(&[file_of(exe)])),
                cpu: Duration::ZERO,
                memory: 0,
                stuck: false,
            },
        }
    }

    #[test]
    fn only_the_users_own_programs_may_be_ended() {
        let all = vec![
            one(1, 0, 0, "/usr/lib/systemd/systemd"),
            one(10, 1, 7, "/opt/starter"),
            one(20, 10, 7, "/usr/bin/pocketdesk"),
            one(21, 20, 7, "/usr/bin/ffmpeg"),
            // From the deck.
            one(22, 20, 7, "/usr/bin/obs"),
            one(30, 1, 7, "/usr/bin/gnome-shell"),
            one(31, 30, 7, "/usr/bin/firefox"),
            one(32, 1, 8, "/usr/bin/firefox"),
            one(33, 31, 7, "/usr/bin/bash"),
            one(34, 33, 7, "/usr/bin/ffmpeg"),
            one(40, 1, 7, "/opt/own-session"),
            running(41, 40, "/usr/bin/python3", "/usr/bin/qtile"),
            one(42, 41, 7, "/usr/bin/mpv"),
        ];
        let may: Vec<u32> = may_end(all, 7, 20).iter().map(|p| p.pid).collect();
        assert_eq!(may, [22, 31, 34, 42]);
    }

    fn running(pid: u32, parent: u32, exe: &str, script: &str) -> Seen {
        let mut seen = one(pid, parent, 7, exe);
        seen.process.runs = format!("{exe}\0{script}");
        seen
    }

    #[test]
    fn a_flatpak_s_program_has_its_plain_name() {
        let electron = "/app/lib/electron/electron";
        let chat = format!("{electron}\0/app/chat.asar{FLATPAK}name=org.example.Chat");
        assert_eq!(name(&chat), "chat.asar (electron)");
        assert_eq!(
            name(&format!("/app/bin/vlc{FLATPAK}name=org.example.Vlc")),
            "vlc"
        );
        let of = |pid, parent, runs: &str| {
            let mut seen = one(pid, parent, 7, electron);
            seen.process.runs = runs.into();
            seen
        };
        let all = vec![
            of(10, 1, &chat),
            of(11, 10, &format!("{electron}{FLATPAK}name=org.example.Chat")),
            of(
                12,
                10,
                &format!("{electron}{FLATPAK}name=org.example.Notes"),
            ),
        ];
        let names: Vec<String> = may_end(all, 7, 99).iter().map(|p| name(&p.runs)).collect();
        assert_eq!(
            names,
            ["chat.asar (electron)", "chat.asar (electron)", "electron"]
        );
    }

    #[test]
    fn one_script_name_in_two_folders_is_two_programs() {
        let of = |runs: &str, folder: &str| placed(runs.into(), || Some(folder.into()));
        let (one, two) = (of("/py\0main.py", "/a"), of("/py\0./main.py", "/b/"));
        assert_eq!(
            (one.as_str(), two.as_str()),
            ("/py\0/a/main.py", "/py\0/b/main.py")
        );
        assert_eq!(
            of("/electron\0.", "/home/me/app"),
            "/electron\0/home/me/app"
        );
        for whole in [
            "/vlc",
            "/py\0/a/main.py",
            "/py\0\0print()",
            "/wine\0C:\\a.exe",
        ] {
            assert_eq!(of(whole, "/b"), whole);
        }
        assert_eq!(placed("/py\0main.py".into(), || None), "/py\0main.py");
    }

    #[test]
    fn a_program_that_goes_to_another_folder_is_the_same() {
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "read line; cd /; echo; read line"])
            .current_dir("/usr")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let before = folder_of(pid, 1);
        use std::io::{Read, Write};
        writeln!(child.stdin.as_mut().unwrap()).unwrap();
        child.stdout.as_mut().unwrap().read_exact(&mut [0]).unwrap();
        let (after, another) = (folder_of(pid, 1), folder_of(pid, 2));
        drop(child.stdin.take());
        child.wait().unwrap();
        assert_eq!(before.as_deref(), Some("/usr"));
        assert_eq!(after, before);
        assert_eq!(another.as_deref(), Some("/"), "its number used again");
    }

    #[test]
    fn two_programs_of_one_electron_are_two() {
        let electron = "/usr/lib/electron39/electron";
        let all = vec![
            running(10, 1, electron, "/usr/lib/code/code.js"),
            one(11, 10, 7, electron),
            one(12, 11, 7, electron),
            running(20, 1, electron, "/usr/lib/element/app.asar"),
            one(21, 20, 7, electron),
            // Opened from a terminal, and no part of it.
            one(30, 1, 7, "/usr/bin/kitty"),
            one(31, 30, 7, electron),
        ];
        let names: Vec<String> = may_end(all, 7, 99).iter().map(|p| name(&p.runs)).collect();
        let (code, element) = ("code.js (electron)", "app.asar (electron)");
        let said = [code, code, code, element, element, "kitty", "electron"];
        assert_eq!(names, said);
    }

    /// A program of the test's own (a copy of the shell, which waits for a
    /// line that never comes), so nothing else has its id; begun by a shell
    /// that has ended, so it is nobody's helper. No copy of `sleep`: that of
    /// Ubuntu 26.04 is one program with many names, and ends at one it does
    /// not know.
    struct Own {
        dir: std::path::PathBuf,
        process: Process,
    }

    impl Own {
        fn start(name: &str, first: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("pd-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let exe = dir.join(name);
            std::fs::copy("/bin/sh", &exe).unwrap();
            let script =
                format!("mkfifo \"$0.in\"; {first} \"$0\" <>\"$0.in\" >/dev/null 2>&1 & echo $!");
            let out = std::process::Command::new("/bin/sh")
                .args(["-c", &script])
                .arg(&exe)
                .output()
                .unwrap();
            let pid: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
            // The shell's own copy of itself, until it runs the program.
            let runs = exe.canonicalize().unwrap().to_string_lossy().into_owned();
            for _ in 0..250 {
                if let Some(seen) = seen(pid)
                    && seen.process.runs == runs
                {
                    let process = seen.process;
                    return Self { dir, process };
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("{name} did not start");
        }

        fn id(&self) -> String {
            id_of(&self.process.runs)
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            kill(&self.process);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_program_that_closes_when_asked_is_gone() {
        let own = Own::start("pdtestsleeper", "");
        assert_eq!(
            end(&own.id(), &Those::new()),
            Ok(Ended::Gone("pdtestsleeper".into()))
        );
        assert!(!runs_still(&own.process));
    }

    #[test]
    fn one_that_does_not_stays_open_until_it_is_forced() {
        let own = Own::start("pdteststubborn", "trap '' TERM;");
        let its = Those::from([(own.process.pid, own.process.started)]);
        assert_eq!(end(&own.id(), &Those::new()), Ok(Ended::Open(its.clone())));
        // What stayed open was another, closed since: this one is not forced.
        let before = Those::from([(own.process.pid, own.process.started - 1)]);
        assert_eq!(end(&own.id(), &before), Ok(Ended::Open(its.clone())));
        assert!(runs_still(&own.process));
        assert_eq!(
            end(&own.id(), &its),
            Ok(Ended::Gone("pdteststubborn".into()))
        );
        assert!(!runs_still(&own.process));
    }

    /// Forced while a second one was opened: that one is asked, and told of.
    #[test]
    fn one_opened_since_is_asked_as_the_other_is_forced() {
        let first = Own::start("pdtesttwice", "trap '' TERM;");
        let exe = first.dir.join("pdtesttwice");
        let script = "trap '' TERM; \"$0\" <>\"$0.in\" >/dev/null 2>&1 & echo $!";
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", script])
            .arg(&exe)
            .output()
            .unwrap();
        let pid: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
        let second = (0..250).find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            seen(pid).filter(|s| s.process.runs == first.process.runs)
        });
        let second = second.unwrap().process;
        let stayed = Those::from([(first.process.pid, first.process.started)]);
        let came = end(&first.id(), &stayed);
        let (gone, open) = (!runs_still(&first.process), runs_still(&second));
        kill(&second);
        assert_eq!(came, Ok(Ended::Open(Those::from([(pid, second.started)]))));
        assert!(gone && open);
    }

    /// Its number gone to another process since: that one is left alone.
    #[test]
    fn only_the_very_process_is_ended() {
        let own = Own::start("pdtestother", "");
        let mut before = own.process.clone();
        before.started += 1;
        assert!(!runs_still(&before));
        kill(&before);
        std::thread::sleep(Duration::from_millis(200));
        assert!(runs_still(&own.process));
    }
}
