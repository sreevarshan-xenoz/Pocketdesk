//! "End a stuck program": a phone with the Power permission sees which
//! programs use the most of this computer and ends one
//! (`kdeconnect.pocketdesk.programs`), while the owner's `end_programs`
//! setting is on (off by default). A program is all the processes of one
//! executable, or for what runs others (Python, Java) of one of those; only the user's own are listed, and never Pocketdesk's or
//! the desktop's. It is asked to close first, and is only forced when the
//! phone asks again.
//!
//! The phone names a program by an id made from its executable, never by a
//! process number: the processes are looked up anew as it is ended, each
//! known by its start time too, so a number used again is no other's end.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "linux.rs")]
mod system;

pub const PROGRAMS: &str = "kdeconnect.pocketdesk.programs";

/// Programs told of at most.
const MOST: usize = 10;

/// Between the two looks CPU use is measured over.
const SAMPLE: Duration = Duration::from_millis(500);

/// How long one asked to close, and one forced, may take to be gone.
const CLOSES_IN: Duration = Duration::from_secs(4);
const ENDS_IN: Duration = Duration::from_secs(2);

/// One process that may be ended.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Process {
    pid: u32,
    parent: u32,
    /// When it started, in the system's own units: with `pid`, which it is.
    started: u64,
    /// What it runs: the executable's path, and for what runs others
    /// (Python, Wine) the program run, or which process it is.
    runs: String,
    /// The CPU time it has had.
    cpu: Duration,
    /// Bytes of its own.
    memory: u64,
    /// Windows says it does not respond.
    stuck: bool,
}

/// One program, as the phone lists it.
#[derive(Debug, Clone, PartialEq)]
struct Program {
    runs: String,
    /// Percent of the whole computer.
    cpu: f64,
    memory: u64,
    stuck: bool,
}

/// What the phone names the program that `runs` by: short, and with nothing
/// of the path in it.
fn id_of(runs: &str) -> String {
    let hash = Sha256::digest(runs.as_bytes());
    hash.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// The programs of two looks at the processes `apart`, on `cores` cores
/// and `total` bytes of memory: the stuck ones first, then those that use
/// the largest share of either.
fn programs(
    before: &[Process],
    after: &[Process],
    apart: Duration,
    cores: usize,
    total: u64,
) -> Vec<Program> {
    let earlier: HashMap<(u32, u64), Duration> =
        before.iter().map(|p| ((p.pid, p.started), p.cpu)).collect();
    let mut all: HashMap<&str, Program> = HashMap::new();
    let whole = apart.as_secs_f64() * cores.max(1) as f64;
    for process in after {
        let had = earlier.get(&(process.pid, process.started));
        let used = had.map_or(Duration::ZERO, |had| process.cpu.saturating_sub(*had));
        let program = all.entry(&process.runs).or_insert_with(|| Program {
            runs: process.runs.clone(),
            cpu: 0.0,
            memory: 0,
            stuck: false,
        });
        if whole > 0.0 {
            program.cpu += 100.0 * used.as_secs_f64() / whole;
        }
        program.memory += process.memory;
        program.stuck |= process.stuck;
    }
    let share = |p: &Program| (p.cpu / 100.0).max(p.memory as f64 / total.max(1) as f64);
    let mut all: Vec<Program> = all.into_values().collect();
    all.sort_by(|a, b| {
        (b.stuck.cmp(&a.stuck))
            .then(share(b).total_cmp(&share(a)))
            .then(a.runs.cmp(&b.runs))
    });
    all.truncate(MOST);
    all
}

/// The programs that use the most now. Blocks for [`SAMPLE`] and more.
fn listed() -> Vec<Value> {
    let before = system::processes();
    let began = Instant::now();
    std::thread::sleep(SAMPLE);
    let after = system::processes();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let total = crate::system_state::memory().map_or(0, |(_, total)| total);
    programs(&before, &after, began.elapsed(), cores, total)
        .into_iter()
        .map(|p| {
            json!({
                "id": id_of(&p.runs),
                "name": system::name(&p.runs),
                "cpu": (p.cpu.min(100.0) * 10.0).round() / 10.0,
                "memory": p.memory,
                "stuck": p.stuck,
            })
        })
        .collect()
}

/// Processes, each by its number and its start.
type Those = HashSet<(u32, u64)>;

/// What came of ending a program.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    /// It is gone (or was not there any more).
    Gone(String),
    /// Asked to close, and these are open still: it may be asking about
    /// unsaved work.
    Open(Those),
}

