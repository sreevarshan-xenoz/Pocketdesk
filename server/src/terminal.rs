//! A terminal on this computer, opened from the phone: a shell of the
//! owner's in a pseudo-terminal, its bytes on the phone's control link. Only
//! for a phone with "Run commands" on (off by default), and only with
//! "Terminal on the phone" on here (off by default). One for each phone; it
//! ends with the link that opened it, and as soon as either switch is off.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

use base64::Engine;
use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::permissions::Capability;
use pocketdesk_core::protocol::terminal::{self as wire, Ask, TERMINAL};
use serde_json::json;

#[cfg_attr(windows, path = "terminal/pty_windows.rs")]
#[cfg_attr(not(windows), path = "terminal/pty_unix.rs")]
mod pty;

use pty::Pty;

/// The output of one packet, at most.
const CHUNK: usize = 16 * 1024;
/// How far the output may be ahead of what the phone says it has: a program
/// that writes without end waits, as it would for a slow screen, and the
/// link stays free for the rest.
const AHEAD: u64 = 256 * 1024;
/// How often the link and the switches are looked at again.
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// How long one packet may take to leave.
const SEND_WITHIN: Duration = Duration::from_secs(10);

/// Each phone's terminal.
static OPEN: Mutex<Option<HashMap<String, Arc<Session>>>> = Mutex::new(None);

/// One terminal.
struct Session {
    /// The phone's word for it.
    id: String,
    pty: Pty,
    keys: mpsc::Sender<Vec<u8>>,
    /// Asked to end: what it still writes goes nowhere.
    ending: AtomicBool,
    /// How much of its output the phone has.
    has: Mutex<u64>,
    more: Condvar,
}

impl Session {
    /// End it, off this thread: a shell has a moment to go by itself.
    fn end(self: &Arc<Self>) {
        if !self.ending.swap(true, Ordering::SeqCst) {
            let this = self.clone();
            std::thread::spawn(move || this.pty.end());
        }
        self.more.notify_all();
    }

    fn has(&self, bytes: u64) {
        let mut has = self.has.lock().unwrap_or_else(|e| e.into_inner());
        *has = bytes.max(*has);
        self.more.notify_all();
    }

