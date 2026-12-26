//! A link for a browser: files of this computer given to any browser on the
//! home network, and files taken from one, at an address made for the
//! occasion, with no app on the other side.
//!
//! This is the part both programs share: the owner's **asks**
//! (`<state>/browser_link_out/<id>.json`) and the server's **status**
//! (`<state>/browser_link.json`, owner-only: the address in it is the key).
//! The server makes and ends the link (`server/src/browser_link.rs`). One
//! link at a time: a new one ends the last.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::approval::is_valid_id;
use super::paths::{BROWSER_LINK_DIR, BROWSER_LINK_FILE};

/// How long a link lasts unless the owner says otherwise.
pub const DEFAULT_MINUTES: u32 = 10;
pub const MIN_MINUTES: u32 = 1;
pub const MAX_MINUTES: u32 = 120;
/// The most files one link gives.
pub const MAX_FILES: usize = 100;
/// How long an ask waits for the server before it is dropped: a link made a
/// minute after it was asked for would surprise.
pub const REQUEST_TTL_SECS: u64 = 60;
/// A status not rewritten for this long was left by a server that no longer
/// runs (it rewrites one every few seconds while a link is on).
pub const STATUS_FRESH_SECS: u64 = 15;

/// What the asker of a link ended by a later ask is told.
pub const REPLACED: &str = "The link ended at once: another was asked for, or it was stopped.";

/// What the owner asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Start {
        /// The files to give, by their full paths.
        files: Vec<PathBuf>,
        /// Whether the page also takes files.
        receive: bool,
        minutes: u32,
    },
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub action: Action,
    pub created_unix: u64,
    /// The same moment in nanoseconds: the order of two asks of one second.
    pub created_nanos: u64,
}

impl Request {
    pub fn new(action: Action, now_unix: u64) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            action,
            created_unix: now_unix,
            created_nanos: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|since| u64::try_from(since.as_nanos()).ok())
                .unwrap_or(0),
        }
    }
}

/// Leave `request` for the server.
pub fn request(state_dir: &Path, request: &Request) -> io::Result<()> {
    if !is_valid_id(&request.id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a valid request id",
        ));
    }
    let dir = state_dir.join(BROWSER_LINK_DIR);
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(format!("{}.json", request.id));
    let tmp = file.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_string(request).map_err(io::Error::other)?,
    )?;
    crate::atomic_file::replace(&tmp, &file)
}

/// Take every waiting ask, oldest first (the server's side). Each file is
/// removed once read; a stale or unreadable one is dropped, and so is one
/// whose writer ended half way, and a [`note_over`] nobody read.
pub fn take_all(state_dir: &Path, now_unix: u64) -> Vec<Request> {
    let Ok(entries) = std::fs::read_dir(state_dir.join(BROWSER_LINK_DIR)) else {
        return Vec::new();
    };
    let mut taken: Vec<Request> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let Some(stem) = path.file_name()?.to_str()?.strip_suffix(".json") else {
                // One being written or not yet read, unless it is old.
                let age = entry.metadata().ok()?.modified().ok()?.elapsed().ok()?;
                if age.as_secs() > REQUEST_TTL_SECS {
                    let _ = std::fs::remove_file(&path);
                }
                return None;
            };
            let raw = std::fs::read_to_string(&path);
            let _ = std::fs::remove_file(&path);
            let request: Request = serde_json::from_str(&raw.ok()?).ok()?;
            let fresh = request.created_unix <= now_unix
                && now_unix - request.created_unix <= REQUEST_TTL_SECS;
            (fresh && request.id == stem).then_some(request)
        })
        .collect();
    taken.sort_by_key(|r| (r.created_unix, r.created_nanos));
    taken
}

/// Say that the ask `id` is over: a stop done, or a link ended by a later
/// ask, perhaps before its asker saw the address (the server's side). The
/// word goes with the asker's look, or after a while ([`take_all`]).
pub fn note_over(state_dir: &Path, id: &str) {
    if is_valid_id(id) {
        let _ = std::fs::write(over_file(state_dir, id), "");
    }
}

/// Whether the server said that the ask `id` is over; said once.
pub fn take_over(state_dir: &Path, id: &str) -> bool {
    is_valid_id(id) && std::fs::remove_file(over_file(state_dir, id)).is_ok()
}

fn over_file(state_dir: &Path, id: &str) -> PathBuf {
    state_dir.join(BROWSER_LINK_DIR).join(format!("{id}.over"))
}

/// Whether the ask `id` still waits for the server.
pub fn is_waiting(state_dir: &Path, id: &str) -> bool {
    is_valid_id(id)
        && state_dir
            .join(BROWSER_LINK_DIR)
            .join(format!("{id}.json"))
            .exists()
}

/// A file a link gives, and how often it was taken whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Given {
    pub name: String,
    pub size: u64,
    pub taken: u32,
}

