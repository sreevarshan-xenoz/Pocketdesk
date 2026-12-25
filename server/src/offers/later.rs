//! Files that wait for their device (deliver later): asked for while the
//! phone or computer was away, they go when it connects. The sent list is
//! what remembers them, so they outlive the server: a row that is
//! [`SentState::Waiting`] is one to try. Each wait ends: it goes, the owner
//! cancels it, its device is unpaired, the setting is turned off, or
//! [`WAITS_FOR`] passes. The file is read when it goes, not when it was
//! asked for, and every check of a send is made then.

use std::path::Path;

use pocketdesk_core::local::outbox::SendRequest;
use pocketdesk_core::local::sent::{self, SentFile, SentState};

/// How many files wait at once, for every device together.
pub(super) const MAX_WAITING: usize = 20;
/// How long one waits.
pub(super) const WAITS_FOR: u64 = 7 * 24 * 60 * 60;

/// What a wait depends on, asked at the moment.
pub(super) struct Now<'a> {
    pub unix: u64,
    /// Settings "Send files later".
    pub on: bool,
    /// Whether files reach the device now.
    pub reaches: &'a dyn Fn(&str) -> bool,
    /// Whether the device is paired and may take files; `None` when that
    /// cannot be read now.
    pub may_take: &'a dyn Fn(&str) -> Option<bool>,
}

/// Keep `request` waiting if being away is all that stops it. Back comes
/// the request to deliver now: its device is there, it was not asked to
/// wait, or something else is wrong with it, which delivering it says. One
/// the list could not take (a full disk) goes to `unwritten`, to be held at
/// the next look: its own file is gone already.
pub(super) fn hold(
    dir: &Path,
    request: SendRequest,
    now: &Now<'_>,
    unwritten: &mut Vec<SendRequest>,
) -> Option<SendRequest> {
    if !request.later || !now.on {
        return Some(request);
    }
    // Not known whether its device may take it: it waits until that is.
    let may_take = (now.may_take)(&request.device_id);
    if may_take == Some(false) || (may_take.is_some() && (now.reaches)(&request.device_id)) {
        return Some(request);
    }
    let path = Path::new(&request.path);
    let Some((name, size)) = fit_to_wait(path) else {
        return Some(request);
    };
    let _guard = super::sent_lock().lock().unwrap_or_else(|e| e.into_inner());
    let waiting = sent::read(dir).iter().filter(|f| f.may_wait()).count();
    let state = if waiting < MAX_WAITING {
        SentState::Waiting
    } else {
        SentState::Failed(format!(
            "{MAX_WAITING} files are waiting already: cancel one first"
        ))
    };
    let row = SentFile {
        id: request.id.clone(),
        name,
        path: request.path.clone(),
        size,
        device_id: request.device_id.clone(),
        sent_unix: request.created_unix,
        state,
        note: None,
        later: true,
    };
    match sent::record(dir, row) {
        Ok(()) => tracing::info!("A file for {} waits until it connects", request.device_id),
        Err(e) => {
            tracing::debug!("Could not record the waiting file: {e}");
            unwritten.push(request);
        }
    }
    None
}

/// The name and size the row of `path` shows, if it could be sent now.
fn fit_to_wait(path: &Path) -> Option<(String, u64)> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    if super::is_servers_own(path, &crate::plugins::file_browse::private_dirs()) {
        return None;
    }
    if path.is_dir() {
        // Walked, and its size known, only when it goes.
        return pocketdesk_core::protocol::relpath::component_problem(&name)
            .is_none()
            .then(|| (format!("{name}/"), 0));
    }
    let size = std::fs::metadata(path).ok().filter(|m| m.is_file())?.len();
    (size <= super::MAX_FILE_BYTES).then_some((name, size))
}

