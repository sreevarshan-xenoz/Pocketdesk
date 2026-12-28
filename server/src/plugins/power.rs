use pocketdesk_core::error::Result;
use pocketdesk_core::local::power_later::PowerAction as Action;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use serde_json::{Value, json};

const POWER: &str = "kdeconnect.pocketdesk.power";

/// Why a phone's request was refused, by its permissions.
pub(crate) const NOT_PERMITTED: &str = "Power is turned off for this phone on the computer";

/// Between the answer and the action, for the answer to leave.
const ANSWER_LEAVES: std::time::Duration = std::time::Duration::from_millis(300);

/// The answer to `request`: whether it is being done, or why not. It echoes
/// the action and the `request` id it named, so a late one answers no other
/// request.
fn answer(request: &NetworkPacket, outcome: &std::result::Result<(), String>) -> NetworkPacket {
    let mut body = json!({ "ok": outcome.is_ok() });
    if let Some(action) = request.body.get("action").and_then(Value::as_str) {
        body["action"] = json!(action.chars().take(32).collect::<String>());
    }
    if let Some(id) = request.body.get("request").and_then(Value::as_str)
        && id.len() <= 64
    {
        body["request"] = json!(id);
    }
    if let Err(why) = outcome {
        body["error"] = json!(why);
    }
    NetworkPacket::new(POWER).with_body(body)
}

/// An answer is never answered.
fn is_answer(packet: &NetworkPacket) -> bool {
    packet.body.get("ok").is_some()
}

/// Tell a phone without the Power permission so, rather than leave it
/// waiting.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == POWER && !is_answer(packet) {
        let said = answer(packet, &Err(NOT_PERMITTED.to_string()));
        let _ = sender.send_packet(&said).await;
    }
}

/// Power management plugin: sleep, hibernate, shut down and restart, as a
/// phone with the Power permission asks (`kdeconnect.pocketdesk.power`).
/// Answered `{action, request?, ok, error?}`: for one the computer would not do, why.
pub struct PowerPlugin;

impl Default for PowerPlugin {
    fn default() -> Self {
        Self
    }
}

impl PowerPlugin {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl Plugin for PowerPlugin {
    fn name(&self) -> &'static str {
        "power"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[POWER]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[POWER]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != POWER || is_answer(packet) {
            return Ok(());
        }
        let name = packet.body.get("action").and_then(Value::as_str);
        let Some(action) = name.and_then(Action::parse) else {
            tracing::warn!("Unknown power action");
            let why = "the computer does not know that power action".to_string();
            return sender.send_packet(&answer(packet, &Err(why))).await;
        };
        // Asked before it is answered, and done after: a computer going to
        // sleep answers nothing.
        let may = may(action).await;
        if let Err(why) = &may {
            tracing::warn!("Power action {action:?} refused: {why}");
        }
        // Done all the same when the answer does not get out.
        let sent = sender.send_packet(&answer(packet, &may)).await;
        if may.is_ok() {
            tracing::info!("Executing power action: {action:?}");
            tokio::spawn(async move {
                tokio::time::sleep(ANSWER_LEAVES).await;
                if let Err(e) = perform(action).await {
                    tracing::warn!("Power action {action:?} failed: {e}");
                }
            });
        }
        sent
    }
}

/// Whether the computer would do `action`, or why not.
pub(crate) async fn may(action: Action) -> std::result::Result<(), String> {
    match stand_in() {
        Some(file) => file.map(|_| ()),
        None => os::may(action).await,
    }
}

/// Do `action`: with `POCKETDESK_POWER_FILE` set to an absolute path, as a
/// line in that file (checks on a computer that must stay on). Never the
/// real one in tests.
pub(crate) async fn perform(action: Action) -> std::result::Result<(), String> {
    if cfg!(test) {
        return Err("never done in tests".to_string());
    }
    let Some(file) = stand_in() else {
        return os::perform(action).await;
    };
    use std::io::Write;
    let now = pocketdesk_core::local::pin::now_unix();
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file?)
        .and_then(|mut f| writeln!(f, "{now} {}", action.name()))
        .map_err(|e| format!("the power file: {e}"))
}

/// The file standing in for the computer's power, when one is set; a
/// relative path stands in for it too, and does nothing.
fn stand_in() -> Option<std::result::Result<std::path::PathBuf, String>> {
    let file = std::path::PathBuf::from(std::env::var_os("POCKETDESK_POWER_FILE")?);
    Some(if file.is_absolute() {
        Ok(file)
    } else {
        Err("POCKETDESK_POWER_FILE is not an absolute path".to_string())
    })
}

/// logind does it, for the person at this session, without asking for a
/// password: nobody may be at the computer to type one.
#[cfg(target_os = "linux")]
mod os {
    use super::Action;

    /// logind's own words for whether it would ([`Action`]'s `Can…`).
    pub(super) fn verdict(said: &str) -> Result<(), String> {
        match said {
            "yes" => Ok(()),
            "challenge" => Err("the computer asks for a password for that".to_string()),
            "na" => Err("the computer cannot do that".to_string()),
            _ => Err("the computer does not allow that".to_string()),
        }
    }

