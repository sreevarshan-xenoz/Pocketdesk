//! Codes scanned by the phone's camera (barcodes, QR codes) and the texts its
//! owner saved there, typed where the computer's cursor is, with no session.
//! A code is somebody else's text, so it is typed as one line: only the
//! phone's owner presses Enter, by asking for a key after it. A saved text is
//! the owner's own, and keeps its lines. Every ask is answered.

use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use pocketdesk_core::streaming::input_packet::InputPacket;
use serde_json::{Value, json};

use crate::input_injector::InputInjector;

/// Asked by a phone and answered by the computer.
pub const TYPE_TEXT: &str = "kdeconnect.pocketdesk.type_text";

/// The longest text typed: more than any one code holds. The phone's
/// `SavedTexts.MAX_BYTES` is the same.
const MAX_BYTES: usize = 8 * 1024;

/// The most texts one phone has typed in a minute.
const MOST_A_MINUTE: usize = 120;

/// The key pressed after a text, as evdev numbers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    Enter = 28,
    Tab = 15,
}

#[derive(Debug, PartialEq, Eq)]
struct Ask {
    text: String,
    then: Option<Then>,
    /// Its owner's own, saved on the phone; else a scanned code.
    saved: bool,
}

/// `text` on one line: a line break or a tab would press Enter or Tab, and
/// the other control characters are no text at all. Spaces stay, as a hand
/// scanner types them.
fn one_line(text: &str) -> String {
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let mut line = String::with_capacity(text.len());
    for c in text.trim_matches(breaks).chars() {
        match c {
            '\n' | '\r' | '\t' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                if !line.ends_with(' ') {
                    line.push(' ');
                }
            }
            c if c.is_control() => {}
            c => line.push(c),
        }
    }
    line
}

