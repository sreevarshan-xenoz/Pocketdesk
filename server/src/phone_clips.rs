//! The clipboard's history on a phone: one with the Clipboard permission
//! lists the texts kept here (`core::local::clip_history`), looks for one,
//! takes it whole, or has it put on this computer's clipboard again
//! (`kdeconnect.pocketdesk.clip_history`), while the owner's
//! `clipboard_history` keeps any and `clipboard_board` is on. What Settings
//! keep on this computer (O4) is not named, also when it was kept before a
//! rule existed.

use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use pocketdesk_core::error::Result;
use pocketdesk_core::local::clip_history::{self, ClipEntry};
use pocketdesk_core::local::config::Config;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use serde_json::{Value, json};

pub const CLIP_HISTORY: &str = "kdeconnect.pocketdesk.clip_history";

/// The most characters of a text a list shows; the rest comes with the whole.
const SHOWN_CHARS: usize = 300;

/// The longest words looked for.
const MAX_FIND: usize = 200;

/// The most asks of one phone in a minute.
const MOST_A_MINUTE: usize = 120;

/// Whether phones see the history, which then keeps every copy made here.
pub(crate) fn on(config: &Config) -> bool {
    config.clipboard_board && config.clipboard_history > 0
}

fn refused(why: &str) -> Value {
    json!({ "ok": false, "error": why })
}

fn denied() -> Value {
    refused("\"Clipboard\" is turned off for this phone on the computer")
}

/// What a phone asks.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    /// The texts with these words in them; all of them with none.
    List(String),
    /// One whole.
    Get(String),
    /// One on this computer's clipboard again.
    Put(String),
}

fn asked(body: &Value) -> std::result::Result<Ask, String> {
    let named = |key: &str| match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(id) => match id.as_str() {
            Some(id) if !id.is_empty() && id.len() <= 64 => Ok(Some(id.to_string())),
            _ => Err("that is not a copy".to_string()),
        },
    };
    if let Some(id) = named("get")? {
        return Ok(Ask::Get(id));
    }
    if let Some(id) = named("put")? {
        return Ok(Ask::Put(id));
    }
    let find = body.get("find").and_then(Value::as_str).unwrap_or("");
    Ok(Ask::List(
        find.trim().to_lowercase().chars().take(MAX_FIND).collect(),
    ))
}

/// What a text is called: the same text is one entry, so its hash names it,
/// also after others came.
fn id_of(text: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
    digest.as_ref()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `entries` with `find` in them, as `phone` lists them.
fn listed(entries: &[ClipEntry], find: &str, phone: &str) -> Value {
    let words: Vec<&str> = find.split_whitespace().collect();
    let found: Vec<Value> = entries
        .iter()
        .filter(|entry| {
            let text = entry.text.to_lowercase();
            words.iter().all(|word| text.contains(word))
        })
        .map(|entry| {
            let shown: String = entry.text.chars().take(SHOWN_CHARS).collect();
            json!({
                "id": id_of(&entry.text),
                "more": entry.cut || shown.len() < entry.text.len(),
                "text": shown,
                "from": match entry.from.as_deref() {
                    None => "computer",
                    Some(id) if id == phone => "you",
                    Some(_) => "other",
                },
                "at": entry.at_unix,
            })
        })
        .collect();
    json!({ "ok": true, "entries": found, "any": !entries.is_empty() })
}

/// The texts a phone may see now. Blocks: it reads the file.
fn entries(limit: u32) -> Vec<ClipEntry> {
    let Ok(dir) = crate::state::state_dir() else {
        return Vec::new();
    };
    let mut entries = clip_history::read_limited(&dir, limit);
    entries.retain(|e| !crate::plugins::clipboard::held_here(Some(&e.text), None));
    entries
}

/// Do what `phone` asks: the answer's body.
async fn obey(ask: Ask, phone: String) -> Value {
    let limit = crate::events::current_config().clipboard_history;
    let Ok(entries) = tokio::task::spawn_blocking(move || entries(limit)).await else {
        return refused("the copies could not be read");
    };
    let one = |id: &str| entries.iter().find(|e| id_of(&e.text) == id);
    let gone = || refused("the computer no longer keeps that copy");
    match ask {
        Ask::List(find) => listed(&entries, &find, &phone),
        Ask::Get(id) => match one(&id) {
            Some(entry) => json!({ "ok": true, "text": entry.text, "cut": entry.cut }),
            None => gone(),
        },
        Ask::Put(id) => match one(&id) {
            Some(entry) => match crate::plugins::clipboard::set_clipboard(&entry.text).await {
                Ok(()) => json!({ "ok": true, "put": true, "cut": entry.cut }),
                Err(e) => {
                    tracing::warn!("A copy was not put on the clipboard for {phone}: {e}");
                    refused("the clipboard could not be written")
                }
            },
            None => gone(),
        },
    }
}

/// The answer to `asked`, which it names.
fn answer(asked: &NetworkPacket, mut body: Value) -> NetworkPacket {
    let id = asked.body.get("request").and_then(Value::as_str);
    if let Some(id) = id.filter(|id| id.len() <= 64) {
        body["request"] = json!(id);
    }
    NetworkPacket::new(CLIP_HISTORY).with_body(body)
}

/// An answer comes back as the same type: not an ask.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

/// Tell a phone without the Clipboard permission why, at once.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == CLIP_HISTORY && !is_answer(packet) {
        let _ = sender.send_packet(&answer(packet, denied())).await;
    }
}