/// End the program the phone calls `id`: asked to close, or those of `force`
/// ended at once. Blocks until it is gone, a few seconds at most.
fn end(id: &str, force: &Those) -> std::result::Result<Ended, String> {
    let mut its: Vec<Process> = system::processes()
        .into_iter()
        .filter(|p| id_of(&p.runs) == id)
        .collect();
    let Some(first) = its.first() else {
        return Ok(Ended::Gone(String::new()));
    };
    let name = system::name(&first.runs);
    let stayed = |p: &Process| force.contains(&(p.pid, p.started));
    its.iter().filter(|p| stayed(p)).for_each(system::kill);
    // Those opened since are asked first. Only what each began with: they
    // close their own helpers.
    let pids: HashSet<u32> = its.iter().map(|p| p.pid).collect();
    let heads: Vec<&Process> = its
        .iter()
        .filter(|p| !stayed(p) && !pids.contains(&p.parent))
        .collect();
    system::ask_to_close(&heads);
    let within = if its.iter().all(stayed) {
        ENDS_IN
    } else {
        CLOSES_IN
    };
    let until = Instant::now() + within;
    loop {
        its.retain(system::runs_still);
        if its.is_empty() {
            return Ok(Ended::Gone(name));
        }
        if Instant::now() >= until {
            return if its.iter().any(stayed) {
                Err(format!("{name} could not be ended"))
            } else {
                Ok(Ended::Open(
                    its.iter().map(|p| (p.pid, p.started)).collect(),
                ))
            };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether a program of this [`plain`] name is Pocketdesk's or the desktop's own: ending it would end the session,
/// or the link the phone asks over.
fn is_the_desktops(name: &str) -> bool {
    const BEGINNINGS: &[&str] = &[
        "pocketdesk",
        "dbus",
        "deepin-kwin",
        "deepin-wm",
        "fcitx",
        "gdm",
        "goa-",
        "gsd-",
        "gnome-session",
        "gvfs",
        "ibus",
        "kwin",
        "lightdm",
        "pipewire",
        "polkit",
        "sddm",
        "swaybar",
        "systemd-",
        "xdg-",
        "xmonad",
    ];
    is_the_session(name) || is_a_lock(name) || BEGINNINGS.iter().any(|b| name.starts_with(b))
}

/// Whether a program of this [`plain`] name may be a screen lock, by the
/// words in it: there are more than a list has, and on X11 the end of one
/// unlocks the computer.
fn is_a_lock(name: &str) -> bool {
    ["screensaver", "lockscreen", "screenlock", "locker"]
        .iter()
        .any(|word| name.contains(word))
        || name
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word.ends_with("lock") && !word.ends_with("clock"))
}

/// The programs a session stands on: on Linux what started one of these is
/// left alone too, for the session is its to end.
fn is_the_session(name: &str) -> bool {
    const NAMES: &[&str] = &[
        // Pocketdesk itself.
        "pd",
        // Linux: sessions, compositors, their shells and locks, sound, keys.
        "systemd",
        "init",
        "login",
        "sshd",
        "sshd-session",
        "sd-pam",
        "startx",
        "xinit",
        "xsession",
        "at-spi-bus-launcher",
        "at-spi2-registryd",
        "awesome",
        "bspwm",
        "budgie-panel",
        "budgie-wm",
        "cage",
        "cinnamon",
        "cinnamon-session",
        "compiz",
        "cosmic-comp",
        "cosmic-panel",
        "cosmic-session",
        "dunst",
        "dwl",
        "enlightenment",
        "fluxbox",
        "gala",
        "gamescope",
        "gamescope-session",
        "gjs",
        "gjs-console",
        "gnome-keyring-daemon",
        "gnome-shell",
        "gpg-agent",
        "gtklock",
        "herbstluftwm",
        "hypridle",
        "hyprland",
        "hyprlock",
        "hyprpaper",
        "i3",
        "i3bar",
        "i3lock",
        "icewm",
        "kded5",
        "kded6",
        "kdeinit5",
        "kdeinit6",
        "kscreenlocker_greet",
        "ksmserver",
        "labwc",
        "lxpanel",
        "lxqt-panel",
        "lxqt-session",
        "lxsession",
        "mako",
        "marco",
        "mate-panel",
        "mate-session",
        "metacity",
        "miriway",
        "muffin",
        "mutter",
        "niri",
        "openbox",
        "phoc",
        "phosh",
        "plasma_session",
        "plasmashell",
        "pulseaudio",
        "qtile",
        "quickshell",
        "river",
        "ssh-agent",
        "start-hyprland",
        "startplasma-wayland",
        "startplasma-x11",
        "sway",
        "swayidle",
        "swaylock",
        "swaync",
        "uwsm",
        "waybar",
        "wayfire",
        "waylock",
        "weston",
        "wingpanel",
        "wireplumber",
        "xfce4-panel",
        "xfce4-session",
        "xfconfd",
        "xfdesktop",
        "xfsettingsd",
        "xfwm4",
        "xmonad",
        "xorg",
        "xscreensaver",
        "xwayland",
        "xwayland-satellite",
        // Windows: the shell, the session, and what hosts others.
        "applicationframehost",
        "conhost",
        "csrss",
        "ctfmon",
        "dllhost",
        "dwm",
        "explorer",
        "fontdrvhost",
        "lockapp",
        "logonui",
        "openconsole",
        "runtimebroker",
        "searchapp",
        "searchhost",
        "shellexperiencehost",
        "shellhost",
        "sihost",
        "smartscreen",
        "startmenuexperiencehost",
        "svchost",
        "systemsettings",
        "taskhostw",
        "textinputhost",
        "userinit",
        "widgets",
        "winlogon",
    ];
    NAMES.contains(&name)
}

/// A program's file name as the lists here have it: in lower case, without
/// `.exe`, or what NixOS puts around it (`.sway-wrapped`).
fn plain(file: &str) -> String {
    let file = file.to_lowercase();
    let file = file.strip_suffix(".exe").unwrap_or(&file);
    let wrapped = file
        .strip_prefix('.')
        .and_then(|f| f.strip_suffix("-wrapped"));
    wrapped.unwrap_or(file).to_string()
}

/// Have each process that `serves` its parent count as its parent's
/// program: a browser engine many programs share is not one of its own.
fn joined(processes: Vec<Process>, serves: fn(&Process, &Process) -> bool) -> Vec<Process> {
    let by_pid: HashMap<u32, usize> = processes
        .iter()
        .enumerate()
        .map(|(at, p)| (p.pid, at))
        .collect();
    let of = |start: usize| {
        let mut at = start;
        // Their numbers may go in a circle, once used again.
        for _ in 0..16 {
            let child = &processes[at];
            match by_pid.get(&child.parent) {
                Some(&up)
                    if processes[up].started <= child.started && serves(child, &processes[up]) =>
                {
                    at = up;
                }
                _ => break,
            }
        }
        processes[at].runs.clone()
    };
    let runs: Vec<String> = (0..processes.len()).map(of).collect();
    processes
        .iter()
        .zip(runs)
        .map(|(process, runs)| Process {
            runs,
            ..process.clone()
        })
        .collect()
}

/// Whether a program of this [`plain`] name is one that Pocketdesk runs for its own work: left out where it started it. Others
/// it started (from the deck, or for a link) are the user's.
fn is_a_helper(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "cmd",
        "ffmpeg",
        "ffprobe",
        "gdbus",
        "hyprctl",
        "nvidia-smi",
        "pacat",
        "pactl",
        "parec",
        "powershell",
        "stdbuf",
        "tailscale",
        "tesseract",
        "wpctl",
    ];
    NAMES.contains(&name) || name.starts_with("pw-") || name.starts_with("wl-")
}

/// Whether the process is the presenter view's helper, or what that runs
/// (LibreOffice's own Python on Windows starts another).
fn is_for_slides(pid: u32, parent: u32) -> bool {
    [pid, parent].into_iter().any(crate::slides::is_a_helper)
}

/// How long after a program stayed open the same phone may force it.
const FORCED_WITHIN: Duration = Duration::from_secs(15 * 60);

/// The programs that stayed open when asked to close: the phone that had
/// them asked, their id, what stayed, and when.
static STAYED: Mutex<Vec<(String, String, Those, Instant)>> = Mutex::new(Vec::new());

fn stayed_open(device: &str, id: &str, those: Those) {
    let mut all = STAYED.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(_, _, _, at)| at.elapsed() < FORCED_WITHIN);
    all.push((device.to_string(), id.to_string(), those, Instant::now()));
}

