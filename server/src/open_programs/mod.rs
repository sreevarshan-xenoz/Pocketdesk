//! "Open a program": a phone with the Input permission sees the programs of
//! this computer's own menu by name and opens one
//! (`kdeconnect.pocketdesk.open_program`), while the owner's `open_programs`
//! setting is on. It is what that phone could do with the pointer in a
//! session. A phone names one of the menu's entries, never a file or a
//! command, and nothing opens while the system says that it is locked.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use serde_json::{Value, json};

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "linux.rs")]
mod system;

pub const OPEN_PROGRAM: &str = "kdeconnect.pocketdesk.open_program";

const NOT_PERMITTED: &str =
    "\"Control the mouse and keyboard\" is turned off for this phone on the computer";

/// The longest id of a program that is looked at.
const MAX_ID: usize = 1024;

/// The most programs an answer names, and the most characters of each text.
const MOST: usize = 2000;
const MOST_CHARS: usize = 120;

/// A program of the computer's menu.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Program {
    /// What the system calls it.
    id: String,
    name: String,
    /// What it is ("Web browser"), empty when the menu does not say.
    about: String,
}

/// The programs as a phone lists them: by name, each once.
fn in_order(mut programs: Vec<Program>) -> Vec<Program> {
    let short = |text: &str| text.trim().chars().take(MOST_CHARS).collect::<String>();
    for program in &mut programs {
        program.name = short(&program.name);
        program.about = short(&program.about);
    }
    programs.retain(|p| !p.name.is_empty() && p.id.len() <= MAX_ID);
    programs.sort_by_cached_key(|p| (p.name.to_lowercase(), p.about.to_lowercase(), p.id.clone()));
    programs.dedup_by(|a, b| a.id == b.id);
    programs.truncate(MOST);
    programs
}

/// What a phone asks.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    List,
    Open(String),
}

fn asked(body: &Value) -> std::result::Result<Ask, String> {
    match body.get("open") {
        None | Some(Value::Null) => Ok(Ask::List),
        Some(Value::String(id)) if !id.is_empty() && id.len() <= MAX_ID => {
            Ok(Ask::Open(id.clone()))
        }
        Some(_) => Err("that is not a program".to_string()),
    }
}

/// Do what `phone` asks: the answer's body. Blocks: it reads the menu, and
/// waits a moment to see whether a program started.
fn obey(ask: Ask, phone: &str, locked: Option<bool>) -> Value {
    let refused = |why: String| json!({ "ok": false, "error": why });
    match ask {
        Ask::List => match system::programs() {
            Ok(programs) => {
                let programs: Vec<Value> = in_order(programs)
                    .into_iter()
                    .map(|p| json!({ "id": p.id, "name": p.name, "about": p.about }))
                    .collect();
                json!({ "ok": true, "programs": programs })
            }
            Err(why) => refused(why),
        },
        Ask::Open(_) if locked == Some(true) => refused("the computer is locked".to_string()),
        Ask::Open(id) => match system::open(&id) {
            Ok(name) => {
                tracing::info!("{name} was opened from {phone}");
                json!({ "ok": true, "opened": name })
            }
            Err(why) => {
                tracing::warn!("Opening a program for {phone}: {why}");
                refused(why)
            }
        },
    }
}

/// The answer to `asked`, which it names.
fn answer(asked: &NetworkPacket, mut body: Value) -> NetworkPacket {
    let id = asked.body.get("request").and_then(Value::as_str);
    if let Some(id) = id.filter(|id| id.len() <= 64) {
        body["request"] = json!(id);
    }
    NetworkPacket::new(OPEN_PROGRAM).with_body(body)
}

/// An answer comes back as the same type: not an ask.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

fn denied() -> Value {
    json!({ "ok": false, "error": NOT_PERMITTED })
}

/// Tell a phone without the Input permission why, at once.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == OPEN_PROGRAM && !is_answer(packet) {
        let _ = sender.send_packet(&answer(packet, denied())).await;
    }
}

/// The most programs all phones together open in a minute.
const MOST_A_MINUTE: usize = 30;

/// When the last programs were asked for.
static OPENED: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

/// Whether one more may be opened at `now`, which then counts.
fn one_more(opened: &mut Vec<Instant>, now: Instant) -> bool {
    opened.retain(|at| now.saturating_duration_since(*at) < Duration::from_secs(60));
    let may = opened.len() < MOST_A_MINUTE;
    if may {
        opened.push(now);
    }
    may
}

/// Why `phone` may open none now, asked right before one is.
fn not_now(phone: &str) -> Option<Value> {
    let refused = |why: &str| Some(json!({ "ok": false, "error": why }));
    if !crate::plugins::pair::allows(phone, Capability::Input) {
        return Some(denied());
    }
    if !crate::events::current_config().open_programs {
        return Some(json!({ "ok": false, "off": true }));
    }
    // As its pointer could not.
    if !crate::driving::may_drive(phone) {
        return refused("another phone is driving the computer");
    }
    let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    if !one_more(&mut opened, Instant::now()) {
        return refused("too many programs at once, try again in a minute");
    }
    None
}