/// When each phone last asked.
static ASKED: LazyLock<Mutex<HashMap<String, VecDeque<Instant>>>> = LazyLock::new(Default::default);

/// Whether one more may be asked at `now`, which then counts.
fn one_more(asked: &mut VecDeque<Instant>, now: Instant) -> bool {
    asked.retain(|at| now.saturating_duration_since(*at) < Duration::from_secs(60));
    let may = asked.len() < MOST_A_MINUTE;
    if may {
        asked.push_back(now);
    }
    may
}

/// Why `phone` is told nothing now.
fn not_now(phone: &str) -> Option<Value> {
    // A computer has its own history, and "Clipboard with my computers".
    if !crate::plugins::pair::allows(phone, Capability::Clipboard)
        || crate::plugins::pair::is_computer_device(phone)
    {
        return Some(denied());
    }
    if !on(&crate::events::current_config()) {
        return Some(json!({ "ok": false, "off": true }));
    }
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if !one_more(asked.entry(phone.to_string()).or_default(), Instant::now()) {
        return Some(refused("too many at once, try again in a minute"));
    }
    None
}

/// The plugin answering a phone's asks.
pub struct ClipHistoryPlugin;

#[async_trait::async_trait]
impl Plugin for ClipHistoryPlugin {
    fn name(&self) -> &'static str {
        "clip_history"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[CLIP_HISTORY]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[CLIP_HISTORY]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != CLIP_HISTORY || is_answer(packet) {
            return Ok(());
        }
        let phone = sender.device_id().to_string();
        let body = match (not_now(&phone), asked(&packet.body)) {
            (Some(why), _) => why,
            (None, Err(why)) => refused(&why),
            (None, Ok(ask)) => {
                // The clipboard can take a moment: the phone's other packets
                // do not wait.
                let packet = packet.clone();
                let connection = sender.connection_id().to_string();
                tokio::spawn(async move {
                    let body = obey(ask, phone.clone()).await;
                    // Not for a phone no longer let in.
                    let may = crate::plugins::pair::allows(&phone, Capability::Clipboard);
                    let body = if may { body } else { denied() };
                    crate::plugins::tasks::send_to(&phone, &connection, &answer(&packet, body))
                        .await;
                });
                return Ok(());
            }
        };
        sender.send_packet(&answer(packet, body)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str, from: Option<&str>) -> ClipEntry {
        ClipEntry::new(text, from, 1_000)
    }

    #[test]
    fn what_a_phone_asks_is_read() {
        assert_eq!(asked(&json!({})), Ok(Ask::List(String::new())));
        assert_eq!(
            asked(&json!({"find": " Two Words "})),
            Ok(Ask::List("two words".into()))
        );
        assert_eq!(asked(&json!({"get": "a1"})), Ok(Ask::Get("a1".into())));
        assert_eq!(asked(&json!({"put": "a1"})), Ok(Ask::Put("a1".into())));
        assert!(asked(&json!({"get": ""})).is_err());
        assert!(asked(&json!({"put": 5})).is_err());
        assert!(asked(&json!({"put": "x".repeat(65)})).is_err());
    }

    #[test]
    fn the_copies_are_listed_with_where_they_came_from() {
        let long = "ü".repeat(SHOWN_CHARS + 1);
        let entries = [
            entry("one", None),
            entry("two", Some("a")),
            entry(&long, Some("b")),
        ];
        let said = listed(&entries, "", "a");
        let of = |i: usize, key: &str| said["entries"][i][key].clone();
        assert_eq!(of(0, "from"), "computer");
        assert_eq!(of(1, "from"), "you");
        assert_eq!(of(2, "from"), "other");
        assert_eq!(of(0, "more"), false);
        assert_eq!(of(2, "more"), true);
        assert_eq!(of(2, "text"), "ü".repeat(SHOWN_CHARS));
        assert_eq!(of(0, "id"), id_of("one"));
        assert_ne!(of(0, "id"), of(1, "id"));
    }

    #[test]
    fn a_word_is_found_past_what_the_list_shows() {
        let long = format!("{} Needle in here", "x ".repeat(SHOWN_CHARS));
        let entries = [entry("hay", None), entry(&long, None)];
        let found = |find: &str| {
            let said = listed(&entries, find, "a");
            assert_eq!(said["any"], true);
            said["entries"].as_array().unwrap().len()
        };
        assert_eq!(found("here needle"), 1);
        assert_eq!(found("needle hay"), 0);
        assert_eq!(listed(&[], "", "a")["any"], false);
    }

    #[test]
    fn it_is_on_only_while_any_are_kept() {
        let mut config = Config::default();
        assert!(!on(&config));
        config.clipboard_history = 20;
        assert!(on(&config));
        config.clipboard_board = false;
        assert!(!on(&config));
    }

    #[test]
    fn a_phone_that_is_not_let_in_is_told_nothing() {
        assert_eq!(not_now("phone-of-no-one"), Some(denied()));
    }

    #[test]
    fn a_minute_has_only_so_many() {
        let (mut asked, now) = (VecDeque::new(), Instant::now());
        assert!((0..MOST_A_MINUTE).all(|_| one_more(&mut asked, now)));
        assert!(!one_more(&mut asked, now + Duration::from_secs(59)));
        assert!(one_more(&mut asked, now + Duration::from_secs(60)));
    }
}