/// The server's word on the link: on file only while there is one, or why
/// the last ask came to nothing.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The ask this answers ([`Request::id`]): the word on an earlier link
    /// is not the answer to a new ask.
    pub request: String,
    /// Where a browser finds it, the likeliest first. Whoever has one gets
    /// in, so they are never logged.
    pub urls: Vec<String>,
    pub files: Vec<Given>,
    pub receive: bool,
    /// The names of the files that came.
    pub received: Vec<String>,
    pub until_unix: u64,
    pub updated_unix: u64,
    pub error: Option<String>,
}

// Never printed: a debug line must not leak the address.
impl std::fmt::Debug for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Status(on: {})", !self.urls.is_empty())
    }
}

impl Status {
    /// A link that could not be made, and why.
    pub fn failed(request: &str, why: impl Into<String>, now_unix: u64) -> Self {
        Self {
            request: request.to_string(),
            urls: Vec::new(),
            files: Vec::new(),
            receive: false,
            received: Vec::new(),
            until_unix: now_unix,
            updated_unix: now_unix,
            error: Some(why.into()),
        }
    }

    /// Whether the link is on at `now_unix`: made, not over, and its server
    /// still running.
    pub fn is_on(&self, now_unix: u64) -> bool {
        !self.urls.is_empty()
            && now_unix < self.until_unix
            && now_unix.saturating_sub(self.updated_unix) <= STATUS_FRESH_SECS
    }
}

/// Write the status, readable by the owner only.
pub fn write_status(state_dir: &Path, status: &Status) -> io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let json = serde_json::to_string(status).map_err(io::Error::other)?;
    let file = state_dir.join(BROWSER_LINK_FILE);
    let tmp = file.with_extension("json.tmp");
    crate::secure_fs::write_private(&tmp, json.as_bytes())?;
    crate::atomic_file::replace(&tmp, &file)
}

/// The status on file, if any and readable.
pub fn read_status(state_dir: &Path) -> Option<Status> {
    let raw = std::fs::read_to_string(state_dir.join(BROWSER_LINK_FILE)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Take the status off file: no link.
pub fn clear_status(state_dir: &Path) {
    let _ = std::fs::remove_file(state_dir.join(BROWSER_LINK_FILE));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pd-browser-link-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn an_ask_is_taken_once_and_a_late_one_dropped() {
        let dir = dir("asks");
        let start = Request::new(
            Action::Start {
                files: vec!["/home/me/a b.txt".into()],
                receive: true,
                minutes: 10,
            },
            100,
        );
        request(&dir, &start).unwrap();
        request(&dir, &Request::new(Action::Stop, 30)).unwrap();
        assert_eq!(
            take_all(&dir, 101),
            vec![start.clone()],
            "the old one is dropped"
        );
        assert_eq!(take_all(&dir, 101), vec![], "taken once");
        // A stop asked in the second of its start ends it, not the reverse.
        let mut two = [start.clone(), Request::new(Action::Stop, 100)];
        two[0].id = "z".into();
        two[1].id = "a".into();
        request(&dir, &two[1]).unwrap();
        request(&dir, &two[0]).unwrap();
        assert!(is_waiting(&dir, "z"));
        assert_eq!(take_all(&dir, 101), two);
        assert!(!is_waiting(&dir, "z"));
        // One being written stays; one whose writer ended goes.
        let half = dir.join(BROWSER_LINK_DIR).join("h.json.tmp");
        let file = std::fs::File::create(&half).unwrap();
        assert_eq!(take_all(&dir, 101), vec![]);
        assert!(half.exists());
        let long_ago =
            std::time::SystemTime::now() - std::time::Duration::from_secs(REQUEST_TTL_SECS + 5);
        file.set_modified(long_ago).unwrap();
        drop(file);
        assert_eq!(take_all(&dir, 101), vec![]);
        assert!(!half.exists());
        // The word that an ask is over is no ask, and is read once.
        assert!(!take_over(&dir, "z"));
        note_over(&dir, "z");
        assert_eq!(take_all(&dir, 101), vec![]);
        assert!(take_over(&dir, "z"));
        assert!(!take_over(&dir, "z"));
        let mut bad = Request::new(Action::Stop, 100);
        bad.id = "../x".into();
        assert!(request(&dir, &bad).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_status_is_on_until_its_end_or_its_server_s() {
        let dir = dir("status");
        let status = Status {
            urls: vec!["http://192.168.1.5:1750/abc/".into()],
            until_unix: 700,
            ..Status::failed("a", "", 100)
        };
        assert!(status.is_on(105));
        assert!(!status.is_on(100 + STATUS_FRESH_SECS + 1), "nobody runs it");
        assert!(!status.is_on(700), "over");
        assert!(!Status::failed("a", "no", 100).is_on(100));
        assert!(!format!("{status:?}").contains("192"), "never printed");
        write_status(&dir, &status).unwrap();
        assert_eq!(read_status(&dir), Some(status));
        clear_status(&dir);
        assert_eq!(read_status(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
