//! "Find a file": a phone that may browse this computer's home folder looks
//! for a file or folder in it by name (`kdeconnect.pocketdesk.find_file`),
//! while the owner's `find_files` setting is on. What is found is what the
//! phone could browse to anyway: each goes through the browser's own rules
//! ([`super::file_browse`]), so nothing hidden, nothing outside home and none
//! of the server's own.

use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use serde_json::{Value, json};

use super::file_browse;

pub const FIND_FILE: &str = "kdeconnect.pocketdesk.find_file";

const NOT_PERMITTED: &str =
    "\"Browse this computer's files\" is turned off for this phone on the computer";

/// The longest name asked for, in bytes: no file's name is longer.
const MAX_NAME: usize = 255;

/// The most files an answer names.
const MOST: usize = 100;

/// How long a search looks, and the most it looks at: a home folder with more
/// is searched in part, the folders nearest to home first.
const LOOKS_FOR: Duration = Duration::from_secs(8);
const LOOKS_AT: usize = 2_000_000;

/// The most folders a search keeps to look into.
const WAITING: usize = 200_000;

/// How long an ask may take in all; the phone waits a little longer.
const WITHIN: Duration = Duration::from_secs(15);

/// Folders that programs fill by the thousand, with nothing a person put
/// there: they are not looked into.
const FILLED_BY_PROGRAMS: [&str; 2] = ["node_modules", "__pycache__"];

/// What to look for: names with every one of the words in them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    whole: String,
    words: Vec<String>,
}

/// How well a name fits, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// The name itself, with or without its ending.
    Is,
    Starts,
    Holds,
    /// The words, apart or in another order.
    Words,
}

impl Wanted {
    fn new(name: &str) -> Option<Self> {
        let words: Vec<String> = name
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        (!words.is_empty() && name.len() <= MAX_NAME).then(|| Self {
            whole: words.join(" "),
            words,
        })
    }

    fn fit(&self, name: &str) -> Option<Fit> {
        let name = name.to_lowercase();
        if !self.words.iter().all(|word| name.contains(word)) {
            return None;
        }
        let stem = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(stem, _)| stem);
        Some(if name == self.whole || stem == self.whole {
            Fit::Is
        } else if name.starts_with(&self.whole) {
            Fit::Starts
        } else if name.contains(&self.whole) {
            Fit::Holds
        } else {
            Fit::Words
        })
    }
}

/// What a search came to: the best of what it found, whether it found more
/// than it kept, and whether it ended before it had looked everywhere.
#[derive(Debug, Default)]
struct Found {
    files: Vec<PathBuf>,
    more: bool,
    part: bool,
}

/// How far a search may go.
struct Bounds<'a> {
    /// Real folders it stays out of.
    not_in: &'a [PathBuf],
    until: Instant,
    at_most: usize,
    /// The most folders kept to be looked into: each takes memory.
    waiting: usize,
    /// Set when nobody waits for it any more.
    stop: &'a AtomicBool,
}

/// Look for `wanted` below `home` (a real path), folder by folder, those
/// nearest to home first. No link is followed: what one inside home leads to
/// is found where it is, and there is no way round in a circle.
fn look(home: &Path, wanted: &Wanted, bounds: &Bounds) -> Found {
    let mut found = Found::default();
    let mut hits: Vec<(Fit, Reverse<SystemTime>, PathBuf)> = Vec::new();
    let mut folders = VecDeque::from([home.to_path_buf()]);
    let mut looked_at = 0;
    'all: while let Some(folder) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            if looked_at >= bounds.at_most
                || Instant::now() >= bounds.until
                || bounds.stop.load(Ordering::Relaxed)
            {
                found.part = true;
                break 'all;
            }
            looked_at += 1;
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            // Before anything is asked of it: a mount may never answer.
            if bounds.not_in.contains(&path) {
                continue;
            }
            let file_name = entry.file_name();
            // The browser opens neither the one nor the other.
            let name = file_name
                .to_str()
                .filter(|n| !super::share::is_reserved_name(n));
            let Some(name) = name else { continue };
            let Some(kind) = in_sight(&entry, name) else {
                continue;
            };
            if let Some(fit) = wanted.fit(name) {
                let changed = entry.metadata().and_then(|m| m.modified());
                let changed = changed.unwrap_or(SystemTime::UNIX_EPOCH);
                hits.push((fit, Reverse(changed), path.clone()));
                if hits.len() >= MOST * 20 {
                    hits.sort();
                    hits.truncate(MOST);
                    found.more = true;
                }
            }
            if kind.is_dir() && !FILLED_BY_PROGRAMS.contains(&name) {
                if folders.len() < bounds.waiting {
                    folders.push_back(path);
                } else {
                    found.part = true;
                }
            }
        }
    }
    hits.sort();
    found.more |= hits.len() > MOST;
    hits.truncate(MOST);
    found.files = hits.into_iter().map(|(_, _, path)| path).collect();
    found
}