/// End the waits that are over, and hand back those whose device is there.
/// Each of these is marked offered at once, so the next look cannot send it
/// a second time while the first is still reading a folder.
pub(super) fn due(dir: &Path, now: &Now<'_>) -> Vec<SendRequest> {
    let _guard = super::sent_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut going = Vec::new();
    for file in sent::read(dir) {
        if file.state != SentState::Waiting {
            continue;
        }
        let may_take = (now.may_take)(&file.device_id);
        let state = if !now.on {
            SentState::Failed("\"Send files later\" was turned off in Settings".to_string())
        } else if now.unix.saturating_sub(file.sent_unix) > WAITS_FOR {
            SentState::Failed("it did not connect within 7 days".to_string())
        } else if may_take == Some(false) {
            SentState::Failed("it is no longer paired, or may no longer take files".to_string())
        } else if may_take.is_some() && (now.reaches)(&file.device_id) {
            SentState::Offered
        } else {
            continue;
        };
        let goes = state == SentState::Offered;
        if let Err(e) = sent::update(dir, &file.id, state) {
            // Not written, not sent: a row that cannot be marked would go
            // again at every look.
            tracing::warn!("Could not update the sent list: {e}");
            continue;
        }
        if goes {
            tracing::info!("{} is back: a file waiting for it goes", file.device_id);
            going.push(SendRequest {
                id: file.id,
                device_id: file.device_id,
                path: file.path,
                created_unix: file.sent_unix,
                later: true,
            });
        }
    }
    going
}

/// Whether anything waits.
pub(super) fn any(dir: &Path) -> bool {
    sent::read(dir)
        .iter()
        .any(|f| f.state == SentState::Waiting)
}

/// The send `id` ended without its device taking it. If it was to wait and
/// the device has left (`reaches`), it waits again; true when it does.
pub(super) fn waits_again(dir: &Path, id: &str, reaches: &dyn Fn(&str) -> bool) -> bool {
    let _guard = super::sent_lock().lock().unwrap_or_else(|e| e.into_inner());
    let again = sent::read(dir).iter().any(|f| {
        f.id == id && f.state == SentState::Offered && f.waits_again() && !reaches(&f.device_id)
    });
    again && sent::update(dir, id, SentState::Waiting).is_ok()
}

/// The owner cancelled the send `id`, which waits or waited a moment ago:
/// its row ends here, so a delivery about to start sees it ([`is_over`]).
/// Back comes the row, for the caller to stop what of it moves already;
/// `None` when no such send is open.
pub(super) fn cancel_in(dir: &Path, id: &str, why: &str) -> Option<SentFile> {
    let _guard = super::sent_lock().lock().unwrap_or_else(|e| e.into_inner());
    let open = sent::read(dir).into_iter().find(|f| {
        f.id == id && f.later && matches!(f.state, SentState::Waiting | SentState::Offered)
    })?;
    sent::update(dir, id, SentState::Failed(why.to_string())).ok()?;
    Some(open)
}

/// Record `row` as its delivery starts; false when the owner cancelled it
/// since it was due, and it is not to go.
pub(super) fn start(dir: &Path, row: SentFile) -> bool {
    let _guard = super::sent_lock().lock().unwrap_or_else(|e| e.into_inner());
    if over_in(dir, &row.id) {
        tracing::info!("A file that waited was cancelled as its device came back");
        return false;
    }
    if let Err(e) = sent::record(dir, row) {
        tracing::warn!("Could not record the sent file: {e}");
    }
    true
}

/// Whether the send `id` has ended: cancelled, while its delivery starts.
pub(super) fn is_over(dir: &Path, id: &str) -> bool {
    let _guard = super::sent_lock().lock().unwrap_or_else(|e| e.into_inner());
    over_in(dir, id)
}

