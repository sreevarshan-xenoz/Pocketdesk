//! Files the desktop has sent, or tried to send, to phones (roadmap F7b).
//!
//! The server records each request it takes from the outbox in
//! `<state>/sent.json` and updates it as the transfer goes, keeping
//! [`KEEP`] entries; the desktop app lists them. Only the server writes the
//! file, so a reader never has to merge.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::paths::SENT_FILE;

/// How many sent files the list remembers.
pub const KEEP: usize = 50;

/// Where a send stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
pub enum SentState {
    /// Its device is away, and it goes when that device connects (deliver
    /// later).
    Waiting,
    /// The phone was told about it and has not fetched it yet.
    Offered,
    /// The phone saved it.
    Sent,
    /// It did not reach the phone, and why.
    Failed(String),
}

/// One file sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentFile {
    /// The outbox request's id.
    pub id: String,
    pub name: String,
    /// The file on this computer.
    pub path: String,
    pub size: u64,
    pub device_id: String,
    pub sent_unix: u64,
    pub state: SentState,
    /// What the person should know beside the state: what a folder send
    /// (T6b) left out. Absent in lists written before it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Asked to go when its device connects: one its device left before
    /// taking waits for it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub later: bool,
}

impl SentFile {
    /// Whether it can wait again once offered: a folder's files may be there
    /// in part, and would all go a second time.
    pub fn waits_again(&self) -> bool {
        self.later && !self.name.ends_with('/')
    }