/// What `entry` is, when it is a file or folder the browser would show: not
/// hidden, and not a link.
fn in_sight(entry: &std::fs::DirEntry, name: &str) -> Option<std::fs::FileType> {
    if name.starts_with('.') {
        return None;
    }
    // Only Windows marks a file hidden; elsewhere asking about each one would
    // slow the search down for nothing.
    if cfg!(windows) && file_browse::is_hidden(name, &entry.metadata().ok()?) {
        return None;
    }
    let kind = entry.file_type().ok()?;
    (kind.is_dir() || kind.is_file()).then_some(kind)
}

/// Folders of other computers and of programs that stand in for one, which
/// may answer slowly or never (a share whose computer is off, a phone's
/// folders): a search stays out of them. From `mountinfo`, Linux' own list.
fn far_folders(mountinfo: &str) -> Vec<PathBuf> {
    /// Programs whose folders are on this computer's own disks.
    const HERE: [&str; 5] = [
        "fuse.gocryptfs",
        "fuse.cryfs",
        "fuse.encfs",
        "fuse.mergerfs",
        "fuse.bindfs",
    ];
    mountinfo
        .lines()
        .filter_map(|line| {
            let (here, there) = line.split_once(" - ")?;
            let kind = there.split(' ').next()?;
            let far = kind == "fuse"
                || (kind.starts_with("fuse.") && !HERE.contains(&kind))
                || [
                    "nfs", "nfs4", "cifs", "smb3", "smbfs", "9p", "afs", "ceph", "autofs", "davfs",
                    "lustre",
                ]
                .contains(&kind);
            far.then(|| PathBuf::from(unescaped(here.split(' ').nth(4).unwrap_or_default())))
        })
        .collect()
}

/// A path as `mountinfo` writes it, where a space is `\040`.
fn unescaped(path: &str) -> String {
    [
        ("\\040", " "),
        ("\\011", "\t"),
        ("\\012", "\n"),
        ("\\134", "\\"),
    ]
    .iter()
    .fold(path.to_string(), |path, (code, is)| path.replace(code, is))
}

/// The answer to a search for `wanted` in `home`.
fn answer_from(home: &Path, wanted: &Wanted, stop: &AtomicBool) -> Value {
    let Ok(real) = home.canonicalize() else {
        return json!({ "ok": false, "error": "this computer has no home folder" });
    };
    let mut not_in = file_browse::private_dirs();
    if cfg!(target_os = "linux") {
        let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        not_in.extend(far_folders(&mounts));
    }
    let found = look(
        &real,
        wanted,
        &Bounds {
            not_in: &not_in,
            until: Instant::now() + LOOKS_FOR,
            at_most: LOOKS_AT,
            waiting: WAITING,
            stop,
        },
    );
    // As the phone names a place: below home as it is written.
    let listed = found
        .files
        .iter()
        .filter_map(|file| Some(home.join(file.strip_prefix(&real).ok()?)))
        .filter_map(|file| Some(file_browse::entry_at(home, &file)?.1))
        .collect();
    let (files, cut) = file_browse::within_budget(listed, file_browse::LISTING_BUDGET);
    json!({
        "ok": true,
        "home": home.display().to_string(),
        "files": files,
        "more": found.more || cut,
        "part": found.part,
    })
}

/// The search each phone waits for: a newer one ends it.
static LATEST: Mutex<Option<HashMap<String, Arc<AtomicBool>>>> = Mutex::new(None);

/// `phone`'s newest search, until this is dropped.
struct Latest {
    phone: String,
    stop: Arc<AtomicBool>,
}