fn over_in(dir: &Path, id: &str) -> bool {
    sent::read(dir)
        .iter()
        .any(|f| f.id == id && matches!(f.state, SentState::Failed(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocketdesk_core::local::outbox;

    /// [`super::hold`], where the list can be written.
    fn hold(dir: &Path, request: SendRequest, now: &Now<'_>) -> Option<SendRequest> {
        let mut unwritten = Vec::new();
        let goes = super::hold(dir, request, now, &mut unwritten);
        assert!(unwritten.is_empty());
        goes
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-later-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn at<'a>(
        unix: u64,
        reaches: &'a dyn Fn(&str) -> bool,
        may_take: &'a dyn Fn(&str) -> Option<bool>,
    ) -> Now<'a> {
        Now {
            unix,
            on: true,
            reaches,
            may_take,
        }
    }

    fn a_file(dir: &Path, name: &str) -> String {
        let path = dir.join(name);
        std::fs::write(&path, b"words").unwrap();
        path.to_str().unwrap().to_string()
    }

    fn states(dir: &Path) -> Vec<SentState> {
        sent::read(dir).into_iter().map(|f| f.state).collect()
    }

    #[test]
    fn a_file_for_a_phone_away_waits_and_goes_once_when_it_connects() {
        let dir = temp_dir("goes");
        let file = a_file(&dir, "report.pdf");
        let asked = outbox::request_later(&dir, "phone-a", &file, 100).unwrap();
        assert!(hold(&dir, asked.clone(), &at(100, &|_| false, &|_| Some(true))).is_none());
        assert_eq!(states(&dir), [SentState::Waiting]);
        assert!(any(&dir));

        // Another phone's link, and then its own.
        let other = |id: &str| id == "phone-b";
        assert!(due(&dir, &at(200, &other, &|_| Some(true))).is_empty());
        let own = |id: &str| id == "phone-a";
        assert_eq!(due(&dir, &at(200, &own, &|_| Some(true))), [asked]);
        assert_eq!(states(&dir), [SentState::Offered]);
        assert!(
            due(&dir, &at(201, &own, &|_| Some(true))).is_empty(),
            "once"
        );
        assert_eq!(sent::read(&dir)[0].sent_unix, 100, "when it was asked for");
    }

    #[test]
    fn only_being_away_makes_a_file_wait() {
        let dir = temp_dir("only");
        let file = a_file(&dir, "a.txt");
        let away: &dyn Fn(&str) -> bool = &|_| false;
        let may: &dyn Fn(&str) -> Option<bool> = &|_| Some(true);
        let later = |path: &str| outbox::request_later(&dir, "phone-a", path, 1).unwrap();
        // Not asked to wait.
        let plain = outbox::request(&dir, "phone-a", &file, 1).unwrap();
        assert!(hold(&dir, plain, &at(1, away, may)).is_some());
        // The phone is there.
        assert!(hold(&dir, later(&file), &at(1, &|_| true, may)).is_some());
        // The setting is off.
        let mut off = at(1, away, may);
        off.on = false;
        assert!(hold(&dir, later(&file), &off).is_some());
        // No such file, and a phone that may take none.
        let gone = dir.join("gone").to_str().unwrap().to_string();
        assert!(hold(&dir, later(&gone), &at(1, away, may)).is_some());
        assert!(hold(&dir, later(&file), &at(1, away, &|_| Some(false))).is_some());
        assert!(sent::read(&dir).is_empty(), "each left to the delivery");
    }

    /// A trust store that cannot be read now ends nothing: the file waits
    /// until it can, though its phone is there.
    #[test]
    fn a_phone_that_cannot_be_looked_up_keeps_its_file_waiting() {
        let dir = temp_dir("unknown");
        let file = a_file(&dir, "a.txt");
        let asked = outbox::request_later(&dir, "phone-a", &file, 1).unwrap();
        let there: &dyn Fn(&str) -> bool = &|_| true;
        assert!(hold(&dir, asked, &at(1, there, &|_| None)).is_none());
        assert!(due(&dir, &at(2, there, &|_| None)).is_empty());
        assert_eq!(states(&dir), [SentState::Waiting]);
        assert_eq!(due(&dir, &at(3, there, &|_| Some(true))).len(), 1);
    }

    /// Its outbox file is gone by then, so a list that cannot be written
    /// must hand it back.
    #[test]
    fn a_file_the_list_could_not_take_is_handed_back() {
        let dir = temp_dir("unwritten");
        let file = a_file(&dir, "a.txt");
        let asked = outbox::request_later(&dir, "phone-a", &file, 1).unwrap();
        let away: &dyn Fn(&str) -> bool = &|_| false;
        // No folder can be there: a file is.
        let gone = std::path::PathBuf::from(&file);
        let mut unwritten = Vec::new();
        let now = at(1, away, &|_| Some(true));
        assert!(super::hold(&gone, asked.clone(), &now, &mut unwritten).is_none());
        assert_eq!(unwritten, [asked]);
    }

    /// Cancelled as its device came back: it does not go, wherever its
    /// delivery had got to, nor wait again.
    #[test]
    fn a_cancel_holds_while_the_delivery_starts() {
        let dir = temp_dir("handoff");
        let file = a_file(&dir, "a.txt");
        let asked = outbox::request_later(&dir, "phone-a", &file, 1).unwrap();
        let id = asked.id.clone();
        hold(&dir, asked, &at(1, &|_| false, &|_| Some(true)));
        due(&dir, &at(2, &|_| true, &|_| Some(true)));
        let row = sent::read(&dir).remove(0);
        assert!(start(&dir, row.clone()), "nobody cancelled it");
        assert!(!is_over(&dir, &id));
        assert_eq!(cancel_in(&dir, &id, "cancelled"), Some(row.clone()));
        assert!(is_over(&dir, &id));
        assert!(!start(&dir, row));
        assert!(!waits_again(&dir, &id, &|_| false));
        assert_eq!(states(&dir), [SentState::Failed("cancelled".into())]);
    }

    /// Those on their way may come back to wait, so they count.
    #[test]
    fn files_on_their_way_keep_their_places() {
        let dir = temp_dir("places");
        let file = a_file(&dir, "a.txt");
        let away: &dyn Fn(&str) -> bool = &|_| false;
        let may: &dyn Fn(&str) -> Option<bool> = &|_| Some(true);
        let ask = || {
            let asked = outbox::request_later(&dir, "phone-a", &file, 1).unwrap();
            hold(&dir, asked, &at(1, away, may));
        };
        for _ in 0..MAX_WAITING {
            ask();
        }
        assert_eq!(due(&dir, &at(2, &|_| true, may)).len(), MAX_WAITING);
        ask();
        assert!(matches!(states(&dir).last(), Some(SentState::Failed(_))));
    }

    #[test]
    fn a_wait_ends_by_time_unpairing_or_the_setting() {
        let away: &dyn Fn(&str) -> bool = &|_| false;
        let waits = |name: &str| {
            let dir = temp_dir(name);
            let file = a_file(&dir, "a.txt");
            let asked = outbox::request_later(&dir, "phone-a", &file, 100).unwrap();
            assert!(hold(&dir, asked, &at(100, away, &|_| Some(true))).is_none());
            dir
        };
        let failed = |dir: &Path| match states(dir).as_slice() {
            [SentState::Failed(why)] => why.clone(),
            other => panic!("not failed: {other:?}"),
        };
        let dir = waits("week");
        assert!(due(&dir, &at(100 + WAITS_FOR, away, &|_| Some(true))).is_empty());
        assert_eq!(states(&dir), [SentState::Waiting]);
        // A clock set back, or a store that cannot be read, ends nothing.
        due(&dir, &at(1, away, &|_| None));
        assert_eq!(states(&dir), [SentState::Waiting]);
        // Its week is over even as it connects.
        assert!(due(&dir, &at(101 + WAITS_FOR, &|_| true, &|_| Some(true))).is_empty());
        assert!(failed(&dir).contains("7 days"));

        let dir = waits("unpaired");
        due(&dir, &at(101, away, &|_| Some(false)));
        assert!(failed(&dir).contains("no longer paired"));

        let dir = waits("off");
        let mut off = at(101, away, &|_| Some(true));
        off.on = false;
        due(&dir, &off);
        assert!(failed(&dir).contains("turned off"));
    }

    #[test]
    fn a_cancelled_wait_ends_and_only_so_many_wait() {
        let dir = temp_dir("many");
        let file = a_file(&dir, "a.txt");
        let away: &dyn Fn(&str) -> bool = &|_| false;
        let ask = || {
            let asked = outbox::request_later(&dir, "phone-a", &file, 1).unwrap();
            let id = asked.id.clone();
            assert!(hold(&dir, asked, &at(1, away, &|_| Some(true))).is_none());
            id
        };
        let first = ask();
        for _ in 1..MAX_WAITING {
            ask();
        }
        ask();
        assert!(matches!(states(&dir).last(), Some(SentState::Failed(_))));
        assert!(cancel_in(&dir, &first, "cancelled").is_some());
        assert!(
            cancel_in(&dir, &first, "cancelled").is_none(),
            "it waits no more"
        );
        ask();
        assert_eq!(states(&dir).last(), Some(&SentState::Waiting));
    }

    /// A phone that left before it took its file: the file waits again. One
    /// still there that did not take it is a failure to say.
    #[test]
    fn an_offer_its_phone_left_waits_again() {
        let dir = temp_dir("again");
        let file = a_file(&dir, "a.txt");
        let asked = outbox::request_later(&dir, "phone-a", &file, 1).unwrap();
        let id = asked.id.clone();
        hold(&dir, asked, &at(1, &|_| false, &|_| Some(true)));
        due(&dir, &at(2, &|_| true, &|_| Some(true)));
        assert!(!waits_again(&dir, &id, &|_| true));
        assert_eq!(states(&dir), [SentState::Offered]);
        assert!(waits_again(&dir, &id, &|_| false));
        assert_eq!(states(&dir), [SentState::Waiting]);
        assert!(!waits_again(&dir, "another", &|_| false));
    }
}