/// Asks of all phones at once.
static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// The plugin answering a phone's asks.
pub struct OpenProgramPlugin;

#[async_trait::async_trait]
impl Plugin for OpenProgramPlugin {
    fn name(&self) -> &'static str {
        "open_program"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[OPEN_PROGRAM]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[OPEN_PROGRAM]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != OPEN_PROGRAM || is_answer(packet) {
            return Ok(());
        }
        let may = |device: &str| crate::plugins::pair::allows(device, Capability::Input);
        // With pairing not required an unpaired phone gets this far.
        if !may(sender.device_id()) {
            return sender.send_packet(&answer(packet, denied())).await;
        }
        if !crate::events::current_config().open_programs {
            let off = json!({ "ok": false, "off": true });
            return sender.send_packet(&answer(packet, off)).await;
        }
        let ask = match asked(&packet.body) {
            Ok(ask) => ask,
            Err(why) => {
                let wrong = json!({ "ok": false, "error": why });
                return sender.send_packet(&answer(packet, wrong)).await;
            }
        };
        let Ok(turn) = TURNS.try_acquire() else {
            let busy = json!({ "ok": false, "error": "the computer is still at an earlier one" });
            return sender.send_packet(&answer(packet, busy)).await;
        };
        // Reading the menu takes a moment: the phone's other packets do not wait.
        let packet = packet.clone();
        let device = sender.device_id().to_string();
        let connection = sender.connection_id().to_string();
        tokio::spawn(async move {
            let phone = crate::state::phone_name(&device);
            let opens = matches!(ask, Ask::Open(_));
            let locked = if opens {
                crate::privacy::locked_hint().await
            } else {
                None
            };
            let asker = device.clone();
            let done = tokio::task::spawn_blocking(move || {
                let _turn = turn;
                match opens.then(|| not_now(&asker)).flatten() {
                    Some(why) => why,
                    None => obey(ask, &phone, locked),
                }
            });
            let body = done
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }));
            // The programs are not for a phone no longer let in.
            let body = if may(&device) { body } else { denied() };
            crate::plugins::tasks::send_to(&device, &connection, &answer(&packet, body)).await;
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(id: &str, name: &str) -> Program {
        Program {
            id: id.into(),
            name: name.into(),
            about: String::new(),
        }
    }

    #[test]
    fn programs_are_listed_by_name_each_once_and_named_shortly() {
        let listed = in_order(vec![
            program("z", "zed"),
            program("f", "Firefox"),
            program("a", " ark "),
            program("f", "Firefox"),
            program("n", "  "),
            program(&"x".repeat(MAX_ID + 1), "Too long an id"),
            program("l", &"ñ".repeat(500)),
        ]);
        let ids: Vec<_> = listed.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a", "f", "z", "l"]);
        assert_eq!(listed[0].name, "ark");
        assert_eq!(listed[3].name.chars().count(), MOST_CHARS);
    }

    #[test]
    fn what_a_phone_asks_is_read() {
        assert_eq!(asked(&json!({"request": "a"})), Ok(Ask::List));
        assert_eq!(asked(&json!({"open": null})), Ok(Ask::List));
        assert_eq!(asked(&json!({"open": "x"})), Ok(Ask::Open("x".into())));
        for wrong in [json!(""), json!(3), json!("y".repeat(MAX_ID + 1))] {
            assert!(asked(&json!({ "open": wrong })).is_err());
        }
    }

    #[test]
    fn nothing_opens_on_a_locked_computer_or_by_a_path() {
        let ask = |id: &str| Ask::Open(id.to_string());
        let said = obey(ask("firefox.desktop"), "Phone", Some(true));
        assert_eq!(said["error"], "the computer is locked");
        for id in [
            "/bin/sh",
            "../../bin/sh",
            r"C:\Windows\System32\cmd.exe",
            "sh",
        ] {
            let said = obey(ask(id), "Phone", Some(false));
            assert_eq!(said["ok"], false, "{id}");
        }
    }

    #[test]
    fn a_minute_has_only_so_many() {
        let (mut opened, now) = (Vec::new(), Instant::now());
        assert!((0..MOST_A_MINUTE).all(|_| one_more(&mut opened, now)));
        assert!(!one_more(&mut opened, now + Duration::from_secs(59)));
        assert!(one_more(&mut opened, now + Duration::from_secs(60)));
    }

    struct Phone(std::sync::Mutex<Vec<NetworkPacket>>);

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
    async fn a_phone_without_input_is_told_why() {
        let phone = Phone(Default::default());
        let ask = NetworkPacket::new(OPEN_PROGRAM).with_body(json!({"request": "r1"}));
        crate::plugins::answer_denied(&ask, &phone).await;
        let said = NetworkPacket::new(OPEN_PROGRAM).with_body(json!({"ok": true}));
        crate::plugins::answer_denied(&said, &phone).await;
        OpenProgramPlugin
            .handle_packet(&said, &phone)
            .await
            .unwrap();
        let sent = phone.0.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].body["request"], "r1");
        assert_eq!(sent[0].body["error"], NOT_PERMITTED);
    }
}