impl Latest {
    fn of(phone: &str) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let mut all = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        let earlier = all
            .get_or_insert_default()
            .insert(phone.to_string(), stop.clone());
        if let Some(earlier) = earlier {
            earlier.store(true, Ordering::Relaxed);
        }
        Self {
            phone: phone.to_string(),
            stop,
        }
    }

    fn over(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl Drop for Latest {
    fn drop(&mut self) {
        // Nobody waits for it any more, so one still at it ends.
        self.stop.store(true, Ordering::Relaxed);
        let mut all = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(all) = all.as_mut()
            && all
                .get(&self.phone)
                .is_some_and(|s| Arc::ptr_eq(s, &self.stop))
        {
            all.remove(&self.phone);
        }
    }
}

/// Searches of all phones at once: each reads the disk as fast as it can.
static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// Look for `wanted` for a phone: the answer's body. A search that hangs in a
/// folder keeps its turn, so that they do not pile up.
async fn find(home: PathBuf, wanted: Wanted, latest: &Latest) -> Value {
    let stop = latest.stop.clone();
    let search = async {
        let turn = TURNS.acquire().await;
        if latest.over() {
            return Ok(json!({ "ok": false, "error": "a newer search took its place" }));
        }
        tokio::task::spawn_blocking(move || {
            let _turn = turn;
            answer_from(&home, &wanted, &stop)
        })
        .await
    };
    match tokio::time::timeout(WITHIN, search).await {
        Ok(Ok(body)) => body,
        Ok(Err(e)) => json!({ "ok": false, "error": e.to_string() }),
        Err(_) => json!({ "ok": false, "error": "the search did not end in time" }),
    }
}

/// The answer to `asked`, which it names.
fn answer(asked: &NetworkPacket, mut body: Value) -> NetworkPacket {
    let id = asked.body.get("request").and_then(Value::as_str);
    if let Some(id) = id.filter(|id| id.len() <= 64) {
        body["request"] = json!(id);
    }
    NetworkPacket::new(FIND_FILE).with_body(body)
}

/// An answer comes back as the same type: not an ask.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

fn denied() -> Value {
    json!({ "ok": false, "error": NOT_PERMITTED })
}

/// Tell a phone that may not browse why, at once.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == FIND_FILE && !is_answer(packet) {
        let _ = sender.send_packet(&answer(packet, denied())).await;
    }
}

/// The plugin answering a phone's searches.
pub struct FindFilePlugin;

