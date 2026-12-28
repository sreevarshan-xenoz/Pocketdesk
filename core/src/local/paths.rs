//! Where the server and its companion app keep their files. Both resolve the
//! same way, so whatever one writes the other reads.

use std::io;
use std::path::PathBuf;

pub const CONFIG_FILE: &str = "config.toml";
pub const PID_FILE: &str = "server.pid";
/// The control port the running server bound (T1), when another program held the configured one.
pub const LISTENING_FILE: &str = "listening.json";
pub const PIN_FILE: &str = "pairing.pin";
pub const TRUST_FILE: &str = "trusted_devices.json";
pub const LIVE_FILE: &str = "live_sessions.json";
/// The phone's cast the server holds now, for the desktop app (T10k).
pub const CAST_FILE: &str = "cast.json";

/// The file naming an app window of a phone's cast (Phone apps tier 2):
/// `cast-window-<n>.json`, one per window.
pub fn cast_window_file(window: u8) -> String {
    format!("cast-window-{window}.json")
}
/// Another computer's screen the server shows now, for the desktop app (BK7).
pub const VIEW_FILE: &str = "view.json";
/// What Pocketdesk did, one event per line (ecosystem phase 1a).
pub const EVENTS_FILE: &str = "events.jsonl";
/// Task starts held for the owner (ecosystem 1c), and the owner's answers.
pub const TASK_REQUESTS_FILE: &str = "task_requests.json";
pub const TASK_ANSWERS_DIR: &str = "task_answers";
pub const KICK_FILE: &str = "kick";
/// One kick request per file (roadmap N7): `*.kick` a target, `*.device`
/// one device's sessions alone (AY3).
pub const KICKS_DIR: &str = "kicks";
/// Requests from the desktop app to hand input control to a session (N7).
pub const CONTROL_DIR: &str = "control";
pub const ENDPOINT_FILE: &str = "endpoint.json";
pub const LOG_DIR: &str = "logs";
pub const CERT_FILE: &str = "certs/identity.der";
pub const DEVICE_ID_FILE: &str = "device_id";
pub const PENDING_APPROVALS_FILE: &str = "pending_approvals.json";
pub const APPROVAL_DIR: &str = "approvals";
pub const RECEIVED_FILE: &str = "received.json";
pub const OUTBOX_DIR: &str = "outbox";
/// Links the desktop app or the local API asks the server to hand to a phone (T8a).
pub const LINKS_DIR: &str = "links_out";
/// Commands for phones' automation apps (L6), one file a command.
pub const COMMANDS_DIR: &str = "commands_out";
/// Numbers for phones to dial (L4), one file a call.
pub const DIALS_DIR: &str = "dials_out";
/// Screenshots and locks asked of phones (O2), one file an ask.
pub const PHONE_ACTIONS_DIR: &str = "phone_actions_out";
/// What the computer types on a phone (M4), batch by batch.
pub const TYPING_DIR: &str = "typing_out";
/// Rings the desktop app or the local API asks the server to send to a phone (N1).
pub const RINGS_DIR: &str = "rings_out";
/// Alerts `pocketdesk done` leaves for the server to show (BF1), one file an alert.
pub const ALERTS_DIR: &str = "alerts_out";
/// Questions `pocketdesk ask` leaves for the server to put to the phones (BF3).
pub const ASKS_DIR: &str = "asks_out";
/// Their answers, which the server leaves for `pocketdesk ask` (BF3).
pub const ASK_ANSWERS_DIR: &str = "asks_in";
/// Requests `pocketdesk-pam-ask` leaves for the server to put to the phones
/// (approve with my phone).
pub const APPROVE_DIR: &str = "approve_out";
/// Where the server says how each went: put to phones, no phone, answered.
pub const APPROVE_STATUS_DIR: &str = "approve_in";
/// The phones' approval keys, as each phone gave it (owner-only; root pins
/// its own copy in `/etc/pocketdesk/pam/`).
pub const APPROVE_KEYS_FILE: &str = "approve_keys.json";
/// Mutes the desktop app or the local API asks the server to send to a phone (D2).
pub const QUIET_DIR: &str = "quiet_out";
/// The texts that crossed between this computer and its phones (D3).
pub const CLIP_HISTORY_FILE: &str = "clip_history.json";
/// Texts the desktop app or the local API asks the server to put on a phone's clipboard (D3).
pub const CLIPBOARD_OUT_DIR: &str = "clipboard_out";
/// KDE Connect devices this computer has seen (3a), for the desktop app.
pub const KDECONNECT_SEEN_FILE: &str = "kdeconnect_seen.json";
/// The desktop app's request to look for KDE Connect devices: until when.
pub const KDECONNECT_FIND_FILE: &str = "kdeconnect_find";
/// KDE Connect devices paired with this computer (3b), owner-only.
pub const KDECONNECT_DEVICES_FILE: &str = "kdeconnect_devices.json";
/// KDE Connect pairings waiting for an answer, with their codes (3b).
pub const KDECONNECT_PAIRING_FILE: &str = "kdeconnect_pairing.json";
/// The desktop app's requests about KDE Connect devices, one file each.
pub const KDECONNECT_OUT_DIR: &str = "kdeconnect_out";
/// The owner's other computers this one paired with (2f), owner-only.
pub const COMPUTERS_FILE: &str = "computers.json";
/// The desktop app's requests about them, one file each.
pub const COMPUTERS_DIR: &str = "computers_out";
/// What the shared keyboard and mouse knows of each computer's screens,
/// this one's first, written by the server.
pub const SHARED_SCREENS_FILE: &str = "shared_screens.json";
/// Where the owner put each computer for the shared keyboard and mouse,
/// written by the desktop app's Keyboard and mouse page.
pub const SHARED_LAYOUT_FILE: &str = "shared_layout.json";
/// How the shared keyboard and mouse stand now (where they are, each
/// computer's link), written by the server.
pub const SHARED_INPUT_STATUS_FILE: &str = "shared_input_status.json";
/// The desktop app's requests for the shared keyboard and mouse
/// (Identify), one file each.
pub const SHARED_INPUT_DIR: &str = "shared_input_out";
/// The owner's asks to make or end a link for a browser, one file each,
/// taken by the server.
pub const BROWSER_LINK_DIR: &str = "browser_link_out";
/// The server's word on that link (owner-only: it holds the address).
pub const BROWSER_LINK_FILE: &str = "browser_link.json";
/// Files coming in through it, until they are whole.
pub const BROWSER_LINK_PARTS_DIR: &str = "browser_link_parts";
/// Files offered with Quick Share that wait for the owner's yes.
pub const QUICK_SHARE_OFFERS_FILE: &str = "quick_share_offers.json";
/// The owner's answers to them, one file each.
pub const QUICK_SHARE_ANSWERS_DIR: &str = "quick_share_answers";
/// Files coming in through it, until they are whole.
pub const QUICK_SHARE_PARTS_DIR: &str = "quick_share_parts";
/// The desktop app's asks to make or remove a direct link (a hotspot for one
/// phone), one file each, taken by the server.
pub const DIRECT_LINK_DIR: &str = "direct_link_out";
/// The server's word on the direct link (owner-only: it holds the passphrase).
pub const DIRECT_LINK_FILE: &str = "direct_link.json";
/// What the server found a direct link could do on this computer (the plan
/// the desktop shows before it asks), refreshed while no link is on. The
/// desktop never asks the system itself: on Windows that is WinRT, which
/// belongs in the server's one process for it.
pub const DIRECT_LINK_PLAN_FILE: &str = "direct_link_plan.json";
/// What this state folder's server made for the direct link (its
/// connection's id, the interface it added, the connection it took the card
/// from), so a restart removes and restores exactly that and no other
/// server's.
pub const DIRECT_LINK_OWNED_FILE: &str = "direct_link_owned.json";
/// `share-test`'s last measurement of the shared keyboard and mouse's
/// latency, written by the server.
pub const SHARED_INPUT_LATENCY_FILE: &str = "shared_input_latency.json";
pub const SENT_FILE: &str = "sent.json";
/// The phone folders kept on this computer (the phone's "Folders kept on my
/// computer"), written by the server for the desktop app.
pub const KEPT_FOLDERS_FILE: &str = "kept_folders.json";
/// The transfers under way (C1), written by the server for the desktop app.
pub const TRANSFERS_FILE: &str = "transfers.json";
/// The desktop app's requests to cancel one, one file each.
pub const TRANSFER_CANCELS_DIR: &str = "transfer_cancels";
/// How the bridge to Home Assistant's MQTT broker stands (ecosystem 1e).
pub const HOME_ASSISTANT_FILE: &str = "home_assistant.json";
/// Each phone's last battery report (T8b), written by the server.
pub const PHONE_STATUS_FILE: &str = "phone_status.json";
/// Which features each phone has on, as it last said (L7), written by the server.
pub const PHONE_SWITCHES_FILE: &str = "phone_switches.json";
/// Whether each phone is in Do Not Disturb, as it last said (D2).
pub const PHONE_QUIET_FILE: &str = "phone_quiet.json";
/// Phone apps whose notifications this computer does not show (K2b).
pub const MUTED_APPS_FILE: &str = "muted_apps.json";
/// Permission profiles (P9): permissions saved under a name.
pub const PERMISSION_PROFILES_FILE: &str = "permission_profiles.json";
/// A pause on what the phones bring to this computer (K2a).
pub const PAUSE_FILE: &str = "pause.json";
/// What the computer does with its power at a time a phone set.
pub const POWER_LATER_FILE: &str = "power_later.json";
/// The icons and pictures phones' notifications bring (K3).
pub const NOTIFICATION_ICONS_DIR: &str = "notification_icons";
/// The icons of the phones' apps (Apps part 1), a folder for each phone, owner-only.
pub const PHONE_APP_ICONS_DIR: &str = "phone_app_icons";
/// Each phone's last word on an apps list or an open (Apps part 1), written by the server.
pub const PHONE_APP_RESULTS_FILE: &str = "phone_app_results.json";
/// The apps this computer opened on each phone, last first (Apps part 1), written by the desktop app.
pub const PHONE_APPS_RECENT_FILE: &str = "phone_apps_recent.json";
/// The phone apps pinned to this computer's Start or applications menu (Apps part 2), written by the desktop app.
pub const PHONE_PINS_FILE: &str = "phone_pins.json";
/// Each phone's last media report (T8d), written by the server.
pub const PHONE_MEDIA_FILE: &str = "phone_media.json";
/// The phones' ongoing updates shown here (N4), owner-only.
pub const PHONE_LIVE_FILE: &str = "phone_live.json";
/// The phones' covers for what they play (N2), owner-only.
pub const PHONE_MEDIA_ART_DIR: &str = "phone_media_art";
/// Each phone's last listing of its shared folders (T10g).
pub const PHONE_FILES_FILE: &str = "phone_files.json";
/// The desktop app's requests to browse them (T10g).
pub const PHONE_FILES_DIR: &str = "phone_files_out";
/// Where the phone's folders are served as a drive (D8), while they are.
pub const DRIVE_FILE: &str = "drive.json";
/// Files fetched for the drive, each removed once served (D8).
pub const DRIVE_CACHE_DIR: &str = "drive_cache";

