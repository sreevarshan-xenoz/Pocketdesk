//! What this computer does with its power at a time a phone set ("Power off
//! later"): sleep, hibernate, restart or shut down. One plan at a time,
//! kept in `<state>/power_later.json`: a phone sets it through the server,
//! and the phone, the desktop app or the warning's own button cancels it.
//! The server reads it again before it warns and before it acts.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::paths::POWER_LATER_FILE;

/// The soonest and the latest a plan may be for, in seconds from now: the
/// same time tomorrow, and an hour and a bit for the night the clocks go
/// back.
pub const SOONEST_SECS: u64 = 60;
pub const LATEST_SECS: u64 = 26 * 60 * 60;

/// How long before it the computer warns.
pub const WARN_SECS: u64 = 60;

/// Warned at least this long before it is done, however late the warning.
const WARNED_SECS: u64 = 50;

/// Past its time by more than this, a plan is dropped: the computer slept
/// through it, and whoever woke it wants it on.
const LATE_SECS: u64 = 120;

/// What may be asked of the computer's power.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerAction {
    Sleep,
    Hibernate,
    Shutdown,
    Restart,
}

impl PowerAction {
    /// The action a phone names, if there is one.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "sleep" => Some(Self::Sleep),
            "hibernate" => Some(Self::Hibernate),
            "shutdown" => Some(Self::Shutdown),
            "restart" => Some(Self::Restart),
            _ => None,
        }
    }

    /// Its name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sleep => "sleep",
            Self::Hibernate => "hibernate",
            Self::Shutdown => "shutdown",
            Self::Restart => "restart",
        }
    }

    /// "This computer …".
    pub fn words(self) -> &'static str {
        match self {
            Self::Sleep => "goes to sleep",
            Self::Hibernate => "hibernates",
            Self::Shutdown => "shuts down",
            Self::Restart => "restarts",
        }
    }
}

/// One plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// A name of its own, so a press on an old warning cancels no new plan.
    pub id: String,
    pub action: PowerAction,
    pub at_unix: u64,
    /// The phone that set it, by device id.
    pub by: String,
}

impl Plan {
    /// Seconds left at `now_unix`.
    pub fn secs_left(&self, now_unix: u64) -> u64 {
        self.at_unix.saturating_sub(now_unix)
    }

    /// Whether it is still to come at `now_unix`, or only just due.
    pub fn stands(&self, now_unix: u64) -> bool {
        now_unix <= self.at_unix + LATE_SECS
    }
}

/// What to do about a plan now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Nothing for this many seconds.
    Wait(u64),
    /// Say that it is about to happen.
    Warn,
    Act,
    /// Its time went by while the computer slept: forget it.
    Drop,
}

/// A warning that was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Warned {
    /// When it was given, or since [`Warned::came_up`], when that was.
    pub at_unix: u64,
    /// It has been on the screen: nothing is done without.
    pub seen: bool,
    /// When the plan was last looked at since: every second.
    pub looked_unix: u64,
    /// The computer slept since, by its own clocks.
    pub slept: bool,
}

impl Warned {
    /// It is on the screen at `now_unix`: its time counts from when it came.
    /// Whether that is now.
    pub fn came_up(&mut self, now_unix: u64) -> bool {
        if self.seen {
            return false;
        }
        self.seen = true;
        self.at_unix = now_unix;
        true
    }
}

/// Not looked at for longer than this, the computer slept meanwhile, on one
/// whose clocks do not tell.
const SLEPT_SECS: u64 = 10;

/// The step for `plan` at `now_unix`, once `warned` of. Nothing is ever
/// done without its warning first, nor after a sleep since it.
pub fn step(plan: &Plan, now_unix: u64, warned: Option<Warned>) -> Step {
    let left = plan.secs_left(now_unix);
    match warned {
        Some(warned) if warned.slept || now_unix > warned.looked_unix + SLEPT_SECS => Step::Drop,
        _ if !plan.stands(now_unix) => Step::Drop,
        None if left == 0 => Step::Drop,
        None if left <= WARN_SECS => Step::Warn,
        None => Step::Wait(left - WARN_SECS),
        Some(Warned { at_unix, .. }) => {
            match left.max((at_unix + WARNED_SECS).saturating_sub(now_unix)) {
                0 => Step::Act,
                secs => Step::Wait(secs),
            }
        }
    }
}

