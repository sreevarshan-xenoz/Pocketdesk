//! "Screen brightness": a phone with the Power permission sees how bright
//! this computer's screens are and changes one
//! (`kdeconnect.pocketdesk.brightness`), while the owner's `phone_brightness`
//! setting is on. A laptop's own screen goes through the system, another
//! through what the monitor itself takes over its cable (DDC/CI); one that
//! takes neither is not listed. Never below 1%, so no screen goes out.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use serde_json::{Value, json};

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "linux.rs")]
mod system;

pub const BRIGHTNESS: &str = "kdeconnect.pocketdesk.brightness";

/// The longest id of a screen that is looked at.
const MAX_ID: usize = 512;

/// One screen whose brightness can be changed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Screen {
    /// What the phone names it by.
    id: String,
    /// The monitor's name, empty when it is not known.
    name: String,
    /// The computer's own, as a laptop's.
    built_in: bool,
    percent: u8,
}

/// `value` of a control that goes from `least` to `most`, in percent.
fn percent(value: u32, least: u32, most: u32) -> u8 {
    let (value, whole) = (
        value.clamp(least, most.max(least)),
        most.saturating_sub(least),
    );
    if whole == 0 {
        return 100;
    }
    let part = u64::from(value - least) * 100 + u64::from(whole) / 2;
    (part / u64::from(whole)) as u8
}

/// The value of `percent` of that control: above its least, at which many a
/// screen is dark.
fn value(percent: u8, least: u32, most: u32) -> u32 {
    let whole = most.saturating_sub(least);
    let part = (u64::from(whole) * u64::from(percent.min(100)) + 50) / 100;
    least + (part as u32).max(1).min(whole)
}

/// What a phone asks.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    List,
    Set { id: String, percent: u8 },
}

fn asked(body: &Value) -> std::result::Result<Ask, String> {
    let Some(id) = body.get("set").filter(|id| !id.is_null()) else {
        return Ok(Ask::List);
    };
    let id = id.as_str().filter(|id| id.len() <= MAX_ID);
    let percent = body.get("percent").and_then(Value::as_u64);
    match (id, percent) {
        (Some(id), Some(percent)) => Ok(Ask::Set {
            id: id.to_string(),
            percent: percent.clamp(1, 100) as u8,
        }),
        _ => Err("that is not a brightness for a screen".to_string()),
    }
}

/// One at a time: a monitor takes one change after another over its cable.
static AT_IT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How long an ask may take, its wait for an earlier one with it: a phone
/// waits a little longer.
const WITHIN: Duration = Duration::from_secs(18);

/// Do what `phone` asks: the answer's body. A monitor that does not answer
/// keeps its turn, so that no second ask waits on it too; one that was being
/// set may still take it.
async fn obey(ask: Ask, phone: String) -> Value {
    let setting = matches!(ask, Ask::Set { .. });
    let begun = AtomicBool::new(false);
    let turn = async {
        let at_it = AT_IT.lock().await;
        begun.store(true, Ordering::Relaxed);
        let done = tokio::spawn(async move {
            let _at_it = at_it;
            carry_out(ask, &phone).await
        });
        done.await
    };
    match tokio::time::timeout(WITHIN, turn).await {
        Ok(Ok(body)) => body,
        Ok(Err(e)) => json!({ "ok": false, "error": e.to_string() }),
        Err(_) => json!({
            "ok": false,
            "unsure": setting && begun.load(Ordering::Relaxed),
            "error": "a screen did not answer in time",
        }),
    }
}