/// Files copied onto the drive (N6), each kept until its phone took it.
pub const DRIVE_UPLOADS_DIR: &str = "drive_uploads";
/// Each phone's last recent photos (C7).
pub const PHONE_PHOTOS_FILE: &str = "phone_photos.json";
/// Their thumbnails, a folder per phone (C7).
pub const PHONE_PHOTOS_DIR: &str = "phone_photos";
/// The desktop app's requests for them (C7).
pub const PHONE_PHOTOS_OUT_DIR: &str = "phone_photos_out";
/// The window's page to open, from the tray program or a second launch (E2).
pub const APP_OPEN_FILE: &str = "app_open.json";
/// Phone notifications the computer can answer (T10c).
pub const PHONE_NOTES_FILE: &str = "phone_notifications.json";
/// How each answer to them went (E1).
pub const NOTIFICATION_ANSWERS_FILE: &str = "notification_answers.json";
/// Answers to them the desktop app asks the server to send (T10c).
pub const NOTIFICATION_OUT_DIR: &str = "notification_out";
/// Presses for a phone's player (T8d), one file each, taken by the server.
pub const PHONE_MEDIA_DIR: &str = "phone_media_out";
/// Phone notifications cleared here, to clear on the phone (L1).
pub const NOTIFICATION_CLEARS_DIR: &str = "notification_clears";
pub const DEVICE_KEYS_FILE: &str = "device_keys.json";
/// The phone held as this computer's wake helper (a key it announced, its
/// relays), and the phones the owner removed.
pub const WAKE_HELPER_FILE: &str = "wake_helper.json";
/// What the server measured about its internet path (N1): yes/no facts,
/// never an address.
pub const WAN_STATUS_FILE: &str = "wan_status.json";
/// One JSON record per streaming session, newest last.
pub const SESSIONS_FILE: &str = "streaming_sessions.jsonl";

