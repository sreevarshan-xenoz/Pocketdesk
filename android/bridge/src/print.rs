//! "Print from the phone": the computer's printers, and a document for one
//! of them, as the phone's own print dialog asks.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use pocketdesk_core::protocol::kdeconnect::NetworkPacket;
use pocketdesk_core::protocol::print::{MAX_DOCUMENT, MOST_TIME, PRINT};
use pocketdesk_core::protocol::transfer::Pace;
use tokio_util::sync::CancellationToken;

use crate::api;
use crate::cancel::CANCELLED;

/// The jobs on their way, by the phone's name for each: several may be.
static RUNNING: Mutex<Option<HashMap<String, CancellationToken>>> = Mutex::new(None);

fn running<T>(with: impl FnOnce(&mut HashMap<String, CancellationToken>) -> T) -> T {
    let mut all = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    with(all.get_or_insert_default())
}

/// The computer gives its queue the whole document before it says so, and
/// Windows draws the pages for that.
const PACE: Pace = Pace {
    keeping: MOST_TIME.saturating_add(Duration::from_secs(30)),
    ..Pace::DEFAULT
};

/// How long the computer's reason may follow the end of the transfer it is
/// about.
const REASON_IN: Duration = Duration::from_secs(2);

/// The computer's printers: `{ok, error?, off?, printers?}`, or `{silent:
/// true}` from one that does not know of this.
pub async fn printers(address: String, port: u16) -> Result<serde_json::Value, String> {
    // CUPS asks each printer, one on the network too.
    let wait = Duration::from_secs(25);
    api::ask_or_silent(&address, port, PRINT, serde_json::json!({}), wait).await
}

/// Print the PDF in `file` as `job` says, which the phone calls `id`.
pub async fn print(
    address: String,
    port: u16,
    file: std::fs::File,
    id: String,
    job: serde_json::Value,
) -> Result<(), String> {
    let token = CancellationToken::new();
    running(|all| all.insert(id.clone(), token.clone()));
    let out = tokio::select! {
        out = send(address, port, file, job) => out,
        () = token.cancelled() => Err(CANCELLED.to_string()),
    };
    running(|all| all.remove(&id));
    out
}

/// Stop the job `id`, if it is still on its way.
pub fn cancel(id: &str) {
    if let Some(token) = running(|all| all.remove(id)) {
        token.cancel();
    }
}

async fn send(
    address: String,
    port: u16,
    file: std::fs::File,
    job: serde_json::Value,
) -> Result<(), String> {
    let mut file = tokio::fs::File::from_std(file);
    let size = file.metadata().await;
    let size = size
        .map_err(|e| format!("Failed to read the document: {e}"))?
        .len();
    if size == 0 || size > MAX_DOCUMENT {
        return Err(format!("A document of {size} bytes is not printed"));
    }
    let key = uuid::Uuid::new_v4().simple().to_string();
    let arrival = crate::link::Arrival::new(&address, port, &key).await?;
    let by_link = arrival.port().is_none();
    let mut body = crate::link::transfer_info(&arrival, &key);
    body["size"] = serde_json::json!(size);
    body["print"] = job;
    let request = NetworkPacket::new(PRINT).with_body(body);
    let replies = crate::download::send_watching_replies(&address, port, &request)
        .await
        .map_err(|e| format!("Failed to offer the document: {e}"))?;
    let refused = crate::download::refusal_on(replies, key.clone());
    tokio::pin!(refused);
    let why = |reason: String| api::refusal_text("document", &reason, by_link);
    let accept = tokio::time::timeout(Duration::from_secs(30), arrival.take(&address, &key));
    let mut stream = tokio::select! {
        accepted = accept => {
            accepted.map_err(|_| "The computer did not take the document".to_string())??
        }
        reason = &mut refused => return Err(why(reason)),
    };
    let sent = tokio::select! {
        sent = api::send_over(&mut file, size, &mut stream, false, PACE) => sent,
        reason = &mut refused => return Err(why(reason)),
    };
    // Its reason comes on the other connection, and may be a moment behind.
    match sent {
        Ok(_) => Ok(()),
        Err(e) => match tokio::time::timeout(REASON_IN, refused).await {
            Ok(reason) => Err(why(reason)),
            Err(_) => Err(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_is_stopped_by_its_own_name() {
        let (one, other) = (CancellationToken::new(), CancellationToken::new());
        running(|all| {
            all.insert("test-one".into(), one.clone());
            all.insert("test-other".into(), other.clone());
        });
        cancel("test-one");
        cancel("test-none");
        assert!(one.is_cancelled() && !other.is_cancelled());
        assert!(running(
            |all| !all.contains_key("test-one") && all.remove("test-other").is_some()
        ));
    }
}
