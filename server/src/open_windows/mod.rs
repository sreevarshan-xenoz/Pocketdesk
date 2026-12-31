//! "Open windows": a phone with the Input permission sees the windows open
//! on this computer and brings one to the front, puts it away or asks it to
//! close (`kdeconnect.pocketdesk.open_windows`), with no session, while the
//! owner's `open_windows` setting is on. It is what that phone could do with
//! the pointer in a session. A window is only asked to close, so its program
//! can offer to save; nothing is ever ended by force here.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use serde_json::{Value, json};

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "linux.rs")]
mod system;

pub const OPEN_WINDOWS: &str = "kdeconnect.pocketdesk.open_windows";

const NOT_PERMITTED: &str =
    "\"Control the mouse and keyboard\" is turned off for this phone on the computer";

/// The longest id of a window that is looked at.
const MAX_ID: usize = 64;

/// The most windows an answer names, and the most characters of each text.
const MOST: usize = 200;
const MOST_CHARS: usize = 200;

/// How long a window has to do as asked before the phone is told that it has
/// not, and how often it is looked at.
const PATIENCE: Duration = Duration::from_millis(2500);
const LOOK_EVERY: Duration = Duration::from_millis(150);

/// A window open on the computer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OpenWindow {
    /// What the system calls it.
    id: String,
    title: String,
    /// The program it is of, as the system names it ("firefox").
    program: String,
    minimized: bool,
    /// It has the keyboard.
    front: bool,
}

/// What can be done with a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Show,
    Minimize,
    Close,
}

impl Act {
    fn name(self) -> &'static str {
        match self {
            Act::Show => "show",
            Act::Minimize => "minimize",
            Act::Close => "close",
        }
    }
}

/// Why the windows cannot be had.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(windows, allow(dead_code))]
enum Trouble {
    /// This desktop does not tell a program of its windows.
    Unsupported,
    Failed(String),
}

impl Trouble {
    fn body(self) -> Value {
        match self {
            Trouble::Unsupported => json!({ "ok": false, "unsupported": true }),
            Trouble::Failed(why) => refused(&why),
        }
    }
}

fn refused(why: &str) -> Value {
    json!({ "ok": false, "error": why })
}

/// What a phone asks.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    List,
    Do(Act, String),
}

fn asked(body: &Value) -> std::result::Result<Ask, String> {
    let act = match body.get("act") {
        None | Some(Value::Null) => return Ok(Ask::List),
        Some(act) => [Act::Show, Act::Minimize, Act::Close]
            .into_iter()
            .find(|a| act.as_str() == Some(a.name()))
            .ok_or("that cannot be done with a window")?,
    };
    match body.get("id").and_then(Value::as_str) {
        Some(id) if !id.is_empty() && id.len() <= MAX_ID => Ok(Ask::Do(act, id.to_string())),
        _ => Err("that is not a window".to_string()),
    }
}

/// The windows as a phone lists them, in the system's order.
fn listed(windows: Vec<OpenWindow>) -> Value {
    let short = |text: &str| {
        let line: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        line.trim().chars().take(MOST_CHARS).collect::<String>()
    };
    let windows: Vec<Value> = windows
        .into_iter()
        .filter(|w| w.id.len() <= MAX_ID)
        .take(MOST)
        .map(|w| {
            json!({
                "id": w.id,
                "title": short(&w.title),
                "program": short(&w.program),
                "minimized": w.minimized,
                "front": w.front,
            })
        })
        .collect();
    let can: Vec<&str> = system::CAN.iter().map(|act| act.name()).collect();
    json!({ "ok": true, "windows": windows, "can": can })
}

/// Whether `windows` show that `act` came of the window `id`.
fn came_of(act: Act, id: &str, windows: &[OpenWindow]) -> bool {
    let window = windows.iter().find(|w| w.id == id);
    match act {
        Act::Show => window.is_some_and(|w| w.front && !w.minimized),
        // Gone meanwhile is as good as put away.
        Act::Minimize => window.is_none_or(|w| w.minimized),
        Act::Close => window.is_none(),
    }
}