fn missing(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("no {what} directory on this system"),
    )
}

/// `<config dir>/pocketdesk` (`%APPDATA%\pocketdesk`, `~/.config/pocketdesk`).
/// `POCKETDESK_CONFIG_DIR` names another folder, so a second server (for
/// tests, or a second set of settings) has its own `config.toml` (its own
/// ports) and its own iroh identity; set `POCKETDESK_STATE_DIR` with it for
/// its own pairings and device id.
pub fn config_dir() -> io::Result<PathBuf> {
    if let Some(dir) = CONFIG_DIR_OVERRIDE.get() {
        return Ok(dir.clone());
    }
    if let Some(dir) = dir_from_env(CONFIG_DIR_VAR, std::env::var_os(CONFIG_DIR_VAR)) {
        return dir;
    }
    if let Some(dir) = instead_in_tests("config", true) {
        return Ok(dir);
    }
    Ok(app_dir(
        &dirs::config_dir().ok_or_else(|| missing("config"))?,
    ))
}

/// The state folder this process uses instead of the user's, once set.
static STATE_DIR_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Use `dir` as the state folder for the rest of this process, and return
/// the one in use (the first caller's: it can be set only once). For tests:
/// the server's gates then read a throwaway folder, never the user's
/// pairings and keys.
pub fn use_state_dir(dir: PathBuf) -> &'static std::path::Path {
    STATE_DIR_OVERRIDE.get_or_init(|| dir)
}

