//! Files a phone nearby offers with Quick Share, for the owner to take or
//! not. The server lists every offer that waits in
//! `<state>/quick_share_offers.json` (it is the only writer); the desktop
//! app answers one with `<state>/quick_share_answers/<id>.json`, as with a
//! held session (`approval`). No answer within [`ASK_SECS`] is a no.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::approval::is_valid_id;
use super::paths::{QUICK_SHARE_ANSWERS_DIR, QUICK_SHARE_OFFERS_FILE};

/// How long an offer waits before it is refused.
pub const ASK_SECS: u64 = 60;

/// How many names an offer lists; the rest are a count.
pub const NAMES: usize = 6;

/// One offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// The server's name for it; also the answer's file name.
    pub id: String,
    /// What the sender calls itself: anybody can take any name, so the
    /// number is what tells who it is.
    pub from: String,
    /// The number the sender's screen shows too.
    pub pin: String,
    /// The first [`NAMES`] files' names.
    pub names: Vec<String>,
    pub count: usize,
    pub bytes: u64,
    pub asked_unix: u64,
}

impl Offer {
    pub fn is_open(&self, now_unix: u64) -> bool {
        self.remaining(now_unix) > 0
    }

    /// Seconds left to answer.
    pub fn remaining(&self, now_unix: u64) -> u64 {
        (self.asked_unix + ASK_SECS).saturating_sub(now_unix)
    }
}

#[derive(Serialize, Deserialize)]
struct Answer {
    accept: bool,
    answered_unix: u64,
}

/// Replace the list (the server's side).
pub fn write_offers(state_dir: &Path, offers: &[Offer]) -> io::Result<()> {
    write(
        &state_dir.join(QUICK_SHARE_OFFERS_FILE),
        &serde_json::to_string(offers).map_err(io::Error::other)?,
    )
}

/// The offers still open at `now_unix`.
pub fn read_offers(state_dir: &Path, now_unix: u64) -> Vec<Offer> {
    std::fs::read_to_string(state_dir.join(QUICK_SHARE_OFFERS_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<Offer>>(&raw).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|o| o.is_open(now_unix) && is_valid_id(&o.id))
        .collect()
}

/// Answer an offer (the app's side).
pub fn answer(state_dir: &Path, id: &str, accept: bool, now_unix: u64) -> io::Result<()> {
    let path = answer_path(state_dir, id)?;
    std::fs::create_dir_all(state_dir.join(QUICK_SHARE_ANSWERS_DIR))?;
    let answer = Answer {
        accept,
        answered_unix: now_unix,
    };
    write(
        &path,
        &serde_json::to_string(&answer).map_err(io::Error::other)?,
    )
}

/// Whether an answer to the offer waits for the server.
pub fn is_answered(state_dir: &Path, id: &str) -> bool {
    answer_path(state_dir, id).is_ok_and(|path| path.exists())
}

/// Take the answer to an offer, if there is one (the server's side).
pub fn take_answer(state_dir: &Path, id: &str, now_unix: u64) -> Option<bool> {
    let path = answer_path(state_dir, id).ok()?;
    let raw = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    let answer: Answer = serde_json::from_str(&raw).ok()?;
    let fresh = answer.answered_unix <= now_unix && now_unix - answer.answered_unix <= ASK_SECS;
    fresh.then_some(answer.accept)
}

/// Forget every offer and answer: an earlier server's.
pub fn clear(state_dir: &Path) {
    let _ = std::fs::remove_file(state_dir.join(QUICK_SHARE_OFFERS_FILE));
    let _ = std::fs::remove_dir_all(state_dir.join(QUICK_SHARE_ANSWERS_DIR));
}

fn answer_path(state_dir: &Path, id: &str) -> io::Result<PathBuf> {
    if !is_valid_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not an offer's id",
        ));
    }
    Ok(state_dir
        .join(QUICK_SHARE_ANSWERS_DIR)
        .join(format!("{id}.json")))
}

fn write(path: &Path, json: &str) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    crate::secure_fs::write_private(&tmp, json.as_bytes())?;
    crate::atomic_file::replace(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offer_waits_is_answered_once_and_runs_out() {
        let dir = std::env::temp_dir().join(format!("pd-qs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let offer = Offer {
            id: "a-1".into(),
            from: "A phone".into(),
            pin: "0042".into(),
            names: vec!["a.jpg".into()],
            count: 1,
            bytes: 5,
            asked_unix: 100,
        };
        write_offers(&dir, std::slice::from_ref(&offer)).unwrap();
        assert_eq!(read_offers(&dir, 159), [offer]);
        assert!(read_offers(&dir, 160).is_empty());
        assert_eq!(take_answer(&dir, "a-1", 110), None);
        assert!(!is_answered(&dir, "a-1"));
        answer(&dir, "a-1", true, 110).unwrap();
        assert!(is_answered(&dir, "a-1"));
        assert_eq!(take_answer(&dir, "a-1", 111), Some(true));
        assert_eq!(take_answer(&dir, "a-1", 111), None, "once");
        answer(&dir, "a-1", true, 10).unwrap();
        assert_eq!(take_answer(&dir, "a-1", 111), None, "an old one");
        assert!(answer(&dir, "../up", true, 1).is_err());
        clear(&dir);
        assert!(read_offers(&dir, 110).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