/// `text` as its owner wrote it, each line break one Enter and a tab one Tab;
/// the other control characters are no text.
fn own_lines(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace(['\r', '\u{85}', '\u{2028}', '\u{2029}'], "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// Whether `body` asks for a text its owner saved.
fn is_saved(body: &Value) -> bool {
    body.get("saved").and_then(Value::as_bool) == Some(true)
}

fn asked(body: &Value) -> std::result::Result<Ask, String> {
    let text = body.get("text").and_then(Value::as_str).unwrap_or("");
    if text.len() > MAX_BYTES {
        return Err("the text is too long".to_string());
    }
    let saved = is_saved(body);
    let text = if saved {
        own_lines(text)
    } else {
        one_line(text)
    };
    if text.trim().is_empty() {
        return Err("there is no text to type".to_string());
    }
    let then = match body.get("then") {
        None | Some(Value::Null) => None,
        Some(key) => match key.as_str() {
            Some("enter") => Some(Then::Enter),
            Some("tab") => Some(Then::Tab),
            _ => return Err("that key cannot be pressed after a text".to_string()),
        },
    };
    Ok(Ask { text, then, saved })
}

/// What types: the computer's injector.
trait Keyboard {
    /// All of `text`, or an error.
    fn text(&mut self, text: &str) -> std::result::Result<(), String>;
    fn key(&mut self, key: u16, pressed: bool) -> std::result::Result<(), String>;
}

impl Keyboard for InputInjector {
    fn text(&mut self, text: &str) -> std::result::Result<(), String> {
        self.text_whole(text)
    }

    fn key(&mut self, key: u16, pressed: bool) -> std::result::Result<(), String> {
        self.handle_input_packet(&InputPacket::KeyEvent { key, pressed })
            .map_err(|e| format!("the key after the text did not go through: {e}"))
    }
}

/// Type what `ask` says, and its key only once all of the text went.
fn type_it(ask: &Ask, keyboard: &mut dyn Keyboard) -> std::result::Result<(), String> {
    keyboard.text(&ask.text)?;
    match ask.then {
        Some(key) => super::deck::press_combination(&[key as u16], &mut |key, pressed| {
            keyboard.key(key, pressed)
        }),
        None => Ok(()),
    }
}

/// Texts are typed in turn, each looked at again when its turn comes.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// When each phone's last texts were typed.
static TYPED: LazyLock<Mutex<HashMap<String, VecDeque<Instant>>>> = LazyLock::new(Default::default);

/// Whether one more may be typed at `now`, which then counts.
fn one_more(typed: &mut VecDeque<Instant>, now: Instant) -> bool {
    typed.retain(|at| now.saturating_duration_since(*at) < Duration::from_secs(60));
    let may = typed.len() < MOST_A_MINUTE;
    if may {
        typed.push_back(now);
    }
    may
}

fn refused(why: &str) -> Value {
    json!({ "ok": false, "error": why })
}

fn denied() -> Value {
    refused("\"Control the mouse and keyboard\" is turned off for this phone on the computer")
}

/// Whether `phone` may have one more typed this minute; counts it.
fn within_rate(phone: &str) -> bool {
    let mut typed = TYPED.lock().unwrap_or_else(|e| e.into_inner());
    one_more(typed.entry(phone.to_string()).or_default(), Instant::now())
}

/// Why nothing is typed for `phone` now: a text it `saved`, or a code.
fn not_now(phone: &str, saved: bool, locked: Option<bool>) -> Option<Value> {
    if !super::pair::allows(phone, Capability::Input) {
        return Some(denied());
    }
    let config = crate::events::current_config();
    let on = if saved {
        config.type_saved_texts
    } else {
        config.type_codes
    };
    if !on {
        return Some(json!({ "ok": false, "off": true }));
    }
    // As its keyboard could not.
    if !crate::driving::may_drive(phone) {
        return Some(refused("another phone is driving the computer"));
    }
    if locked == Some(true) {
        return Some(refused("the computer is locked"));
    }
    None
}

/// Type `ask` for `phone` when its turn comes, and what to tell it.
async fn obey(phone: String, ask: Ask) -> Value {
    let _turn = TURN.lock().await;
    let locked = crate::privacy::locked_hint().await;
    let done = super::deck::inject(move |injector| {
        // Asked now, not when the text came: it may have waited.
        if let Some(why) = not_now(&phone, ask.saved, locked) {
            return Ok(why);
        }
        type_it(&ask, injector)?;
        Ok(json!({ "ok": true }))
    })
    .await;
    done.unwrap_or_else(|why| {
        // Never the text: it may be a password or a ticket.
        tracing::warn!("Typing a text of a phone: {why}");
        refused(&why)
    })
}

/// The answer to `asked`, which it names.
fn answer(asked: &NetworkPacket, mut body: Value) -> NetworkPacket {
    let id = asked.body.get("request").and_then(Value::as_str);
    if let Some(id) = id.filter(|id| id.len() <= 64) {
        body["request"] = json!(id);
    }
    NetworkPacket::new(TYPE_TEXT).with_body(body)
}

/// An answer comes back as the same type: not an ask.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

/// Tell a phone without the Input permission why, at once.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == TYPE_TEXT && !is_answer(packet) {
        let _ = sender.send_packet(&answer(packet, denied())).await;
    }
}

/// The plugin typing a phone's scanned codes and saved texts.
pub struct TypeTextPlugin;