/// The plan as written, if any; one that does not parse is none.
pub fn load(state_dir: &Path) -> Option<Plan> {
    let raw = std::fs::read_to_string(state_dir.join(POWER_LATER_FILE)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// The plan still to come at `now_unix`.
pub fn current(state_dir: &Path, now_unix: u64) -> Option<Plan> {
    load(state_dir).filter(|plan| plan.stands(now_unix))
}

fn locked(state_dir: &Path) -> io::Result<crate::protocol::kdeconnect::StoreLock> {
    crate::protocol::kdeconnect::StoreLock::acquire(&state_dir.join(POWER_LATER_FILE))
        .map_err(|e| io::Error::other(e.to_string()))
}

/// Plan `action` in `in_secs`, in place of any plan there was.
pub fn set(
    state_dir: &Path,
    action: PowerAction,
    in_secs: u64,
    by: &str,
    now_unix: u64,
) -> io::Result<Plan> {
    let plan = Plan {
        id: uuid::Uuid::new_v4().simple().to_string(),
        action,
        at_unix: now_unix + in_secs.clamp(SOONEST_SECS, LATEST_SECS),
        by: by.to_string(),
    };
    let json = serde_json::to_string(&plan).map_err(io::Error::other)?;
    let _lock = locked(state_dir)?;
    let path = state_dir.join(POWER_LATER_FILE);
    let tmp = path.with_extension(format!("json.{}.tmp", plan.id));
    crate::secure_fs::write_private(&tmp, json.as_bytes())?;
    crate::atomic_file::replace(&tmp, &path)?;
    Ok(plan)
}

/// Forget the plan: the one with `id`, or whichever there is. Whether there
/// was one.
pub fn cancel(state_dir: &Path, id: Option<&str>) -> io::Result<bool> {
    let _lock = locked(state_dir)?;
    if let Some(id) = id
        && load(state_dir).is_none_or(|plan| plan.id != id)
    {
        return Ok(false);
    }
    match std::fs::remove_file(state_dir.join(POWER_LATER_FILE)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Whether `trust` lets the phone of `plan` have it: paired, with the Power
/// permission, and that never taken away since the plan was made.
pub fn allowed(trust: &crate::protocol::kdeconnect::TrustStore, plan: &Plan) -> bool {
    let power = crate::protocol::permissions::Capability::Power;
    trust.is_trusted(&plan.by)
        && trust.permissions(&plan.by).allows(power)
        && trust.dropped_plan() != Some(plan.id.as_str())
}

/// The plan there is that `trust` does not allow. The trust store is saved
/// with its id, so that a permission given back brings no old plan with it
/// even where the plan's file stays.
pub(crate) fn disallowed(
    trust: &crate::protocol::kdeconnect::TrustStore,
    state_dir: &Path,
) -> Option<Plan> {
    load(state_dir).filter(|plan| !allowed(trust, plan))
}

/// "in 42 min", "in 1 h 5 min", "in less than a minute".
pub fn left_words(secs: u64) -> String {
    match secs.div_ceil(60) {
        _ if secs < 60 => "in less than a minute".to_string(),
        m if m < 60 => format!("in {m} min"),
        m if m % 60 == 0 => format!("in {} h", m / 60),
        m => format!("in {} h {} min", m / 60, m % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(at_unix: u64) -> Plan {
        Plan {
            id: "a".into(),
            action: PowerAction::Shutdown,
            at_unix,
            by: "phone".into(),
        }
    }

    /// Warned of at `at_unix`, and looked at each second until `now_unix`.
    fn warned(at_unix: u64, now_unix: u64) -> Option<Warned> {
        Some(Warned {
            at_unix,
            seen: true,
            looked_unix: now_unix - 1,
            slept: false,
        })
    }

    #[test]
    fn it_is_warned_of_a_minute_before_and_then_done() {
        let plan = plan(10_000);
        assert_eq!(step(&plan, 8_200, None), Step::Wait(1_740));
        assert_eq!(step(&plan, 9_940, None), Step::Warn);
        assert_eq!(step(&plan, 9_941, warned(9_940, 9_941)), Step::Wait(59));
        assert_eq!(step(&plan, 10_000, warned(9_940, 10_000)), Step::Act);
    }

    #[test]
    fn a_warning_slow_to_come_up_is_still_given_in_full() {
        let plan = plan(10_000);
        let mut late = Warned {
            at_unix: 9_940,
            seen: false,
            looked_unix: 9_969,
            slept: false,
        };
        assert!(late.came_up(9_970));
        assert!(!late.came_up(9_971));
        late.looked_unix = 9_999;
        assert_eq!(step(&plan, 10_000, Some(late)), Step::Wait(20));
        late.looked_unix = 10_019;
        assert_eq!(step(&plan, 10_020, Some(late)), Step::Act);
    }

    #[test]
    fn a_computer_that_slept_through_it_stays_on() {
        let plan = plan(10_000);
        assert_eq!(step(&plan, 10_005, None), Step::Drop, "never warned of");
        assert_eq!(
            step(&plan, 20_000, warned(9_940, 20_000)),
            Step::Drop,
            "long past"
        );
        // Slept from half a minute before it, warned of already.
        let before = Warned {
            at_unix: 9_940,
            seen: true,
            looked_unix: 9_970,
            slept: false,
        };
        assert_eq!(step(&plan, 9_975, Some(before)), Step::Wait(25));
        assert_eq!(step(&plan, 10_030, Some(before)), Step::Drop);
        // However short the sleep, where the clocks tell of it.
        let slept = Warned {
            looked_unix: 9_999,
            slept: true,
            ..before
        };
        assert_eq!(step(&plan, 10_002, Some(slept)), Step::Drop);
        // Woken seconds before it: warned of in full first.
        assert_eq!(step(&plan, 9_995, None), Step::Warn);
        assert_eq!(step(&plan, 10_000, warned(9_995, 10_000)), Step::Wait(45));
        assert_eq!(step(&plan, 10_045, warned(9_995, 10_045)), Step::Act);
    }

    #[test]
    fn one_plan_at_a_time_and_an_old_warning_cancels_no_new_one() {
        let dir = std::env::temp_dir().join(format!("pd-power-later-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(current(&dir, 1), None);
        assert!(!cancel(&dir, None).unwrap());
        let first = set(&dir, PowerAction::Sleep, 1_800, "phone", 1_000).unwrap();
        assert_eq!(first.at_unix, 2_800);
        let second = set(&dir, PowerAction::Shutdown, 1, "phone", 1_000).unwrap();
        assert_eq!(second.at_unix, 1_060, "never sooner than a minute");
        assert_eq!(load(&dir), Some(second.clone()));
        assert!(!cancel(&dir, Some(&first.id)).unwrap());
        assert_eq!(current(&dir, 1_100), Some(second.clone()));
        assert_eq!(current(&dir, 9_999), None, "long past");
        assert!(cancel(&dir, Some(&second.id)).unwrap());
        assert_eq!(load(&dir), None);
        std::fs::write(dir.join(POWER_LATER_FILE), "not json").unwrap();
        assert_eq!(load(&dir), None);
        assert!(set(&dir, PowerAction::Sleep, 60, "phone", 1).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plan_goes_with_its_phones_permission_and_does_not_come_back() {
        use crate::protocol::kdeconnect::TrustStore;
        let dir = std::env::temp_dir().join(format!("pd-power-may-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.as_path();
        let trust = dir.join("trusted_devices.json");
        let power = |phone: &str, on: bool| {
            TrustStore::update(&trust, |store| {
                let mut may = store.permissions(phone);
                may.set(crate::protocol::permissions::Capability::Power, on);
                store.set_permissions(phone, may)
            })
            .unwrap()
        };
        for phone in ["phone", "other"] {
            TrustStore::update(&trust, |store| store.trust_device(phone)).unwrap();
        }
        let plan = || set(dir, PowerAction::Sleep, 1_800, "phone", 1_000).unwrap();
        let kept = plan();
        power("other", false);
        assert_eq!(load(dir), Some(kept), "another phone's");
        power("phone", false);
        power("phone", true);
        assert_eq!(load(dir), None, "given back, it is not planned again");
        // A file that could not be removed is no plan either.
        let stays = plan();
        power("phone", false);
        power("phone", true);
        let store = TrustStore::read(&trust).unwrap();
        assert!(!allowed(&store, &stays));
        assert!(allowed(&store, &plan()), "a new one is");
        TrustStore::update(&trust, |store| store.untrust_device("phone")).unwrap();
        assert_eq!(load(dir), None, "unpaired");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_time_left_reads_as_a_person_says_it() {
        for (secs, words) in [
            (59, "in less than a minute"),
            (60, "in 1 min"),
            (2_500, "in 42 min"),
            (3_600, "in 1 h"),
            (3_900, "in 1 h 5 min"),
        ] {
            assert_eq!(left_words(secs), words);
        }
    }
}
