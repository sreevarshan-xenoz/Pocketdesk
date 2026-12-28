//! "Power off later": a phone with the Power permission plans a sleep, a
//! hibernation, a restart or a shutdown for a time within a day
//! (`kdeconnect.pocketdesk.power_later`), and this computer warns a minute
//! before, with Cancel, and then does it. The plan and its rules are
//! `core::local::power_later`; the desktop app shows it with a Cancel of
//! its own. A type of its own, not a field of the power packet: a computer
//! that does not know of plans would do it at once.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pocketdesk_core::error::Result;
use pocketdesk_core::local::pin::now_unix;
use pocketdesk_core::local::power_later::{self, LATEST_SECS, Plan, PowerAction, SOONEST_SECS};
use pocketdesk_core::local::power_later::{Step, Warned, step};
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use serde_json::{Value, json};

use crate::plugins::power;

const POWER_LATER: &str = "kdeconnect.pocketdesk.power_later";

/// How often the plan is read again while it is far off (the clock may stand
/// still while the computer sleeps), and in its last minute, when a Cancel
/// in the desktop app must count at once.
const FAR: u64 = 15;
const NEAR: u64 = 1;

/// How long to leave a plan that could not be removed. It is not done.
const STUCK: Duration = Duration::from_secs(15);

/// Told as a phone sets or cancels a plan, so [`run`] looks at once.
static CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// A plan is being done, its time for a Cancel over: set before the plan is
/// let go, so whoever then finds none knows why.
static BEGUN: AtomicBool = AtomicBool::new(false);

const NO_CANCEL: &str =
    "it could not warn whoever is at it: its notifications are off, or have no buttons";

const TOO_LATE: &str = "it is too late: the computer is already doing it";

/// What a phone asks: to see the plan, to set one, or to cancel it.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    Look,
    Set(PowerAction, u64),
    Cancel,
}

fn asked(body: &Value) -> std::result::Result<Ask, String> {
    if body.get("cancel").and_then(Value::as_bool) == Some(true) {
        return Ok(Ask::Cancel);
    }
    let Some(set) = body.get("set").filter(|set| !set.is_null()) else {
        return Ok(Ask::Look);
    };
    let action = set.get("action").and_then(Value::as_str);
    let Some(action) = action.and_then(PowerAction::parse) else {
        return Err("the computer does not know that power action".to_string());
    };
    match set.get("in_secs").and_then(Value::as_u64) {
        Some(secs) if (SOONEST_SECS..=LATEST_SECS).contains(&secs) => Ok(Ask::Set(action, secs)),
        _ => Err("that is not a time within a day".to_string()),
    }
}

/// The answer to `request`: whether it was done, why not, and the plan now.
fn answer(
    request: &NetworkPacket,
    outcome: &std::result::Result<(), String>,
    plan: Option<&Plan>,
    now: u64,
) -> NetworkPacket {
    let mut body = json!({
        "ok": outcome.is_ok(),
        "plan": plan.map(|p| json!({ "action": p.action.name(), "in_secs": p.secs_left(now) })),
    });
    if let Some(id) = request.body.get("request").and_then(Value::as_str)
        && id.len() <= 64
    {
        body["request"] = json!(id);
    }
    if let Err(why) = outcome {
        body["error"] = json!(why);
    }
    NetworkPacket::new(POWER_LATER).with_body(body)
}

/// An answer is never answered.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

/// Tell a phone without the Power permission so.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == POWER_LATER && !is_answer(packet) {
        let said = answer(packet, &Err(power::NOT_PERMITTED.to_string()), None, 0);
        let _ = sender.send_packet(&said).await;
    }
}

/// Do what `device_id` asks of the plan in `dir`.
async fn obey(dir: &Path, ask: Ask, device_id: &str) -> std::result::Result<(), String> {
    let kept = |e: std::io::Error| format!("the computer could not keep the plan: {e}");
    match ask {
        // Nothing planned, but not for a Cancel: a phone that heard no answer
        // to its own looks for one.
        Ask::Look if BEGUN.load(Ordering::SeqCst) && power_later::load(dir).is_none() => {
            return Err(TOO_LATE.to_string());
        }
        Ask::Look => return Ok(()),
        Ask::Set(action, secs) => {
            // Refused now, not at its hour, when it can be known.
            power::may(action).await?;
            if !can_warn().await {
                return Err(NO_CANCEL.to_string());
            }
            let plan = power_later::set(dir, action, secs, device_id, now_unix()).map_err(kept)?;
            BEGUN.store(false, Ordering::SeqCst);
            tracing::info!("Planned: {:?} in {secs} s", plan.action);
        }
        Ask::Cancel => {
            if power_later::cancel(dir, None).map_err(kept)? {
                tracing::info!("The planned power action was cancelled from a phone");
            } else if BEGUN.load(Ordering::SeqCst) {
                return Err(TOO_LATE.to_string());
            }
        }
    }
    CHANGED.notify_one();
    Ok(())
}