#[async_trait::async_trait]
impl Plugin for TypeTextPlugin {
    fn name(&self) -> &'static str {
        "type_text"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[TYPE_TEXT]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[TYPE_TEXT]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != TYPE_TEXT || is_answer(packet) {
            return Ok(());
        }
        let phone = sender.device_id().to_string();
        let why = not_now(&phone, is_saved(&packet.body), None);
        let wrong = match (why, asked(&packet.body)) {
            (Some(why), _) => why,
            (None, Err(why)) => refused(&why),
            (None, Ok(_)) if !within_rate(&phone) => {
                refused("too many texts at once, try again in a minute")
            }
            (None, Ok(ask)) => {
                // Typing takes a moment: the phone's other packets do not wait.
                let packet = packet.clone();
                let connection = sender.connection_id().to_string();
                tokio::spawn(async move {
                    let said = obey(phone.clone(), ask).await;
                    super::tasks::send_to(&phone, &connection, &answer(&packet, said)).await;
                });
                return Ok(());
            }
        };
        sender.send_packet(&answer(packet, wrong)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_typed_as_one_line() {
        assert_eq!(one_line("4006381333931"), "4006381333931");
        assert_eq!(one_line("rm -rf ~\n"), "rm -rf ~");
        assert_eq!(one_line("a\r\nb\tc\u{2028}d"), "a b c d");
        assert_eq!(one_line("0109\u{1d}21\u{1b}[A\u{7f}"), "010921[A");
        assert_eq!(one_line("\n *A 1* \r\n"), " *A 1* ");
        assert_eq!(one_line("வணக்கம் ñ 👍"), "வணக்கம் ñ 👍");
    }

    #[test]
    fn a_saved_text_keeps_its_lines() {
        let text = "1 Road\r\n\tTown\u{2028}\u{1b}[A 👍\r";
        assert_eq!(own_lines(text), "1 Road\n\tTown\n[A 👍\n");
        let body = json!({"text": "a\nb\n", "then": "enter", "saved": true});
        let ask = Ask {
            text: "a\nb\n".into(),
            then: Some(Then::Enter),
            saved: true,
        };
        assert_eq!(asked(&body), Ok(ask));
        assert_eq!(asked(&json!({"text": "a\nb"})).unwrap().text, "a b");
        assert_eq!(
            asked(&json!({"text": "a\nb", "saved": 1})).unwrap().text,
            "a b"
        );
        assert!(asked(&json!({"text": " \n\t", "saved": true})).is_err());
    }

    #[test]
    fn what_a_phone_asks_is_read() {
        let ask = |then| {
            Ok(Ask {
                text: "12".into(),
                then,
                saved: false,
            })
        };
        assert_eq!(asked(&json!({"text": "12"})), ask(None));
        assert_eq!(asked(&json!({"text": "12", "then": null})), ask(None));
        assert_eq!(
            asked(&json!({"text": "12\n", "then": "enter"})),
            ask(Some(Then::Enter))
        );
        assert_eq!(
            asked(&json!({"text": "12", "then": "tab"})),
            ask(Some(Then::Tab))
        );
        for wrong in [
            json!({}),
            json!({"text": 12}),
            json!({"text": " \n"}),
            json!({"text": "x".repeat(MAX_BYTES + 1)}),
            json!({"text": "12", "then": "f4"}),
            json!({"text": "12", "then": 28}),
        ] {
            assert!(asked(&wrong).is_err());
        }
    }

    /// Writes down what it is to type; takes no text when `refuses`.
    #[derive(Default)]
    struct Paper {
        said: Vec<String>,
        refuses: bool,
    }

    impl Keyboard for Paper {
        fn text(&mut self, text: &str) -> std::result::Result<(), String> {
            self.said.push(text.to_string());
            if self.refuses {
                Err("no".into())
            } else {
                Ok(())
            }
        }

        fn key(&mut self, key: u16, pressed: bool) -> std::result::Result<(), String> {
            self.said.push(format!("{key} {pressed}"));
            Ok(())
        }
    }

    #[test]
    fn its_key_follows_only_a_text_that_went() {
        let ask = Ask {
            text: "12".into(),
            then: Some(Then::Enter),
            saved: false,
        };
        let mut paper = Paper::default();
        assert_eq!(type_it(&ask, &mut paper), Ok(()));
        assert_eq!(paper.said, ["12", "28 true", "28 false"]);

        let mut paper = Paper {
            refuses: true,
            ..Default::default()
        };
        assert_eq!(type_it(&ask, &mut paper), Err("no".to_string()));
        assert_eq!(paper.said, ["12"]);
    }

    #[test]
    fn a_minute_has_only_so_many() {
        let (mut typed, now) = (VecDeque::new(), Instant::now());
        assert!((0..MOST_A_MINUTE).all(|_| one_more(&mut typed, now)));
        assert!(!one_more(&mut typed, now + Duration::from_secs(59)));
        assert!(one_more(&mut typed, now + Duration::from_secs(60)));
    }

    #[test]
    fn a_phone_that_is_not_let_in_types_nothing() {
        let said = not_now("phone-of-no-one", true, Some(false)).unwrap();
        assert_eq!(said, denied());
    }

    #[test]
    fn an_answer_names_what_it_answers() {
        let ask = NetworkPacket::new(TYPE_TEXT).with_body(json!({"request": "r1", "text": "12"}));
        assert!(!is_answer(&ask));
        let said = answer(&ask, json!({ "ok": true }));
        assert_eq!(said.body, json!({"ok": true, "request": "r1"}));
        assert!(is_answer(&said));
    }
}