/// What `device` may force of the program `id`: what stayed open when it was
/// asked last, once.
fn may_force(device: &str, id: &str) -> Those {
    let mut all = STAYED.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(_, _, _, at)| at.elapsed() < FORCED_WITHIN);
    let mut those = Those::new();
    all.retain(|(of, stayed, its, _)| {
        let asked = (of.as_str(), stayed.as_str()) == (device, id);
        if asked {
            those.clone_from(its);
        }
        !asked
    });
    those
}

/// What a phone asks.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    List,
    End { id: String, force: bool },
}

fn asked(body: &Value) -> Ask {
    match body.get("end").and_then(Value::as_str) {
        None => Ask::List,
        Some(id) => Ask::End {
            id: id.to_string(),
            force: body.get("force").and_then(Value::as_bool) == Some(true),
        },
    }
}

/// Do what `device` asks: the answer's body.
async fn obey(ask: Ask, device: String) -> Value {
    let phone = crate::state::phone_name(&device);
    let done = match ask {
        Ask::List => {
            tokio::task::spawn_blocking(|| json!({ "ok": true, "programs": listed() })).await
        }
        Ask::End { id, force } => {
            // One not asked to close yet is asked first.
            let force = if force {
                may_force(&device, &id)
            } else {
                Those::new()
            };
            tokio::task::spawn_blocking(move || match end(&id, &force) {
                Ok(Ended::Gone(name)) => {
                    if !name.is_empty() {
                        tracing::info!(
                            "Ended {name} for {phone}{}",
                            if force.is_empty() { "" } else { " (forced)" }
                        );
                        // By itself: the phone's answer does not wait for it.
                        std::thread::spawn(move || {
                            crate::platform::notify(
                                &format!("{name} was ended"),
                                &format!("Asked from {phone}."),
                                Duration::from_secs(10),
                            );
                        });
                    }
                    json!({ "ok": true, "open": false })
                }
                Ok(Ended::Open(those)) => {
                    stayed_open(&device, &id, those);
                    json!({ "ok": true, "open": true })
                }
                Err(why) => {
                    tracing::warn!("Ending a program for {phone}: {why}");
                    json!({ "ok": false, "error": why })
                }
            })
            .await
        }
    };
    done.unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }))
}

