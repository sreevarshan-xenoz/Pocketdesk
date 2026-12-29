//! "Print from the phone": a phone with the Files permission sees this
//! computer's printers in its own print dialog and prints on one
//! (`kdeconnect.pocketdesk.print`), while the owner's `phone_printing`
//! setting is on. The document comes as a PDF over a transfer of its own,
//! is held in memory, and goes to the system's own queue: it is in no
//! folder of the user's.

use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use pocketdesk_core::protocol::print::{MAX_COPIES, MAX_DOCUMENT, PRINT, paper};
use serde_json::{Value, json};

use crate::plugins::{clipboard, share};

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "linux.rs")]
mod system;

const OFF: &str = "printing from phones is turned off in the computer's Pocketdesk Settings";
const NOT_ALLOWED: &str = "this phone may not send files to the computer";

/// The most printers told of.
const MOST: usize = 50;

/// The longest title a job keeps, in characters.
const MAX_TITLE: usize = 120;

/// One printer of this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Printer {
    /// What the system calls it.
    id: String,
    /// What its owner does.
    name: String,
    is_default: bool,
    /// None: it did not say.
    colour: Option<bool>,
    both_sides: bool,
    /// Those it takes, by their name in the protocol, the one it has first.
    papers: Vec<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sides {
    One,
    /// Turned as a book's page, and as a wall calendar's.
    LongEdge,
    ShortEdge,
}

/// What to print a document on, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    printer: String,
    title: String,
    copies: u32,
    colour: bool,
    sides: Sides,
    /// None: as the printer is set.
    paper: Option<&'static str>,
}

impl Job {
    fn read(said: &Value) -> std::result::Result<Self, String> {
        let text = |key: &str| said.get(key).and_then(Value::as_str);
        let printer = text("printer").filter(|p| !p.is_empty() && p.len() <= 512);
        let title: String = text("title")
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_TITLE)
            .collect();
        let title = title.trim();
        let copies = said.get("copies").and_then(Value::as_u64).unwrap_or(1);
        if copies == 0 || copies > u64::from(MAX_COPIES) {
            return Err(format!("{copies} copies are not printed at once"));
        }
        Ok(Self {
            printer: printer.ok_or("no printer was named")?.to_string(),
            title: if title.is_empty() { "Document" } else { title }.to_string(),
            copies: copies as u32,
            colour: said.get("colour").and_then(Value::as_bool).unwrap_or(true),
            sides: match text("sides") {
                Some("long") => Sides::LongEdge,
                Some("short") => Sides::ShortEdge,
                _ => Sides::One,
            },
            paper: text("paper").and_then(paper),
        })
    }
}

/// The answer's body with the printers there are.
async fn listed() -> Value {
    match system::printers().await {
        Ok(printers) => {
            let all: Vec<Value> = printers
                .into_iter()
                .take(MOST)
                .map(|p| {
                    json!({
                        "id": p.id,
                        "name": p.name,
                        "default": p.is_default,
                        "colour": p.colour,
                        "both_sides": p.both_sides,
                        "papers": p.papers,
                    })
                })
                .collect();
            json!({ "ok": true, "printers": all })
        }
        Err(why) => {
            tracing::warn!("The printers could not be listed: {why}");
            json!({ "ok": false, "error": why })
        }
    }
}

/// The answer to `asked`, which it names.
fn answer(asked: &NetworkPacket, mut body: Value) -> NetworkPacket {
    let id = asked.body.get("request").and_then(Value::as_str);
    if let Some(id) = id.filter(|id| id.len() <= 64) {
        body["request"] = json!(id);
    }
    NetworkPacket::new(PRINT).with_body(body)
}

/// Say why not: to a document by its key, which its transfer waits on.
async fn refuse(packet: &NetworkPacket, sender: &dyn DeviceSender, why: &str) {
    if packet.body.get("print").is_none() {
        let mut no = json!({ "ok": false, "error": why });
        no["off"] = json!(why == OFF);
        let _ = sender.send_packet(&answer(packet, no)).await;
    } else if let Some(key) = clipboard::transfer_key(packet) {
        share::refuse(sender, &key, why).await;
    }
}

/// An answer comes back as the same type: not an ask.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

/// Tell a phone without the Files permission why, at once.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == PRINT && !is_answer(packet) {
        refuse(packet, sender, NOT_ALLOWED).await;
    }
}