    /// Wait until the phone is near enough to `sent`, or the end is asked.
    fn wait_for_room(&self, sent: u64) {
        let mut has = self.has.lock().unwrap_or_else(|e| e.into_inner());
        while sent.saturating_sub(*has) >= AHEAD && !self.ending.load(Ordering::SeqCst) {
            has = self
                .more
                .wait_timeout(has, LOOK_AGAIN)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

fn open_ones<T>(with: impl FnOnce(&mut HashMap<String, Arc<Session>>) -> T) -> T {
    with(
        OPEN.lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_default(),
    )
}

/// `device`'s terminal, when it is the one called `id`.
fn of(device: &str, id: &str) -> Option<Arc<Session>> {
    open_ones(|open| open.get(device).filter(|s| s.id == id).cloned())
}

/// Why `device` may have no terminal now, or none.
fn refusal(device: &str) -> Option<&'static str> {
    if !crate::events::current_config().phone_terminal {
        return Some(wire::OFF_HERE);
    }
    (!crate::plugins::pair::allows(device, Capability::Exec)).then_some(wire::NOT_PERMITTED)
}

/// Read what the terminal writes into `out` until it ends.
fn read_out(session: &Arc<Session>, mut from: impl Read, out: &tokio::sync::mpsc::Sender<Vec<u8>>) {
    let mut sent = 0u64;
    let mut buffer = vec![0u8; CHUNK];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                sent += n as u64;
                // Ending: still read, so that the shell is not held up, and dropped.
                if session.ending.load(Ordering::SeqCst) {
                    continue;
                }
                if out.blocking_send(buffer[..n].to_vec()).is_err() {
                    session.end();
                }
                session.wait_for_room(sent);
            }
            // Nothing for now; ended, a program it left behind may hold it open.
            Err(e) if e.kind() == ErrorKind::TimedOut => {
                if session.pty.ended() {
                    break;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

/// Send `packet` on the connection that opened the terminal; whether it went.
async fn send_on(connection: &str, packet: &NetworkPacket) -> bool {
    let target = {
        let clients = crate::state::ACTIVE_CLIENTS.lock().await;
        clients
            .iter()
            .find(|c| c.connection_id() == connection)
            .filter(|c| crate::state::may_receive_pushes(c.as_ref()))
            .cloned()
    };
    match target {
        Some(client) => matches!(
            tokio::time::timeout(SEND_WITHIN, client.send_packet(packet)).await,
            Ok(Ok(()))
        ),
        None => false,
    }
}

/// Whether the connection that opened it is still up.
async fn is_up(connection: &str) -> bool {
    crate::state::ACTIVE_CLIENTS
        .lock()
        .await
        .iter()
        .any(|c| c.connection_id() == connection)
}

/// Carry a terminal's output to its phone until it ends, and say so.
async fn carry(
    device: String,
    connection: String,
    session: Arc<Session>,
    mut out: tokio::sync::mpsc::Receiver<Vec<u8>>,
) {
    let mut look = tokio::time::interval(LOOK_AGAIN);
    let mut why = None;
    loop {
        tokio::select! {
            bytes = out.recv() => {
                let Some(bytes) = bytes else { break };
                if session.ending.load(Ordering::SeqCst) {
                    continue;
                }
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                let packet = NetworkPacket::new(TERMINAL)
                    .with_body(json!({ "id": session.id, "data": data }));
                if !send_on(&connection, &packet).await {
                    session.end();
                }
            }
            _ = look.tick() => {
                if session.ending.load(Ordering::SeqCst) {
                    continue;
                }
                why = refusal(&device);
                if why.is_some() || !is_up(&connection).await {
                    session.end();
                }
            }
        }
    }
    open_ones(|open| {
        if open.get(&device).is_some_and(|s| Arc::ptr_eq(s, &session)) {
            open.remove(&device);
        }
    });
    tracing::info!("A terminal of {device} ended");
    let mut body = json!({ "id": session.id, "state": "ended", "code": session.pty.code() });
    if let Some(why) = why {
        body["why"] = json!(why);
    }
    send_on(&connection, &NetworkPacket::new(TERMINAL).with_body(body)).await;
}

/// Open a terminal for `device`, in place of one it has.
fn open(device: &str, connection: &str, id: &str, cols: u16, rows: u16) -> std::io::Result<()> {
    let (pty, reader, mut writer) = Pty::open(cols, rows)?;
    let (keys, typed) = mpsc::channel::<Vec<u8>>();
    let session = Arc::new(Session {
        id: id.to_string(),
        pty,
        keys,
        ending: AtomicBool::new(false),
        has: Mutex::new(0),
        more: Condvar::new(),
    });
    let old = open_ones(|open| open.insert(device.to_string(), session.clone()));
    if let Some(old) = old {
        old.end();
    }
    // The keys end with the session, which holds their sender.
    std::thread::Builder::new()
        .name("terminal-keys".into())
        .spawn(move || {
            for bytes in typed {
                if writer
                    .write_all(&bytes)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        })?;
    let (send, out) = tokio::sync::mpsc::channel(4);
    let reading = session.clone();
    std::thread::Builder::new()
        .name("terminal-output".into())
        .spawn(move || read_out(&reading, reader, &send))?;
    tokio::spawn(carry(
        device.to_string(),
        connection.to_string(),
        session,
        out,
    ));
    Ok(())
}

/// Tell the phone why its terminal did not open.
fn refused(id: &str, why: &str) -> NetworkPacket {
    NetworkPacket::new(TERMINAL).with_body(json!({ "id": id, "state": "refused", "why": why }))
}

/// Tell a phone without the permission so, rather than leave it waiting.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == TERMINAL
        && let Some(Ask::Open { id, .. }) = Ask::from_body(&packet.body)
    {
        let _ = sender.send_packet(&refused(&id, wire::NOT_PERMITTED)).await;
    }
}

/// Terminals for the phones allowed to run commands.
#[derive(Default)]
pub struct TerminalPlugin;

#[async_trait::async_trait]
impl Plugin for TerminalPlugin {
    fn name(&self) -> &'static str {
        "terminal"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[TERMINAL]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[TERMINAL]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != TERMINAL {
            return Ok(());
        }
        let Some(ask) = Ask::from_body(&packet.body) else {
            return Ok(());
        };
        let device = sender.device_id().to_string();
        match ask {
            Ask::Open { id, cols, rows } => {
                if let Some(why) = refusal(&device) {
                    return sender.send_packet(&refused(&id, why)).await;
                }
                tracing::info!("Opening a terminal for {device}");
                if let Err(e) = open(&device, sender.connection_id(), &id, cols, rows) {
                    let why = format!("No terminal could be opened: {e}");
                    return sender.send_packet(&refused(&id, &why)).await;
                }
            }
            Ask::Keys { id, text } => {
                if let Some(session) = of(&device, &id) {
                    let _ = session.keys.send(text.into_bytes());
                }
            }
            Ask::Size { id, cols, rows } => {
                if let Some(session) = of(&device, &id) {
                    session.pty.resize(cols, rows);
                }
            }
            Ask::Has { id, bytes } => {
                if let Some(session) = of(&device, &id) {
                    session.has(bytes);
                }
            }
            Ask::Close { id } => {
                if let Some(session) = of(&device, &id) {
                    session.end();
                }
            }
        }
        Ok(())
    }
}

/// End every terminal, and wait for each: the server is stopping.
pub(crate) fn end_all() {
    for session in open_ones(|open| open.values().cloned().collect::<Vec<_>>()) {
        session.ending.store(true, Ordering::SeqCst);
        session.pty.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Read `reader` until `wanted` is in what came, or the time is up.
    fn read_until(reader: &mut impl Read, wanted: &str) -> String {
        let mut got = Vec::new();
        let mut buffer = [0u8; 4096];
        let end = Instant::now() + Duration::from_secs(30);
        while Instant::now() < end {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => got.extend(&buffer[..n]),
                Err(e) if e.kind() == ErrorKind::TimedOut => {}
                Err(_) => break,
            }
            if String::from_utf8_lossy(&got).contains(wanted) {
                break;
            }
        }
        String::from_utf8_lossy(&got).into_owned()
    }

    /// A real shell of this computer's: what is typed runs, it has the size
    /// asked for, and it ends with its code.
    #[test]
    fn a_shell_runs_what_is_typed_and_ends() {
        let (pty, mut reader, mut writer) = Pty::open(97, 31).unwrap();
        // Written so that the echo of the typing is not the answer.
        #[cfg(windows)]
        let (line, wanted) = (
            "echo \"size=$($Host.UI.RawUI.WindowSize.Width)-$(40+2)\"\r",
            "size=97-42",
        );
        #[cfg(not(windows))]
        let (line, wanted) = ("echo size=$(stty size)-$((40+2))\r", "size=31 97-42");
        writer.write_all(line.as_bytes()).unwrap();
        let got = read_until(&mut reader, wanted);
        assert!(got.contains(wanted), "{got:?}");
        pty.resize(80, 24);
        writer.write_all(b"exit 3\r").unwrap();
        let end = Instant::now() + Duration::from_secs(30);
        let mut buffer = [0u8; 4096];
        while !pty.ended() && Instant::now() < end {
            // Read on, as the server does: its last words must not hold it up.
            let _ = reader.read(&mut buffer);
        }
        assert!(pty.ended());
        assert_eq!(pty.code(), Some(3));
    }

    /// Asked to end, a shell with a program running does.
    #[test]
    fn a_shell_is_ended_with_what_runs_in_it() {
        let (pty, mut reader, mut writer) = Pty::open(80, 24).unwrap();
        let line: &[u8] = if cfg!(windows) {
            b"ping -t 127.0.0.1\r"
        } else {
            b"sleep 600\r"
        };
        writer.write_all(line).unwrap();
        read_until(&mut reader, if cfg!(windows) { "ping" } else { "sleep" });
        pty.end();
        let end = Instant::now() + Duration::from_secs(20);
        let mut buffer = [0u8; 4096];
        while !pty.ended() && Instant::now() < end {
            let _ = reader.read(&mut buffer);
        }
        assert!(pty.ended());
    }

    /// Output waits for the phone, and goes on as it says what it has.
    #[test]
    fn output_waits_for_the_phone() {
        let (pty, _reader, _writer) = Pty::open(80, 24).unwrap();
        let session = Arc::new(Session {
            id: "t".into(),
            pty,
            keys: mpsc::channel().0,
            ending: AtomicBool::new(false),
            has: Mutex::new(0),
            more: Condvar::new(),
        });
        session.wait_for_room(AHEAD - 1);
        let waiting = session.clone();
        let thread = std::thread::spawn(move || waiting.wait_for_room(AHEAD + 10));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!thread.is_finished());
        session.has(11);
        thread.join().unwrap();
        // An older word never takes room back.
        session.has(3);
        session.wait_for_room(AHEAD + 10);
        session.end();
        session.wait_for_room(u64::MAX);
    }
}