    fn method(action: Action) -> &'static str {
        match action {
            Action::Sleep => "Suspend",
            Action::Hibernate => "Hibernate",
            Action::Shutdown => "PowerOff",
            Action::Restart => "Reboot",
        }
    }

    async fn manager() -> zbus::Result<zbus::Proxy<'static>> {
        let conn = zbus::Connection::system().await?;
        zbus::Proxy::new(
            &conn,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .await
    }

    pub(super) async fn may(action: Action) -> Result<(), String> {
        let ask = async {
            let can = format!("Can{}", method(action));
            manager().await?.call::<_, _, String>(can, &()).await
        };
        let asked = tokio::time::timeout(std::time::Duration::from_secs(3), ask).await;
        match asked {
            Ok(Ok(said)) => verdict(&said),
            other => {
                tracing::warn!("logind did not say whether it may {action:?}: {other:?}");
                Err("the computer's login service did not answer".to_string())
            }
        }
    }

    pub(super) async fn perform(action: Action) -> Result<(), String> {
        let done = async {
            // Not interactive: no password dialog.
            manager()
                .await?
                .call::<_, _, ()>(method(action), &(false,))
                .await
        };
        done.await.map_err(|e: zbus::Error| e.to_string())
    }
}

#[cfg(windows)]
mod os {
    use super::{Action, windows_power};

    /// Windows says only as it is done.
    pub(super) async fn may(_action: Action) -> Result<(), String> {
        Ok(())
    }

    pub(super) async fn perform(action: Action) -> Result<(), String> {
        match tokio::task::spawn_blocking(move || windows_power::perform(action)).await {
            Ok(done) => done.map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod os {
    use super::Action;

    pub(super) async fn may(_action: Action) -> Result<(), String> {
        Err("the computer cannot do that".to_string())
    }

    pub(super) async fn perform(_action: Action) -> Result<(), String> {
        Ok(())
    }
}

/// The Windows power actions. Sleep and hibernate are `SetSuspendState`;
/// shutdown and restart are `ExitWindowsEx`, after enabling the
/// `SeShutdownPrivilege` every interactive user holds but has disabled.
#[cfg(windows)]
mod windows_power {
    use super::Action;
    use pocketdesk_core::error::{PocketdeskError, Result};
    use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
    };
    use windows::Win32::System::Power::SetSuspendState;
    use windows::Win32::System::Shutdown::{
        EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN, EXIT_WINDOWS_FLAGS, ExitWindowsEx,
        SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::PCWSTR;

    /// `ExitWindowsEx` flags for the actions that end the session.
    fn exit_flags(action: Action) -> Option<EXIT_WINDOWS_FLAGS> {
        match action {
            Action::Shutdown => Some(EWX_SHUTDOWN | EWX_POWEROFF),
            Action::Restart => Some(EWX_REBOOT),
            Action::Sleep | Action::Hibernate => None,
        }
    }

    fn other(detail: String) -> PocketdeskError {
        PocketdeskError::Other { detail }
    }

    fn enable_shutdown_privilege() -> Result<()> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) }
            .map_err(|e| other(format!("opening the process token: {e}")))?;
        let mut luid = LUID::default();
        let looked_up =
            unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut luid) };
        let adjusted = looked_up.and_then(|()| {
            let privileges = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            unsafe { AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None) }
        });
        let _ = unsafe { CloseHandle(token) };
        adjusted.map_err(|e| other(format!("enabling SeShutdownPrivilege: {e}")))
    }

    pub(super) fn perform(action: Action) -> Result<()> {
        match exit_flags(action) {
            Some(flags) => {
                enable_shutdown_privilege()?;
                unsafe {
                    ExitWindowsEx(flags, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED)
                }
                .map_err(|e| other(format!("power action {action:?} failed: {e}")))
            }
            None => {
                let hibernate = action == Action::Hibernate;
                if unsafe { SetSuspendState(hibernate, false, false) } {
                    Ok(())
                } else {
                    Err(other(format!(
                        "power action {action:?} failed: {}",
                        windows::core::Error::from_thread()
                    )))
                }
            }
        }
    }

    // Mapping only: per the project rule, nothing here ever calls `perform`.
    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_shutdown_and_restart_end_the_session() {
            assert_eq!(exit_flags(Action::Sleep), None);
            assert_eq!(exit_flags(Action::Hibernate), None);
            assert_eq!(
                exit_flags(Action::Shutdown),
                Some(EWX_SHUTDOWN | EWX_POWEROFF)
            );
            assert_eq!(exit_flags(Action::Restart), Some(EWX_REBOOT));
        }
    }
}

// Nothing here lets an action through: `os::perform` is never reached.
#[cfg(test)]
mod tests {
    use super::*;

    fn asked(action: &str) -> NetworkPacket {
        NetworkPacket::new(POWER).with_body(json!({ "action": action }))
    }

    #[test]
    fn an_answer_names_its_action_and_why_not() {
        let done = answer(&asked("sleep"), &Ok(()));
        assert_eq!(done.body, json!({ "ok": true, "action": "sleep" }));
        assert!(is_answer(&done), "never answered itself");
        let refused = answer(&asked("shutdown"), &Err("no".into()));
        assert_eq!(
            refused.body,
            json!({ "ok": false, "action": "shutdown", "error": "no" })
        );
        assert!(!is_answer(&asked("sleep")));
    }

    #[test]
    fn only_known_actions_are_done() {
        for (name, action) in [
            ("sleep", Action::Sleep),
            ("hibernate", Action::Hibernate),
            ("shutdown", Action::Shutdown),
            ("restart", Action::Restart),
        ] {
            assert_eq!(Action::parse(name), Some(action));
        }
        assert_eq!(Action::parse("reboot-now"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_a_plain_yes_from_logind_is_one() {
        assert!(os::verdict("yes").is_ok());
        for said in ["no", "na", "challenge", "inhibited", ""] {
            assert!(os::verdict(said).is_err(), "{said}");
        }
    }
}