/// The plugin answering a phone's asks.
pub struct PowerLaterPlugin;

#[async_trait::async_trait]
impl Plugin for PowerLaterPlugin {
    fn name(&self) -> &'static str {
        "power_later"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[POWER_LATER]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[POWER_LATER]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != POWER_LATER || is_answer(packet) {
            return Ok(());
        }
        let dir = crate::state::state_dir().map_err(|e| {
            pocketdesk_core::error::PocketdeskError::Other {
                detail: e.to_string(),
            }
        })?;
        // With pairing not required an unpaired phone gets this far: it could
        // plan nothing that would be done, but see or undo another's plan.
        let may = crate::plugins::pair::allows(sender.device_id(), Capability::Power);
        let outcome = match asked(&packet.body) {
            _ if !may => Err(power::NOT_PERMITTED.to_string()),
            Ok(ask) => obey(&dir, ask, sender.device_id()).await,
            Err(why) => Err(why),
        };
        let now = now_unix();
        let plan = power_later::current(&dir, now).filter(|_| may);
        sender
            .send_packet(&answer(packet, &outcome, plan.as_ref(), now))
            .await
    }
}

/// Warn of the plan and carry it out, for as long as the server runs.
/// Asleep while there is none.
pub async fn run() {
    let Ok(dir) = crate::state::state_dir() else {
        return;
    };
    let mut warned: Option<(Warning, Warned)> = None;
    loop {
        let plan = power_later::load(&dir);
        // A plan cancelled or replaced takes its warning with it.
        if let Some((warning, at)) = warned.take() {
            if plan.as_ref().is_some_and(|p| p.id == warning.plan) {
                warned = Some((warning, at));
            } else {
                warning.take_down().await;
            }
        }
        let Some(plan) = plan else {
            CHANGED.notified().await;
            continue;
        };
        // Unpaired since, or its Power permission taken away.
        if !allowed(&plan) {
            tracing::info!(
                "The planned {:?} is dropped: its phone may not",
                plan.action
            );
            let_go(&dir, &plan).await;
            continue;
        }
        let now = now_unix();
        if let Some((warning, at)) = &mut warned {
            if warning.shown.up() && at.came_up(now) {
                let quiet = crate::overlay::Fallback::Quiet;
                crate::overlay::flash(&warning.title, Duration::from_secs(8), quiet);
            }
            at.slept |= warning.slept();
        }
        let next = step(&plan, now, warned.as_ref().map(|(_, at)| *at));
        if let Some((_, at)) = &mut warned {
            at.looked_unix = now;
        }
        let secs = match next {
            Step::Wait(secs) => secs.clamp(NEAR, if warned.is_some() { NEAR } else { FAR }),
            Step::Warn => {
                let at = Warned {
                    at_unix: now,
                    seen: false,
                    looked_unix: now,
                    slept: false,
                };
                warned = Some((Warning::show(&dir, &plan), at));
                NEAR
            }
            Step::Drop => {
                tracing::info!(
                    "The planned {:?} is dropped: this computer slept through it",
                    plan.action
                );
                let_go(&dir, &plan).await;
                continue;
            }
            Step::Act => {
                // Asked with the plan still there: that takes seconds at
                // worst, and a Cancel meanwhile counts.
                let may = power::may(plan.action).await;
                match &warned {
                    Some((warning, at)) if at.seen && warning.stands().await => {
                        carry_out(&dir, &plan, may).await;
                    }
                    _ => {
                        tracing::warn!(
                            "The planned {:?} is dropped: its warning with Cancel is not on the \
                             screen, or this computer slept since",
                            plan.action
                        );
                        let_go(&dir, &plan).await;
                    }
                }
                continue;
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(secs), CHANGED.notified()).await;
    }
}

/// Whether the phone of `plan` may still have it done. A store that cannot be
/// read is no.
fn allowed(plan: &Plan) -> bool {
    crate::state::trust_store_path()
        .ok()
        .and_then(|path| pocketdesk_core::protocol::kdeconnect::TrustStore::read(path).ok())
        .is_some_and(|trust| power_later::allowed(&trust, plan))
}

/// Remove `plan`; whether it was there. One that cannot be removed (a disk
/// gone read-only) is left alone for a while, or [`run`] would find it again
/// at once, without end.
async fn let_go(dir: &Path, plan: &Plan) -> bool {
    match power_later::cancel(dir, Some(&plan.id)) {
        Ok(was) => was,
        Err(e) => {
            tracing::warn!("The planned {:?} could not be removed: {e}", plan.action);
            tokio::time::sleep(STUCK).await;
            false
        }
    }
}

/// Let go of `plan` to do it: a restart must not find it again. False when
/// it was cancelled or replaced first, and is not to be done.
async fn begin(dir: &Path, plan: &Plan) -> bool {
    BEGUN.store(true, Ordering::SeqCst);
    let begun = let_go(dir, plan).await;
    if !begun {
        BEGUN.store(false, Ordering::SeqCst);
    }
    begun
}

/// Do what `plan` says as the computer `may`, unless it was cancelled.
async fn carry_out(dir: &Path, plan: &Plan, may: std::result::Result<(), String>) {
    if !begin(dir, plan).await {
        return;
    }
    let done = match may {
        Ok(()) => {
            tracing::info!("Executing the planned power action: {:?}", plan.action);
            power::perform(plan.action).await
        }
        refused => refused,
    };
    // One that shuts down goes on after this returns.
    let going = matches!(plan.action, PowerAction::Shutdown | PowerAction::Restart);
    if done.is_err() || !going {
        BEGUN.store(false, Ordering::SeqCst);
    }
    if let Err(why) = done {
        tracing::warn!("The planned {:?} failed: {why}", plan.action);
        let _ = tokio::task::spawn_blocking(move || {
            crate::platform::notify(
                "Power off later did not work",
                &why,
                Duration::from_secs(20),
            )
        })
        .await;
    }
}

/// Whether a warning can be shown here with its Cancel.
async fn can_warn() -> bool {
    #[cfg(target_os = "linux")]
    return crate::plugins::notification::shows_buttons().await;
    #[cfg(windows)]
    return tokio::task::spawn_blocking(crate::platform::shows_choice)
        .await
        .unwrap_or(false);
    #[cfg(not(any(windows, target_os = "linux")))]
    false
}

/// The warning's title and text.
fn words(action: PowerAction, phone: &str) -> (String, String) {
    let title = format!("This computer {} in about a minute", action.words());
    let text = match action {
        PowerAction::Shutdown | PowerAction::Restart => {
            format!("Planned from {phone}. Save your work, or press Cancel.")
        }
        PowerAction::Sleep | PowerAction::Hibernate => format!("Planned from {phone}."),
    };
    (title, text)
}

/// The notification with the button, once it is up.
#[derive(Default)]
struct Shown {
    #[cfg(target_os = "linux")]
    asked: crate::plugins::notification::Asked,
    #[cfg(not(target_os = "linux"))]
    up: AtomicBool,
}

impl Shown {
    /// Whether whoever is at the computer could have read it, and cancelled.
    fn up(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self
            .asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        #[cfg(not(target_os = "linux"))]
        self.up.load(Ordering::Relaxed)
    }
}

/// A warning on this computer's screen: a notification with Cancel, and for
/// a moment its title, over whatever fills the screen.
struct Warning {
    /// The plan it is of.
    plan: String,
    title: String,
    shown: Arc<Shown>,
    /// How long the computer had slept in all when it was given.
    asleep: Duration,
    task: tokio::task::JoinHandle<()>,
}

impl Warning {
    fn show(dir: &Path, plan: &Plan) -> Self {
        let (title, text) = words(plan.action, &crate::state::phone_name(&plan.by));
        let shown = Arc::new(Shown::default());
        let (dir, id) = (dir.to_path_buf(), plan.id.clone());
        let cancel = move || {
            if matches!(power_later::cancel(&dir, Some(&id)), Ok(true)) {
                tracing::info!("The planned power action was cancelled at the computer");
            }
            CHANGED.notify_one();
        };
        Self {
            plan: plan.id.clone(),
            task: tokio::spawn(notice(title.clone(), text, shown.clone(), cancel)),
            title,
            shown,
            asleep: crate::platform::asleep(),
        }
    }

    /// Whether the computer slept since; its two clocks are read a moment
    /// apart.
    fn slept(&self) -> bool {
        crate::platform::asleep() > self.asleep + Duration::from_millis(250)
    }

    /// Whether it still counts, as its plan is about to be done.
    async fn stands(&self) -> bool {
        #[cfg(target_os = "linux")]
        let there = crate::plugins::notification::still_asked(&self.shown.asked).await;
        #[cfg(not(target_os = "linux"))]
        let there = self.shown.up();
        there && !self.slept()
    }

    async fn take_down(mut self) {
        // One on its way to the screen could not be taken back: until it is
        // there, or a moment. (On Windows the task ends as it shows.)
        for _ in 0..40 {
            if self.task.is_finished() || self.shown.up() {
                break;
            }
            let _ = tokio::time::timeout(Duration::from_millis(50), &mut self.task).await;
        }
        self.task.abort();
        #[cfg(target_os = "linux")]
        crate::plugins::notification::close_asked(&self.shown.asked).await;
        #[cfg(windows)]
        let _ = tokio::task::spawn_blocking(crate::platform::remove_choice).await;
    }
}

/// The button's name to the notification server and its label.
#[cfg(any(windows, target_os = "linux"))]
const CANCEL: (&str, &str) = ("cancel", "Cancel");

/// Show the notification and run `cancel` when its button is pressed.
#[cfg(target_os = "linux")]
async fn notice(
    title: String,
    text: String,
    shown: Arc<Shown>,
    cancel: impl FnOnce() + Send + 'static,
) {
    match crate::plugins::notification::ask_with_button(&title, &text, CANCEL, &shown.asked).await {
        Ok(true) => cancel(),
        Ok(false) => {}
        Err(e) => tracing::debug!("The warning cannot be shown: {e}"),
    }
}

#[cfg(windows)]
async fn notice(
    title: String,
    text: String,
    shown: Arc<Shown>,
    cancel: impl FnOnce() + Send + 'static,
) {
    let _ = tokio::task::spawn_blocking(move || {
        if crate::platform::notify_choice(&title, &text, CANCEL, cancel) {
            shown.up.store(true, Ordering::Relaxed);
        }
    })
    .await;
}

/// No plan is taken here ([`can_warn`]).
#[cfg(not(any(windows, target_os = "linux")))]
async fn notice(_: String, _: String, _: Arc<Shown>, _: impl FnOnce() + Send + 'static) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_looks_sets_or_cancels() {
        assert_eq!(asked(&json!({"request": "r"})), Ok(Ask::Look));
        assert_eq!(asked(&json!({"cancel": true})), Ok(Ask::Cancel));
        assert_eq!(
            asked(&json!({"set": {"action": "sleep", "in_secs": 1800}})),
            Ok(Ask::Set(PowerAction::Sleep, 1800))
        );
        for wrong in [
            json!({"action": "sleep"}),
            json!({"action": "explode", "in_secs": 1800}),
            json!({"action": "sleep", "in_secs": 59}),
            json!({"action": "sleep", "in_secs": LATEST_SECS + 1}),
            json!({"action": "sleep", "in_secs": -5}),
            json!({"action": "sleep", "in_secs": "soon"}),
            json!("sleep"),
        ] {
            assert!(asked(&json!({ "set": wrong })).is_err());
        }
    }

    struct Phone(&'static str, std::sync::Mutex<Vec<NetworkPacket>>);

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
    async fn an_unpaired_phone_neither_sees_nor_undoes_a_plan() {
        let dir = crate::state::state_dir().unwrap();
        let trust = crate::state::trust_store_path().unwrap();
        let paired = "power-later-paired";
        pocketdesk_core::protocol::kdeconnect::TrustStore::update(trust, |s| {
            s.trust_device(paired)
        })
        .unwrap();
        let plan = power_later::set(&dir, PowerAction::Sleep, 1_800, paired, now_unix()).unwrap();
        let ask = async |phone, body| {
            let phone = Phone(phone, std::sync::Mutex::default());
            let packet = NetworkPacket::new(POWER_LATER).with_body(body);
            PowerLaterPlugin
                .handle_packet(&packet, &phone)
                .await
                .unwrap();
            phone.1.into_inner().unwrap().remove(0).body
        };
        for body in [
            json!({}),
            json!({"cancel": true}),
            json!({"set": {"action": "sleep", "in_secs": 60}}),
        ] {
            let said = ask("power-later-stranger", body).await;
            assert_eq!((&said["ok"], &said["plan"]), (&json!(false), &Value::Null));
        }
        assert_eq!(power_later::load(&dir), Some(plan), "left as it was");
        assert_eq!(ask(paired, json!({})).await["plan"]["action"], "sleep");
        assert_eq!(ask(paired, json!({"cancel": true})).await["ok"], true);
        assert_eq!(power_later::load(&dir), None);
    }

    #[test]
    fn an_answer_says_what_is_planned() {
        let request = NetworkPacket::new(POWER_LATER).with_body(json!({"request": "r1"}));
        let plan = Plan {
            id: "a".into(),
            action: PowerAction::Restart,
            at_unix: 1_600,
            by: "phone".into(),
        };
        let said = answer(&request, &Ok(()), Some(&plan), 1_000);
        assert_eq!(
            said.body,
            json!({"ok": true, "request": "r1", "plan": {"action": "restart", "in_secs": 600}})
        );
        assert!(is_answer(&said), "never answered itself");
        assert!(!is_answer(&request));
        let said = answer(&request, &Err("no".into()), None, 1_000);
        assert_eq!(
            said.body,
            json!({"ok": false, "request": "r1", "plan": null, "error": "no"})
        );
    }

    #[tokio::test]
    async fn a_cancel_that_comes_too_late_says_so() {
        let dir = std::env::temp_dir().join(format!("pd-power-begun-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let plan = |action| power_later::set(&dir, action, 60, "phone", 1_000).unwrap();
        let first = plan(PowerAction::Sleep);
        assert_eq!(obey(&dir, Ask::Cancel, "phone").await, Ok(()));
        assert!(!begin(&dir, &first).await, "cancelled in time: not done");
        assert_eq!(obey(&dir, Ask::Cancel, "phone").await, Ok(()), "none");
        let replaced = plan(PowerAction::Sleep);
        let second = plan(PowerAction::Sleep);
        assert!(!begin(&dir, &replaced).await, "not the one there now");
        assert!(begin(&dir, &second).await);
        assert_eq!(
            obey(&dir, Ask::Cancel, "phone").await,
            Err(TOO_LATE.to_string())
        );
        assert!(
            obey(&dir, Ask::Look, "phone").await.is_err(),
            "nor by a look"
        );
        BEGUN.store(false, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(start_paused = true)]
    async fn a_plan_that_cannot_be_removed_is_not_done_nor_tried_without_end() {
        let dir = std::env::temp_dir().join(format!("pd-power-stuck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join(pocketdesk_core::local::paths::POWER_LATER_FILE);
        std::fs::create_dir_all(&dir).unwrap();
        let plan = power_later::set(&dir, PowerAction::Sleep, 60, "phone", 1_000).unwrap();
        // The lock cannot be taken: its folder is a file.
        let gone = file.join("under");
        let at = tokio::time::Instant::now();
        assert!(!let_go(&gone, &plan).await);
        assert_eq!(at.elapsed(), STUCK);
        assert!(let_go(&dir, &plan).await);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_computer_awake_does_not_count_as_having_slept() {
        let before = crate::platform::asleep();
        std::thread::sleep(Duration::from_millis(60));
        assert!(crate::platform::asleep() < before + Duration::from_millis(500));
    }

    #[test]
    fn the_warning_says_what_who_and_the_way_out() {
        let (title, text) = words(PowerAction::Shutdown, "Test Phone");
        assert_eq!(title, "This computer shuts down in about a minute");
        assert_eq!(
            text,
            "Planned from Test Phone. Save your work, or press Cancel."
        );
        let (title, text) = words(PowerAction::Sleep, "Test Phone");
        assert_eq!(title, "This computer goes to sleep in about a minute");
        assert_eq!(text, "Planned from Test Phone.");
    }
}