/// The config folder, set in-process as [`use_state_dir`] sets the state
/// folder: for a test that must not read the owner's config (the idle
/// harness). Set once, before anything reads the config.
static CONFIG_DIR_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Use `dir` as the config folder for the rest of this process.
pub fn use_config_dir(dir: PathBuf) -> &'static std::path::Path {
    CONFIG_DIR_OVERRIDE.get_or_init(|| dir)
}

/// For tests: the state and config folders become throwaways in the temp
/// folder, `pd-<name>-<pid>` and `pd-<name>-<pid>-config`, for the rest of
/// this process, so no test reads the owner's settings or writes beside the
/// owner's pairings. Each test that can reach either folder calls it first:
/// the folders are set once per process, and a test that skipped it would
/// use the owner's whenever it ran before every test that did. Returns the
/// state folder in use, made if missing.
pub fn use_test_dirs(name: &str) -> &'static std::path::Path {
    let state = std::env::temp_dir().join(format!("pd-{name}-{}", std::process::id()));
    let mut config = state.clone().into_os_string();
    config.push("-config");
    use_config_dir(PathBuf::from(config));
    let dir = use_state_dir(state);
    let _ = std::fs::create_dir_all(dir);
    dir
}

/// A test that reaches the owner's folder never gets it. One of this crate
/// fails loudly (it must call [`use_test_dirs`] first). With the
/// `test-harness` feature, which only test builds turn on (other crates'
/// `[dev-dependencies]`, never a release or normal build), a Cargo test
/// binary of another crate, where `cfg(test)` does not reach, is turned to
/// throwaway folders of its own, `pd-harness-<pid>`, so a test that skipped
/// [`use_test_dirs`] can never read the owner's settings or write beside
/// the owner's pairings. `Some` is then the folder to use (state or config,
/// as `config` says); `None` otherwise.
///
/// An override set in-process, then `POCKETDESK_STATE_DIR` /
/// `POCKETDESK_CONFIG_DIR`, are read before this: a test run from a shell
/// that exported one of them uses that folder.
fn instead_in_tests(what: &str, config: bool) -> Option<PathBuf> {
    if cfg!(test) {
        panic!("a test reached the owner's {what} folder: call use_test_dirs first");
    }
    #[cfg(feature = "test-harness")]
    if harness::is_test_binary() {
        return Some(harness::folder(what, config));
    }
    #[cfg(not(feature = "test-harness"))]
    let _ = config;
    None
}