/// The answer to `asked`, which it names.
fn answer(asked: &NetworkPacket, mut body: Value) -> NetworkPacket {
    let id = asked.body.get("request").and_then(Value::as_str);
    if let Some(id) = id.filter(|id| id.len() <= 64) {
        body["request"] = json!(id);
    }
    NetworkPacket::new(PROGRAMS).with_body(body)
}

/// An answer comes back as the same type: not an ask.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

/// Tell a phone without the Power permission why, at once.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type != PROGRAMS || is_answer(packet) {
        return;
    }
    let _ = sender.send_packet(&answer(packet, denied())).await;
}

fn denied() -> Value {
    json!({ "ok": false, "error": crate::plugins::power::NOT_PERMITTED })
}

/// Asks of all phones done at once.
static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// The plugin answering a phone's asks.
pub struct ProgramsPlugin;

#[async_trait::async_trait]
impl Plugin for ProgramsPlugin {
    fn name(&self) -> &'static str {
        "programs"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[PROGRAMS]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[PROGRAMS]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != PROGRAMS || is_answer(packet) {
            return Ok(());
        }
        let may = |device: &str| crate::plugins::pair::allows(device, Capability::Power);
        // With pairing not required an unpaired phone gets this far.
        if !may(sender.device_id()) {
            return sender.send_packet(&answer(packet, denied())).await;
        }
        if !crate::events::current_config().end_programs {
            let off = json!({ "ok": false, "off": true });
            return sender.send_packet(&answer(packet, off)).await;
        }
        let Ok(turn) = TURNS.try_acquire() else {
            let busy = json!({ "ok": false, "error": "the computer is still at an earlier one" });
            return sender.send_packet(&answer(packet, busy)).await;
        };
        // It takes seconds: the phone's other packets do not wait for it.
        let (packet, ask) = (packet.clone(), asked(&packet.body));
        let device = sender.device_id().to_string();
        let connection = sender.connection_id().to_string();
        tokio::spawn(async move {
            let _turn = turn;
            let body = obey(ask, device.clone()).await;
            // Not for a phone no longer let in.
            if may(&device) {
                crate::plugins::tasks::send_to(&device, &connection, &answer(&packet, body)).await;
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, runs: &str, cpu_ms: u64, memory: u64) -> Process {
        Process {
            pid,
            parent: 1,
            started: 5,
            runs: runs.into(),
            cpu: Duration::from_millis(cpu_ms),
            memory,
            stuck: false,
        }
    }

    struct Phone(&'static str, Mutex<Vec<NetworkPacket>>);

    #[async_trait::async_trait]
    impl DeviceSender for Phone {
        fn device_id(&self) -> &str {
            self.0
        }
        fn connection_id(&self) -> &str {
            self.0
        }
        async fn send_packet(&self, packet: &NetworkPacket) -> Result<()> {
            self.1.lock().unwrap().push(packet.clone());
            Ok(())
        }
    }

    /// With pairing not required, an unpaired phone's packets come this far.
    #[tokio::test]
    async fn only_a_paired_phone_is_told_and_only_when_it_is_on() {
        let trust = crate::state::trust_store_path().unwrap();
        pocketdesk_core::protocol::kdeconnect::TrustStore::update(trust, |s| {
            s.trust_device("programs-paired")
        })
        .unwrap();
        let ask = async |phone| {
            let phone = Phone(phone, Mutex::default());
            let packet = NetworkPacket::new(PROGRAMS).with_body(json!({}));
            ProgramsPlugin.handle_packet(&packet, &phone).await.unwrap();
            phone.1.into_inner().unwrap().remove(0).body
        };
        assert_eq!(ask("programs-stranger").await, denied());
        // Off until its owner turns it on.
        assert_eq!(ask("programs-paired").await["off"], true);
    }

    #[test]
    fn a_program_is_one_row_with_all_its_processes() {
        let before = [process(1, "/web", 100, 10), process(2, "/web", 0, 10)];
        let after = [
            process(1, "/web", 600, 20),
            process(2, "/web", 500, 30),
            // Only just started: its time so far is not of this half second.
            process(3, "/new", 9_000, 5),
        ];
        let half = Duration::from_millis(500);
        let all = programs(&before, &after, half, 4, 100);
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].runs.as_str(), all[0].memory), ("/web", 50));
        assert!((all[0].cpu - 50.0).abs() < 0.01, "two of four cores");
        assert_eq!(all[1].cpu, 0.0);
    }