/// Do what `phone` asks: the answer's body. Blocks: it asks the desktop, and
/// waits a moment to see what came of it.
fn obey(ask: Ask, phone: &str, locked: Option<bool>) -> Value {
    let (act, id) = match ask {
        Ask::List => return system::windows().map_or_else(Trouble::body, listed),
        Ask::Do(..) if locked == Some(true) => return refused("the computer is locked"),
        Ask::Do(act, id) => (act, id),
    };
    if !system::CAN.contains(&act) {
        return refused("this desktop cannot do that with a window");
    }
    let window = match system::windows() {
        Ok(windows) => windows.into_iter().find(|w| w.id == id),
        Err(trouble) => return trouble.body(),
    };
    let Some(window) = window else {
        return refused("that window is no longer open");
    };
    if let Err(why) = system::act(act, &window) {
        tracing::warn!("A window asked by {phone} to {}: {why}", act.name());
        return refused(&why);
    }
    // The title can be private: the program's name is enough for the log.
    tracing::info!(
        "A window of {} was asked by {phone} to {}",
        window.program,
        act.name()
    );
    let until = Instant::now() + PATIENCE;
    loop {
        std::thread::sleep(LOOK_EVERY);
        if system::windows().is_ok_and(|windows| came_of(act, &id, &windows)) {
            return json!({ "ok": true, "done": true });
        }
        if Instant::now() >= until {
            // Asked, and it has not: it may be asking whether to save.
            return json!({ "ok": true, "done": false });
        }
    }
}

/// The answer to `asked`, which it names.
fn answer(asked: &NetworkPacket, mut body: Value) -> NetworkPacket {
    let id = asked.body.get("request").and_then(Value::as_str);
    if let Some(id) = id.filter(|id| id.len() <= 64) {
        body["request"] = json!(id);
    }
    NetworkPacket::new(OPEN_WINDOWS).with_body(body)
}

/// An answer comes back as the same type: not an ask.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

fn denied() -> Value {
    refused(NOT_PERMITTED)
}

/// Tell a phone without the Input permission why, at once.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == OPEN_WINDOWS && !is_answer(packet) {
        let _ = sender.send_packet(&answer(packet, denied())).await;
    }
}

/// The most windows all phones together act on in a minute.
const MOST_A_MINUTE: usize = 60;

/// When the last windows were acted on.
static ACTED: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

/// Whether one more may be at `now`, which then counts.
fn one_more(acted: &mut Vec<Instant>, now: Instant) -> bool {
    acted.retain(|at| now.saturating_duration_since(*at) < Duration::from_secs(60));
    let may = acted.len() < MOST_A_MINUTE;
    if may {
        acted.push(now);
    }
    may
}

/// Why `phone` may act on none now, asked right before it does.
fn not_now(phone: &str) -> Option<Value> {
    if !crate::plugins::pair::allows(phone, Capability::Input) {
        return Some(denied());
    }
    if !crate::events::current_config().open_windows {
        return Some(json!({ "ok": false, "off": true }));
    }
    // As its pointer could not.
    if !crate::driving::may_drive(phone) {
        return Some(refused("another phone is driving the computer"));
    }
    let mut acted = ACTED.lock().unwrap_or_else(|e| e.into_inner());
    if !one_more(&mut acted, Instant::now()) {
        return Some(refused("too many at once, try again in a minute"));
    }
    None
}

/// Asks of all phones at once.
static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// The plugin answering a phone's asks.
pub struct OpenWindowsPlugin;