/// The test-binary redirect ([`instead_in_tests`]), compiled only into test
/// builds (and this crate's own tests of it).
#[cfg(any(test, feature = "test-harness"))]
mod harness {
    use std::path::Path;

    /// Throwaway folders older than this, left by test processes long gone,
    /// are removed when a new one is made.
    #[cfg(feature = "test-harness")]
    const STALE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

    /// The throwaway folder for `what` (state, or config when `config`),
    /// said once on stderr, the older ones swept the first time.
    #[cfg(feature = "test-harness")]
    pub(super) fn folder(what: &str, config: bool) -> std::path::PathBuf {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            sweep_stale(&std::env::temp_dir());
            eprintln!(
                "pocketdesk: a test binary reached the {what} folder with no override; using throwaway pd-harness-{} folders",
                std::process::id()
            );
        });
        let state = super::use_test_dirs("harness");
        match (config, super::CONFIG_DIR_OVERRIDE.get()) {
            (true, Some(dir)) => dir.clone(),
            (true, None) => state.join("config"),
            (false, _) => state.to_path_buf(),
        }
    }

    /// Remove `pd-harness-*` folders in `temp` not changed for [`STALE`].
    #[cfg(feature = "test-harness")]
    fn sweep_stale(temp: &Path) {
        let Ok(entries) = std::fs::read_dir(temp) else {
            return;
        };
        for entry in entries.flatten() {
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > STALE);
            if old
                && entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("pd-harness-")
            {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    /// Whether this process is a Cargo test binary, read once from its own
    /// path.
    #[cfg(feature = "test-harness")]
    pub(super) fn is_test_binary() -> bool {
        static HARNESS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *HARNESS.get_or_init(|| {
            std::env::current_exe()
                .ok()
                .is_some_and(|exe| is_harness_path(&exe))
        })
    }

    /// Cargo builds every test binary as `target/<profile>/deps/<crate>-<16
    /// hex digits>` (`.exe` on Windows). With the feature on, `cargo test`
    /// also builds the crate's real binaries (`target/<profile>/<name>`,
    /// for the integration tests to run): those are not in a `deps` folder
    /// under a hashed name, and keep the real folders.
    pub(super) fn is_harness_path(exe: &Path) -> bool {
        let in_deps = exe
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|name| name == "deps");
        let hashed = exe
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.rsplit_once('-'))
            .is_some_and(|(_, hash)| {
                hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit())
            });
        in_deps && hashed
    }
}

/// `<state dir>/pocketdesk`, falling back to local data (`%LOCALAPPDATA%` on
/// Windows, which has no state dir). `POCKETDESK_STATE_DIR` names another
/// folder (a portable install, or a separate set of pairings).
pub fn state_dir() -> io::Result<PathBuf> {
    if let Some(dir) = STATE_DIR_OVERRIDE.get() {
        return Ok(dir.clone());
    }
    if let Some(dir) = dir_from_env(STATE_DIR_VAR, std::env::var_os(STATE_DIR_VAR)) {
        return dir;
    }
    if let Some(dir) = instead_in_tests("state", false) {
        return Ok(dir);
    }
    Ok(app_dir(
        &dirs::state_dir()
            .or_else(dirs::data_local_dir)
            .ok_or_else(|| missing("state"))?,
    ))
}

/// Make the state folder `dir` owner-only on Unix (`0700`): it holds the
/// pairings, the identity key, received texts and session records, and a
/// folder only the owner can open keeps them private whatever mode each
/// file was written with. Creates it if needed. Returns whether the mode was
/// changed, so the caller can say so; a folder that cannot be changed (one
/// the user does not own, or a filesystem without modes) is an error the
/// caller may treat as a warning. On Windows the default folder
/// (`%LOCALAPPDATA%`) is already the user's own, and its DACL is left alone.
pub fn protect_state_dir(dir: &std::path::Path) -> io::Result<bool> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir)?.permissions().mode() & 0o777;
        if mode != 0o700 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// The variable that moves the state folder.
pub const STATE_DIR_VAR: &str = "POCKETDESK_STATE_DIR";
/// The variable that moves the config folder.
pub const CONFIG_DIR_VAR: &str = "POCKETDESK_CONFIG_DIR";

