use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;
use tokio::process::Command;

/// A command still running after this is stopped (ecosystem 1c).
const DEADLINE: Duration = Duration::from_secs(60);
/// The most of each of stdout and stderr sent back: its end.
const MAX_OUTPUT: usize = 32 * 1024;

/// Run `cmd` to its end or `deadline`, keeping the last [`MAX_OUTPUT`]
/// bytes of its stdout and of its stderr as they come.
async fn run(cmd: &str, deadline: Duration) -> std::io::Result<crate::plugins::tasks::Captured> {
    crate::plugins::tasks::run_capped(shell(cmd), deadline, MAX_OUTPUT).await
}

const EXEC: &str = "kdeconnect.pocketdesk.exec";

/// Why a phone's command was refused, by its permissions.
const NOT_PERMITTED: &str = "\"Run commands\" is turned off for this phone on the computer";

/// A command done within this is answered where it was read; a longer one
/// must not hold up what else the phone sends on that connection.
const AT_ONCE: Duration = Duration::from_secs(1);

/// The devices with a command running: one each.
static RUNNING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// A device's turn, given back when dropped.
struct Turn(String);

impl Turn {
    fn take(device: &str) -> Option<Self> {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        running
            .get_or_insert_default()
            .insert(device.to_string())
            .then(|| Self(device.to_string()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(running) = running.as_mut() {
            running.remove(&self.0);
        }
    }
}

/// An answer to `request`, with the `request` id it named, so that a late one
/// answers no other.
fn answer(request: &NetworkPacket, mut body: Value) -> NetworkPacket {
    if let Some(id) = request.body.get("request").and_then(Value::as_str)
        && id.len() <= 64
    {
        body["request"] = json!(id);
    }
    NetworkPacket::new(EXEC).with_body(body)
}

/// Not run, and why; `refused` tells it from a command that failed.
fn refused(request: &NetworkPacket, why: &str) -> NetworkPacket {
    answer(
        request,
        json!({ "stdout": "", "stderr": why, "exit_code": -1, "refused": true }),
    )
}

/// Tell a phone without the permission so, rather than leave it waiting.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == EXEC && packet.body.get("command").is_some() {
        let _ = sender.send_packet(&refused(packet, NOT_PERMITTED)).await;
    }
}

/// What came of running `cmd`, as the phone is told.
async fn outcome(cmd: &str) -> Value {
    match run(cmd, DEADLINE).await {
        Ok(out) if !out.timed_out => json!({
            "stdout": String::from_utf8_lossy(&out.stdout),
            "stderr": String::from_utf8_lossy(&out.stderr),
            "exit_code": out.status.and_then(|s| s.code()).unwrap_or(-1),
            "truncated": out.cut,
        }),
        Ok(out) => json!({
            "stdout": String::from_utf8_lossy(&out.stdout),
            "stderr": format!("Stopped after {} s", DEADLINE.as_secs()),
            "exit_code": -1,
            "timed_out": true,
        }),
        Err(e) => json!({
            "stdout": "",
            "stderr": format!("Execution error: {e}"),
            "exit_code": -1,
        }),
    }
}

/// Runs a command line a phone sends, as the owner of this computer: only
/// for a phone with "Run commands" on, which it is not until chosen.
#[derive(Default)]
pub struct ExecPlugin;

impl ExecPlugin {
    pub fn new() -> Self {
        Self
    }
}

/// The command-line shell: `sh -c` on Unix; on Windows the real
/// `System32\cmd.exe /S /C "command"` (located through the OS, never `PATH`), with no
/// console window and the command passed verbatim, since cmd does its own
/// parsing and Rust's argument quoting would corrupt it.
fn shell(cmd: &str) -> Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new(crate::platform::system32("cmd.exe"));
        // `/S` and the outer quotes: cmd strips just those, so a command
        // that starts with a quoted program and quotes more keeps them.
        command
            .raw_arg(format!("/S /C \"{cmd}\""))
            .creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = Command::new("sh");
        command.arg("-c").arg(cmd);
        command
    }
}

#[async_trait::async_trait]
impl Plugin for ExecPlugin {
    fn name(&self) -> &'static str {
        "exec"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[EXEC]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[EXEC]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != EXEC {
            return Ok(());
        }
        let Some(cmd) = packet.body.get("command").and_then(Value::as_str) else {
            return Ok(());
        };
        let device = sender.device_id().to_string();
        let Some(turn) = Turn::take(&device) else {
            let busy = "a command from this phone is still running";
            return sender.send_packet(&refused(packet, busy)).await;
        };
        // Not the command itself: it may hold a password.
        tracing::info!("Running a command for {device}");
        let cmd = cmd.to_string();
        let mut work = tokio::spawn(async move {
            let _turn = turn;
            outcome(&cmd).await
        });
        let failed = |_| json!({ "stdout": "", "stderr": "Execution error", "exit_code": -1 });
        if let Ok(done) = tokio::time::timeout(AT_ONCE, &mut work).await {
            let body = done.unwrap_or_else(failed);
            return sender.send_packet(&answer(packet, body)).await;
        }
        let connection = sender.connection_id().to_string();
        let request = packet.clone();
        tokio::spawn(async move {
            let body = work.await.unwrap_or_else(failed);
            // Its output is not for a phone no longer let in.
            if super::pair::permits(&device, EXEC) {
                super::tasks::send_to(&device, &connection, &answer(&request, body)).await;
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_has_one_turn_and_gets_it_back() {
        let first = Turn::take("exec-turn").expect("free");
        assert!(Turn::take("exec-turn").is_none(), "one at a time");
        assert!(Turn::take("exec-turn-other").is_some(), "each its own");
        drop(first);
        assert!(Turn::take("exec-turn").is_some());
    }

    #[test]
    fn an_answer_names_its_request() {
        let asked = NetworkPacket::new(EXEC).with_body(json!({ "command": "x", "request": "r1" }));
        let said = refused(&asked, "no");
        assert_eq!(said.body["request"], "r1");
        assert_eq!(said.body["refused"], true);
        let old = NetworkPacket::new(EXEC).with_body(json!({ "command": "x" }));
        assert!(answer(&old, json!({})).body.get("request").is_none());
    }

    #[tokio::test]
    async fn a_command_past_its_deadline_is_stopped() {
        let slow = if cfg!(windows) {
            "ping -n 30 127.0.0.1 > NUL"
        } else {
            "sleep 30"
        };
        let started = std::time::Instant::now();
        assert!(
            run(slow, Duration::from_millis(500))
                .await
                .unwrap()
                .timed_out
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        let quick = run("echo hi", Duration::from_secs(10)).await.unwrap();
        assert!(!quick.timed_out);
        assert!(String::from_utf8_lossy(&quick.stdout).contains("hi"));
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    /// cmd.exe sees the command exactly as typed: quotes, `&` chaining and
    /// all — the reason for `raw_arg`.
    #[tokio::test]
    async fn cmd_receives_the_command_verbatim() {
        let out = shell(r#"echo "a  b"&echo c"#).output().await.unwrap();
        assert!(out.status.success());
        let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert_eq!(text, "\"a  b\"\nc\n");
    }

    /// A command naming a quoted program, with a quoted argument, runs as
    /// sent: cmd's own rule would strip its first and last quote.
    #[tokio::test]
    async fn a_command_starting_with_a_quoted_program_runs_as_sent() {
        let line = format!(
            "\"{}\" /C echo \"x y\"",
            crate::platform::system32("cmd.exe").display()
        );
        let out = shell(&line).output().await.unwrap();
        assert!(
            out.status.success(),
            "{:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "\"x y\"");
    }
}