    #[test]
    fn a_number_used_again_brings_no_time_from_before() {
        let before = [process(1, "/a", 100, 1)];
        let mut again = process(1, "/a", 400, 1);
        again.started = 6;
        let all = programs(&before, &[again], Duration::from_secs(1), 1, 100);
        assert_eq!(all[0].cpu, 0.0);
    }

    #[test]
    fn the_stuck_come_first_then_the_largest_share() {
        let mut stuck = process(1, "/stuck", 0, 1);
        stuck.stuck = true;
        let mut now = vec![
            process(2, "/busy", 300, 1),
            process(3, "/large", 0, 60),
            stuck,
        ];
        now.extend((10..30).map(|n| process(n, &format!("/idle{n}"), 0, 0)));
        let before: Vec<Process> = now
            .iter()
            .map(|p| Process {
                cpu: Duration::ZERO,
                ..p.clone()
            })
            .collect();
        let all = programs(&before, &now, Duration::from_secs(1), 1, 100);
        let runs: Vec<&str> = all.iter().map(|p| p.runs.as_str()).collect();
        assert_eq!(runs[..3], ["/stuck", "/large", "/busy"]);
        assert_eq!(all.len(), MOST);
    }

    #[test]
    fn the_desktop_and_pocketdesk_are_left_out() {
        for name in [
            "pocketdesk",
            "pocketdesk-desktop",
            "pd",
            "gnome-shell",
            "kwin_wayland",
            "xdg-desktop-portal",
            "explorer",
            "dwm",
            "startx",
            "gdm-wayland-session",
            "swaylock",
            "xsecurelock",
            "light-locker",
            "mate-screensaver",
            "cinnamon-screensaver-main.py",
            "betterlockscreen",
            "xss-lock",
            "xmonad-x86_64-linux",
        ] {
            assert!(is_the_desktops(name), "{name}");
        }
        let others = ["blockbench", "gnome-clocks", "alarm-clock", "clockify"];
        for name in ["firefox", "code", "steam", "notepad", "pdftotext"]
            .into_iter()
            .chain(others)
        {
            assert!(!is_the_desktops(name), "{name}");
        }
    }