/// The folder the variable `name` names, if it is set. It must be absolute:
/// a relative one would resolve against each process's own working folder,
/// so the server and the desktop app could each use a different one without
/// a word.
fn dir_from_env(name: &str, value: Option<std::ffi::OsString>) -> Option<io::Result<PathBuf>> {
    let dir = PathBuf::from(value.filter(|d| !d.is_empty())?);
    Some(if dir.is_absolute() {
        Ok(dir)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name} must be an absolute path, not {}", dir.display()),
        ))
    })
}

/// The folder name under the config and state directories.
pub const DIR_NAME: &str = "pocketdesk";

/// The name before the rename, moved to [`DIR_NAME`] on first use.
pub const OLD_DIR_NAME: &str = "linux-link";

/// `<base>/pocketdesk`. A folder from before the rename (`<base>/linux-link`)
/// is moved there the first time, so pairings, keys and settings carry
/// over; an existing new folder is never touched. If the move fails (a file
/// held open), the old folder keeps being used rather than starting empty.
fn app_dir(base: &std::path::Path) -> PathBuf {
    let new = base.join(DIR_NAME);
    let old = base.join(OLD_DIR_NAME);
    if new.exists() || !old.is_dir() {
        return new;
    }
    match std::fs::rename(&old, &new) {
        Ok(()) => new,
        Err(_) => old,
    }
}