async fn carry_out(ask: Ask, phone: &str) -> Value {
    match ask {
        Ask::List => {
            let screens = match system::screens().await {
                Ok(screens) => screens,
                Err(why) => return json!({ "ok": false, "error": why }),
            };
            let screens: Vec<Value> = screens
                .into_iter()
                .map(|s| {
                    json!({
                        "id": s.id,
                        "name": s.name,
                        "built_in": s.built_in,
                        "percent": s.percent.max(1),
                    })
                })
                .collect();
            json!({ "ok": true, "screens": screens })
        }
        Ask::Set { id, percent } => match system::set(&id, percent).await {
            Ok(()) => {
                tracing::info!("A screen's brightness was set to {percent}% from {phone}");
                json!({ "ok": true, "percent": percent })
            }
            Err(why) => {
                tracing::warn!("Setting a screen's brightness for {phone}: {why}");
                json!({ "ok": false, "error": why })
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
    NetworkPacket::new(BRIGHTNESS).with_body(body)
}

/// An answer comes back as the same type: not an ask.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

fn denied() -> Value {
    json!({ "ok": false, "error": crate::plugins::power::NOT_PERMITTED })
}

/// Tell a phone without the Power permission why, at once.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == BRIGHTNESS && !is_answer(packet) {
        let _ = sender.send_packet(&answer(packet, denied())).await;
    }
}

/// Asks of all phones waiting at once.
static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// The plugin answering a phone's asks.
pub struct BrightnessPlugin;

#[async_trait::async_trait]
impl Plugin for BrightnessPlugin {
    fn name(&self) -> &'static str {
        "brightness"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[BRIGHTNESS]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[BRIGHTNESS]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != BRIGHTNESS || is_answer(packet) {
            return Ok(());
        }
        let may = |device: &str| crate::plugins::pair::allows(device, Capability::Power);
        // With pairing not required an unpaired phone gets this far.
        if !may(sender.device_id()) {
            return sender.send_packet(&answer(packet, denied())).await;
        }
        if !crate::events::current_config().phone_brightness {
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
        // A monitor takes its time: the phone's other packets do not wait.
        let packet = packet.clone();
        let device = sender.device_id().to_string();
        let connection = sender.connection_id().to_string();
        tokio::spawn(async move {
            let _turn = turn;
            let body = obey(ask, crate::state::phone_name(&device)).await;
            // Not for a phone no longer let in.
            if may(&device) {
                crate::plugins::tasks::send_to(&device, &connection, &answer(&packet, body)).await;
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controls_value_and_its_percent_agree() {
        for (least, most) in [(0, 100), (0, 255), (0, 96_000), (20, 80), (0, 7)] {
            assert_eq!(percent(least, least, most), 0);
            assert_eq!(percent(most, least, most), 100);
            assert_eq!(value(100, least, most), most);
            assert_eq!(value(200, least, most), most, "no more than all");
            assert_eq!(value(0, least, most), least + 1, "a screen never goes out");
        }
        for p in 1..=100 {
            assert_eq!(percent(value(p, 0, 255), 0, 255), p);
            assert_eq!(percent(value(p, 0, 96_000), 0, 96_000), p);
        }
        // One that cannot be moved.
        assert_eq!((percent(5, 5, 5), value(40, 5, 5)), (100, 5));
        assert_eq!(percent(300, 0, 255), 100);
    }

    #[test]
    fn what_a_phone_asks_is_read_and_held_to_its_bounds() {
        assert_eq!(asked(&json!({"request": "a"})), Ok(Ask::List));
        let set = |percent| {
            Ok(Ask::Set {
                id: "x".into(),
                percent,
            })
        };
        assert_eq!(asked(&json!({"set": "x", "percent": 40})), set(40));
        assert_eq!(asked(&json!({"set": "x", "percent": 0})), set(1));
        assert_eq!(asked(&json!({"set": "x", "percent": 900})), set(100));
        for wrong in [
            json!({"set": "x"}),
            json!({"set": "x", "percent": -3}),
            json!({"set": 4, "percent": 5}),
            json!({"set": "y".repeat(MAX_ID + 1), "percent": 5}),
        ] {
            assert!(asked(&wrong).is_err(), "{wrong}");
        }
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
    async fn a_phone_without_power_is_told_why() {
        let phone = Phone(Default::default());
        let ask = NetworkPacket::new(BRIGHTNESS).with_body(json!({"request": "r1"}));
        crate::plugins::answer_denied(&ask, &phone).await;
        let said = NetworkPacket::new(BRIGHTNESS).with_body(json!({"ok": true}));
        crate::plugins::answer_denied(&said, &phone).await;
        BrightnessPlugin.handle_packet(&said, &phone).await.unwrap();
        let sent = phone.0.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].body["ok"], false);
        assert_eq!(sent[0].body["request"], "r1");
        assert_eq!(sent[0].body["error"], crate::plugins::power::NOT_PERMITTED);
    }
}