    #[test]
    fn a_name_is_read_whatever_is_around_it() {
        assert_eq!(plain("Explorer.EXE"), "explorer");
        assert_eq!(plain(".sway-wrapped"), "sway");
        assert_eq!(plain("notepad++.exe"), "notepad++");
    }

    #[test]
    fn a_shared_engine_counts_as_the_program_it_serves() {
        let of = |pid, parent, runs: &str| Process {
            parent,
            ..process(pid, runs, 0, 0)
        };
        let mut late = of(9, 8, "engine");
        late.started = 1;
        let all = vec![
            of(1, 0, "chat"),
            of(2, 1, "engine"),
            of(3, 2, "engine"),
            of(4, 0, "notes"),
            of(5, 4, "engine"),
            of(6, 77, "engine"),
            of(7, 1, "own"),
            of(8, 0, "later"),
            late,
        ];
        let runs: Vec<String> = joined(all, |child, _| child.runs == "engine")
            .into_iter()
            .map(|p| p.runs)
            .collect();
        let said = [
            "chat", "chat", "chat", "notes", "notes", "engine", "own", "later", "engine",
        ];
        assert_eq!(runs, said);
    }

    #[test]
    fn only_one_that_stayed_open_may_be_forced_and_once() {
        let none = Those::new();
        let (early, late) = (Those::from([(7, 1)]), Those::from([(7, 1), (8, 2)]));
        assert_eq!(may_force("test-phone", "x1"), none);
        stayed_open("test-phone", "x1", early);
        stayed_open("test-phone", "x1", late.clone());
        assert_eq!(may_force("another", "x1"), none);
        assert_eq!(may_force("test-phone", "x2"), none);
        assert_eq!(may_force("test-phone", "x1"), late);
        assert_eq!(may_force("test-phone", "x1"), none);
    }

    #[test]
    fn an_id_says_nothing_of_the_path() {
        let id = id_of("/home/someone/bin/thing");
        assert_eq!(id.len(), 24);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(id, id_of("/home/someone/bin/thing2"));
    }

    #[test]
    fn asks_are_read_and_answers_name_them() {
        assert_eq!(asked(&json!({"request": "r"})), Ask::List);
        let end = |force| Ask::End {
            id: "a1".into(),
            force,
        };
        assert_eq!(asked(&json!({"end": "a1"})), end(false));
        assert_eq!(asked(&json!({"end": "a1", "force": "yes"})), end(false));
        assert_eq!(asked(&json!({"end": "a1", "force": true})), end(true));
        let request = NetworkPacket::new(PROGRAMS).with_body(json!({"request": "r1"}));
        let answered = answer(&request, json!({"ok": true}));
        assert_eq!(answered.body, json!({"ok": true, "request": "r1"}));
        assert!(is_answer(&answered) && !is_answer(&request));
    }

    /// One that is not there any more is simply gone.
    #[test]
    fn what_is_gone_is_not_an_error() {
        assert_eq!(
            end("not an id", &Those::from([(1, 1)])),
            Ok(Ended::Gone(String::new()))
        );
    }
}