#[async_trait::async_trait]
impl Plugin for FindFilePlugin {
    fn name(&self) -> &'static str {
        "find_file"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[FIND_FILE]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[FIND_FILE]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != FIND_FILE || is_answer(packet) {
            return Ok(());
        }
        let may = |device: &str| super::pair::allows(device, Capability::Browse);
        // With pairing not required an unpaired phone gets this far.
        if !may(sender.device_id()) {
            return sender.send_packet(&answer(packet, denied())).await;
        }
        if !crate::events::current_config().find_files {
            let off = json!({ "ok": false, "off": true });
            return sender.send_packet(&answer(packet, off)).await;
        }
        let name = packet.body.get("name").and_then(Value::as_str);
        let Some(wanted) = name.and_then(Wanted::new) else {
            let wrong = json!({ "ok": false, "error": "that is not a name to look for" });
            return sender.send_packet(&answer(packet, wrong)).await;
        };
        let Some(home) = file_browse::browse_home() else {
            let none = json!({ "ok": false, "error": "this computer has no home folder" });
            return sender.send_packet(&answer(packet, none)).await;
        };
        // It takes seconds: the phone's other packets do not wait.
        let packet = packet.clone();
        let device = sender.device_id().to_string();
        let connection = sender.connection_id().to_string();
        let latest = Latest::of(&device);
        tokio::spawn(async move {
            let body = find(home, wanted, &latest).await;
            // What was found is not for a phone no longer let in.
            let body = if may(&device) { body } else { denied() };
            super::tasks::send_to(&device, &connection, &answer(&packet, body)).await;
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(name: &str) -> Wanted {
        Wanted::new(name).unwrap()
    }

    #[test]
    fn a_name_fits_by_all_its_words_whatever_their_case() {
        let tax = wanted("  Tax  2026 ");
        assert_eq!(tax.fit("tax 2026.pdf"), Some(Fit::Is));
        assert_eq!(tax.fit("Tax 2026 draft.pdf"), Some(Fit::Starts));
        assert_eq!(tax.fit("My TAX 2026.pdf"), Some(Fit::Holds));
        assert_eq!(tax.fit("2026-tax.pdf"), Some(Fit::Words));
        assert_eq!(tax.fit("tax 2025.pdf"), None);
        assert_eq!(wanted("notes.txt").fit("Notes.txt"), Some(Fit::Is));
        assert_eq!(wanted("வரி").fit("என் வரி.pdf"), Some(Fit::Holds));
        assert_eq!(wanted("ÑANDÚ").fit("ñandú.jpg"), Some(Fit::Is));
        assert_eq!(Wanted::new("  "), None);
        assert_eq!(Wanted::new(&"x".repeat(MAX_NAME + 1)), None);
    }

    #[test]
    fn folders_of_other_computers_are_told_from_disks() {
        let mounts = "\
36 35 98:0 / / rw,noatime shared:1 - ext4 /dev/root rw
40 36 0:40 / /home/me/My\\040NAS rw - cifs //nas/share rw
41 36 0:41 / /home/me/phone rw,nosuid shared:2 - fuse.sshfs me@phone:/ rw
42 36 8:17 / /home/me/usb rw shared:3 - fuseblk /dev/sdb1 rw
43 36 0:43 / /home/me/work rw - nfs4 box:/work rw
44 36 0:44 / /home/me/Vault rw - fuse.gocryptfs /home/me/.vault rw
a line that is not one";
        assert_eq!(
            far_folders(mounts),
            ["/home/me/My NAS", "/home/me/phone", "/home/me/work"].map(PathBuf::from)
        );
    }

    /// A throwaway home, and the test's turn on the state folder, held by
    /// the caller as long as it looks.
    fn temp_home(name: &str) -> (crate::state::TestState, PathBuf) {
        let state = crate::state::use_test_dirs();
        let home = std::env::temp_dir().join(format!("pd-find-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        (state, home)
    }

    fn put(home: &Path, file: &str) {
        let file = home.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "12345").unwrap();
    }

    fn names(answer: &Value) -> Vec<&str> {
        let files = answer["files"].as_array().unwrap();
        files.iter().map(|f| f["name"].as_str().unwrap()).collect()
    }

    fn found(home: &Path, name: &str) -> Value {
        answer_from(home, &wanted(name), &AtomicBool::new(false))
    }

    #[test]
    fn a_file_is_found_wherever_it_is_and_can_be_fetched_as_named() {
        let (_state, home) = temp_home("deep");
        put(&home, "Documents/Work/2026/Plan.odt");
        put(&home, "Documents/an old plan.txt");
        put(&home, "Planning/other.txt");
        let answer = found(&home, "plan");
        assert_eq!(answer["ok"], true);
        assert_eq!(names(&answer), ["Plan.odt", "Planning", "an old plan.txt"]);
        assert_eq!(
            (&answer["more"], &answer["part"]),
            (&json!(false), &json!(false))
        );
        let first = &answer["files"][0];
        assert_eq!(first["isDirectory"], false);
        assert_eq!(first["size"], 5);
        let path = home
            .join("Documents")
            .join("Work")
            .join("2026")
            .join("Plan.odt");
        assert_eq!(first["path"], path.display().to_string());
        assert_eq!(answer["files"][1]["isDirectory"], true);
        assert_eq!(answer["home"], home.display().to_string());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn nothing_hidden_or_filled_by_programs_is_found() {
        let (_state, home) = temp_home("hidden");
        for file in [
            ".ssh/plan",
            ".plan",
            "Documents/.git/plan",
            "site/node_modules/plan/plan.js",
            "seen/plan",
        ] {
            put(&home, file);
        }
        let answer = found(&home, "plan");
        assert_eq!(names(&answer), ["plan"]);
        assert_eq!(
            answer["files"][0]["path"],
            home.join("seen").join("plan").display().to_string()
        );
        // The folder itself is there to be opened by hand.
        assert_eq!(names(&found(&home, "node_modules")), ["node_modules"]);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The server's own state and config may lie in a folder in sight.
    #[test]
    fn the_servers_own_folders_are_stayed_out_of() {
        let (_state, home) = temp_home("own");
        put(&home, "state/plan");
        put(&home, "mine/plan");
        let real = home.canonicalize().unwrap();
        let out = |not_in: &[PathBuf]| {
            let bounds = Bounds {
                not_in,
                until: Instant::now() + LOOKS_FOR,
                at_most: LOOKS_AT,
                waiting: WAITING,
                stop: &AtomicBool::new(false),
            };
            look(&real, &wanted("plan"), &bounds).files
        };
        assert_eq!(out(&[]).len(), 2);
        assert_eq!(out(&[real.join("state")]), [real.join("mine").join("plan")]);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The browser opens none of them, so they take no other's place.
    #[cfg(unix)]
    #[test]
    fn names_the_browser_cannot_open_are_left_out() {
        use std::os::unix::ffi::OsStrExt;
        let (_state, home) = temp_home("names");
        put(&home, "aux.plan");
        put(&home, "a/plan");
        let odd = std::ffi::OsStr::from_bytes(b"plan \xff");
        std::fs::write(home.join(odd), "x").unwrap();
        let real = home.canonicalize().unwrap();
        let bounds = Bounds {
            not_in: &[],
            until: Instant::now() + LOOKS_FOR,
            at_most: LOOKS_AT,
            waiting: WAITING,
            stop: &AtomicBool::new(false),
        };
        let found = look(&real, &wanted("plan"), &bounds).files;
        assert_eq!(found, [real.join("a").join("plan")]);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed_out_of_home_or_in_a_circle() {
        let (_state, home) = temp_home("links");
        let outside = home.with_extension("outside");
        put(&outside, "plan.txt");
        put(&home, "a/plan.txt");
        std::os::unix::fs::symlink(&outside, home.join("out")).unwrap();
        std::os::unix::fs::symlink(&home, home.join("a").join("round")).unwrap();
        std::os::unix::fs::symlink(outside.join("plan.txt"), home.join("plan.txt")).unwrap();
        let answer = found(&home, "plan");
        assert_eq!(names(&answer), ["plan.txt"]);
        assert_eq!(
            answer["files"][0]["path"],
            home.join("a").join("plan.txt").display().to_string()
        );
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn of_many_the_best_are_kept_and_the_rest_told_of() {
        let (_state, home) = temp_home("many");
        for n in 0..MOST * 21 {
            put(&home, &format!("a/a plan {n}.txt"));
        }
        put(&home, "z/z/z/plan.txt");
        let answer = found(&home, "plan");
        assert_eq!(answer["files"].as_array().unwrap().len(), MOST);
        assert_eq!(names(&answer)[0], "plan.txt", "the last one looked at");
        assert_eq!(
            (&answer["more"], &answer["part"]),
            (&json!(true), &json!(false))
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_search_that_ends_early_says_so() {
        let (_state, home) = temp_home("early");
        for n in 0..10 {
            put(&home, &format!("plan {n}"));
        }
        let real = home.canonicalize().unwrap();
        put(&home, "a/x");
        put(&home, "b/x");
        let look = |until, at_most, waiting, stop: bool| {
            let bounds = Bounds {
                not_in: &[],
                until,
                at_most,
                waiting,
                stop: &AtomicBool::new(stop),
            };
            let found = look(&real, &wanted("plan"), &bounds);
            (found.files.len(), found.part)
        };
        let later = Instant::now() + LOOKS_FOR;
        assert_eq!(look(later, 100, 2, false), (10, false));
        assert!(look(later, 4, 2, false).1);
        assert_eq!(look(later, 100, 1, false), (10, true), "too many folders");
        assert_eq!(look(Instant::now(), 100, 2, false), (0, true));
        assert_eq!(look(later, 100, 2, true), (0, true));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_phones_newer_search_ends_its_earlier_one_only() {
        let (first, other) = (Latest::of("find-a"), Latest::of("find-b"));
        let second = Latest::of("find-a");
        assert_eq!(
            (first.over(), second.over(), other.over()),
            (true, false, false)
        );
        drop(first);
        let third = Latest::of("find-a");
        assert!(
            second.over(),
            "the earlier one's end left the newer one listed"
        );
        assert!(!third.over());
    }

    struct Phone(Mutex<Vec<NetworkPacket>>);

    #[async_trait::async_trait]
    impl DeviceSender for Phone {
        fn device_id(&self) -> &str {
            "phone-of-no-one"
        }
        fn connection_id(&self) -> &str {
            "phone-of-no-one"
        }
        async fn send_packet(&self, packet: &NetworkPacket) -> Result<()> {
            self.0.lock().unwrap().push(packet.clone());
            Ok(())
        }
    }

    /// A phone that may not is told so at once, and an answer is no ask.
    #[tokio::test]
    async fn a_phone_that_may_not_browse_is_told_why() {
        let phone = Phone(Default::default());
        let ask = NetworkPacket::new(FIND_FILE).with_body(json!({"request": "r1", "name": "x"}));
        crate::plugins::answer_denied(&ask, &phone).await;
        let said = NetworkPacket::new(FIND_FILE).with_body(json!({"ok": true}));
        crate::plugins::answer_denied(&said, &phone).await;
        FindFilePlugin.handle_packet(&said, &phone).await.unwrap();
        let sent = phone.0.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].body["request"], "r1");
        assert_eq!(sent[0].body["error"], NOT_PERMITTED);
    }
}