/// Whether `name` is a state or config file saved through
/// `atomic_file::temp_beside` (its temp files are named after it), for the
/// startup sweep of what a crash left. A name left out is never swept.
pub fn is_temp_beside_file(name: &str) -> bool {
    const NAMES: &[&str] = &[
        CONFIG_FILE,
        TRUST_FILE,
        LIVE_FILE,
        CAST_FILE,
        VIEW_FILE,
        ENDPOINT_FILE,
        RECEIVED_FILE,
        CLIP_HISTORY_FILE,
        KDECONNECT_SEEN_FILE,
        KDECONNECT_DEVICES_FILE,
        KDECONNECT_PAIRING_FILE,
        COMPUTERS_FILE,
        SHARED_SCREENS_FILE,
        SHARED_LAYOUT_FILE,
        SHARED_INPUT_STATUS_FILE,
        SHARED_INPUT_LATENCY_FILE,
        SENT_FILE,
        TRANSFERS_FILE,
        HOME_ASSISTANT_FILE,
        PHONE_STATUS_FILE,
        PHONE_SWITCHES_FILE,
        PHONE_QUIET_FILE,
        PHONE_MEDIA_FILE,
        PHONE_LIVE_FILE,
        PHONE_FILES_FILE,
        DRIVE_FILE,
        PHONE_PHOTOS_FILE,
        APP_OPEN_FILE,
        PHONE_NOTES_FILE,
        NOTIFICATION_ANSWERS_FILE,
        DEVICE_KEYS_FILE,
        WAKE_HELPER_FILE,
        APPROVE_KEYS_FILE,
        WAN_STATUS_FILE,
        super::sms::SMS_FILE,
        "virtual_screens.json",
        "lent_windows.json",
    ];
    // The extra windows' `view-<n>.json`.
    let window = name
        .strip_prefix("view-")
        .and_then(|r| r.strip_suffix(".json"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    // Phone apps tier 2: an app window's `cast-window-<n>.json`.
    let app_window = name
        .strip_prefix("cast-window-")
        .and_then(|r| r.strip_suffix(".json"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    window || app_window || NAMES.contains(&name)
}

/// Sweep the temp files a crash left in the state and config folders (see
/// `atomic_file::sweep_leftovers`); run once as the server starts. Returns
/// how many went.
pub fn sweep_temp_leftovers() -> usize {
    let now = std::time::SystemTime::now();
    [state_dir(), config_dir()]
        .into_iter()
        .flatten()
        .map(|dir| {
            crate::atomic_file::sweep_leftovers(
                &dir,
                is_temp_beside_file,
                now,
                crate::atomic_file::LEFTOVER_AGE,
            )
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_binary_is_told_from_an_installed_one() {
        use harness::is_harness_path;
        use std::path::Path;
        assert!(is_harness_path(Path::new(
            "/w/target/debug/deps/pocketdesk_server-afd6384e55342381"
        )));
        assert!(is_harness_path(Path::new(
            "E:/w/target/debug/deps/pocketdesk_server-afd6384e55342381.exe"
        )));
        // `cargo run`, an install, and a hashless name in a deps folder.
        assert!(!is_harness_path(Path::new("/w/target/debug/pocketdesk")));
        assert!(!is_harness_path(Path::new("/usr/bin/pocketdesk")));
        assert!(!is_harness_path(Path::new("/opt/deps/pocketdesk")));
        assert!(!is_harness_path(Path::new("/opt/deps/pocketdesk-server")));
        // Near misses: 15 or 17 digits, a letter past f, a hashed binary
        // outside deps, and a build script.
        assert!(!is_harness_path(Path::new(
            "/w/target/debug/deps/pocketdesk-afd6384e5534238"
        )));
        assert!(!is_harness_path(Path::new(
            "/w/target/debug/deps/pocketdesk-afd6384e553423811"
        )));
        assert!(!is_harness_path(Path::new(
            "/w/target/debug/deps/pocketdesk-afd6384e5534238g"
        )));
        assert!(!is_harness_path(Path::new(
            "/w/target/debug/pocketdesk-afd6384e55342381"
        )));
        assert!(!is_harness_path(Path::new(
            "/w/target/debug/build/pocketdesk-core-afd6384e55342381/build-script-build"
        )));
    }

    #[cfg(unix)]
    #[test]
    fn the_state_dir_is_made_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("pd-protect-{}", std::process::id()));
        let dir = base.join("state");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(protect_state_dir(&dir).unwrap(), "changed");
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        assert!(!protect_state_dir(&dir).unwrap(), "already private");
        protect_state_dir(&base.join("fresh")).unwrap();
        let mode = std::fs::metadata(base.join("fresh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700, "a new folder too");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_folder_variable_must_name_an_absolute_folder() {
        for name in [STATE_DIR_VAR, CONFIG_DIR_VAR] {
            assert!(dir_from_env(name, None).is_none());
            assert!(
                dir_from_env(name, Some("".into())).is_none(),
                "empty is unset"
            );
            let absolute = std::env::temp_dir().join("pd-second");
            assert_eq!(
                dir_from_env(name, Some(absolute.clone().into()))
                    .unwrap()
                    .unwrap(),
                absolute
            );
            let relative = dir_from_env(name, Some("pd-second".into())).unwrap();
            let message = relative.unwrap_err().to_string();
            assert!(
                message.contains(name),
                "relative is refused, not resolved against the working folder: {message}"
            );
        }
    }

    fn base(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_folder_from_before_the_rename_moves_to_the_new_name_once() {
        let base = base("migrate");
        std::fs::create_dir_all(base.join(OLD_DIR_NAME)).unwrap();
        std::fs::write(base.join(OLD_DIR_NAME).join(TRUST_FILE), "{}").unwrap();
        let dir = app_dir(&base);
        assert_eq!(dir, base.join(DIR_NAME));
        assert!(dir.join(TRUST_FILE).is_file(), "pairings carried over");
        assert!(!base.join(OLD_DIR_NAME).exists());
        assert_eq!(app_dir(&base), base.join(DIR_NAME), "and stays put");
    }

    #[test]
    fn an_existing_new_folder_is_never_overwritten() {
        let base = base("both");
        std::fs::create_dir_all(base.join(OLD_DIR_NAME)).unwrap();
        std::fs::create_dir_all(base.join(DIR_NAME)).unwrap();
        std::fs::write(base.join(DIR_NAME).join(TRUST_FILE), "new").unwrap();
        assert_eq!(app_dir(&base), base.join(DIR_NAME));
        assert_eq!(
            std::fs::read_to_string(base.join(DIR_NAME).join(TRUST_FILE)).unwrap(),
            "new"
        );
    }

    #[test]
    fn a_fresh_install_uses_the_new_name() {
        let base = base("fresh");
        assert_eq!(app_dir(&base), base.join(DIR_NAME));
    }

    #[test]
    fn only_known_state_files_have_their_leftovers_swept() {
        for ok in [
            "computers.json",
            "trusted_devices.json",
            "view-2.json",
            "cast-window-2.json",
            "sms.json",
        ] {
            assert!(is_temp_beside_file(ok), "{ok}");
        }
        for no in [
            "",
            "view-.json",
            "view-x.json",
            "cast-window-.json",
            "cast-window-x.json",
            "notes.txt",
            "crash.log",
            "certs",
        ] {
            assert!(!is_temp_beside_file(no), "{no}");
        }
    }
}