#[async_trait::async_trait]
impl Plugin for OpenWindowsPlugin {
    fn name(&self) -> &'static str {
        "open_windows"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[OPEN_WINDOWS]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[OPEN_WINDOWS]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != OPEN_WINDOWS || is_answer(packet) {
            return Ok(());
        }
        let may = |device: &str| crate::plugins::pair::allows(device, Capability::Input);
        // With pairing not required an unpaired phone gets this far.
        if !may(sender.device_id()) {
            return sender.send_packet(&answer(packet, denied())).await;
        }
        if !crate::events::current_config().open_windows {
            let off = json!({ "ok": false, "off": true });
            return sender.send_packet(&answer(packet, off)).await;
        }
        let ask = match asked(&packet.body) {
            Ok(ask) => ask,
            Err(why) => return sender.send_packet(&answer(packet, refused(&why))).await,
        };
        let Ok(turn) = TURNS.try_acquire() else {
            let busy = refused("the computer is still at an earlier one");
            return sender.send_packet(&answer(packet, busy)).await;
        };
        // A window takes a moment: the phone's other packets do not wait.
        let packet = packet.clone();
        let device = sender.device_id().to_string();
        let connection = sender.connection_id().to_string();
        tokio::spawn(async move {
            let phone = crate::state::phone_name(&device);
            let acts = matches!(ask, Ask::Do(..));
            let locked = if acts {
                crate::privacy::locked_hint().await
            } else {
                None
            };
            let asker = device.clone();
            let done = tokio::task::spawn_blocking(move || {
                let _turn = turn;
                match acts.then(|| not_now(&asker)).flatten() {
                    Some(why) => why,
                    None => obey(ask, &phone, locked),
                }
            });
            let body = done.await.unwrap_or_else(|e| refused(&e.to_string()));
            // The windows are not for a phone no longer let in.
            let body = if may(&device) { body } else { denied() };
            crate::plugins::tasks::send_to(&device, &connection, &answer(&packet, body)).await;
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: &str, minimized: bool, front: bool) -> OpenWindow {
        OpenWindow {
            id: id.into(),
            title: format!("Window {id}"),
            program: "editor".into(),
            minimized,
            front,
        }
    }

    #[test]
    fn what_a_phone_asks_is_read() {
        assert_eq!(asked(&json!({"request": "a"})), Ok(Ask::List));
        assert_eq!(
            asked(&json!({"act": "close", "id": "0x1"})),
            Ok(Ask::Do(Act::Close, "0x1".into()))
        );
        for wrong in [
            json!({"act": "kill", "id": "0x1"}),
            json!({"act": 3, "id": "0x1"}),
            json!({"act": "show"}),
            json!({"act": "show", "id": ""}),
            json!({"act": "show", "id": 7}),
            json!({"act": "show", "id": "x".repeat(MAX_ID + 1)}),
        ] {
            assert!(asked(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn windows_are_listed_in_order_on_one_line_each() {
        let mut long = window("b", true, false);
        long.title = format!("two\nlines {}", "ñ".repeat(500));
        let said = listed(vec![window("a", false, true), long]);
        assert_eq!(said["windows"][0]["id"], "a");
        assert_eq!(said["windows"][0]["front"], true);
        assert_eq!(said["windows"][1]["minimized"], true);
        let title = said["windows"][1]["title"].as_str().unwrap();
        assert!(title.starts_with("two lines ñ"));
        assert_eq!(title.chars().count(), MOST_CHARS);
        assert!(
            said["can"]
                .as_array()
                .unwrap()
                .contains(&json!(Act::Close.name()))
        );
    }

    #[test]
    fn what_came_of_it_is_seen_in_the_windows() {
        let open = [window("a", false, true), window("b", true, false)];
        assert!(came_of(Act::Show, "a", &open));
        assert!(!came_of(Act::Show, "b", &open));
        assert!(!came_of(Act::Show, "gone", &open));
        assert!(came_of(Act::Minimize, "b", &open));
        assert!(!came_of(Act::Minimize, "a", &open));
        assert!(came_of(Act::Close, "gone", &open));
        assert!(!came_of(Act::Close, "a", &open));
    }

    #[test]
    fn nothing_is_done_on_a_locked_computer() {
        let said = obey(Ask::Do(Act::Close, "0x1".into()), "Phone", Some(true));
        assert_eq!(said["error"], "the computer is locked");
    }

    #[test]
    fn a_minute_has_only_so_many() {
        let (mut acted, now) = (Vec::new(), Instant::now());
        assert!((0..MOST_A_MINUTE).all(|_| one_more(&mut acted, now)));
        assert!(!one_more(&mut acted, now + Duration::from_secs(59)));
        assert!(one_more(&mut acted, now + Duration::from_secs(60)));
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
        let ask = NetworkPacket::new(OPEN_WINDOWS).with_body(json!({"request": "r1"}));
        crate::plugins::answer_denied(&ask, &phone).await;
        let said = NetworkPacket::new(OPEN_WINDOWS).with_body(json!({"ok": true}));
        crate::plugins::answer_denied(&said, &phone).await;
        OpenWindowsPlugin
            .handle_packet(&said, &phone)
            .await
            .unwrap();
        let sent = phone.0.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].body["request"], "r1");
        assert_eq!(sent[0].body["error"], NOT_PERMITTED);
    }
}