    /// Whether it waits for its device, or would again: it is on its way,
    /// and its device may yet leave without it.
    pub fn may_wait(&self) -> bool {
        match self.state {
            SentState::Waiting => true,
            SentState::Offered => self.waits_again(),
            _ => false,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct SentList {
    files: Vec<SentFile>,
}

/// The sent files, oldest first. A missing or unreadable list is empty.
pub fn read(state_dir: &Path) -> Vec<SentFile> {
    std::fs::read_to_string(state_dir.join(SENT_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str::<SentList>(&raw).ok())
        .map(|list| list.files)
        .unwrap_or_default()
}

/// Add `file`, or put it in the place of its own earlier row (one that
/// waited and now goes), dropping the oldest beyond [`KEEP`] but never one
/// that waits or may again: the list is what remembers it. The caller serializes
/// calls; the file is replaced whole.
pub fn record(state_dir: &Path, file: SentFile) -> io::Result<()> {
    let mut files = read(state_dir);
    match files.iter_mut().find(|f| f.id == file.id) {
        Some(row) => *row = file,
        None => files.push(file),
    }
    let mut excess = files.len().saturating_sub(KEEP);
    files.retain(|f| {
        let dropped = excess > 0 && !f.may_wait();
        excess -= usize::from(dropped);
        !dropped
    });
    write(state_dir, files)
}

/// Set the state of the send `id`; nothing happens if it is no longer
/// listed.
pub fn update(state_dir: &Path, id: &str, state: SentState) -> io::Result<()> {
    let mut files = read(state_dir);
    let Some(file) = files.iter_mut().find(|f| f.id == id) else {
        return Ok(());
    };
    file.state = state;
    write(state_dir, files)
}

/// Fail every send still offered, with `reason`: a server that stopped
/// held its offers in memory, so none of them can be taken now (BD2). One
/// that was to go when its device connects waits for it again instead.
/// Returns how many. A list with none is not written.
pub fn settle_offered(state_dir: &Path, reason: &str) -> io::Result<usize> {
    let mut files = read(state_dir);
    let mut settled = 0;
    for file in files.iter_mut().filter(|f| f.state == SentState::Offered) {
        file.state = if file.waits_again() {
            SentState::Waiting
        } else {
            SentState::Failed(reason.to_string())
        };
        settled += 1;
    }
    if settled > 0 {
        write(state_dir, files)?;
    }
    Ok(settled)
}

fn write(state_dir: &Path, files: Vec<SentFile>) -> io::Result<()> {
    let json = serde_json::to_string(&SentList { files }).map_err(io::Error::other)?;
    let path = state_dir.join(SENT_FILE);
    let tmp = crate::atomic_file::temp_beside(&path);
    std::fs::create_dir_all(state_dir)?;
    std::fs::write(&tmp, json)?;
    crate::atomic_file::replace(&tmp, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One on its way to a device that may yet leave is not dropped from a
    /// full list: only the list could make it wait again.
    #[test]
    fn a_file_that_may_wait_again_is_never_dropped() {
        let dir = std::env::temp_dir().join(format!("ll-sent-may-wait-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let row = |id: &str, state: SentState, later: bool| SentFile {
            id: id.to_string(),
            name: "a.txt".to_string(),
            path: "/x/a.txt".to_string(),
            size: 1,
            device_id: "phone".to_string(),
            sent_unix: 1,
            state,
            note: None,
            later,
        };
        record(&dir, row("going", SentState::Offered, true)).unwrap();
        record(&dir, row("plain", SentState::Offered, false)).unwrap();
        for n in 0..KEEP {
            record(&dir, row(&n.to_string(), SentState::Sent, false)).unwrap();
        }
        let kept: Vec<String> = read(&dir).into_iter().map(|f| f.id).collect();
        assert_eq!(kept.len(), KEEP);
        assert!(kept.contains(&"going".to_string()));
        assert!(!kept.contains(&"plain".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-sent-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(n: u64) -> SentFile {
        SentFile {
            id: format!("id-{n}"),
            name: format!("f{n}.pdf"),
            path: format!("/home/me/f{n}.pdf"),
            size: n,
            device_id: "phone".to_string(),
            sent_unix: n,
            state: SentState::Offered,
            note: None,
            later: false,
        }
    }

    #[test]
    fn sent_files_are_kept_newest_last_up_to_the_limit() {
        let dir = temp_dir("keep");
        assert!(read(&dir).is_empty());
        for n in 0..(KEEP as u64 + 3) {
            record(&dir, file(n)).unwrap();
        }
        let files = read(&dir);
        assert_eq!(files.len(), KEEP);
        assert_eq!(files.first(), Some(&file(3)));
    }

    #[test]
    fn a_note_is_kept_and_a_row_without_one_still_reads() {
        let dir = temp_dir("note");
        let mut noted = file(1);
        noted.note = Some("2 files left out".to_string());
        record(&dir, noted.clone()).unwrap();
        assert_eq!(read(&dir), [noted]);
        // A row without one is written as before notes existed, and such
        // a row still reads.
        let plain = serde_json::to_string(&file(2)).unwrap();
        assert!(!plain.contains("note"), "{plain}");
        std::fs::write(dir.join(SENT_FILE), format!(r#"{{"files":[{plain}]}}"#)).unwrap();
        assert_eq!(read(&dir), [file(2)]);
    }

    #[test]
    fn a_send_is_updated_by_its_id() {
        let dir = temp_dir("update");
        record(&dir, file(1)).unwrap();
        record(&dir, file(2)).unwrap();
        update(
            &dir,
            "id-1",
            SentState::Failed("phone not connected".into()),
        )
        .unwrap();
        update(&dir, "id-2", SentState::Sent).unwrap();
        update(&dir, "gone", SentState::Sent).unwrap();
        let files = read(&dir);
        assert_eq!(
            files[0].state,
            SentState::Failed("phone not connected".into())
        );
        assert_eq!(files[1].state, SentState::Sent);
    }

    /// BD2: a send still offered when the server stopped was never taken
    /// (offers live in memory), and stayed "waiting to be taken" for good,
    /// with no Send again; at start it is failed, saying so.
    #[test]
    fn sends_left_offered_by_a_stopped_server_are_failed() {
        let dir = temp_dir("settle");
        record(&dir, file(1)).unwrap();
        record(&dir, file(2)).unwrap();
        update(&dir, "id-2", SentState::Sent).unwrap();
        // Review: a row already failed, and a row's note, are kept.
        let mut noted = file(3);
        noted.state = SentState::Failed("no room".into());
        noted.note = Some("2 files left out".into());
        record(&dir, noted.clone()).unwrap();
        assert_eq!(settle_offered(&dir, "stopped").unwrap(), 1);
        let files = read(&dir);
        assert_eq!(files[0].state, SentState::Failed("stopped".into()));
        assert_eq!(files[1].state, SentState::Sent);
        assert_eq!(files[2], noted);
        assert_eq!(settle_offered(&dir, "stopped").unwrap(), 0, "nothing left");
        assert_eq!(
            settle_offered(&temp_dir("settle-none"), "stopped").unwrap(),
            0
        );
    }

    /// Deliver later: a row that waits is never the one dropped for room,
    /// is replaced where it stands when it goes, and waits again after a
    /// restart (a folder's does not: part of it may be there).
    #[test]
    fn a_waiting_send_is_kept_replaced_in_place_and_waits_again() {
        let dir = temp_dir("waiting");
        let mut waiting = file(1);
        waiting.state = SentState::Waiting;
        waiting.later = true;
        record(&dir, waiting.clone()).unwrap();
        for n in 2..(KEEP as u64 + 4) {
            record(&dir, file(n)).unwrap();
        }
        let files = read(&dir);
        assert_eq!(files.len(), KEEP);
        assert_eq!(files[0], waiting);
        assert_eq!(files[1], file(5), "the oldest others made the room");

        waiting.state = SentState::Offered;
        record(&dir, waiting.clone()).unwrap();
        assert_eq!(read(&dir)[0], waiting, "in its own place, once");
        assert_eq!(read(&dir).len(), KEEP);

        let mut folder = waiting.clone();
        folder.id = "folder".into();
        folder.name = "Trip/".into();
        record(&dir, folder).unwrap();
        settle_offered(&dir, "stopped").unwrap();
        let files = read(&dir);
        let state = |id: &str| files.iter().find(|f| f.id == id).map(|f| f.state.clone());
        let failed = Some(SentState::Failed("stopped".into()));
        assert_eq!(state("folder"), failed);
        assert_eq!(state("id-9"), failed);
        // The list was full with the first already offered: it made room.
        let mut again = waiting;
        again.id = "again".into();
        record(&dir, again).unwrap();
        settle_offered(&dir, "stopped").unwrap();
        let files = read(&dir);
        assert_eq!(files.last().unwrap().state, SentState::Waiting);
    }

    #[test]
    fn a_corrupt_list_reads_as_empty_and_is_replaced() {
        let dir = temp_dir("corrupt");
        std::fs::write(dir.join(SENT_FILE), "{not json").unwrap();
        assert!(read(&dir).is_empty());
        record(&dir, file(1)).unwrap();
        assert_eq!(read(&dir), [file(1)]);
    }

    #[test]
    fn the_state_reads_naturally_in_json() {
        let json = serde_json::to_string(&SentState::Failed("x".into())).unwrap();
        assert_eq!(json, r#"{"state":"failed","reason":"x"}"#);
        let json = serde_json::to_string(&SentState::Sent).unwrap();
        assert_eq!(json, r#"{"state":"sent"}"#);
    }
}