/// Take the document `packet` offers and print it.
async fn receive(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    let Some(key) = clipboard::transfer_key(packet) else {
        tracing::warn!("A document to print was refused: no transfer key");
        return;
    };
    let size = packet.body.get("size").and_then(Value::as_u64);
    let size = size.unwrap_or(0);
    let plan = (|| -> std::result::Result<_, String> {
        let job = Job::read(&packet.body["print"])?;
        if size == 0 || size > MAX_DOCUMENT {
            let most = MAX_DOCUMENT >> 20;
            return Err(format!("the document is empty, or larger than {most} MB"));
        }
        share::fits_the_road(sender, size)?;
        let route = clipboard::transfer_route(packet, sender)?;
        let slot = share::transfer_slots().take(sender.device_id())?;
        Ok((job, route, slot))
    })();
    let (job, route, slot) = match plan {
        Ok(plan) => plan,
        Err(why) => {
            tracing::warn!("A document to print was refused: {why}");
            share::refuse(sender, &key, &why).await;
            return;
        }
    };
    let device = sender.device_id().to_string();
    let connection = sender.connection_id().to_string();
    tokio::spawn(async move {
        let _slot = slot;
        let phone = crate::state::phone_name(&device);
        let (device, connection, named) = (&device, &connection, &key);
        let done =
            share::receive_bytes_while(route, &key, size, MAX_DOCUMENT, true, |pdf| async move {
                let printed = if pdf.starts_with(b"%PDF-") {
                    system::print(&job, pdf).await
                } else {
                    Err("it is not a PDF".to_string())
                };
                if let Err(why) = &printed {
                    // Before the transfer's own word, which says only that it failed.
                    let no = share::refusal(named, why);
                    crate::plugins::tasks::send_to(device, connection, &no).await;
                }
                printed.map_err(|why| share::io_error("print", why))
            })
            .await;
        match done {
            Ok(()) => tracing::info!("Printing a document of {size} bytes from {phone}"),
            Err(e) => tracing::warn!("A document from {phone} was not printed: {e}"),
        }
    });
}

/// Asks for the printers answered at once.
static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// The plugin answering a phone's print dialog.
pub struct PrintingPlugin;

#[async_trait::async_trait]
impl Plugin for PrintingPlugin {
    fn name(&self) -> &'static str {
        "printing"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[PRINT]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[PRINT]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != PRINT || is_answer(packet) {
            return Ok(());
        }
        let may = |device: &str| crate::plugins::pair::allows(device, Capability::Files);
        // With pairing not required an unpaired phone gets this far.
        if !may(sender.device_id()) {
            refuse(packet, sender, NOT_ALLOWED).await;
            return Ok(());
        }
        if !crate::events::current_config().phone_printing {
            refuse(packet, sender, OFF).await;
            return Ok(());
        }
        if packet.body.get("print").is_some() {
            receive(packet, sender).await;
            return Ok(());
        }
        let Ok(turn) = TURNS.try_acquire() else {
            refuse(packet, sender, "the computer is still at an earlier one").await;
            return Ok(());
        };
        // The print system may take its time: other packets do not wait.
        let packet = packet.clone();
        let device = sender.device_id().to_string();
        let connection = sender.connection_id().to_string();
        tokio::spawn(async move {
            let _turn = turn;
            let body = listed().await;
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
    fn a_job_is_held_to_what_can_be_printed() {
        let job = Job::read(&json!({
            "printer": "Office", "title": " Trip\u{7}\nplan ", "copies": 2,
            "colour": false, "sides": "long", "paper": "a4",
        }));
        assert_eq!(
            job,
            Ok(Job {
                printer: "Office".into(),
                title: "Tripplan".into(),
                copies: 2,
                colour: false,
                sides: Sides::LongEdge,
                paper: Some("a4"),
            })
        );
        let plain = Job::read(&json!({"printer": "x", "paper": "a4 -o raw", "sides": 7})).unwrap();
        assert_eq!(plain.title, "Document");
        assert_eq!((plain.copies, plain.colour), (1, true));
        assert_eq!((plain.sides, plain.paper), (Sides::One, None));
        for wrong in [
            json!({}),
            json!({"printer": ""}),
            json!({"printer": "x", "copies": 0}),
            json!({"printer": "x", "copies": 100}),
        ] {
            assert!(Job::read(&wrong).is_err(), "{wrong}");
        }
        let long = Job::read(&json!({"printer": "x", "title": "é".repeat(500)}));
        assert_eq!(long.unwrap().title.chars().count(), MAX_TITLE);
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

    /// One waiting for the printers is told on its ask, one with a document
    /// on the transfer it waits for.
    #[tokio::test]
    async fn a_phone_without_files_is_told_why() {
        let phone = Phone(Default::default());
        let key = uuid::Uuid::new_v4().simple().to_string();
        for body in [
            json!({"request": "r1"}),
            json!({"print": {"printer": "x"}, "size": 5, "key": key}),
            json!({"ok": true}),
        ] {
            let packet = NetworkPacket::new(PRINT).with_body(body);
            crate::plugins::answer_denied(&packet, &phone).await;
        }
        let sent = phone.0.lock().unwrap().clone();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].packet_type, PRINT);
        assert_eq!(sent[0].body["request"], "r1");
        assert_eq!(sent[0].body["error"], NOT_ALLOWED);
        assert_eq!(sent[1].body["key"], json!(key));
        assert_eq!(sent[1].body["reason"], NOT_ALLOWED);
    }
}
