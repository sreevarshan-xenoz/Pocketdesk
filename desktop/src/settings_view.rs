//! The Settings tab: edit `config.toml` (the server reads it at startup).

use std::path::Path;

use eframe::egui::{self, RichText};
use pocketdesk_core::local::commands::{
    MAX_PHONE_COMMANDS as PHONE_COMMANDS_MAX, PhoneCommandSpec,
};
use pocketdesk_core::local::config::{
    Config, ConfigError, DhtPublish, InputControlMode, relay_url_problem,
};
use pocketdesk_core::local::deck::{
    DeckButton, DeckPage, MAX_BUTTONS as DECK_MAX_BUTTONS, MAX_PAGES as DECK_MAX_PAGES,
    page_problem, parse_keys,
};
use pocketdesk_core::local::events::{EventsDetail, KINDS, hookable};
use pocketdesk_core::local::home_assistant as ha;
use pocketdesk_core::local::tasks::{
    DEFAULT_DEADLINE_SECS, MAX_DEADLINE_SECS, TaskSpec, name_problem,
};
use pocketdesk_core::local::wake::WakeFacts;
use pocketdesk_core::protocol::bluetooth::RoadState;
use pocketdesk_core::streaming::{CaptureBackend, VideoQualityPreset};

/// Settings' sections, in page order (U5): a flat grid of about 35 rows
/// had everyday choices beside developer ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Connection,
    Phones,
    Notifications,
    Wake,
    Automation,
    Computers,
    SharedInput,
    KdeConnect,
    Advanced,
}

impl Section {
    pub const ALL: [Section; 9] = [
        Section::Connection,
        Section::Phones,
        Section::Notifications,
        Section::Wake,
        Section::Automation,
        Section::Computers,
        Section::SharedInput,
        Section::KdeConnect,
        Section::Advanced,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::Connection => "Connection",
            Section::Phones => "Phones",
            Section::Notifications => "Notifications and texts",
            Section::Wake => "Wake",
            Section::Automation => "Automation",
            Section::Computers => "Other computers",
            Section::SharedInput => "Keyboard and mouse",
            Section::KdeConnect => "KDE Connect",
            Section::Advanced => "Advanced",
        }
    }

    /// What is in it, in a line beside the title.
    pub fn summary(self) -> &'static str {
        match self {
            Section::Connection => "ports, pairing, this network, the internet, files",
            Section::Phones => "video, control, clipboard, drive, locking, links, batteries",
            Section::Notifications => "phones' notifications and texts here",
            Section::Wake => "waking this computer from a phone",
            Section::Automation => "event log, hooks, tasks, Home Assistant",
            Section::Computers => "pairing and sharing with your other computers",
            Section::SharedInput => "one keyboard and mouse across your computers",
            Section::KdeConnect => "devices that run KDE Connect",
            Section::Advanced => "screen capture, logs, relays, the DHT",
        }
    }

    /// Open when the page first shows.
    pub fn opens(self) -> bool {
        matches!(self, Section::Connection | Section::Phones)
    }
}

/// Every setting the form edits: its key in config.toml, its name on the
/// page and its section. One table, so the save bar names a change as its
/// row does, and a test holds it to the config's keys (none lost in a move).
pub const SETTINGS: &[(&str, &str, Section)] = &[
    ("control_port", "Control port (TCP)", Section::Connection),
    (
        "streaming_port",
        "Streaming port (UDP)",
        Section::Connection,
    ),
    ("pairing_required", "Require pairing", Section::Connection),
    (
        "lan_discovery",
        "Visible on this network",
        Section::Connection,
    ),
    (
        "internet_path",
        "Reachable from the internet",
        Section::Connection,
    ),
    (
        "remember_screen_grant",
        "Remember the screen-sharing grant",
        Section::Connection,
    ),
    (
        "gnome_unattended",
        "Unattended on GNOME",
        Section::Connection,
    ),
    ("direct_link", "Offer a direct link", Section::Connection),
    (
        "direct_link_band",
        "Direct link's band",
        Section::Connection,
    ),
    (
        "direct_link_idle_minutes",
        "Turn the direct link off after",
        Section::Connection,
    ),
    (
        "internet_files",
        "Files over the internet",
        Section::Connection,
    ),
    (
        "bluetooth_fallback",
        "Keep working over Bluetooth when Wi-Fi drops",
        Section::Connection,
    ),
    ("keep_file_dates", "Keep files' dates", Section::Connection),
    ("send_later", "Send files later", Section::Connection),
    (
        "recent_files",
        "Recent files on the phone",
        Section::Connection,
    ),
    ("find_files", "Find files from phones", Section::Connection),
    (
        "transfer_keep_hours",
        "Unfinished files",
        Section::Connection,
    ),
    ("video_quality", "Video quality", Section::Phones),
    ("allow_hevc", "H.265 (HEVC)", Section::Phones),
    ("slow_link_frame_rate", "Slow links", Section::Phones),
    ("smooth_keyframes", "Smooth keyframes", Section::Phones),
    (
        "capture_copy",
        "Copy the screen through memory",
        Section::Phones,
    ),
    ("nvenc_through_ffmpeg", "NVIDIA encoder", Section::Phones),
    (
        "laser_pointer",
        "Laser pointer from phones",
        Section::Phones,
    ),
    (
        "draw_on_screen",
        "Drawing on the screen from phones",
        Section::Phones,
    ),
    ("input_control", "Several phones at once", Section::Phones),
    (
        "input_idle_secs",
        "Hand control back after",
        Section::Phones,
    ),
    ("clipboard_push", "Clipboard to phones", Section::Phones),
    (
        "clipboard_images",
        "Images to phones' clipboards",
        Section::Phones,
    ),
    (
        "received_images_clipboard",
        "Images sent here onto the clipboard",
        Section::Phones,
    ),
    ("clipboard_history", "Clipboard history", Section::Phones),
    (
        "clipboard_board",
        "Clipboard history on phones",
        Section::Phones,
    ),
    ("scan_text", "Text of scanned papers", Section::Phones),
    (
        "clipboard_never_from",
        "Never send copies from these programs",
        Section::Phones,
    ),
    (
        "clipboard_never_like",
        "Never send copies that look like",
        Section::Phones,
    ),
    (
        "clipboard_hotkey",
        "Send the clipboard with a key",
        Section::Phones,
    ),
    (
        "typing_hotkey",
        "Type on the phone with a key",
        Section::Phones,
    ),
    (
        "window_hotkey",
        "Show a window on the phone with a key",
        Section::Phones,
    ),
    ("phone_terminal", "Terminal on the phone", Section::Phones),
    ("browser_link", "Link for a browser", Section::Phones),
    (
        "browser_link_minutes",
        "End the browser link after",
        Section::Phones,
    ),
    ("quick_share", "Files with Quick Share", Section::Phones),
    (
        "presenter_view",
        "Slides and notes on the phone",
        Section::Phones,
    ),
    (
        "phone_media_controls",
        "The phone's music in this computer's media controls",
        Section::Phones,
    ),
    (
        "phone_drive",
        "The phone's folders as a drive",
        Section::Phones,
    ),
    (
        "phone_drive_write",
        "The phone's folders take files",
        Section::Phones,
    ),
    (
        "away_lock_minutes",
        "Lock after the phone leaves",
        Section::Phones,
    ),
    ("phone_approves", "Approve with my phone", Section::Phones),
    (
        "phone_approves_lock_screen",
        "The lock screen too",
        Section::Phones,
    ),
    ("phone_approves_polkit", "polkit too", Section::Phones),
    (
        "phone_approves_local_only",
        "Only from this desk, not ssh",
        Section::Phones,
    ),
    (
        "phone_approves_timeout_secs",
        "Wait for the phone",
        Section::Phones,
    ),
    (
        "phone_approves_phones",
        "Phones that may approve",
        Section::Phones,
    ),
    ("open_links", "Links from phones", Section::Phones),
    ("version_hints", VERSION_HINTS, Section::Phones),
    ("link_rules", "Links by site", Section::Phones),
    ("share_state", "This computer's state", Section::Phones),
    ("end_programs", "End programs from phones", Section::Phones),
    (
        "phone_brightness",
        "Screen brightness from phones",
        Section::Phones,
    ),
    (
        "open_programs",
        "Open programs from phones",
        Section::Phones,
    ),
    ("open_windows", "Open windows on phones", Section::Phones),
    (
        "type_codes",
        "Type codes scanned by phones",
        Section::Phones,
    ),
    (
        "type_saved_texts",
        "Type texts saved on phones",
        Section::Phones,
    ),
    ("phone_printing", "Print from phones", Section::Phones),
    ("phone_battery_alerts", "Phones' batteries", Section::Phones),
    (
        "charged_alert",
        "Tell me when a phone has charged to",
        Section::Phones,
    ),
    (
        "phone_storage_alerts",
        "Tell me when a phone is nearly full",
        Section::Phones,
    ),
    (
        "computer_alerts",
        "Tell my phones about this computer",
        Section::Phones,
    ),
    (
        "virtual_screens",
        "Phones may add a screen",
        Section::Phones,
    ),
    ("peek", "Phones may peek at this screen", Section::Phones),
    ("mic_relay_device", "Phone mic plays into", Section::Phones),
    (
        "downloads_folder",
        "Received files land in",
        Section::Phones,
    ),
    (
        "kept_folders",
        "Phones may keep folders here",
        Section::Phones,
    ),
    (
        "kept_folders_root",
        "Folders phones keep here",
        Section::Phones,
    ),
    (
        "kept_folders_cap_gb",
        "Size cap for kept folders",
        Section::Phones,
    ),
    (
        "kept_folders_allow_delete",
        "Kept folders may mirror deletions",
        Section::Phones,
    ),
    (
        "kept_folders_both_ways",
        "Kept folders both ways",
        Section::Phones,
    ),
    ("notes_file", "Notes from phones go in", Section::Phones),
    (
        "cast_control",
        "Control phones from their screen window",
        Section::Phones,
    ),
    (
        "phone_apps_page",
        "Show the Phone apps page",
        Section::Phones,
    ),
    (
        "phone_apps_pin",
        "Offer to pin phone apps to Start or the applications menu",
        Section::Phones,
    ),
    (
        "phone_drop_share",
        "Share a dropped file into the phone's app in front",
        Section::Phones,
    ),
    (
        "phone_app_windows",
        "Open phone apps in windows of their own",
        Section::Phones,
    ),
    (
        "phone_app_keymaps",
        "Keymaps for phone apps",
        Section::Phones,
    ),
    (
        "phone_hotspot_network",
        "Join my phone's hotspot network",
        Section::Phones,
    ),
    (
        "gamepad_controller",
        "The phone's gamepad as a game controller",
        Section::Phones,
    ),
    ("phone_camera", "Offer phones as a camera", Section::Phones),
    ("phone_camera_lens", "The phone's camera", Section::Phones),
    (
        "phone_camera_height",
        "The camera's picture",
        Section::Phones,
    ),
    (
        "phone_camera_fps",
        "The camera's frame rate",
        Section::Phones,
    ),
    ("phone_location", "Location from my phone", Section::Phones),
    (
        "phone_location_precision",
        "How close the location is",
        Section::Phones,
    ),
    (
        "phone_location_phone",
        "The phone that gives it",
        Section::Phones,
    ),
    (
        "phone_notifications",
        "Phone notifications",
        Section::Notifications,
    ),
    (
        "notifications_per_minute",
        "Notifications a minute, per phone",
        Section::Notifications,
    ),
    ("quiet_hours", "Quiet hours", Section::Notifications),
    (
        "hold_words",
        "Hold notifications with these words",
        Section::Notifications,
    ),
    (
        "phone_alarms",
        "Phones' alarms ring here",
        Section::Notifications,
    ),
    ("quiet_from", "Quiet hours start", Section::Notifications),
    ("quiet_to", "Quiet hours end", Section::Notifications),
    ("quiet_days", "Quiet hours' days", Section::Notifications),
    (
        "quiet_presenting",
        "While presenting or in full screen",
        Section::Notifications,
    ),
    (
        "toast_answers",
        "Answer in the notification",
        Section::Notifications,
    ),
    (
        "tell_in_use",
        "Tell phones when this computer is in use",
        Section::Notifications,
    ),
    (
        "clear_on_phone",
        "Clearing here clears it on the phone",
        Section::Notifications,
    ),
    (
        "phone_live_updates",
        "Ongoing updates from phones",
        Section::Notifications,
    ),
    (
        "notification_pictures",
        "Apps' icons and pictures",
        Section::Notifications,
    ),
    ("sms_notify", "Text notifications", Section::Notifications),
    (
        "sms_names",
        "Contact names in texts",
        Section::Notifications,
    ),
    ("sms_keep", "Texts kept", Section::Notifications),
    ("wake_announce", "Wake from the phone", Section::Wake),
    ("wake_port", "Outside wake port", Section::Wake),
    ("events", "Event log", Section::Automation),
    ("events_detail", "Details in events", Section::Automation),
    ("hooks", "Hooks", Section::Automation),
    ("tasks", "Tasks", Section::Automation),
    ("deck_enabled", "Deck", Section::Automation),
    ("deck", "Deck buttons", Section::Automation),
    ("deck_pages", "Deck pages", Section::Automation),
    ("phone_command", "Phone commands", Section::Automation),
    ("home_assistant", "Home Assistant", Section::Automation),
    (
        "mqtt_broker",
        "Home Assistant's broker",
        Section::Automation,
    ),
    ("mqtt_user", "Home Assistant's user", Section::Automation),
    (
        "mqtt_password",
        "Home Assistant's password",
        Section::Automation,
    ),
    (
        "computer_clipboard",
        "Clipboard with my computers",
        Section::Computers,
    ),
    (
        "nearby_pairing",
        "Let computers nearby ask to pair",
        Section::Computers,
    ),
    (
        "remote_revoke",
        "Let my devices remove others from afar",
        Section::Computers,
    ),
    (
        "computer_introductions",
        "Let my computers add my phones here",
        Section::Computers,
    ),
    (
        "lend_windows",
        "Let my computers borrow my windows",
        Section::Computers,
    ),
    (
        "borrowed_window_follows_size",
        "Borrowed windows take the size of their window here",
        Section::Computers,
    ),
    (
        "drag_windows_across",
        "Drag windows to my other computers",
        Section::Computers,
    ),
    (
        "drag_window_trigger",
        "What starts a window drag across the edge",
        Section::Computers,
    ),
    (
        "computer_view_quality",
        "Quality of a computer's screen here",
        Section::Computers,
    ),
    (
        "computer_view_only",
        "Show a computer's screen view-only",
        Section::Computers,
    ),
    (
        "computer_view_stats",
        "Show how a computer's screen comes",
        Section::Computers,
    ),
    // UX 2: drawn on the Keyboard and mouse page, named as there.
    (
        "computer_view_clipboard",
        "Clipboard follows a computer's screen window",
        Section::Computers,
    ),
    (
        "computer_view_grab_keys",
        "Send Win and Alt+Tab there",
        Section::Computers,
    ),
    (
        "computer_view_hw_decode",
        "Decode a computer's screen on the graphics card",
        Section::Computers,
    ),
    (
        "computer_view_hevc",
        "Use HEVC when both can",
        Section::Computers,
    ),
    (
        "computer_view_no_idle_repeats",
        "Send nothing while the other screen is still",
        Section::Computers,
    ),
    (
        "computer_view_local_cursor",
        "Draw the other computer's pointer here",
        Section::Computers,
    ),
    (
        "computer_view_lock_on_close",
        "Lock it when I close the window",
        Section::Computers,
    ),
    (
        "computer_view_fit",
        "Fit the screen to this window",
        Section::Computers,
    ),
    (
        "computer_view_scancodes",
        "Keys by position",
        Section::Computers,
    ),
    ("smooth_scrolling", "Smooth scrolling", Section::Computers),
    (
        "display_no_vsync",
        "Show pictures without waiting for the display",
        Section::Computers,
    ),
    (
        "computer_view_mic_device",
        "Microphone for computer windows",
        Section::Computers,
    ),
    (
        "computer_wake_facts",
        "Let my computers wake this one",
        Section::Computers,
    ),
    (
        "shared_input",
        crate::arrange_view::SHARE_SWITCH,
        Section::SharedInput,
    ),
    (
        "shared_input_drive",
        "Carry this pointer to the others",
        Section::SharedInput,
    ),
    (
        "shared_input_hotkey",
        "Switch computer with a key",
        Section::SharedInput,
    ),
    (
        "shared_input_game_lock",
        "Stay here while a game runs",
        Section::SharedInput,
    ),
    (
        "shared_input_lock_programs",
        "Stay here for these programs",
        Section::SharedInput,
    ),
    (
        "shared_input_clipboard",
        "Clipboard follows the mouse",
        Section::SharedInput,
    ),
    (
        "shared_input_files",
        "Drag files across the edge",
        Section::SharedInput,
    ),
    (
        "shared_input_sound",
        "Hear the computer you're driving",
        Section::SharedInput,
    ),
    (
        "shared_input_low_latency",
        "Keep the connection quick",
        Section::SharedInput,
    ),
    (
        "kdeconnect_compat",
        "KDE Connect devices",
        Section::KdeConnect,
    ),
    ("capture_backend", "Screen capture", Section::Advanced),
    ("log_level", "Log level", Section::Advanced),
    ("relay_urls", "Your own relays", Section::Advanced),
    ("dht_publish", "Found by id (DHT)", Section::Advanced),
];

/// The lines of a list's text box (O4): trimmed, blank ones left out.
fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Add each of `items` not in the box `text` yet, one a line (O4).
fn add_lines(text: &mut String, items: &[&str]) {
    let have = lines(text);
    for item in items {
        if !have.iter().any(|line| line == item) {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(item);
            text.push('\n');
        }
    }
}

/// A setting's name on the page.
pub fn name(key: &str) -> &'static str {
    SETTINGS
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, name, _)| *name)
        .unwrap_or("A setting")
}

/// Settings' name for the version hints switch (item 4), as the phone's.
pub const VERSION_HINTS: &str = "Tell me when my devices run different versions";

/// "Send from the browser", beside Phones' rows (J2: found by its name).
pub const EXTRA_BROWSER: &str = "Send from the browser";
/// The file manager's "Send to phone", beside Phones' rows.
pub const EXTRA_SEND_MENU: &str = "Send to phone in the file manager";
/// Phone numbers' links on the phone (M8), beside Phones' rows.
pub const EXTRA_TEL: &str = "Open phone numbers on the phone";
/// The other computers' list, beside Computers' rows.
pub const EXTRA_COMPUTERS: &str = "Your other computers";
/// KDE Connect's devices, beside its rows.
pub const EXTRA_KDE: &str = "KDE Connect devices";
/// The phone apps muted here, beside Notifications' rows (K2b).
pub const EXTRA_MUTED: &str = "Muted apps";
/// The phone this computer holds as its wake helper, beside Wake's rows.
pub const EXTRA_WAKE_HELPER: &str = "Wake helper phone";

/// What a section draws beside its rows, by name.
fn extras(section: Section) -> &'static [&'static str] {
    match section {
        Section::Phones => &[EXTRA_BROWSER, EXTRA_SEND_MENU, EXTRA_TEL],
        Section::Computers => &[EXTRA_COMPUTERS],
        Section::KdeConnect => &[EXTRA_KDE],
        Section::Notifications => &[EXTRA_MUTED],
        Section::Wake => &[EXTRA_WAKE_HELPER],
        _ => &[],
    }
}

/// Every word of `query`, case ignored, is in one of `texts` (J2). A key's
/// `_` reads as a space, both in the words and in the texts.
pub fn matches(query: &str, texts: &[&str]) -> bool {
    let texts: Vec<String> = texts
        .iter()
        .map(|t| t.to_lowercase().replace('_', " "))
        .collect();
    query.split_whitespace().all(|word| {
        let word = word.to_lowercase().replace('_', " ");
        texts.iter().any(|t| t.contains(word.as_str()))
    })
}

/// The row a setting is drawn in: its own, or the one it shares (J2
/// review: the broker's fields sit in Home Assistant's row, the details
/// switch in the event log's, so a search for them found an empty section).
fn drawn_in(key: &str) -> &str {
    match key {
        "mqtt_broker" | "mqtt_user" | "mqtt_password" => "home_assistant",
        "events_detail" => "events",
        "quiet_from" | "quiet_to" | "quiet_days" => "quiet_hours",
        // Ticked beside each phone's key in the set-up.
        "phone_approves_phones" => "phone_approves",
        _ => key,
    }
}

/// What starts a window drag across the edge, as the page names it.
pub fn drag_trigger_label(name: &str) -> &'static str {
    match name {
        "any" => "Any left-button drag",
        _ => "Super or Alt held with the button",
    }
}

/// A computer's window's quality, as the page names it (BK7).
pub fn computer_quality_label(name: &str) -> &'static str {
    match name {
        "quality" => "Best",
        "balanced" => "Balanced",
        "economy" => "Economy",
        _ => "Auto",
    }
}

/// Whether this computer's page draws `key`'s row: some are for one
/// system only (J2 review: on Windows "grant" opened an empty Connection).
pub(crate) fn drawn_here(key: &str) -> bool {
    match key {
        "remember_screen_grant" | "gnome_unattended" => cfg!(target_os = "linux"),
        // Window handoff, phase 4: the window dragged is this computer's own,
        // lent through Sway's or Hyprland's compositor, and the drag is seen
        // by Linux's input capture.
        "drag_windows_across" | "drag_window_trigger" => cfg!(target_os = "linux"),
        // The direct link is made on Linux (NetworkManager) and on Windows
        // (the Mobile Hotspot).
        "direct_link" | "direct_link_band" | "direct_link_idle_minutes" => {
            cfg!(any(target_os = "linux", windows))
        }
        // P3: Windows says when it is presenting; Linux does not.
        // Q4: GNOME's and KDE's Do Not Disturb on Linux.
        "quiet_presenting" => cfg!(any(windows, target_os = "linux")),
        // O4: a copy names its program on Windows only (Q2 review).
        "clipboard_never_from" => cfg!(windows),
        // R4: the keys on Linux through the GlobalShortcuts portal.
        "clipboard_hotkey" | "typing_hotkey" | "window_hotkey" => {
            cfg!(any(windows, target_os = "linux"))
        }
        // R3: the lock on Linux too.
        "away_lock_minutes" => cfg!(any(windows, target_os = "linux")),
        // Approve with my phone: Linux's PAM.
        "phone_approves"
        | "phone_approves_lock_screen"
        | "phone_approves_polkit"
        | "phone_approves_local_only"
        | "phone_approves_timeout_secs"
        | "phone_approves_phones" => cfg!(target_os = "linux"),
        // Joining a phone's hotspot network by itself: NetworkManager's, so Linux.
        "phone_hotspot_network" => cfg!(target_os = "linux"),
        // The phone's location for GeoClue: Linux's.
        "phone_location" | "phone_location_precision" | "phone_location_phone" => {
            cfg!(target_os = "linux")
        }
        "mic_relay_device" => cfg!(windows),
        // BG8: only the Windows server has NVIDIA's encoder inside it.
        "nvenc_through_ffmpeg" => cfg!(windows),
        // PC10: the window reads the microphone on Windows and Linux.
        "computer_view_mic_device" => cfg!(any(windows, target_os = "linux")),
        // The shared keyboard and mouse runs on Windows and Linux.
        "shared_input"
        | "shared_input_drive"
        | "shared_input_hotkey"
        | "shared_input_game_lock"
        | "shared_input_lock_programs"
        | "shared_input_clipboard"
        | "shared_input_low_latency" => cfg!(any(windows, target_os = "linux")),
        // BK4: only Windows drives with Explorer's drag. BK6: the sound
        // follows the mouse to the computer driving, Windows.
        "shared_input_files" | "shared_input_sound" => cfg!(windows),
        // PC4: the keyboard grab is Windows' low-level hook; on Linux the
        // window has only its Send keys menu.
        "computer_view_grab_keys" => cfg!(windows),
        // N10: an MPRIS player on Linux.
        "phone_media_controls" => cfg!(any(windows, target_os = "linux")),
        _ => true,
    }
}

/// What "Keep the connection quick while sharing" does here: Windows'
/// timer is Windows' only (BK10 review M8).
pub(crate) fn quick_note() -> &'static str {
    if cfg!(windows) {
        "While the pointer is on another computer, or this one is driven, and keys or moves keep coming: Windows' timer runs finer for Pocketdesk, and this computer sends the other a byte every 50 ms so its Wi-Fi does not doze between keys. Moves go at most every 2 ms, the newest kept. A little more battery while it lasts."
    } else {
        "While the pointer is on another computer, or this one is driven, and keys or moves keep coming: this computer sends the other a byte every 50 ms so its Wi-Fi does not doze between keys. Moves go at most every 2 ms, the newest kept. A little more battery while it lasts."
    }
}

/// Settings' Keyboard and mouse section, a pointer (UX 2).
pub const INPUT_ELSEWHERE: &str = "These are on the Keyboard and mouse page.";
/// Its button.
pub const OPEN_KEYBOARD_MOUSE: &str = "Open Keyboard and mouse";

/// A row shows for `query` when each word is in its name or key, a
/// setting drawn in it, or its section's title (J2 review: "advanced
/// capture" had found nothing, a word on each).
pub fn row_shown(query: &str, key: &str) -> bool {
    let mut texts = vec![name(key), key];
    for (k, n, _) in SETTINGS {
        if *k != key && drawn_in(k) == key {
            texts.extend([*n, *k]);
        }
    }
    texts.extend(section_of(key).map(Section::title));
    matches(query, &texts)
}

/// A section is drawn for `query` by its title, or for a row or an extra
/// in it that matches.
pub fn section_shown(query: &str, section: Section) -> bool {
    matches(query, &[section.title()])
        || SETTINGS.iter().any(|(key, _, s)| {
            *s == section && drawn_in(key) == *key && drawn_here(key) && row_shown(query, key)
        })
        || extras(section).iter().any(|x| matches(query, &[x]))
}

/// An extra beside a section's rows shows for `query` when each word is in
/// its own name or its section's title.
pub fn extra_shown(query: &str, section: Section, extra: &str) -> bool {
    matches(query, &[extra, section.title()])
}

/// Where the search box's words wait while the page draws, for `row`.
fn search_id() -> egui::Id {
    egui::Id::new("settings-search")
}

/// Set what the rows drawn next are held to; empty for all of them.
pub fn set_search(ctx: &egui::Context, query: &str) {
    ctx.data_mut(|d| d.insert_temp(search_id(), query.to_string()));
}

fn section_of(key: &str) -> Option<Section> {
    SETTINGS
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, _, section)| *section)
}

/// The Bluetooth fallback's switch, beside its row's name.
pub const BLUETOOTH_SWITCH: &str = "let a phone bonded to this computer reach it over Bluetooth";

/// What the Bluetooth fallback's row says of the road now: the running
/// server's last check, or nothing while no server says. Nothing either
/// where there is no listener (not Windows, not Linux), where the row's
/// note already says so.
pub fn bluetooth_line(road: Option<RoadState>) -> Option<String> {
    road.filter(|road| *road != RoadState::Unsupported)
        .map(|road| format!("Bluetooth: {}", road.words()))
}

/// Whether the running server reads `key` again on its own: the event log
/// and hooks at each event, tasks at each start, Home Assistant every 2 s,
/// files over the internet at each transfer, answers in notifications at
/// each notification. The rest wait for a restart.
pub fn applies_live(key: &str) -> bool {
    matches!(
        key,
        // Item 4: read by this app as it draws a device's row.
        "version_hints" |
        // Read by the server at each nearby computer's ask.
        "nearby_pairing"
            // Remote revoke: read by the server at each ask.
            | "remote_revoke"
            // Ecosystem phase 4: read by the server at each introduction.
            | "computer_introductions"
            // Window handoff 3a: read by the server at each ask.
            | "lend_windows"
            // Read by an open borrowed window at once.
            | "borrowed_window_follows_size"
            // Window handoff 4: read by the shared keyboard and mouse's loop
            // within a couple of seconds.
            | "drag_windows_across"
            | "drag_window_trigger"
            // BK7: read by this app as a computer's window opens.
            | "computer_view_quality"
            | "computer_view_only"
            | "computer_view_stats"
            // PC3: read by the server at each focus of the window.
            | "computer_view_clipboard"
            // PC4: read by an open window at once.
            | "computer_view_grab_keys"
            // PC5: read as each view starts, and by the server as each
            // view dials.
            | "computer_view_hw_decode"
            | "computer_view_hevc"
            // Read by the server as each view dials.
            | "computer_view_no_idle_repeats"
            // Read as each view starts.
            | "computer_view_local_cursor"
            // PC8: read by an open window at once.
            | "computer_view_lock_on_close"
            // Item 8: read as a window starts showing a computer.
            | "computer_view_fit"
            // Read as each window opens.
            | "computer_view_scancodes"
            // Read by an open window at once, and by shared input within a
            // second or two.
            | "smooth_scrolling"
            // PC10: read as the window's mic starts.
            | "computer_view_mic_device"
            | "events"
            | "events_detail"
            | "hooks"
            | "tasks"
            | "deck"
            | "deck_pages"
            | "deck_enabled"
            | "phone_command"
            | "share_state"
            | "end_programs"
            | "phone_brightness"
            | "open_programs"
            | "open_windows"
            | "type_codes"
            | "type_saved_texts"
            | "phone_printing"
            | "home_assistant"
            | "mqtt_broker"
            | "mqtt_user"
            | "mqtt_password"
            | "internet_files"
            // Read by the server's Bluetooth listener every second.
            | "bluetooth_fallback"
            | "keep_file_dates"
            | "send_later"
            | "recent_files"
            | "find_files"
            | "toast_answers"
            | "tell_in_use"
            | "clear_on_phone"
            | "phone_live_updates"
            | "notification_pictures"
            | "cast_control"
            | "phone_apps_page"
            | "phone_apps_pin"
            | "phone_drop_share"
            | "phone_app_windows"
            | "phone_app_keymaps"
            // Read by the window at each "Use my phone's hotspot".
            | "phone_hotspot_network"
            | "gamepad_controller"
            | "downloads_folder"
            // Read by the server at each kept file and each run's end.
            | "kept_folders"
            | "kept_folders_root"
            | "kept_folders_cap_gb"
            | "kept_folders_allow_delete"
            | "kept_folders_both_ways"
            | "remember_screen_grant"
            | "gnome_unattended"
            // Read as each link is asked for, and each tick of one that is on.
            | "direct_link"
            | "direct_link_band"
            | "direct_link_idle_minutes"
            | "clipboard_history"
            | "clipboard_board"
            | "scan_text"
            | "clipboard_never_from"
            | "clipboard_never_like"
            | "clipboard_images"
            | "received_images_clipboard"
            | "clipboard_hotkey"
            | "typing_hotkey"
            | "window_hotkey"
            | "phone_terminal"
            | "browser_link"
            | "browser_link_minutes"
            | "quick_share"
            | "presenter_view"
            | "phone_media_controls"
            | "phone_drive"
            | "phone_drive_write"
            | "charged_alert"
            | "phone_storage_alerts"
            | "computer_alerts"
            | "quiet_hours"
            | "quiet_from"
            | "quiet_to"
            | "quiet_days"
            | "quiet_presenting"
            | "hold_words"
            | "phone_alarms"
            | "link_rules"
            | "away_lock_minutes"
            // Read by the PAM helper and the server at each request.
            | "phone_approves"
            | "phone_approves_lock_screen"
            | "phone_approves_polkit"
            | "phone_approves_local_only"
            | "phone_approves_timeout_secs"
            | "phone_approves_phones"
            // The key is read at start; the rest at each crossing.
            | "shared_input"
            | "shared_input_drive"
            | "shared_input_game_lock"
            | "shared_input_lock_programs"
            | "shared_input_clipboard"
            | "shared_input_files"
            | "shared_input_sound"
            | "shared_input_low_latency"
            // F6 part 2: read by the server at each camera ask and cast.
            | "phone_camera"
            | "phone_camera_lens"
            | "phone_camera_height"
            | "phone_camera_fps"
            // Read by the server every few seconds and at each ask.
            | "phone_location"
            | "phone_location_precision"
            | "phone_location_phone"
    )
}

/// What changes from `saved` to `edited`, by name: those that apply now,
/// and those after a restart.
pub fn split_changes(saved: &Config, edited: &Config) -> (Vec<&'static str>, Vec<&'static str>) {
    let (now, later): (Vec<_>, Vec<_>) = saved
        .changed_keys(edited)
        .into_iter()
        .partition(|key| applies_live(key));
    let names = |keys: Vec<&str>| {
        let mut names: Vec<&'static str> = keys.into_iter().map(name).collect();
        names.dedup();
        names
    };
    (names(now), names(later))
}

/// The settings being edited against what is saved.
pub struct SettingsForm {
    saved: Config,
    pub edited: Config,
    /// The text box behind `mic_relay_device` (blank means the default).
    pub mic_device_text: String,
    /// The text box behind `computer_view_mic_device` (PC10; blank, the
    /// system's default microphone).
    pub view_mic_text: String,
    /// The text box behind `relay_urls`: one per line, or comma separated.
    pub relay_urls_text: String,
    /// The text box behind `[hooks]`: `kind = command`, one per line.
    pub hooks_text: String,
    /// The text box behind `link_rules`: one rule a line (P8).
    pub link_rules_text: String,
    /// The text boxes behind `clipboard_never_from` and `clipboard_never_like` (O4), one a line.
    pub never_from_text: String,
    pub never_like_text: String,
    /// Each pattern's problem as last checked (O4 review: compiled once a
    /// text, not on every frame the page is drawn).
    pattern_checks: std::cell::RefCell<std::collections::HashMap<String, Option<String>>>,
    /// The text box behind `hold_words`: one rule a line (P4).
    pub hold_words_text: String,
    /// The text box behind `shared_input_lock_programs`: one program a line.
    pub lock_programs_text: String,
    /// The settings as the running server read them: saved changes wait
    /// for a restart (the KDE section's buttons follow this, not the box).
    running: Config,
    /// The adapter a phone on this network would wake this computer
    /// through, read when the tab opens (N6).
    wake: Option<WakeFacts>,
    /// The Home Assistant bridge's status as last read, and when (it is
    /// read again every 2 s, not every frame).
    home_assistant: Option<(std::time::Instant, Option<ha::Status>)>,
    /// How the Bluetooth road stood at the server's last check, as last
    /// read, and when (read again every 2 s, not every frame).
    bluetooth: Option<(std::time::Instant, Option<RoadState>)>,
    /// A folder being picked for received files (C2).
    picking_downloads: Option<std::thread::JoinHandle<Option<std::path::PathBuf>>>,
    /// A folder being picked for the folders phones keep here.
    picking_kept: Option<std::thread::JoinHandle<Option<std::path::PathBuf>>>,
    /// A file being picked for notes from phones (BF4).
    picking_notes: Option<std::thread::JoinHandle<Option<std::path::PathBuf>>>,
    /// Approve with my phone's set-up and Test.
    approve: crate::approve_view::ApproveUi,
    /// The recording of a deck button's steps.
    steps: crate::deck_steps_view::StepsUi,
    /// The paired phones, id and name, for the phone commands' pickers
    /// (M9); the window sets it each frame.
    pub phones: Vec<(String, String)>,
}

impl SettingsForm {
    /// The settings as the running server read them.
    pub fn running(&self) -> &Config {
        &self.running
    }

    /// The server was restarted: it has read what is saved.
    pub fn restarted(&mut self) {
        self.running = self.saved.clone();
    }

    pub fn from_config(config: Config) -> Self {
        Self {
            mic_device_text: config.mic_relay_device.clone().unwrap_or_default(),
            view_mic_text: config.computer_view_mic_device.clone().unwrap_or_default(),
            relay_urls_text: config.relay_urls.join("\n"),
            hooks_text: hooks_text(&config.hooks),
            link_rules_text: config.link_rules.join("\n"),
            never_from_text: config.clipboard_never_from.join("\n"),
            never_like_text: config.clipboard_never_like.join("\n"),
            pattern_checks: Default::default(),
            hold_words_text: config.hold_words.join("\n"),
            lock_programs_text: config.shared_input_lock_programs.join("\n"),
            saved: config.clone(),
            running: config.clone(),
            edited: config,
            wake: pocketdesk_core::local::wake::wake_facts(None),
            home_assistant: None,
            bluetooth: None,
            picking_downloads: None,
            picking_kept: None,
            picking_notes: None,
            approve: Default::default(),
            steps: Default::default(),
            phones: Vec::new(),
        }
    }

    /// Copy the free-text fields into the config being edited.
    pub fn apply_text_fields(&mut self) {
        let text = self.mic_device_text.trim();
        self.edited.mic_relay_device = (!text.is_empty()).then(|| text.to_string());
        let text = self.view_mic_text.trim();
        self.edited.computer_view_mic_device = (!text.is_empty()).then(|| text.to_string());
        self.edited.relay_urls = self
            .relay_urls_text
            .split(['\n', ','])
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(str::to_string)
            .collect();
        self.edited.hooks = parse_hooks(&self.hooks_text).0;
        self.edited.link_rules = self
            .link_rules_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect();
        self.edited.clipboard_never_from = lines(&self.never_from_text);
        self.edited.clipboard_never_like = lines(&self.never_like_text);
        self.edited.hold_words = lines(&self.hold_words_text);
        self.edited.shared_input_lock_programs = lines(&self.lock_programs_text);
    }

    pub fn dirty(&self) -> bool {
        self.edited != self.saved
    }

    /// Whether a computer's screen window shows its stats, as saved.
    pub fn saved_computer_view_stats(&self) -> bool {
        self.saved.computer_view_stats
    }

    /// Whether a borrowed window takes the size of its window here, as saved.
    pub fn saved_borrowed_window_follows_size(&self) -> bool {
        self.saved.borrowed_window_follows_size
    }

    /// The screen window's Stats switch saved `computer_view_stats` (PC2):
    /// the form follows, so it neither shows it changed nor saves it back.
    pub fn saved_elsewhere_computer_view_stats(&mut self, on: bool) {
        self.saved.computer_view_stats = on;
        self.edited.computer_view_stats = on;
        self.running.computer_view_stats = on;
    }

    /// "Send Win and Alt+Tab there" as saved (PC4), for an open window.
    #[cfg(windows)]
    pub fn saved_computer_view_grab_keys(&self) -> bool {
        self.saved.computer_view_grab_keys
    }

    /// The window's bar saved `computer_view_grab_keys` (PC4): this form
    /// says the same, with nothing left to save.
    #[cfg(windows)]
    pub fn saved_elsewhere_computer_view_grab_keys(&mut self, on: bool) {
        self.saved.computer_view_grab_keys = on;
        self.edited.computer_view_grab_keys = on;
        self.running.computer_view_grab_keys = on;
    }

    /// "Lock it when I close the window" as saved (PC8), for an open window.
    pub fn saved_computer_view_lock_on_close(&self) -> bool {
        self.saved.computer_view_lock_on_close
    }

    /// "Fit the screen to this window" as saved (item 8), for the windows
    /// that open next.
    pub fn saved_computer_view_fit(&self) -> bool {
        self.saved.computer_view_fit
    }

    /// The window's bar saved `computer_view_fit` (item 8): this form says
    /// the same, with nothing left to save.
    pub fn saved_elsewhere_computer_view_fit(&mut self, on: bool) {
        self.saved.computer_view_fit = on;
        self.edited.computer_view_fit = on;
        self.running.computer_view_fit = on;
    }

    /// "Smooth scrolling" as saved, for an open window.
    pub fn saved_smooth_scrolling(&self) -> bool {
        self.saved.smooth_scrolling
    }

    /// The window's bar saved `computer_view_lock_on_close` (PC8): this
    /// form says the same, with nothing left to save.
    pub fn saved_elsewhere_computer_view_lock_on_close(&mut self, on: bool) {
        self.saved.computer_view_lock_on_close = on;
        self.edited.computer_view_lock_on_close = on;
        self.running.computer_view_lock_on_close = on;
    }

    /// `keys`, the shared keyboard and mouse's, were saved elsewhere (the
    /// Keyboard and mouse page) as `config` has them: the form says so too,
    /// and the server reads them without a restart (or, for the hotkey, at
    /// its next start, as Settings' save has it).
    pub fn saved_elsewhere_input(&mut self, config: &Config, keys: &[&str]) {
        for key in keys {
            crate::input_options::copy_key(config, &mut self.saved, key);
            crate::input_options::copy_key(config, &mut self.edited, key);
            if applies_live(key) {
                crate::input_options::copy_key(config, &mut self.running, key);
            }
            if *key == "shared_input_lock_programs" {
                self.lock_programs_text = config.shared_input_lock_programs.join("\n");
            }
        }
    }

    /// Whether the save bar shows: for changes, or for a problem in what
    /// is saved (a hand-edited config), which would otherwise go unsaid
    /// (U1 review).
    pub fn shows_save_bar(&self) -> bool {
        self.dirty() || !self.problems().is_empty()
    }

    /// Back to what is saved, keeping what the server read and whether a
    /// saved change waits for a restart (U1 review: Undo had forgotten
    /// both).
    pub fn undo(&mut self) {
        let running = std::mem::take(&mut self.running);
        *self = Self::from_config(self.saved.clone());
        self.running = running;
    }

    /// What stops the edit from being saved, in words for the user.
    pub fn problems(&self) -> Vec<String> {
        self.problems_by_key()
            .into_iter()
            .map(|(_, problem)| problem)
            .collect()
    }

    /// The problems, each with the key it is about, so its section opens.
    fn problems_by_key(&self) -> Vec<(&'static str, String)> {
        let mut problems = Vec::new();
        // O4: a pattern that does not read would keep nothing back.
        for pattern in &self.edited.clipboard_never_like {
            let problem = self
                .pattern_checks
                .borrow_mut()
                .entry(pattern.clone())
                .or_insert_with(|| pocketdesk_core::local::clip_filter::pattern_problem(pattern))
                .clone();
            if let Some(problem) = problem {
                problems.push(("clipboard_never_like", problem));
            }
        }
        // Q2 review: these were said only in their row, a closed section
        // hiding them, and saved unread.
        let bad = pocketdesk_core::local::link_rules::bad_lines(&self.edited.link_rules);
        if !bad.is_empty() {
            problems.push((
                "link_rules",
                format!(
                    "Links by site: not read (a site, \"=\", and browser, show or a program): {}",
                    bad.join(", ")
                ),
            ));
        }
        if let Some(problem) = pocketdesk_core::local::hold_words::problem(&self.edited.hold_words)
        {
            problems.push(("hold_words", format!("Holding by words: {problem}")));
        }
        if let Some(problem) = quiet_problem(&self.edited) {
            problems.push(("quiet_hours", format!("Quiet hours: {problem}")));
        }
        for (name, port) in [
            ("control", self.edited.control_port),
            ("streaming", self.edited.streaming_port),
        ] {
            if port < 1024 {
                let key = if name == "control" {
                    "control_port"
                } else {
                    "streaming_port"
                };
                problems.push((key, format!(
                    "The {name} port must be 1024 or higher (lower ports need administrator rights)."
                )));
            }
        }
        if self.edited.control_port == self.edited.streaming_port {
            problems.push((
                "control_port",
                "The control and streaming ports must be different.".to_string(),
            ));
        }
        if self.edited.wake_port != 0 && self.edited.wake_port == self.edited.streaming_port {
            problems.push((
                "wake_port",
                "The outside wake port must differ from the streaming port, so the two router forwards do not clash."
                    .to_string(),
            ));
        }
        if self.edited.input_control == InputControlMode::One
            && !(3..=120).contains(&self.edited.input_idle_secs)
        {
            problems.push((
                "input_idle_secs",
                "Control is handed back after 3 to 120 seconds.".to_string(),
            ));
        }
        for url in &self.edited.relay_urls {
            if let Some(problem) = relay_url_problem(url) {
                problems.push(("relay_urls", format!("Relay: {problem}.")));
            }
        }
        for problem in parse_hooks(&self.hooks_text).1 {
            problems.push(("hooks", format!("Hooks: {problem}.")));
        }
        problems.extend(
            task_problems(&self.edited.tasks)
                .into_iter()
                .map(|problem| ("tasks", problem)),
        );
        problems.extend(
            deck_problems(&self.edited.deck)
                .into_iter()
                .map(|problem| ("deck", problem)),
        );
        problems.extend(
            deck_page_problems(&self.edited.deck_pages)
                .into_iter()
                .map(|problem| ("deck_pages", problem)),
        );
        problems.extend(
            command_problems(&self.edited.phone_command)
                .into_iter()
                .map(|problem| ("phone_command", problem)),
        );
        if self.edited.home_assistant
            && let Err(why) = ha::parse_broker(&self.edited.mqtt_broker)
        {
            problems.push(("mqtt_broker", format!("Home Assistant: {why}.")));
        }
        problems
    }

    /// Whether a problem is about a setting in `section`, which then opens.
    pub fn section_has_problem(&self, section: Section) -> bool {
        self.problems_by_key()
            .iter()
            .any(|(key, _)| section_of(key) == Some(section))
    }

    /// The bridge's status, read again when 2 s old.
    fn home_assistant_status(&mut self) -> Option<ha::Status> {
        let stale = self
            .home_assistant
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() >= std::time::Duration::from_secs(2));
        if stale {
            // A file a stopped server left says nothing about now.
            let status = pocketdesk_core::local::paths::state_dir()
                .ok()
                .filter(|dir| pocketdesk_core::local::server::is_running(dir))
                .and_then(|dir| ha::read_status(&dir));
            self.home_assistant = Some((std::time::Instant::now(), status));
        }
        self.home_assistant.as_ref().and_then(|(_, s)| s.clone())
    }

    /// How the Bluetooth road stands, from the running server's mirror,
    /// read again when 2 s old; `None` while no server says.
    fn bluetooth_road(&mut self) -> Option<RoadState> {
        let stale = self
            .bluetooth
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() >= std::time::Duration::from_secs(2));
        if stale {
            // A mirror a stopped server left says nothing about now.
            let road = pocketdesk_core::local::paths::state_dir()
                .ok()
                .filter(|dir| pocketdesk_core::local::server::is_running(dir))
                .and_then(|dir| {
                    std::fs::read_to_string(dir.join(pocketdesk_core::local::paths::LIVE_FILE)).ok()
                })
                .and_then(|raw| pocketdesk_core::local::sessions::parse_mirror(&raw))
                .filter(|m| m.is_fresh(pocketdesk_core::local::pin::now_unix()))
                .and_then(|m| m.bluetooth);
            self.bluetooth = Some((std::time::Instant::now(), road));
        }
        self.bluetooth.as_ref().and_then(|(_, road)| *road)
    }

    /// Whether saving turns the clipboard's history off (D3): it is emptied then.
    pub fn turns_history_off(&self) -> bool {
        self.saved.clipboard_history > 0 && self.edited.clipboard_history == 0
    }

    /// Save the edit to `path` if it is valid.
    pub fn save_to(&mut self, path: &Path) -> Result<(), String> {
        self.apply_text_fields();
        let problems = self.problems();
        if !problems.is_empty() {
            return Err(problems.join(" "));
        }
        // Only what the form changed (I3): a hand edit to the file made
        // while the app ran stays.
        let changed = self.saved.changed_keys(&self.edited);
        self.edited
            .save_keys_to(path, &changed)
            .map_err(|e: ConfigError| e.to_string())?;
        self.saved = self.edited.clone();
        // The Bluetooth road may change now: read it again at the next
        // frame, not up to 2 s on.
        self.bluetooth = None;
        Ok(())
    }

    /// What is saved but not yet read by the server, by name: the settings
    /// it reads only at start (applies_live) that differ from what it read.
    /// Saved back to what it runs, a setting no longer waits (U5 review).
    pub fn restart_names(&self) -> Vec<&'static str> {
        split_changes(&self.running, &self.saved).1
    }

    /// Whether a saved change waits for a restart.
    pub fn restart_needed(&self) -> bool {
        !self.restart_names().is_empty()
    }

    /// The rows of one section; Save and Undo are in [`Self::save_bar`],
    /// shown in view while there are changes.
    pub fn show_section(&mut self, ui: &mut egui::Ui, section: Section) {
        let home_assistant = if section == Section::Automation && self.saved.home_assistant {
            self.home_assistant_status()
        } else {
            None
        };
        let bluetooth = if section == Section::Connection {
            bluetooth_line(self.bluetooth_road())
        } else {
            None
        };
        let e = &mut self.edited;
        match section {
            Section::Connection => {
                row(ui, "control_port", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        crate::widgets::number(ui, &mut e.control_port, 1..=65535, "");
                    });
                });
                row(ui, "streaming_port", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        crate::widgets::number(ui, &mut e.streaming_port, 1..=65535, "");
                    });
                });
                row(ui, "pairing_required", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.pairing_required,
                        "only paired phones may connect",
                    );
                });
                row(ui, "lan_discovery", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.lan_discovery,
                        "phones on the same network list this computer",
                    );
                });
                row(ui, "internet_path", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.internet_path,
                        "phones away from home and your other computers reach this computer",
                    );
                    note(
                        ui,
                        "Off, phones reach it only on the same network or through Tailscale, your other computers do not link with it, and no relay or DHT is contacted.",
                    );
                });
                // GNOME and KDE only: nothing to remember elsewhere.
                if drawn_here("remember_screen_grant") {
                    row(ui, "remember_screen_grant", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.remember_screen_grant,
                            "after you allow screen sharing once, sessions start with no one at this computer",
                        );
                        note(
                            ui,
                            "GNOME and KDE: their screen-sharing dialog asks once, then sessions start without it until you revoke it in the desktop's own privacy settings, or Forget it here. Every session still needs a paired phone and its permissions.",
                        );
                        let state = pocketdesk_core::local::paths::state_dir().ok();
                        let kept = state.as_deref().is_some_and(|dir| {
                            pocketdesk_core::portal_grant::read(dir).is_some()
                                || pocketdesk_core::portal_grant::read_remote(dir).is_some()
                        });
                        if ui
                            .add_enabled(kept, egui::Button::new("Forget the grant"))
                            .on_hover_text("The next session asks at this computer again.")
                            .on_disabled_hover_text("No grant is kept.")
                            .clicked()
                            && let Some(dir) = state
                        {
                            let _ = pocketdesk_core::portal_grant::forget(&dir);
                        }
                    });
                }
                // GNOME only: mutter's own D-Bus API, with no dialog.
                if drawn_here("gnome_unattended") {
                    row(ui, "gnome_unattended", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.gnome_unattended,
                            "start the screen and input with no dialog at this computer",
                        );
                        note(
                            ui,
                            "GNOME only, off by default. Sessions start through GNOME's own screen-casting and remote-desktop service, as gnome-remote-desktop's headless mode does, so no one has to allow anything at this computer. Any program running as you can make the same calls. If GNOME's service is missing or refuses, the screen-sharing dialog is used instead. Every session still needs a paired phone and its permissions.",
                        );
                    });
                }
                // Linux and Windows: this computer's own Wi-Fi for one phone.
                if drawn_here("direct_link") {
                    row(ui, "direct_link", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.direct_link,
                            "show \"Make a direct link\" on the Pair page",
                        );
                        note(
                            ui,
                            if cfg!(windows) {
                                "For a train, a café with client isolation or a guest Wi-Fi, where a phone cannot reach this computer. You start each link, the phone joins this computer's own Wi-Fi for Pocketdesk only, and it turns itself off. It uses Windows' Mobile Hotspot, which shares this computer's internet connection (so it needs one), and while a link is on it changes the hotspot's name and passphrase and puts them back when it ends. If your own hotspot is on, no link is made."
                            } else {
                                "For a train, a café with client isolation or a guest Wi-Fi, where a phone cannot reach this computer. You start each link, the phone joins this computer's own Wi-Fi for Pocketdesk only, and it turns itself off. If this computer's Wi-Fi card cannot host its own network beside its connection, this computer's Wi-Fi disconnects while the link is on, and the Pair page says so first. Needs NetworkManager (and dnsmasq for sharing)."
                            },
                        );
                    });
                    row(ui, "direct_link_band", |ui| {
                        let label = |setting: &str| match setting {
                            "2.4" => "2.4 GHz",
                            "5" => "5 GHz",
                            _ => "Automatic (2.4 GHz)",
                        };
                        crate::widgets::beside(ui, |ui| {
                            egui::ComboBox::from_id_salt("direct-link-band")
                                .selected_text(label(&e.direct_link_band))
                                .show_ui(ui, |ui| {
                                    for setting in ["auto", "2.4", "5"] {
                                        ui.selectable_value(
                                            &mut e.direct_link_band,
                                            setting.to_string(),
                                            label(setting),
                                        );
                                    }
                                });
                        });
                        note(
                            ui,
                            "2.4 GHz is joined by every phone; 5 GHz is faster where the card allows a hotspot on it. A card that keeps one channel for both connections uses its connection's band.",
                        );
                    });
                    row(ui, "direct_link_idle_minutes", |ui| {
                        crate::widgets::beside(ui, |ui| {
                            crate::widgets::number(
                                ui,
                                &mut e.direct_link_idle_minutes,
                                1..=120,
                                "min",
                            );
                        });
                        note(
                            ui,
                            "A direct link turns itself off after this long with no phone using it (a phone has this long to scan and join).",
                        );
                    });
                }
                row(ui, "internet_files", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.internet_files,
                        "move files with a phone linked from away",
                    );
                    note(
                        ui,
                        "On the phone's own link, so nothing dials it back. Relays see sizes and timing, never content.",
                    );
                });
                row(ui, "bluetooth_fallback", |ui| {
                    crate::widgets::switch_beside(ui, &mut e.bluetooth_fallback, BLUETOOTH_SWITCH);
                    if let Some(line) = &bluetooth {
                        ui.label(line);
                    }
                    note(
                        ui,
                        if cfg!(windows) {
                            "When neither this network nor the internet reaches this computer, a phone bonded to it in Windows' Bluetooth settings still can, for the light features (not the screen). Pairing and each phone's permissions still apply. The server follows the switch within about a second."
                        } else if cfg!(target_os = "linux") {
                            "When neither this network nor the internet reaches this computer, a phone bonded to it (in your desktop's Bluetooth settings, with bluetoothd running and the adapter on) still can, for the light features (not the screen). Pairing and each phone's permissions still apply. The server follows the switch within about a second."
                        } else {
                            "When neither this network nor the internet reaches this computer, a phone bonded to it can still reach it over Bluetooth, for the light features (not the screen). Windows and Linux only for now: this system does not listen yet."
                        },
                    );
                });
                row(ui, "keep_file_dates", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.keep_file_dates,
                        "files keep the date they were last changed",
                    );
                    note(
                        ui,
                        "A photo from June stays dated June here, and a file sent to a phone keeps its date there.",
                    );
                });
                row(ui, "send_later", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.send_later,
                        "a file for a phone or computer that is away waits for it",
                    );
                    note(
                        ui,
                        "It goes when the device connects, within a week. Files shows what waits, each with Cancel; turning this off ends them.",
                    );
                });
                row(ui, "recent_files", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.recent_files,
                        "the phone's Files opens with the files last worked with here",
                    );
                    note(
                        ui,
                        "At most 8, from this system's own recent list, and only those in your home folder that the phone may open anyway.",
                    );
                });
                row(ui, "find_files", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.find_files,
                        "the phone's Files can look for a file here by its name",
                    );
                    note(
                        ui,
                        "In your home folder, for phones that may browse it. Hidden files and folders on other computers are left out.",
                    );
                });
                row(ui, "transfer_keep_hours", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        egui::ComboBox::from_id_salt("transfer-keep")
                            .selected_text(keep_label(e.transfer_keep_hours))
                            .show_ui(ui, |ui| {
                                for hours in [0, 1, 24] {
                                    ui.selectable_value(
                                        &mut e.transfer_keep_hours,
                                        hours,
                                        keep_label(hours),
                                    );
                                }
                            });
                    });
                    note(
                        ui,
                        "A file from a phone that stops part way is kept this long, so the phone's retry continues it.",
                    );
                });
            }
            Section::Phones => {
                row(ui, "video_quality", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        egui::ComboBox::from_id_salt("quality")
                            .selected_text(quality_label(&e.video_quality))
                            .show_ui(ui, |ui| {
                                for preset in [
                                    VideoQualityPreset::Low,
                                    VideoQualityPreset::Balanced,
                                    VideoQualityPreset::High,
                                ] {
                                    let label = quality_label(&preset);
                                    ui.selectable_value(&mut e.video_quality, preset, label);
                                }
                            });
                    });
                    // What each means, since the phone's Quality caps the
                    // bitrate at the computer's resolution (U5 review).
                    note(
                        ui,
                        "Economy: 720p at 2 Mbit/s. Balanced: 1080p at 5. Max: 1080p at 10. \
                         A phone's own Quality choice can lower the bitrate for its session.",
                    );
                });
                row(ui, "allow_hevc", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.allow_hevc,
                        "use it with phones that can decode it",
                    );
                });
                row(ui, "slow_link_frame_rate", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.slow_link_frame_rate,
                        "lower the frame rate to keep the picture moving",
                    );
                });
                row(ui, "smooth_keyframes", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.smooth_keyframes,
                        "no whole picture every two seconds: fewer hitches in the video",
                    )
                    .on_hover_text(
                        "A whole picture (a keyframe) is several times the size of any other \
                         frame, so it arrives a little late, every two seconds. With this on, \
                         the encoders that can (the software one, NVIDIA's on Windows) spread \
                         it over the stream; the rest send one every ten seconds. A viewer that \
                         loses a frame still gets a whole picture at once. Read when the \
                         server starts.",
                    );
                });
                row(ui, "capture_copy", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.capture_copy,
                        "copy the screen through memory instead of the graphics card",
                    )
                    .on_hover_text(
                        "On a Linux desktop built on wlroots (Sway, Hyprland), or GNOME or KDE \
                         through PipeWire, with a graphics card that does video, the screen is \
                         rendered into a buffer on the card and encoded from there, with no copy \
                         through memory. Turn this on to copy it through memory as before, if \
                         the picture ever misbehaves with your card or driver. Read when the \
                         server starts.",
                    );
                });
                row(ui, "nvenc_through_ffmpeg", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.nvenc_through_ffmpeg,
                        "run it through ffmpeg.exe",
                    )
                    .on_hover_text(
                        "With an NVIDIA graphics card the video is encoded inside Pocketdesk: \
                             a lost picture is replaced at once and the quality changes without \
                             a pause. Turn this on to run it through ffmpeg.exe as before, if \
                             the picture ever misbehaves with your driver. Read when the server \
                             starts.",
                    );
                });
                row(ui, "laser_pointer", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.laser_pointer,
                        "the air mouse in a phone's Remote can show a red dot here",
                    )
                    .on_hover_text(
                        "A dot above every window that never takes a click, for a talk. \
                         Drawn on Windows and on Wayland desktops with the layer shell \
                         (Sway, Hyprland, other wlroots ones); elsewhere the phone is \
                         not offered it.",
                    );
                });
                row(ui, "draw_on_screen", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.draw_on_screen,
                        "a phone's session can draw lines and arrows over this screen",
                    )
                    .on_hover_text(
                        "They lie above every window, never take a click and go when the \
                         phone leaves. For phones with the Input permission. Drawn on \
                         Windows and on Wayland desktops with the layer shell (Sway, \
                         Hyprland, other wlroots ones, and KDE with one screen); elsewhere \
                         the phone is not offered it. Read when the server starts.",
                    );
                });
                row(ui, "input_control", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        egui::ComboBox::from_id_salt("input-control")
                            .selected_text(input_control_label(e.input_control))
                            .show_ui(ui, |ui| {
                                for mode in [InputControlMode::One, InputControlMode::Shared] {
                                    ui.selectable_value(
                                        &mut e.input_control,
                                        mode,
                                        input_control_label(mode),
                                    );
                                }
                            });
                    });
                });
                row(ui, "input_idle_secs", |ui| {
                    let one = e.input_control == InputControlMode::One;
                    crate::widgets::beside(ui, |ui| {
                        ui.add_enabled_ui(one, |ui| {
                            crate::widgets::number(
                                ui,
                                &mut e.input_idle_secs,
                                3..=120,
                                "s without input",
                            );
                        });
                    });
                });
                row(ui, "clipboard_push", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.clipboard_push,
                        "send what I copy to connected phones (those with \"Share the clipboard\" on in Devices)",
                    );
                });
                // O4: copies kept here by their program or their look.
                let never_from = &mut self.never_from_text;
                row(ui, "clipboard_never_from", |ui| {
                    ui.add(
                        crate::widgets::lines(never_from)
                            .desired_rows(2)
                            .hint_text("one program a line, as KeePassXC.exe"),
                    );
                    if ui.button("Add the usual password managers").clicked() {
                        add_lines(
                            never_from,
                            pocketdesk_core::local::clip_filter::USUAL_PROGRAMS,
                        );
                    }
                    note(
                        ui,
                        "A copy one of these programs makes never leaves this computer: not to phones, not to computers, not into the history. On top of the private marks a password manager sets, which not every one does. Windows does not always say which program copied (one that has closed, or one run as another user), and a browser extension's copy is the browser's: the patterns below catch those.",
                    );
                });
                let never_like = &mut self.never_like_text;
                row(ui, "clipboard_never_like", |ui| {
                    ui.add(
                        crate::widgets::lines(never_like)
                            .desired_rows(2)
                            .hint_text("one pattern a line (a regular expression)"),
                    );
                    if ui.button("Add keys and tokens").clicked() {
                        add_lines(
                            never_like,
                            pocketdesk_core::local::clip_filter::USUAL_PATTERNS,
                        );
                    }
                    note(
                        ui,
                        "A copy with text matching one of these never leaves this computer: \"Add keys and tokens\" adds a private key's first line and common access tokens' shapes.",
                    );
                });
                row(ui, "clipboard_images", |ui| {
                    crate::widgets::switch_beside_if(
                        ui,
                        e.clipboard_push,
                        &mut e.clipboard_images,
                        "send an image I copy too, for the phone to fetch",
                    );
                    note(
                        ui,
                        "Only to phones the clipboard goes to, and only with \"Computer's copied images in the background\" on there, which fetches it on Wi-Fi. Never a copy marked private.",
                    );
                });
                row(ui, "received_images_clipboard", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.received_images_clipboard,
                        "put an image sent here on the clipboard too",
                    );
                    note(
                        ui,
                        "From a phone, a computer or a KDE device allowed the clipboard: a PNG or a JPEG of at most 32 MB, sent on its own (not in a folder, nor a file you asked the phone for). It stays in the folder it landed in as well.",
                    );
                });
                row(ui, "clipboard_history", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        crate::widgets::number(
                            ui,
                            &mut e.clipboard_history,
                            0..=pocketdesk_core::local::clip_history::MAX_ENTRIES,
                            "texts",
                        );
                    });
                    note(
                        ui,
                        "The last texts that crossed between this computer and its phones, either way, and with the switch below every other one copied here, kept on this computer for the Clipboard page; 0 keeps none, and emptying it there or here forgets them. A copy a password manager marks private is never kept.",
                    );
                });
                row(ui, "clipboard_board", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.clipboard_board,
                        "phones that may use the clipboard see the texts kept above and copy one again; copies made with no phone connected are kept too",
                    );
                });
                // Windows, and Linux through the portal (R4): elsewhere nothing
                // registers the key (H3 review).
                if drawn_here("clipboard_hotkey") {
                    row(ui, "clipboard_hotkey", |ui| {
                        crate::widgets::beside(ui, |ui| {
                            ui.add(
                                crate::widgets::field(&mut e.clipboard_hotkey)
                                    .hint_text("win+shift+c")
                                    .desired_width(140.0),
                            );
                        });
                        let text = e.clipboard_hotkey.trim();
                        // What the tray program made of it (H3 review).
                        let status = pocketdesk_core::local::paths::state_dir()
                            .ok()
                            .and_then(|dir| pocketdesk_desktop::hotkey::read_status(&dir));
                        if let Some(words) =
                            pocketdesk_desktop::hotkey::status_words(text, status.as_ref())
                        {
                            note(ui, words);
                        }
                        if !text.is_empty() && pocketdesk_desktop::hotkey::parse(text).is_none() {
                            ui.label(
                                egui::RichText::new(
                                    "Ctrl, Alt or Win, then a letter, a digit, F1 to F12 or an arrow, joined by +.",
                                )
                                .color(crate::theme::bad(ui)),
                            );
                        }
                        note(
                            ui,
                            "Pressed anywhere, sends what this computer has copied to the phone the clipboard reaches (the one in the newest session when several do). It needs the tray program (pocketdesk-tray) beside the app; the window's own tray does not take it. Empty is off. Ctrl+Alt with a letter is AltGr on many keyboards, which types characters such as @: Win+Shift is safer. On Linux the desktop asks you once, and its own shortcut settings may give it another key or change it later.",
                        );
                    });
                }
                // N9: M4's typing window, from anywhere, where H3's is.
                if drawn_here("typing_hotkey") {
                    row(ui, "typing_hotkey", |ui| {
                        crate::widgets::beside(ui, |ui| {
                            ui.add(
                                crate::widgets::field(&mut e.typing_hotkey)
                                    .hint_text("win+shift+t")
                                    .desired_width(140.0),
                            );
                        });
                        let text = e.typing_hotkey.trim();
                        // N9 review: one combination cannot do both.
                        if !text.is_empty() && text.eq_ignore_ascii_case(e.clipboard_hotkey.trim())
                        {
                            ui.label(
                                egui::RichText::new(
                                    "The same key as \"Send the clipboard with a key\": give each its own.",
                                )
                                .color(crate::theme::bad(ui)),
                            );
                        }
                        let status =
                            pocketdesk_core::local::paths::state_dir()
                                .ok()
                                .and_then(|dir| {
                                    pocketdesk_desktop::hotkey::read_status_from(
                                        &dir,
                                        pocketdesk_desktop::hotkey::TYPING_STATUS_FILE,
                                    )
                                });
                        if let Some(words) =
                            pocketdesk_desktop::hotkey::typing_status_words(text, status.as_ref())
                        {
                            note(ui, words);
                        }
                        if !text.is_empty() && pocketdesk_desktop::hotkey::parse(text).is_none() {
                            ui.label(
                                egui::RichText::new(
                                    "Ctrl, Alt or Win, then a letter, a digit, F1 to F12 or an arrow, joined by +.",
                                )
                                .color(crate::theme::bad(ui)),
                            );
                        }
                        note(
                            ui,
                            "Pressed anywhere, opens the window that types on the phone (the one in the newest session when several are linked), as \"Type on the phone\" on the Overview does. It needs the tray program (pocketdesk-tray) beside the app. Empty is off.",
                        );
                    });
                }
                if drawn_here("window_hotkey") {
                    row(ui, "window_hotkey", |ui| {
                        crate::widgets::beside(ui, |ui| {
                            ui.add(
                                crate::widgets::field(&mut e.window_hotkey)
                                    .hint_text("win+shift+w")
                                    .desired_width(140.0),
                            );
                        });
                        let text = e.window_hotkey.trim();
                        let same = |other: &str| text.eq_ignore_ascii_case(other.trim());
                        if !text.is_empty() && (same(&e.clipboard_hotkey) || same(&e.typing_hotkey))
                        {
                            ui.label(
                                egui::RichText::new(
                                    "The same key as another one here: give each its own.",
                                )
                                .color(crate::theme::bad(ui)),
                            );
                        }
                        let status =
                            pocketdesk_core::local::paths::state_dir()
                                .ok()
                                .and_then(|dir| {
                                    pocketdesk_desktop::hotkey::read_status_from(
                                        &dir,
                                        pocketdesk_desktop::hotkey::WINDOW_STATUS_FILE,
                                    )
                                });
                        if let Some(words) =
                            pocketdesk_desktop::hotkey::window_status_words(text, status.as_ref())
                        {
                            note(ui, words);
                        }
                        if !text.is_empty() && pocketdesk_desktop::hotkey::parse(text).is_none() {
                            ui.label(
                                egui::RichText::new(
                                    "Ctrl, Alt or Win, then a letter, a digit, F1 to F12 or an arrow, joined by +.",
                                )
                                .color(crate::theme::bad(ui)),
                            );
                        }
                        note(
                            ui,
                            "Pressed anywhere, offers the window in front to the phone: a tap on its notification opens a session with that window alone. The phone needs \"Phone actions\" on the Devices page. On Windows, Hyprland and Sway, with the tray program (pocketdesk-tray) running. Empty is off.",
                        );
                    });
                }
                row(ui, "phone_terminal", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_terminal,
                        "a phone allowed to run commands may open a terminal here",
                    );
                    note(
                        ui,
                        "Your own shell, on the phone's screen: it can do whatever you can here. The phone also needs \"Run commands\" on the Devices page, which is off until you turn it on. It ends with the phone's link, and at once when either is turned off.",
                    );
                });
                row(ui, "browser_link", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.browser_link,
                        "offer a link that any browser on this network opens",
                    );
                    note(
                        ui,
                        "On the Files page: files you choose, or a page that sends files here, for a device with no Pocketdesk. Nothing is open until you make a link.",
                    );
                });
                row(ui, "browser_link_minutes", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        crate::widgets::number(ui, &mut e.browser_link_minutes, 1..=120, "min");
                    });
                });
                row(ui, "quick_share", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.quick_share,
                        "take files sent with Google's Quick Share",
                    );
                    note(
                        ui,
                        "For a phone or computer with no Pocketdesk. While on, this computer shows by its name to anyone sharing on this network. Each offer asks here first, with a number both screens show.",
                    );
                });
                row(ui, "presenter_view", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.presenter_view,
                        "show a phone the slide and notes of the slideshow here",
                    );
                    note(
                        ui,
                        if cfg!(windows) {
                            "In PowerPoint or LibreOffice Impress, under \"Slides\" in the phone's Remote, with buttons to move it. The phone needs Input on the Devices page."
                        } else {
                            "In LibreOffice Impress, under \"Slides\" in the phone's Remote, with buttons to move it. The phone needs Input on the Devices page. Some systems have LibreOffice's Python part in a package of its own (python3-uno, libreoffice-pyuno)."
                        },
                    );
                });
                // Windows, and Linux through MPRIS (N10).
                if drawn_here("phone_media_controls") {
                    row(ui, "phone_media_controls", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.phone_media_controls,
                            if cfg!(windows) {
                                "show a phone's player in the volume flyout, with its buttons"
                            } else {
                                "show a phone's player in the desktop's media controls, with its buttons"
                            },
                        );
                        note(
                            ui,
                            if cfg!(windows) {
                                "While a phone in a session plays music and says so (\"My media on the computer\" on in its Settings, Pocketdesk in front on the phone, and Media on the Devices page here), Windows' media controls show its song with Previous, Play/Pause and Next; a paused one stays five minutes. The keyboard's media keys may then go to the phone instead of a player here. It needs the tray program (pocketdesk-tray) beside the app."
                            } else {
                                "While a phone in a session plays music and says so (\"My media on the computer\" on in its Settings, Pocketdesk in front on the phone, and Media on the Devices page here), the desktop's media controls (GNOME's and KDE's, playerctl) show its song as a player named \"Pocketdesk (the phone's music)\", with Previous, Play/Pause and Next; a paused one stays five minutes. Media keys your desktop sends to the newest player may then go to the phone. It needs the tray program (pocketdesk-tray) beside the app."
                            },
                        );
                    });
                }
                row(ui, "phone_drive", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_drive,
                        "open the folders a phone shares in the file manager",
                    );
                    note(
                        ui,
                        "Served on this computer only, at an address with a secret in it that the Phone page shows. Any program you run can read those folders while this is on.",
                    );
                });
                // N6: into the folders the phone marks, never over a file.
                row(ui, "phone_drive_write", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_drive_write,
                        "let files and folders copied onto the drive go to the phone",
                    );
                    note(
                        ui,
                        "Only into a folder whose \"The computer may add files\" is on in Pocketdesk's Settings on the phone. Nothing on the phone is replaced, removed or renamed: a name taken gets the next free one.",
                    );
                });
                // Only where it locks: Windows, and Linux since R3 (V5: this
                // row stayed Windows-only after it).
                if drawn_here("away_lock_minutes") {
                    row(ui, "away_lock_minutes", |ui| {
                        crate::widgets::beside(ui, |ui| {
                            crate::widgets::number(ui, &mut e.away_lock_minutes, 2..=60, "min");
                        });
                        note(
                            ui,
                            "How long a phone with \"Lock this computer when it leaves\" on (Devices) must be gone, with nobody at the keyboard or mouse, before this computer locks. A sleeping phone can drop its link, so it can lock while you read.",
                        );
                        // V5 review: Linux cannot always say how long it
                        // has been idle, and then it never locks.
                        if !cfg!(windows) {
                            note(
                                ui,
                                "Only where this computer can tell how long it has been idle (GNOME, KDE, Sway, Hyprland, X11 with xprintidle); elsewhere it never locks.",
                            );
                        }
                    });
                }
                // Approve with my phone (Linux): sudo, polkit, the lock screen.
                let approve = &mut self.approve;
                let phones = &self.phones;
                row(ui, "phone_approves", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_approves,
                        "approve sudo and administrator prompts on my phone",
                    );
                    note(
                        ui,
                        "Through PAM, with your fingerprint or screen lock on the phone. The password always still works: when no phone is linked the password prompt comes at once, and otherwise after the wait below. Off by default.",
                    );
                    if e.phone_approves {
                        approve.show(ui, &mut e.phone_approves_phones, phones);
                    }
                });
                if e.phone_approves {
                    row(ui, "phone_approves_lock_screen", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.phone_approves_lock_screen,
                            "unlock the lock screen from the phone (hyprlock, swaylock, KDE, gtklock)",
                        );
                        note(
                            ui,
                            "Its own switch, off by default, and its own PAM line. The phone is asked when the lock screen starts checking; the password works as before.",
                        );
                    });
                    row(ui, "phone_approves_polkit", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.phone_approves_polkit,
                            "approve polkit's administrator prompts from the phone",
                        );
                        note(
                            ui,
                            "Its own switch, off by default. polkit does not tell PAM which action it asks for, so the phone cannot show it; a request from another user is refused; and the newer socket-started polkit helper has no parent processes to tell ssh by, so \"Only from this desk\" cannot judge it.",
                        );
                    });
                    row(ui, "phone_approves_local_only", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.phone_approves_local_only,
                            "refuse requests from an ssh session",
                        );
                        note(
                            ui,
                            "On by default: a best-effort guard, not a boundary. sudo typed in an ssh session asks for the password, not the phone; but sudo run over ssh inside a tmux started at this desk, or through systemd-run or a timer, is not seen as remote.",
                        );
                    });
                    row(ui, "phone_approves_timeout_secs", |ui| {
                        crate::widgets::beside(ui, |ui| {
                            crate::widgets::number(
                                ui,
                                &mut e.phone_approves_timeout_secs,
                                5..=60,
                                "s",
                            );
                        });
                        note(
                            ui,
                            "How long a request waits for the phone before the password prompt.",
                        );
                    });
                }
                row(ui, "open_links", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.open_links,
                        "open in the browser (off: show as a notification)",
                    );
                });
                // P8: a site's links in the browser, shown, or to a program.
                let rules = &mut self.link_rules_text;
                row(ui, "link_rules", |ui| {
                    ui.add(
                        crate::widgets::lines(rules)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text(if cfg!(windows) {
                                "youtube.com = show\nzoom.us = C:\\Program Files\\Zoom\\bin\\Zoom.exe"
                            } else {
                                "youtube.com = show\nzoom.us = /usr/bin/zoom"
                            }),
                    );
                    note(
                        ui,
                        "One a line: a site, \"=\", and browser, show, or a program's path. A link to the site or any name under it (youtube.com covers m.youtube.com) opens in the browser, is shown in a notification, or is handed to the program as its one argument, never through a shell. The longest site that matches wins (an address only whole); a link no rule names goes as above, and with \"open in the browser\" off every link is only shown. A program is named by its whole path, never a .bat or .cmd file; at most 8 run at once. A link that cannot be opened is said.",
                    );
                    let lines: Vec<String> = rules.lines().map(str::to_string).collect();
                    let bad = pocketdesk_core::local::link_rules::bad_lines(&lines);
                    if !bad.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Not read (a site, \"=\", and browser, show or a program): {}",
                                bad.join(", ")
                            ))
                            .small()
                            .color(crate::theme::warn(ui)),
                        );
                    }
                });
                row(ui, "share_state", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.share_state,
                        "phones may see this computer's CPU, memory, disks, battery and uptime",
                    );
                });
                row(ui, "end_programs", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.end_programs,
                        "phones that may lock and sleep it see the programs that use the most here, and can end one",
                    );
                });
                row(ui, "phone_brightness", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_brightness,
                        "phones that may lock and sleep it can make its screens brighter or darker",
                    );
                });
                row(ui, "open_programs", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.open_programs,
                        "phones that may use its mouse and keyboard can open a program of its menu",
                    );
                });
                row(ui, "open_windows", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.open_windows,
                        "phones that may use its mouse and keyboard see its open windows, and bring one up or close it",
                    );
                });
                row(ui, "type_codes", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.type_codes,
                        "a barcode or QR code scanned by a phone that may use its keyboard is typed where the cursor is",
                    );
                });
                row(ui, "type_saved_texts", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.type_saved_texts,
                        "a text kept on a phone that may use its keyboard is typed where the cursor is, when tapped there",
                    );
                });
                row(ui, "scan_text", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.scan_text,
                        "read a paper scanned with a phone as it arrives, on this computer, so its PDF can be searched",
                    );
                });
                row(ui, "phone_printing", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_printing,
                        "phones that may send files here find this computer's printers in their own print dialog",
                    );
                });
                row(ui, "phone_battery_alerts", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_battery_alerts,
                        "a notification when a phone runs low",
                    );
                });
                row(ui, "charged_alert", |ui| {
                    let label = |level: u8| match level {
                        0 => "Off".to_string(),
                        level => format!("{level} %"),
                    };
                    crate::widgets::beside(ui, |ui| {
                        egui::ComboBox::from_id_salt("charged_alert")
                            .selected_text(label(e.charged_alert))
                            .show_ui(ui, |ui| {
                                for level in [0, 80, 90, 100] {
                                    ui.selectable_value(&mut e.charged_alert, level, label(level));
                                }
                            });
                    });
                    note(
                        ui,
                        "One notification each time a phone charging reaches it, again once it is unplugged or 5 % under. A phone that stops itself at 80 % (Android's own charging limit) never reaches 100.",
                    );
                });
                // N9: the phone nearly full, which L9 reports.
                row(ui, "phone_storage_alerts", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_storage_alerts,
                        "a notification when a phone is nearly full",
                    );
                    note(
                        ui,
                        "Once, when its free storage falls under a gigabyte (or 2 % of a large phone), again only after it has had room. The phone says its storage with \"Share the phone's state with the computer\" on.",
                    );
                });
                row(ui, "computer_alerts", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_alerts,
                        "a notification on them when its battery is low or a disk is almost full",
                    );
                    note(
                        ui,
                        "The battery at 15 % and again at 5 %, not charging; a disk with less than a tenth free, or less than 5 GB on a large one. A phone shows them with \"Alerts from the computer\" on, with no session open.",
                    );
                });
                row(ui, "virtual_screens", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.virtual_screens,
                        "a phone, or a computer's screen window, with Input can add a screen (Sway, Hyprland): a phone's of its own shape, a window's of its own size",
                    );
                });
                // BF2: a still of the screen on a phone's Home.
                row(ui, "peek", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.peek,
                        "a phone with the Peek permission can see this screen as one still",
                    );
                    note(
                        ui,
                        "Each phone also needs \u{201c}Peek at this screen\u{201d} on its Devices page, off until you turn it on. Nothing is sent while this computer is paused.",
                    );
                });
                // A folder picked for received files (C2) fills the box.
                if self
                    .picking_downloads
                    .as_ref()
                    .is_some_and(|h| h.is_finished())
                    && let Some(Ok(Some(path))) = self.picking_downloads.take().map(|h| h.join())
                {
                    e.downloads_folder = path.display().to_string();
                }
                let picking = &mut self.picking_downloads;
                row(ui, "downloads_folder", |ui| {
                    ui.add(
                        crate::widgets::field(&mut e.downloads_folder)
                            .hint_text("Downloads")
                            .desired_width(320.0),
                    );
                    if crate::pick_file::AVAILABLE
                        && ui
                            .add_enabled(picking.is_none(), egui::Button::new("Choose folder…"))
                            .clicked()
                    {
                        *picking = Some(crate::pick_file::spawn(true));
                    }
                    if !e.downloads_folder.trim().is_empty() && ui.button("Use Downloads").clicked()
                    {
                        e.downloads_folder.clear();
                    }
                    note(
                        ui,
                        "Files from phones, other computers and KDE Connect devices. A folder that is gone means Downloads.",
                    );
                });
                row(ui, "kept_folders", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.kept_folders,
                        "your phones may keep folders here, on their own",
                    );
                    note(
                        ui,
                        "Only your own phones, and only the folders you pick on the phone (Settings, Folders kept on my computer). Each phone's folder lands in its own folder below the one chosen next.",
                    );
                });
                // A folder picked for kept folders fills the box.
                if self.picking_kept.as_ref().is_some_and(|h| h.is_finished())
                    && let Some(Ok(Some(path))) = self.picking_kept.take().map(|h| h.join())
                {
                    e.kept_folders_root = path.display().to_string();
                }
                let picking = &mut self.picking_kept;
                row(ui, "kept_folders_root", |ui| {
                    ui.add(
                        crate::widgets::field(&mut e.kept_folders_root)
                            .hint_text("Documents/Pocketdesk phones")
                            .desired_width(320.0),
                    );
                    if crate::pick_file::AVAILABLE
                        && ui
                            .add_enabled(picking.is_none(), egui::Button::new("Choose folder..."))
                            .clicked()
                    {
                        *picking = Some(crate::pick_file::spawn(true));
                    }
                    if !e.kept_folders_root.trim().is_empty()
                        && ui.button("Use the default").clicked()
                    {
                        e.kept_folders_root.clear();
                    }
                    note(
                        ui,
                        "A folder that is not there, or is Pocketdesk's own, means the default. Files already kept stay where they are if you change it.",
                    );
                });
                row(ui, "kept_folders_cap_gb", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        crate::widgets::number(ui, &mut e.kept_folders_cap_gb, 0..=100_000, "GB");
                    });
                    note(
                        ui,
                        "All kept folders together. A file that would pass it is refused and the Files page says so; 0 means no limit.",
                    );
                });
                row(ui, "kept_folders_allow_delete", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.kept_folders_allow_delete,
                        "a phone that mirrors deletions may delete here what it deleted",
                    );
                    note(
                        ui,
                        "Off, nothing is ever deleted from a kept folder. On, only plain files inside that phone's own folder here, and only ones it names; this and the phone's own Mirror deletions switch must both be on.",
                    );
                });
                row(ui, "kept_folders_both_ways", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.kept_folders_both_ways,
                        "a phone may keep a folder the same here and there",
                    );
                    note(
                        ui,
                        "Each folder is chosen for it on the phone. What you change in that folder here then goes to the phone too. A file changed on both sides is kept twice, and what is replaced or removed stays up to 30 days in the hidden folder .pocketdesk-removed inside it.",
                    );
                });
                // BF4: a file picked for notes from phones fills the box.
                if self.picking_notes.as_ref().is_some_and(|h| h.is_finished())
                    && let Some(Ok(Some(path))) = self.picking_notes.take().map(|h| h.join())
                {
                    e.notes_file = path.display().to_string();
                }
                let picking = &mut self.picking_notes;
                row(ui, "notes_file", |ui| {
                    ui.add(
                        crate::widgets::field(&mut e.notes_file)
                            .hint_text("no file: notes are refused")
                            .desired_width(320.0),
                    );
                    if crate::pick_file::AVAILABLE
                        && ui
                            .add_enabled(picking.is_none(), egui::Button::new("Choose file…"))
                            .clicked()
                    {
                        *picking = Some(crate::pick_file::spawn(false));
                    }
                    if !e.notes_file.trim().is_empty() && ui.button("No notes").clicked() {
                        e.notes_file.clear();
                    }
                    note(
                        ui,
                        "A Markdown file (made if it is not there, in a folder that is): each note shared to \u{201c}Note to computer\u{201d} on a phone with \u{201c}Add to my notes\u{201d} on (Devices) is added at its end, with the time. Empty: phones are told to pick one here.",
                    );
                });
                row(ui, "cast_control", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.cast_control,
                        "tap, drag, scroll and type on a phone in the window showing its screen",
                    );
                    note(
                        ui,
                        "Only once the phone allows it: \"Let the computer control this phone\" in Pocketdesk's Settings on the phone.",
                    );
                });
                row(ui, "phone_apps_page", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_apps_page,
                        "list the Phone apps page, to open a phone's apps from here",
                    );
                    note(
                        ui,
                        "The page shows a linked phone's apps and opens one there, with its screen in a window here. On the phone it needs \"Let the computer open my apps\" on (off by default) and Pocketdesk's control service.",
                    );
                });
                row(ui, "phone_apps_pin", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_apps_pin,
                        "right-click a phone app to pin it to Start (Windows) or the applications menu (Linux)",
                    );
                    note(
                        ui,
                        "The pin is a shortcut named \"<app> (phone)\" that opens the app on the phone from this computer. On Windows, right-click it in Start to put it on the taskbar too. Shortcuts already pinned keep working with this off.",
                    );
                });
                row(ui, "phone_drop_share", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_drop_share,
                        "a file dropped on a phone's screen window is also shared into the app in front there, when it takes that file",
                    );
                    note(
                        ui,
                        "One file at a time; if the app takes no such file it stays in Downloads and the window says so. On the phone it needs \"Let the computer open my apps\" on (off by default) and Pocketdesk's control service, with the screen shown to this computer. Pocketdesk reads only which app is in front, once, when the file is dropped.",
                    );
                });
                row(ui, "phone_app_windows", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_app_windows,
                        "open a phone's app in a window of its own, several at once, when the phone offers it",
                    );
                    note(
                        ui,
                        "Only with the phone's \"Separate windows (Shizuku)\" on, which is off by default and shown there only when Shizuku is installed and running. Each app then runs on a screen of its own on the phone, and the phone's own screen stays off or shows something else. Off, or with a phone that does not offer it, an app opens on the phone's screen as before.",
                    );
                });
                row(ui, "phone_app_keymaps", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_app_keymaps,
                        "play a phone's game from this computer's keyboard and mouse, in its app window",
                    );
                    note(
                        ui,
                        "Off by default. Each app window then has \u{201c}Keys to taps\u{201d} on its bar: draw where keys tap, a stick and a swipe on the picture, and lock the pointer to aim with the mouse (Ctrl+Alt+Shift+M). It sends several fingers at once and needs the window setting above, so Shizuku on the phone: the phone's own screen window and a phone without Shizuku have no keymaps. Some online games flag injected input as cheating: use it where that is fine. The keymaps are kept on this computer only, one per app.",
                    );
                });
                // Use my phone's hotspot: joining by itself is NetworkManager's, so Linux only.
                if drawn_here("phone_hotspot_network") {
                    row(ui, "phone_hotspot_network", |ui| {
                        ui.add(
                            crate::widgets::field(&mut e.phone_hotspot_network)
                                .char_limit(
                                    pocketdesk_core::local::phone_hotspot::MAX_NETWORK_BYTES,
                                )
                                .hint_text("a saved Wi-Fi network, e.g. My phone"),
                        );
                        note(
                            ui,
                            "After \u{201c}Use my phone's hotspot\u{201d} (Overview, for a phone that offers it: its \u{201c}Let my computers turn on my hotspot\u{201d} is on, which needs Shizuku), join this Wi-Fi network by itself with NetworkManager, but only if it is already saved on this computer. Empty (the default): you are only told to connect. The phone's password is never asked for, kept or sent; the phone is asked for nothing but \u{201c}on\u{201d} or \u{201c}off\u{201d}.",
                        );
                    });
                }
                // F6: a PipeWire camera, or one of Windows 11's.
                if cfg!(any(target_os = "linux", windows)) {
                    row(ui, "phone_camera", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.phone_camera,
                            "a phone can be this computer's camera, for video calls, OBS and the browser",
                        );
                        let how = if cfg!(windows) {
                            "Windows adds to its name that it is a virtual one"
                        } else {
                            "PipeWire; apps that only read /dev/video reach it through pw-v4l2. No kernel module"
                        };
                        note(
                            ui,
                            format!(
                                "Use as a camera, on the Overview, asks a phone with \u{201c}Use its camera as a webcam\u{201d} on (Devices); the phone asks its owner in a notification, and while its camera is in use apps here see \u{201c}Pocketdesk camera (phone)\u{201d} ({how}). Stopped from the phone's notification."
                            ),
                        );
                        if let Err(why) = pocketdesk_core::local::windows_camera::can_be_here() {
                            ui.colored_label(crate::theme::warn(ui), why);
                        }
                    });
                    if e.phone_camera {
                        row(ui, "phone_camera_lens", |ui| {
                            crate::widgets::beside(ui, |ui| {
                                for (lens, label) in [("back", "Back"), ("front", "Front")] {
                                    let picked = e.phone_camera_lens.eq_ignore_ascii_case(lens);
                                    if ui.radio(picked, label).clicked() {
                                        e.phone_camera_lens = lens.to_string();
                                    }
                                }
                            });
                        });
                        row(ui, "phone_camera_height", |ui| {
                            crate::widgets::beside(ui, |ui| {
                                for height in pocketdesk_core::protocol::phone_camera::HEIGHTS {
                                    ui.radio_value(
                                        &mut e.phone_camera_height,
                                        u32::from(height),
                                        format!("{height}p"),
                                    );
                                }
                            });
                        });
                        row(ui, "phone_camera_fps", |ui| {
                            crate::widgets::beside(ui, |ui| {
                                for fps in pocketdesk_core::protocol::phone_camera::FRAME_RATES {
                                    ui.radio_value(
                                        &mut e.phone_camera_fps,
                                        u32::from(fps),
                                        format!("{fps} a second"),
                                    );
                                }
                            });
                            note(
                                ui,
                                "What the phone is asked for; it takes the nearest its camera offers.",
                            );
                        });
                    }
                }
                // The phone's location for GeoClue (Linux): off by default.
                if drawn_here("phone_location") {
                    let phones = &self.phones;
                    row(ui, "phone_location", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.phone_location,
                            "give this computer's apps my phone's location, through GeoClue (weather, night light, time zone, maps)",
                        );
                        note(
                            ui,
                            "This computer serves one location source to itself only and tells GeoClue about it over Avahi (needs avahi-daemon running); when an app wants a place, the phone is asked for one fix, at most every ten minutes, and only with \u{201c}Give my computer my location\u{201d} on in Pocketdesk's Settings on the phone. Nothing is stored or logged but the accuracy; each fix shows in Activity. Off by default.",
                        );
                    });
                    if e.phone_location {
                        row(ui, "phone_location_precision", |ui| {
                            crate::widgets::beside(ui, |ui| {
                                for (name, label) in
                                    [("city", "City (about 1 km)"), ("exact", "Exact")]
                                {
                                    let picked =
                                        e.phone_location_precision.eq_ignore_ascii_case(name);
                                    if ui.radio(picked, label).clicked() {
                                        e.phone_location_precision = name.to_string();
                                    }
                                }
                            });
                            note(
                                ui,
                                "City rounds the place to about a kilometre before it leaves the phone. Exact needs the phone's \u{201c}Exact location\u{201d} on as well; without it the phone still gives the city.",
                            );
                        });
                        row(ui, "phone_location_phone", |ui| {
                            let any = e.phone_location_phone.is_empty();
                            if ui.radio(any, "Any of my phones that is linked").clicked() {
                                e.phone_location_phone.clear();
                            }
                            for (id, name) in phones {
                                let picked = e.phone_location_phone == *id;
                                if ui.radio(picked, name).clicked() {
                                    e.phone_location_phone = id.clone();
                                }
                            }
                        });
                    }
                }
                // T7: Linux makes the controller; Windows has the keys only.
                if !cfg!(windows) {
                    row(ui, "gamepad_controller", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.gamepad_controller,
                            "games see the phone's gamepad as a controller",
                        );
                        note(
                            ui,
                            "An Xbox 360 pad's layout through uinput (needs access to /dev/uinput, as the mouse and keys do). Off, or without it, the gamepad types keys and moves the mouse.",
                        );
                    });
                }
                // Item 4: which device to update, beside its release.
                row(ui, "version_hints", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.version_hints,
                        "say which to update when a phone or computer runs another Pocketdesk release than this one",
                    );
                    note(
                        ui,
                        "Each device says its release as it connects, shown on Devices and under Other computers, such as: runs 0.8.1, older than this one: update it. Off, the release is still shown. Nothing asks the internet for the newest release.",
                    );
                });
                if drawn_here("mic_relay_device") {
                    let mic = &mut self.mic_device_text;
                    row(ui, "mic_relay_device", |ui| {
                        ui.add(crate::widgets::field(mic).hint_text("CABLE Input (VB-CABLE)"));
                    });
                }
            }
            Section::Notifications => {
                row(ui, "phone_notifications", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_notifications,
                        "show the notifications phones and KDE Connect devices share",
                    );
                });
                row(ui, "notifications_per_minute", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        crate::widgets::number(
                            ui,
                            &mut e.notifications_per_minute,
                            1..=600,
                            "a minute",
                        );
                    });
                });
                // P3: phones' notifications held at times of the owner's.
                row(ui, "quiet_hours", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.quiet_hours,
                        "hold phones' notifications and texts at these times",
                    );
                    ui.add_enabled_ui(e.quiet_hours, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("From");
                            ui.add(
                                crate::widgets::field(&mut e.quiet_from)
                                    .hint_text("22:00")
                                    .desired_width(56.0),
                            );
                            ui.label("to");
                            ui.add(
                                crate::widgets::field(&mut e.quiet_to)
                                    .hint_text("07:00")
                                    .desired_width(56.0),
                            );
                        });
                        ui.horizontal_wrapped(|ui| {
                            let days = &mut e.quiet_days;
                            for (day, label) in pocketdesk_core::local::quiet_hours::DAYS
                                .iter()
                                .zip(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"])
                            {
                                let mut on = days.iter().any(|d| d.eq_ignore_ascii_case(day));
                                if ui.checkbox(&mut on, label).changed() {
                                    *days = with_day(days, day, on);
                                }
                            }
                        });
                    });
                    if let Some(problem) = quiet_problem(e) {
                        ui.label(RichText::new(problem).small().color(crate::theme::warn(ui)));
                    }
                    note(
                        ui,
                        "Held as a pause holds them: logged on the Activity page, and kept on the Notifications page when the phone lets this computer answer them, but no pop-up. Times are this computer's (22:00); a span past midnight belongs to the day it starts on, and the same time twice is that whole day.",
                    );
                });
                row(ui, "quiet_presenting", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.quiet_presenting,
                        if cfg!(windows) {
                            "hold phones' notifications and texts while Windows says this computer is presenting or runs something in full screen"
                        } else {
                            "hold phones' notifications and texts while this computer's Do Not Disturb is on"
                        },
                    );
                    note(
                        ui,
                        if cfg!(windows) {
                            "Held as quiet hours hold them, whatever the time. Windows says so for a slideshow, a game or a video in full screen, and while its own Do Not Disturb is on."
                        } else {
                            "Held as quiet hours hold them, whatever the time: GNOME's Do Not Disturb, or KDE's (also while it presents). Elsewhere nothing is held."
                        },
                    );
                });
                // P4: held by their words, as a muted app's.
                let words = &mut self.hold_words_text;
                row(ui, "hold_words", |ui| {
                    ui.add(
                        crate::widgets::lines(words)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("Sale\nSlack: standup"),
                    );
                    note(
                        ui,
                        format!(
                            "One a line: words a phone notification's title or text holds (case aside), or an app's name, \": \" and the words, for that app only (start a line with \": \" for words that have one). A match is held as a pause holds it: logged on the Activity page (with the line that held it when \"Details in events\" is on), kept on the Notifications page when the phone lets this computer answer it, never shown. A call is never held. At most {} lines.",
                            pocketdesk_core::local::hold_words::MAX_RULES
                        ),
                    );
                    let lines: Vec<String> = words.lines().map(str::to_string).collect();
                    if let Some(problem) = pocketdesk_core::local::hold_words::problem(&lines) {
                        ui.label(RichText::new(problem).small().color(crate::theme::warn(ui)));
                    }
                });
                // P5: a phone's ringing alarm, rung here.
                row(ui, "phone_alarms", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_alarms,
                        "a phone's ringing alarm or finished timer rings here too",
                    );
                    note(
                        ui,
                        "With \"Alarms on the computer\" on in Pocketdesk's Settings on the phone. On Windows it stays on screen with an alarm's sound until it stops on the phone, its Snooze or Stop is pressed, or ten minutes pass; on Linux it is an urgent notification that stays. Closing it here leaves the phone ringing: its Stop stops both. One that reaches this computer more than two minutes late shows as a plain notification. With this off, every alarm shows as a plain notification. A pause, quiet hours and a muted app hold it as any other.",
                    );
                });
                row(ui, "toast_answers", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.toast_answers,
                        "a phone notification you may answer shows its buttons and a reply box",
                    );
                    note(
                        ui,
                        "Only for notifications the phone lets this computer answer, while this server runs. The Notifications page answers them too.",
                    );
                });
                // N7: for phones that toast only on the computer in use.
                row(ui, "tell_in_use", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.tell_in_use,
                        "a phone may ask whether someone uses this computer's keyboard or mouse",
                    );
                    note(
                        ui,
                        "With \"Toast only on the computer I'm using\" on in Pocketdesk's Settings on the phone, a phone notification then pops up only on the computer in use; the others log it on their Activity page, and keep it on their Notifications page when they may answer it. Off, or paused, this computer always shows them. Any paired phone with Notifications on may ask, and hears only whether input came in the last two minutes. Windows only: Linux does not say yet.",
                    );
                });
                row(ui, "notification_pictures", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.notification_pictures,
                        "a phone notification shows its app's icon, and its picture when the phone sends one",
                    );
                    note(
                        ui,
                        "Kept in this computer's state folder while they show: icons by app, pictures by notification, removed once it closes. A phone sends pictures only with \"Pictures in notifications\" on in its Settings.",
                    );
                });
                row(ui, "clear_on_phone", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.clear_on_phone,
                        "a phone notification closed here is cleared on the phone",
                    );
                    note(
                        ui,
                        "Its ✕ (closing its banner too, so a notification closed to read later goes from the phone and the Action Center alike), Clear on the Notifications page, or closing it on Linux; the phone takes it with its own \"Let the computer clear my notifications\" on. The Action Center's Clear all is not seen: Windows tells only packaged apps.",
                    );
                });
                // N4: a phone's progress and timers, one card each.
                row(ui, "phone_live_updates", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.phone_live_updates,
                        "a phone's ongoing updates show as one card that updates in place",
                    );
                    note(
                        ui,
                        "A download's progress, a timer, a delivery on its way: the toast changes without popping up again, and Going on now on the Notifications page lists them. A phone sends them with \"Ongoing updates on the computer\" on in its Settings, for the apps whose notifications it shares.",
                    );
                });
                row(ui, "sms_notify", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.sms_notify,
                        "a notification for each text",
                    );
                });
                row(ui, "sms_names", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.sms_names,
                        "keep the contact names phones send with texts (off forgets those kept, when the server restarts)",
                    );
                });
                row(ui, "sms_keep", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        crate::widgets::number(ui, &mut e.sms_keep, 50..=100_000, "texts");
                    });
                });
            }
            Section::Wake => {
                row(ui, "wake_announce", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.wake_announce,
                        "tell paired phones how to wake this computer",
                    );
                    note(
                        ui,
                        match &self.wake {
                            Some(w) => format!(
                                "Through {} ({}), {}.",
                                w.adapter,
                                if w.wired {
                                    "wired"
                                } else {
                                    "Wi-Fi: usually wakes only from sleep"
                                },
                                w.mac
                            ),
                            None => "No adapter with a hardware address was found.".to_string(),
                        },
                    );
                });
                row(ui, "wake_port", |ui| {
                    let unit = if e.wake_port == 0 { "none" } else { "" };
                    crate::widgets::beside(ui, |ui| {
                        crate::widgets::number(ui, &mut e.wake_port, 0..=65535, unit);
                    });
                    note(
                        ui,
                        "To wake it from outside, forward this UDP port on the router to this computer's address. \
                         It reaches the computer while the router still remembers it (minutes to hours after it sleeps), \
                         or always when the router can forward to the network's broadcast address.",
                    );
                });
            }
            Section::Automation => {
                row(ui, "events", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.events,
                        "keep a log of what happens, for scripts and hooks",
                    );
                    let mut full = e.events_detail == EventsDetail::Full;
                    if crate::widgets::switch(
                        ui,
                        &mut full,
                        "details in events: notification and text content, file names, whole links",
                    )
                    .changed()
                    {
                        e.events_detail = if full {
                            EventsDetail::Full
                        } else {
                            EventsDetail::Metadata
                        };
                    }
                });
                let hooks = &mut self.hooks_text;
                row(ui, "hooks", |ui| {
                    ui.add(
                        crate::widgets::lines(hooks)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("file_received = notify-send \"A file came\""),
                    );
                    note(
                        ui,
                        format!(
                            "One per line: an event, \"=\", a command. It runs as you, with the event on stdin. Events: {}.",
                            KINDS
                                .iter()
                                .copied()
                                .filter(|k| hookable(k))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    );
                    let unknown = unknown_hook_kinds(&parse_hooks(hooks).0)
                        .into_iter()
                        .map(str::to_string)
                        .collect::<Vec<_>>();
                    if !unknown.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "No such event here, so never run: {}.",
                                unknown.join(", ")
                            ))
                            .small()
                            .color(crate::theme::warn(ui)),
                        );
                    }
                });
                row(ui, "tasks", |ui| {
                    let mut remove = None;
                    for (i, task) in e.tasks.iter_mut().enumerate() {
                        // Wrapped: name, command, ask, deadline and Remove
                        // are wider than a narrow page (U1 review).
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                crate::widgets::field(&mut task.name)
                                    .desired_width(110.0)
                                    .hint_text("name"),
                            );
                            ui.add(
                                crate::widgets::field(&mut task.command)
                                    .desired_width(240.0)
                                    .hint_text("command"),
                            );
                            ui.checkbox(&mut task.ask, "ask first");
                            crate::widgets::number(
                                ui,
                                &mut task.deadline_secs,
                                1..=MAX_DEADLINE_SECS,
                                "s",
                            )
                            .on_hover_text("Stopped if still running after this.");
                            if ui.small_button("Remove").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        e.tasks.remove(i);
                    }
                    if ui.button("Add task").clicked() {
                        e.tasks.push(TaskSpec {
                            name: String::new(),
                            command: String::new(),
                            ask: true,
                            deadline_secs: DEFAULT_DEADLINE_SECS,
                        });
                    }
                    ui.label(
                        RichText::new(
                            "A phone with \"Start my tasks\" sees the names (never the commands) and can start one. It runs as you; \"ask first\" waits for your yes here.",
                        )
                        .small()
                        .weak(),
                    );
                });
                row(ui, "deck_enabled", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.deck_enabled,
                        "phones may show and press the buttons below",
                    );
                });
                row(ui, "deck", |ui| {
                    let mut remove = None;
                    let pages: Vec<String> = e
                        .deck_pages
                        .iter()
                        .map(|p| p.name.trim().to_string())
                        .filter(|name| !name.is_empty())
                        .collect();
                    for (i, button) in e.deck.iter_mut().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                crate::widgets::field(&mut button.label)
                                    .desired_width(110.0)
                                    .hint_text("label"),
                            );
                            let mut kind = deck_kind(button);
                            egui::ComboBox::from_id_salt(("deck-kind", i))
                                .selected_text(deck_kind_words(kind))
                                .show_ui(ui, |ui| {
                                    for k in DECK_KINDS {
                                        ui.selectable_value(&mut kind, k, deck_kind_words(k));
                                    }
                                });
                            if kind != deck_kind(button) {
                                set_deck_kind(button, kind);
                            }
                            if kind == "media" {
                                let value = deck_value_mut(button);
                                egui::ComboBox::from_id_salt(("deck-media", i))
                                    .selected_text(media_words(value))
                                    .show_ui(ui, |ui| {
                                        for m in ["playPause", "next", "previous"] {
                                            ui.selectable_value(
                                                value,
                                                m.to_string(),
                                                media_words(m),
                                            );
                                        }
                                    });
                            } else if kind != "steps" {
                                ui.add(
                                    crate::widgets::field(deck_value_mut(button))
                                        .desired_width(240.0)
                                        .hint_text(deck_hint(kind)),
                                );
                            }
                            if !pages.is_empty() {
                                let on = button.page.as_deref().map(|p| p.trim().to_string());
                                let on = on.filter(|p| pages.contains(p));
                                egui::ComboBox::from_id_salt(("deck-page", i))
                                    .selected_text(on.as_deref().unwrap_or("Every page"))
                                    .show_ui(ui, |ui| {
                                        if ui.selectable_label(on.is_none(), "Every page").clicked()
                                        {
                                            button.page = None;
                                        }
                                        for page in &pages {
                                            let here = on.as_ref() == Some(page);
                                            if ui.selectable_label(here, page).clicked() {
                                                button.page = Some(page.clone());
                                            }
                                        }
                                    });
                            }
                            if ui.small_button("Remove").clicked() {
                                remove = Some(i);
                            }
                        });
                        // Under its button: they are as many lines as steps.
                        if deck_kind(button) == "steps" {
                            self.steps.show(ui, i, deck_value_mut(button));
                        }
                    }
                    if let Some(i) = remove {
                        self.steps.removed(i);
                        e.deck.remove(i);
                    }
                    if e.deck.len() < DECK_MAX_BUTTONS && ui.button("Add button").clicked() {
                        e.deck.push(DeckButton {
                            keys: Some(String::new()),
                            ..Default::default()
                        });
                    }
                    ui.label(
                        RichText::new(
                            "Each button shows on the phone's Deck and does its action here when pressed, if the phone may: keys, text and steps need \"Control the mouse and keyboard\", a task \"Start my tasks\", media Audio, a link \"Open its links here\". The phone sees the labels, never the keys, links, text or steps.",
                        )
                        .small()
                        .weak(),
                    );
                });
                row(ui, "deck_pages", |ui| {
                    let mut remove = None;
                    let names: Vec<String> = e.deck_pages.iter().map(|p| p.name.clone()).collect();
                    // The buttons of the page whose name is being typed.
                    let typing = ui.id().with("deck-page-typing");
                    for (i, page) in e.deck_pages.iter_mut().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            let name = ui.add(
                                crate::widgets::field(&mut page.name)
                                    .desired_width(110.0)
                                    .hint_text("name"),
                            );
                            if name.gained_focus() {
                                let on = page_buttons(&e.deck, &names, i);
                                ui.data_mut(|d| d.insert_temp(typing, on));
                            }
                            if name.changed() {
                                let on: Vec<usize> =
                                    ui.data(|d| d.get_temp(typing)).unwrap_or_default();
                                follow_page_name(&mut e.deck, &on, &page.name);
                            }
                            ui.label("when in front:");
                            ui.add(
                                crate::widgets::field(&mut page.app)
                                    .desired_width(180.0)
                                    .hint_text(DECK_APP_HINT),
                            );
                            if ui.small_button("Remove").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        e.deck_pages.remove(i);
                    }
                    if e.deck_pages.len() < DECK_MAX_PAGES && ui.button("Add page").clicked() {
                        e.deck_pages.push(DeckPage::default());
                    }
                    ui.label(RichText::new(DECK_PAGES_HELP).small().weak());
                });
                row(ui, "phone_command", |ui| {
                    let mut remove = None;
                    let phones = self.phones.clone();
                    for (i, command) in e.phone_command.iter_mut().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                crate::widgets::field(&mut command.label)
                                    .desired_width(110.0)
                                    .hint_text("label"),
                            );
                            let shown = phones
                                .iter()
                                .find(|(id, _)| *id == command.phone)
                                .map(|(_, name)| name.clone())
                                .unwrap_or_else(|| {
                                    if command.phone.is_empty() {
                                        "Choose a phone".to_string()
                                    } else {
                                        "A phone no longer paired".to_string()
                                    }
                                });
                            egui::ComboBox::from_id_salt(("phone-command-phone", i))
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    for (id, name) in &phones {
                                        ui.selectable_value(&mut command.phone, id.clone(), name);
                                    }
                                });
                            ui.add(
                                crate::widgets::field(&mut command.name)
                                    .desired_width(110.0)
                                    .hint_text("command name"),
                            );
                            ui.add(
                                crate::widgets::field(&mut command.text)
                                    .desired_width(160.0)
                                    .hint_text("text (optional)"),
                            );
                            if ui.small_button("Remove").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        e.phone_command.remove(i);
                    }
                    if e.phone_command.len() < PHONE_COMMANDS_MAX
                        && ui.button("Add command").clicked()
                    {
                        e.phone_command.push(PhoneCommandSpec::default());
                    }
                    ui.label(
                        RichText::new(
                            "Each is a button in Home Assistant (with \"Home Assistant\" on) that sends the phone the command for its automation apps, as pocketdesk phone-command does: the phone needs \"Send commands to its automation apps\" here (Devices) and \"Commands from the computer to my automation apps\" on there. Home Assistant sees the labels, and anyone who can press its buttons can start these.",
                        )
                        .small()
                        .weak(),
                    );
                });
                row(ui, "home_assistant", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.home_assistant,
                        "publish this computer, its phones and its tasks through an MQTT broker",
                    );
                    if e.home_assistant {
                        egui::Grid::new("home_assistant").show(ui, |ui| {
                            ui.label("Broker");
                            ui.add(
                                crate::widgets::field(&mut e.mqtt_broker)
                                    .desired_width(240.0)
                                    .hint_text("mqtt://homeassistant.local:1883"),
                            );
                            ui.end_row();
                            ui.label("User");
                            ui.add(
                                crate::widgets::field(&mut e.mqtt_user)
                                    .desired_width(160.0)
                                    .hint_text("none"),
                            );
                            ui.end_row();
                            ui.label("Password");
                            ui.add(
                                crate::widgets::field(&mut e.mqtt_password)
                                    .password(true)
                                    .desired_width(160.0),
                            );
                            ui.end_row();
                        });
                    }
                    let note = match (&home_assistant, self.saved.home_assistant) {
                        (Some(status), true) if status.connected => match &status.error {
                            Some(why) => format!("Connected to the broker, but {why}."),
                            None => "Connected to the broker.".to_string(),
                        },
                        (Some(status), true) => format!(
                            "Not connected: {}",
                            status.error.as_deref().unwrap_or("trying")
                        ),
                        (None, true) => "Not connected yet (is the server running?)".to_string(),
                        _ => "Battery, connection, sessions and an Activity entity appear in Home Assistant by MQTT discovery, and a button per task (one that asks first still asks here). No notification, text, file name or link goes to the broker; the password is kept in config.toml, readable only by you.".to_string(),
                    };
                    ui.label(RichText::new(note).small().weak());
                });
            }
            Section::Computers => {
                row(ui, "computer_clipboard", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_clipboard,
                        "share what I copy with my other paired computers, both ways (turn it on on each)",
                    );
                });
                // Pair a computer nearby: its ask shows a code here.
                row(ui, "nearby_pairing", |ui| {
                    crate::widgets::switch_alone(ui, &mut e.nearby_pairing, name("nearby_pairing"));
                    note(
                        ui,
                        "Their ask shows a matching code; only your Accept pairs.",
                    );
                });
                // Remote revoke: an owner device lists and removes others.
                row(ui, "remote_revoke", |ui| {
                    crate::widgets::switch_alone(ui, &mut e.remote_revoke, name("remote_revoke"));
                    note(
                        ui,
                        "Your own phone and computers paired both ways may list this computer's devices and remove a lost one. Off: only Devices → Unpair here removes one.",
                    );
                });
                // Ecosystem phase 4: a computer paired both ways introduces
                // the owner's phone here.
                row(ui, "computer_introductions", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_introductions,
                        name("computer_introductions"),
                    );
                    note(
                        ui,
                        "A phone paired with your other computer's own code can pair here too, once you say yes on the phone: it gets this computer's usual permissions, never more than it has there. Only your computers paired both ways can ask. Removing the phone on one computer removes it on the other.",
                    );
                });
                // Window handoff, phase 3a: a computer paired both ways
                // moves one of this computer's windows onto a hidden screen
                // and shows it there.
                row(ui, "lend_windows", |ui| {
                    crate::widgets::switch_alone(ui, &mut e.lend_windows, name("lend_windows"));
                    note(
                        ui,
                        "A computer of yours paired both ways, with Input allowed, can see which windows are open here (their titles too) and move one of them (Sway, Hyprland) to a hidden screen of its own size and show it there. The program keeps running here; the window leaves your screen until it is returned, the other computer goes away, the window is closed or this server stops. On GNOME the window stays where it is (it needs \u{201c}Unattended on GNOME\u{201d} on, and GNOME Shell must give a program its window list, which a stock one does not: install the Pocketdesk GNOME Shell extension, which does nothing until you install and enable it). With the extension the other computer can click and type into that window alone; without it, it only looks at it. On Windows no window moves: it stays where it is on your screen, is brought to the front and used with this computer\u{2019}s own pointer and keyboard by the other computer, may be resized to the window that shows it (not if it is maximised), and is put back as it was when it is returned. Turning this off puts every window lent back at once, and nothing is listed or lent.",
                    );
                });
                // The window handoff's resize: a borrowed window here takes the
                // size of its window.
                row(ui, "borrowed_window_follows_size", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.borrowed_window_follows_size,
                        name("borrowed_window_follows_size"),
                    );
                    note(
                        ui,
                        "A window you borrowed from another of your computers (\u{201c}Borrow a window\u{2026}\u{201d}) is given the size of the window that shows it here: resize it, maximise it or move it to a screen of another scale and, a moment after it stops changing, the other computer sizes the window to the picture area in real pixels, so the picture stays sharp instead of scaled. Until the new size is in, the old picture is scaled to fit. Off, the window keeps the size it was lent at and the picture is scaled. It needs this version on the other computer too (an older one lends the window as it is). Applies at once.",
                    );
                });
                // Window handoff, phase 4: a window dragged past the edge the
                // shared keyboard and mouse crosses goes to the other computer.
                if drawn_here("drag_windows_across") {
                    row(ui, "drag_windows_across", |ui| {
                        crate::widgets::switch_alone(
                            ui,
                            &mut e.drag_windows_across,
                            name("drag_windows_across"),
                        );
                        note(
                            ui,
                            "With the shared keyboard and mouse on, drag a floating window to the screen's edge that leads to another of your computers and let go there: the window is lent to that computer and opens in a window of its own where you let go (Sway, Hyprland). Drag it back over the edge and it returns here, as long as its window there has the focus. It needs \u{201c}Let my computers borrow my windows\u{201d} on here, this switch on at the other computer too (it is the one that opens the window), and that computer paired both ways with Input allowed, and it does nothing to a Windows computer yet. Tiled and full-screen windows are never taken. Read within a couple of seconds.",
                        );
                    });
                }
                if drawn_here("drag_window_trigger") {
                    row(ui, "drag_window_trigger", |ui| {
                        let named = e.drag_window_trigger.trim().to_ascii_lowercase();
                        crate::widgets::beside(ui, |ui| {
                            egui::ComboBox::from_id_salt("drag-window-trigger")
                                .selected_text(drag_trigger_label(&named))
                                .show_ui(ui, |ui| {
                                    for choice in ["mod", "any"] {
                                        if ui
                                            .selectable_label(
                                                named == choice,
                                                drag_trigger_label(choice),
                                            )
                                            .clicked()
                                        {
                                            e.drag_window_trigger = choice.to_string();
                                        }
                                    }
                                });
                        });
                        note(
                            ui,
                            "Super or Alt held with the left button (the keys the compositor moves a window with) keeps a text selection or a file drag from taking a window. Any left-button drag also takes a drag by the title bar, and a selection made inside a floating window that reaches the edge.",
                        );
                    });
                }
                // BK7: "Show its screen" is on each computer's line below.
                row(ui, "computer_view_quality", |ui| {
                    let named = e.computer_view_quality.trim().to_ascii_lowercase();
                    crate::widgets::beside(ui, |ui| {
                        egui::ComboBox::from_id_salt("computer-view-quality")
                            .selected_text(computer_quality_label(&named))
                            .show_ui(ui, |ui| {
                                for (name, _) in
                                    pocketdesk_core::local::config::COMPUTER_VIEW_QUALITIES
                                {
                                    if ui
                                        .selectable_label(
                                            named == name,
                                            computer_quality_label(name),
                                        )
                                        .clicked()
                                    {
                                        e.computer_view_quality = name.to_string();
                                    }
                                }
                            });
                    });
                    note(
                        ui,
                        "Where the window opens with Show its screen: Auto follows the link, Economy suits the internet road. The window's own Quality changes it for that view.",
                    );
                });
                row(ui, "computer_view_only", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_only,
                        "a computer's screen window starts view-only: it sends no clicks or keys",
                    );
                    note(
                        ui,
                        "Controlling also needs that computer's Control switch for this one, on its Devices page: it is off until turned on there.",
                    );
                });
                row(ui, "computer_view_stats", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_stats,
                        "a computer's screen window shows how the picture comes: frames, bitrate, round trip, road and decode time",
                    );
                    note(ui, "The window's own Stats switch changes it too.");
                });
                row(ui, "computer_view_clipboard", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_clipboard,
                        "the clipboard follows a computer's screen window: what I copied here goes there as the window gets the focus, and what I copied there comes back as it loses it",
                    );
                    note(
                        ui,
                        "Only while the window controls that computer, and with this on on both. Never a password manager's copy, nor one Never send keeps here. With Clipboard with my computers on here, the window leaves copies to that sync: turn it on on the other computer too, or nothing crosses. Files dropped on the window go to its Downloads either way.",
                    );
                });
                if drawn_here("computer_view_grab_keys") {
                    row(ui, "computer_view_grab_keys", |ui| {
                        crate::widgets::switch_beside(
                            ui,
                            &mut e.computer_view_grab_keys,
                            "send Win and Alt+Tab there: the Windows key, Alt+Tab, Alt+Esc and Ctrl+Esc go to the computer whose screen window controls it, has the focus and fills the screen",
                        );
                        note(
                            ui,
                            "Press and let go of Ctrl+Alt+Shift to keep them here until the window leaves full screen or loses the focus. The window's Send keys menu sends them too, and Task Manager to a Windows computer.",
                        );
                    });
                }
                // PC5: how the window decodes.
                row(ui, "computer_view_hw_decode", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_hw_decode,
                        "decode a computer's screen on the graphics card when it can",
                    );
                    note(
                        ui,
                        "Direct3D 11 on Windows, VA-API on Linux, else what ffmpeg finds; a card that gives no picture in 2 s is left for the processor. The window's Stats say which. Applies from the next view.",
                    );
                });
                row(ui, "computer_view_hevc", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_hevc,
                        "use HEVC when both can: a computer's screen comes as HEVC when its encoder makes it and this computer's ffmpeg decodes it",
                    );
                    note(
                        ui,
                        "HEVC usually needs less bitrate for a moving picture, which helps most over the internet. Only with decoding on the graphics card on too: on the processor HEVC is slower than H.264. The other computer sends it only with H.265 (HEVC) on there, in its Settings under Phones (allow_hevc). Applies from the next view.",
                    );
                });
                // Phase 1a of the window handoff: a still screen sends nothing.
                row(ui, "computer_view_no_idle_repeats", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_no_idle_repeats,
                        "send nothing while the other screen is still: a computer's screen window keeps its last picture, and the other computer stops repeating a screen that does not change",
                    );
                    note(
                        ui,
                        "Saves bandwidth and decoding, most over the internet or on a battery. A change on that screen shows at once. Turn it off if a still picture ever goes stale or grey; the other computer then repeats it once a second, as before. It needs this version on the other computer too (an older one repeats anyway), and a phone is not affected. Applies from the next view.",
                    );
                });
                // The window handoff's local cursor.
                row(ui, "computer_view_local_cursor", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_local_cursor,
                        "draw the other computer's pointer here: it is shown as this computer's own pointer, so it moves with no wait for the picture",
                    );
                    note(
                        ui,
                        "The other computer takes its pointer out of the picture and sends its shape (an arrow, a text cursor, a hand) apart, on a Sway or Hyprland desktop, or GNOME and KDE through screen sharing; where it cannot (Windows, an X session, or a version before this one) the pointer stays in the picture as before, and nothing is hidden. With your pointer locked to the window, the other computer's is drawn where that one says it is. Off, the pointer stays as the picture has it. Applies from the next view.",
                    );
                });
                row(ui, "computer_view_lock_on_close", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_lock_on_close,
                        "lock it when I close the window: the computer whose screen the window shows locks as the window closes",
                    );
                    note(
                        ui,
                        "With that computer's own lock, when the window closes, or Pocketdesk quits with it open, while it shows that computer (not while it reconnects); a notification says when it could not lock. That computer decides: its Devices page needs \u{201c}Lock, sleep, privacy and wake others\u{201d} on for this computer. The window's bar has it too, with \u{201c}Hide what I do there\u{201d}.",
                    );
                });
                row(ui, "computer_view_fit", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_fit,
                        "fit the screen to this window: a computer's screen window asks the other computer for a screen of its own size, and resizes it as the window is resized",
                    );
                    note(
                        ui,
                        "Only a Linux computer on Hyprland or Sway can: it makes an extra, empty screen (a virtual one, an \u{201c}empty extra desktop\u{201d}; nothing is moved onto it) and removes it when the window closes. A Windows computer cannot, and the switch is greyed on the window's bar. The other computer needs \u{201c}Phones may add a screen\u{201d} on (Settings under Phones) and Input control on for this one; at most four screens are made there in all. Starts from this the next time a window shows a computer; the window's bar has the switch too.",
                    );
                });
                // Keys by position: the window's start for a computer with
                // no choice of its own.
                row(ui, "computer_view_scancodes", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_view_scancodes,
                        "keys by position: a computer's screen window sends every key as the key at its place on the keyboard, for games, instead of the text it types here",
                    );
                    note(
                        ui,
                        "The other computer's own keyboard layout then says what each key types. The window's bar switches it for each computer, and that choice is kept for that computer; this is the start for a computer never switched. Shortcuts follow the key's place there too, and the keypad's digits go as the main keyboard's.",
                    );
                });
                // Fine scrolling: a touchpad's scroll in 120ths of a notch.
                row(ui, "smooth_scrolling", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.smooth_scrolling,
                        "smooth scrolling: a touchpad's scroll goes to the other computer as finely as it comes, from a computer's screen window and from shared input",
                    );
                    note(
                        ui,
                        "That computer scrolls by it as finely as it can, so a slow two-finger scroll moves a little at a time instead of a notch at a time. Off, the window sends what it sent before this setting came. A computer older than this gets whole notches either way. The phone has its own switch.",
                    );
                });
                // Window handoff 1d: the swap does not wait for the display.
                row(ui, "display_no_vsync", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.display_no_vsync,
                        "show pictures without waiting for the display: a computer's screen in a window comes about a frame sooner",
                    );
                    note(
                        ui,
                        "Off, a picture waits for the display's next refresh before it is drawn, which never tears. On, it is drawn at once: on X11 and Windows a picture can tear, and no window draws more than twice the display's refresh a second, so an animation does not run flat out. On Wayland this changes nothing: the app never waits for the display there (a window the compositor is not showing gets no signal, and waiting would stop every window of the app), and the compositor shows whole frames. Applies after the app restarts.",
                    );
                });
                // PC10: the microphone "Send my mic" sends.
                if drawn_here("computer_view_mic_device") {
                    let mic = &mut self.view_mic_text;
                    row(ui, "computer_view_mic_device", |ui| {
                        ui.add(crate::widgets::field(mic).hint_text("System default"));
                        note(ui, view_mic_note());
                    });
                }
                // PC6: what Wake on the other computers needs from this one.
                row(ui, "computer_wake_facts", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.computer_wake_facts,
                        "tell my paired computers how to wake this one: its network adapter's hardware address and broadcast address",
                    );
                    note(
                        ui,
                        "Sent on each link as it comes up; turned off, they forget it at the next. A wired adapter wakes best: Wi-Fi rarely wakes a computer. Wake-on-LAN must be on in this computer's firmware and adapter settings too.",
                    );
                });
            }
            Section::SharedInput => {
                // UX 2: one home, the Keyboard and mouse page; a search for
                // one of its options finds this pointer.
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(INPUT_ELSEWHERE).weak());
                    if ui.button(OPEN_KEYBOARD_MOUSE).clicked() {
                        crate::widgets::ask(
                            ui.ctx(),
                            crate::widgets::Ask::Go(crate::app::Tab::KeyboardMouse),
                        );
                    }
                });
            }
            Section::KdeConnect => {
                row(ui, "kdeconnect_compat", |ui| {
                    crate::widgets::switch_beside(
                        ui,
                        &mut e.kdeconnect_compat,
                        "work with devices that run KDE Connect (pairing asks you first)",
                    );
                });
            }
            Section::Advanced => {
                row(ui, "capture_backend", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        egui::ComboBox::from_id_salt("capture")
                            .selected_text(e.capture_backend.config_key())
                            .show_ui(ui, |ui| {
                                for backend in CaptureBackend::ALL {
                                    ui.selectable_value(
                                        &mut e.capture_backend,
                                        *backend,
                                        backend.config_key(),
                                    );
                                }
                            });
                    });
                });
                row(ui, "log_level", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        egui::ComboBox::from_id_salt("log")
                            .selected_text(e.log_level.clone())
                            .show_ui(ui, |ui| {
                                for level in ["error", "warn", "info", "debug", "trace"] {
                                    ui.selectable_value(&mut e.log_level, level.to_string(), level);
                                }
                            });
                    });
                });
                let relays = &mut self.relay_urls_text;
                row(ui, "relay_urls", |ui| {
                    ui.add(
                        crate::widgets::lines(relays)
                            .desired_rows(2)
                            .hint_text("blank: n0's public relays\nhttps://relay.example.org"),
                    );
                });
                row(ui, "dht_publish", |ui| {
                    crate::widgets::beside(ui, |ui| {
                        egui::ComboBox::from_id_salt("dht")
                            .selected_text(dht_label(e.dht_publish))
                            .show_ui(ui, |ui| {
                                for mode in
                                    [DhtPublish::Relay, DhtPublish::Addresses, DhtPublish::Off]
                                {
                                    ui.selectable_value(&mut e.dht_publish, mode, dht_label(mode));
                                }
                            });
                    });
                });
            }
        }
        self.apply_text_fields();
    }

    /// Save and Undo, with what keeps Save off, for a bar that stays in
    /// view while the form has changes (U1: at the end of the form they
    /// were out of reach); whether Save was pressed.
    pub fn save_bar(&mut self, ui: &mut egui::Ui) -> bool {
        let problems = self.problems();
        for problem in &problems {
            ui.label(RichText::new(problem).color(crate::theme::bad(ui)));
        }
        if !self.dirty() {
            ui.label(
                RichText::new("The saved settings have a problem: change them here and save.")
                    .weak(),
            );
            return false;
        }
        let (now, later) = split_changes(&self.saved, &self.edited);
        if !now.is_empty() {
            ui.label(RichText::new(format!("Applies now: {}.", now.join(", "))).weak());
        }
        if !later.is_empty() {
            ui.label(
                RichText::new(format!("After the server restarts: {}.", later.join(", "))).weak(),
            );
        }
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            save = ui
                .add_enabled(problems.is_empty(), egui::Button::new("Save"))
                .clicked();
            if ui.button("Undo changes").clicked() {
                self.undo();
            }
            ui.label(RichText::new("Settings have changes not saved yet.").weak());
        });
        save
    }
}

/// The video quality in the phone's words (U5: the phone said Economy,
/// Balanced and Max where this page said Low, Balanced and High); the
/// config's keys stay as they are.
fn quality_label(preset: &VideoQualityPreset) -> &'static str {
    match preset {
        VideoQualityPreset::Low => "Economy",
        VideoQualityPreset::Balanced => "Balanced",
        VideoQualityPreset::High => "Max",
    }
}

/// How the "Unfinished files" choice reads.
fn keep_label(hours: u32) -> String {
    match hours {
        0 => "not kept: a retry starts over".to_string(),
        1 => "kept 1 hour".to_string(),
        h => format!("kept {h} hours"),
    }
}

fn input_control_label(mode: InputControlMode) -> &'static str {
    match mode {
        InputControlMode::One => "one phone drives at a time",
        InputControlMode::Shared => "every phone drives",
    }
}

/// How the DHT choice reads in the form.
fn dht_label(mode: DhtPublish) -> &'static str {
    match mode {
        DhtPublish::Relay => "publish the relay only",
        DhtPublish::Addresses => "publish the relay and public addresses",
        DhtPublish::Off => "off",
    }
}

/// The hooks for events this version does not have: kept (a newer server
/// may), but said, as a mistyped name would never run.
fn unknown_hook_kinds(hooks: &std::collections::BTreeMap<String, String>) -> Vec<&str> {
    hooks
        .keys()
        .map(String::as_str)
        .filter(|kind| !hookable(kind))
        .collect()
}

/// The kinds of deck button, in the editor's order.
const DECK_KINDS: [&str; 6] = ["keys", "task", "media", "link", "text", "steps"];

/// A deck button's kind: which of its actions it holds (keys when none).
fn deck_kind(button: &DeckButton) -> &'static str {
    if button.task.is_some() {
        "task"
    } else if button.media.is_some() {
        "media"
    } else if button.link.is_some() {
        "link"
    } else if button.text.is_some() {
        "text"
    } else if button.steps.is_some() {
        "steps"
    } else {
        "keys"
    }
}

/// Make `button` a `kind` button, keeping what was typed when it fits.
fn set_deck_kind(button: &mut DeckButton, kind: &str) {
    let was_steps = button.steps.is_some();
    let old = [
        button.keys.take(),
        button.task.take(),
        button.media.take(),
        button.link.take(),
        button.text.take(),
        button.steps.take(),
    ]
    .into_iter()
    .flatten()
    .next()
    .unwrap_or_default();
    let value = match kind {
        "media" => "playPause".to_string(),
        // Its first line, for a box of one.
        _ if was_steps => old.lines().next().unwrap_or_default().to_string(),
        // Keys typed so far are its first step.
        "steps" if parse_keys(&old).is_ok() => format!("keys {old}"),
        _ => old,
    };
    match kind {
        "task" => button.task = Some(value),
        "media" => button.media = Some(value),
        "link" => button.link = Some(value),
        "text" => button.text = Some(value),
        "steps" => button.steps = Some(value),
        _ => button.keys = Some(value),
    }
}

/// The value the editor's box edits for `button`'s kind.
fn deck_value_mut(button: &mut DeckButton) -> &mut String {
    let slot = match deck_kind(button) {
        "task" => &mut button.task,
        "media" => &mut button.media,
        "link" => &mut button.link,
        "text" => &mut button.text,
        "steps" => &mut button.steps,
        _ => &mut button.keys,
    };
    slot.get_or_insert_with(String::new)
}

fn deck_kind_words(kind: &str) -> &'static str {
    match kind {
        "task" => "Start a task",
        "media" => "Media",
        "link" => "Open a link",
        "text" => "Type text",
        "steps" => "Do recorded steps",
        _ => "Press keys",
    }
}

fn deck_hint(kind: &str) -> &'static str {
    match kind {
        "task" => "the task's name",
        "link" => "https://…",
        "text" => "the text to type",
        _ => "ctrl+shift+m",
    }
}

/// An example of a page's program, as this system names one.
const DECK_APP_HINT: &str = if cfg!(windows) { "obs64.exe" } else { "code" };

const DECK_PAGES_HELP: &str = if cfg!(windows) {
    "An open Deck on the phone turns to a page when its program (its file name, as in Task Manager's Details) comes to the front here. Choose each button's page above; one on \"Every page\" always shows. The phone hears the page's name, never the program's."
} else {
    "An open Deck on the phone turns to a page when its program (its window class, from \"hyprctl activewindow\") comes to the front here. On Hyprland; on other desktops the phone still has the pages to choose from. Choose each button's page above; one on \"Every page\" always shows. The phone hears the page's name, never the program's."
};

/// The buttons on page `index` of the pages named `names`, by their place;
/// none for a name an earlier page has, whose buttons they are. Taken when
/// its name starts being typed, as on the way that name may be blank or
/// another page's.
fn page_buttons(buttons: &[DeckButton], names: &[String], index: usize) -> Vec<usize> {
    let name = names[index].trim();
    if names[..index].iter().any(|n| n.trim() == name) {
        return Vec::new();
    }
    let on = |b: &DeckButton| b.page.as_deref().map(str::trim) == Some(name);
    (0..buttons.len()).filter(|i| on(&buttons[*i])).collect()
}

/// Their page is called `name` now: the buttons at `on` follow it.
fn follow_page_name(buttons: &mut [DeckButton], on: &[usize], name: &str) {
    for i in on {
        if let Some(button) = buttons.get_mut(*i) {
            button.page = Some(name.trim().to_string());
        }
    }
}

/// What is wrong with the deck's pages, in words for the user.
fn deck_page_problems(pages: &[DeckPage]) -> Vec<String> {
    let too_many =
        (pages.len() > DECK_MAX_PAGES).then(|| format!("Deck pages: at most {DECK_MAX_PAGES}."));
    let each = (0..pages.len()).filter_map(|i| {
        let why = page_problem(pages, i)?;
        let name = pages[i].name.trim();
        let which = if name.is_empty() {
            format!("page {}", i + 1)
        } else {
            format!("\"{name}\"")
        };
        Some(format!("Deck pages: {which}: {why}."))
    });
    too_many.into_iter().chain(each).collect()
}

fn media_words(media: &str) -> &'static str {
    match media {
        "next" => "Next",
        "previous" => "Previous",
        _ => "Play/Pause",
    }
}

/// What is wrong with the phone commands, in words for the user (M9).
fn command_problems(commands: &[PhoneCommandSpec]) -> Vec<String> {
    let mut problems = Vec::new();
    if commands.len() > PHONE_COMMANDS_MAX {
        problems.push(format!("Phone commands: at most {PHONE_COMMANDS_MAX}."));
    }
    for (i, command) in commands.iter().enumerate() {
        if let Some(why) = command.problem() {
            let which = if command.label.trim().is_empty() {
                format!("command {}", i + 1)
            } else {
                format!("\"{}\"", command.label.trim())
            };
            problems.push(format!("Phone commands: {which}: {why}."));
        }
    }
    problems
}

/// What is wrong with the deck's buttons, in words for the user.
fn deck_problems(buttons: &[DeckButton]) -> Vec<String> {
    let mut problems = Vec::new();
    if buttons.len() > DECK_MAX_BUTTONS {
        problems.push(format!("Deck: at most {DECK_MAX_BUTTONS} buttons."));
    }
    for (i, button) in buttons.iter().enumerate() {
        if let Err(why) = button.action() {
            let which = if button.label.trim().is_empty() {
                format!("button {}", i + 1)
            } else {
                format!("\"{}\"", button.label.trim())
            };
            problems.push(format!("Deck: {which}: {why}."));
        }
    }
    problems
}

/// What is wrong with the tasks, in words for the user.
fn task_problems(tasks: &[TaskSpec]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for task in tasks {
        if let Some(problem) = name_problem(&task.name) {
            problems.push(format!("Tasks: {problem}."));
        } else if !seen.insert(task.name.trim().to_string()) {
            problems.push(format!("Tasks: two are named \"{}\".", task.name.trim()));
        }
        if task.command.trim().is_empty() {
            problems.push(format!("Tasks: \"{}\" has no command.", task.name.trim()));
        }
    }
    problems
}

/// One setting: its name, then its control and any note under it, wrapping
/// at the page's width (U5: a grid's long labels widened the page).
/// What "Microphone for computer windows" says of itself (PC10): how this
/// system names a microphone.
fn view_mic_note() -> &'static str {
    if cfg!(windows) {
        "The microphone a computer's screen window sends with Send my mic: part of its name as Sound settings list it under Input. Blank, the system's default. Read as the mic starts."
    } else {
        "The microphone a computer's screen window sends with Send my mic: the source's name as pactl list short sources lists it. Blank, the system's default. Read as the mic starts."
    }
}

fn row(ui: &mut egui::Ui, key: &str, add: impl FnOnce(&mut egui::Ui)) {
    // One system's rows are not drawn on another (Q2 review: Linux showed
    // switches that did nothing there).
    if !drawn_here(key) {
        return;
    }
    let query: String = ui
        .ctx()
        .data(|d| d.get_temp(search_id()))
        .unwrap_or_default();
    if !row_shown(&query, key) {
        return;
    }
    crate::widgets::setting(ui, name(key), add);
}

/// `days` with `day` on or off, in the week's order.
fn with_day(days: &[String], day: &str, on: bool) -> Vec<String> {
    pocketdesk_core::local::quiet_hours::DAYS
        .iter()
        .filter(|d| {
            if d.eq_ignore_ascii_case(day) {
                on
            } else {
                days.iter().any(|x| x.eq_ignore_ascii_case(d))
            }
        })
        .map(|d| d.to_string())
        .collect()
}

/// What keeps quiet hours from holding anything, said beside them.
fn quiet_problem(config: &Config) -> Option<&'static str> {
    use pocketdesk_core::local::quiet_hours::{days_mask, parse_time};
    if !config.quiet_hours {
        return None;
    }
    if parse_time(&config.quiet_from).is_none() || parse_time(&config.quiet_to).is_none() {
        return Some(
            "Write the times as hours and minutes, such as 22:00 and 07:00. Until then nothing is held.",
        );
    }
    (days_mask(&config.quiet_days) == 0).then_some("No day is chosen, so nothing is held.")
}

/// A row's note, small and quiet.
pub(crate) fn note(ui: &mut egui::Ui, text: impl Into<String>) {
    let text = RichText::new(text.into()).small().weak();
    if ui.layout().is_vertical() {
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(NOTE_WIDTH));
            ui.label(text);
        });
    } else {
        ui.label(text);
    }
}

/// The widest a note's lines run: small text across a whole window is hard to
/// follow from one line to the next.
const NOTE_WIDTH: f32 = 520.0;

/// `[hooks]` as the text box shows it.
fn hooks_text(hooks: &std::collections::BTreeMap<String, String>) -> String {
    hooks
        .iter()
        .map(|(kind, command)| format!("{kind} = {command}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The hooks in the text box, and what is wrong with its lines.
fn parse_hooks(text: &str) -> (std::collections::BTreeMap<String, String>, Vec<String>) {
    let mut hooks = std::collections::BTreeMap::new();
    let mut problems = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((kind, command)) = line.split_once('=') else {
            problems.push(format!("\"{line}\" has no \"=\""));
            continue;
        };
        let (kind, command) = (kind.trim(), command.trim());
        if kind.is_empty() {
            problems.push(format!("\"{line}\" names no event"));
        } else if command.is_empty() {
            problems.push(format!("{kind} has no command"));
        } else if hooks
            .insert(kind.to_string(), command.to_string())
            .is_some()
        {
            problems.push(format!("{kind} is given twice"));
        }
    }
    (hooks, problems)
}

#[cfg(test)]
mod tests {
    /// J2: a row shows when every word is in its name or its key.
    /// A note's lines stay short however wide the window is.
    #[test]
    fn a_note_wraps_at_its_width_in_a_wide_window() {
        use egui_kittest::kittest::Queryable;
        let text = "One long explanation of a setting. ".repeat(12);
        let harness = egui_kittest::Harness::builder()
            .with_size([1400.0, 300.0])
            .build_ui(|ui| note(ui, text.clone()));
        let width = harness.get_by_label(&text).rect().width();
        assert!(width > 400.0 && width <= NOTE_WIDTH, "{width}");
    }

    #[test]
    fn a_search_finds_a_row_by_its_name_or_its_key() {
        use super::{matches, row_shown};
        assert!(matches("", &["anything"]), "nothing typed matches all");
        assert!(matches("LASER", &["Laser pointer from phones"]));
        assert!(matches("pointer laser", &["Laser pointer from phones"]));
        assert!(!matches("laser mouse", &["Laser pointer from phones"]));
        assert!(row_shown("laser", "laser_pointer"));
        assert!(row_shown("tcp", "control_port"), "by its name");
        assert!(row_shown("control port", "control_port"));
        assert!(row_shown("streaming_port", "streaming_port"), "by its key");
        assert!(!row_shown("laser", "control_port"));
        assert!(row_shown("", "control_port"));
        assert!(row_shown("  ", "control_port"), "only spaces is nothing");
    }

    /// P3: days stay in the week's order, and the row says what holds nothing.
    #[test]
    fn quiet_hours_days_and_problems() {
        use super::{quiet_problem, with_day};
        let days = |d: &[&str]| d.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            with_day(&days(&["fri"]), "mon", true),
            days(&["mon", "fri"])
        );
        assert_eq!(
            with_day(&days(&["mon", "fri"]), "mon", false),
            days(&["fri"])
        );
        let mut config = pocketdesk_core::local::config::Config::default();
        assert_eq!(quiet_problem(&config), None, "off: nothing to say");
        config.quiet_hours = true;
        assert_eq!(quiet_problem(&config), None);
        config.quiet_from = "10pm".into();
        assert!(quiet_problem(&config).unwrap().contains("22:00"));
        config.quiet_from = "22:00".into();
        config.quiet_days.clear();
        assert!(quiet_problem(&config).unwrap().contains("No day"));
    }

    /// J2 review: a setting drawn in another's row is found through that
    /// row, so no search opens a section with nothing in it.
    #[test]
    fn every_setting_is_found_by_its_name_in_the_row_that_draws_it() {
        use super::{SETTINGS, drawn_in, row_shown};
        for (key, name, _) in SETTINGS {
            assert!(row_shown(name, drawn_in(key)), "{key}");
            assert!(row_shown(key, drawn_in(key)), "{key}");
        }
        assert!(row_shown("broker", "home_assistant"));
        assert!(row_shown("details", "events"));
        assert!(!row_shown("broker", "events"));
    }

    /// J2 review: a search's words may fall on a row and on its section's
    /// title.
    #[test]
    fn a_search_reads_a_section_title_with_its_rows() {
        use super::{EXTRA_BROWSER, Section, extra_shown, row_shown};
        assert!(row_shown("advanced capture", "capture_backend"));
        assert!(!row_shown("advanced laser", "laser_pointer"));
        assert!(extra_shown(
            "phones browser",
            Section::Phones,
            EXTRA_BROWSER
        ));
        assert!(!extra_shown(
            "advanced browser",
            Section::Phones,
            EXTRA_BROWSER
        ));
    }

    /// J2 review: a row this system does not draw finds no section.
    #[test]
    fn a_search_finds_no_row_this_system_does_not_draw() {
        use super::{Section, section_shown};
        assert_eq!(
            section_shown("sharing grant", Section::Connection),
            cfg!(target_os = "linux")
        );
        // R4: the key is drawn on Linux too, through the portal.
        assert_eq!(
            section_shown("clipboard with a key", Section::Phones),
            cfg!(any(windows, target_os = "linux"))
        );
        assert_eq!(
            section_shown("mic plays into", Section::Phones),
            cfg!(windows)
        );
    }

    /// J2: a section shows whole by its title, with a match, or not at all.
    #[test]
    fn a_search_shows_only_the_sections_it_finds() {
        use super::{Section, row_shown, section_shown};
        assert!(section_shown("laser", Section::Phones));
        assert!(!section_shown("laser", Section::Connection));
        assert!(section_shown("", Section::Connection));
        // Its title shows all of it, every row included.
        assert!(section_shown("advanced", Section::Advanced));
        assert!(row_shown("connection", "control_port"));
        // An extra counts for its section.
        assert!(section_shown("browser", Section::Phones));
        assert!(section_shown("kde", Section::KdeConnect));
        // The wake helper phone sits with the wake rows.
        assert!(section_shown("wake helper", Section::Wake));
        assert!(!section_shown("wake helper", Section::Phones));
        for section in Section::ALL {
            assert!(!section_shown("zzzz nothing", section), "{section:?}");
        }
    }

    /// J2: the extras beside a section's rows are found by their own names
    /// or their section's title.
    #[test]
    fn a_search_finds_an_extra_by_its_name() {
        use super::{EXTRA_BROWSER, EXTRA_SEND_MENU, Section, extra_shown};
        assert!(extra_shown("browser", Section::Phones, EXTRA_BROWSER));
        assert!(!extra_shown("browser", Section::Phones, EXTRA_SEND_MENU));
        assert!(extra_shown(
            "file manager",
            Section::Phones,
            EXTRA_SEND_MENU
        ));
        assert!(extra_shown("phones", Section::Phones, EXTRA_SEND_MENU));
        assert!(extra_shown("", Section::Phones, EXTRA_BROWSER));
    }

    use super::*;
    use pocketdesk_core::local::config::Config;

    #[test]
    fn undo_keeps_a_saved_change_waiting_for_a_restart() {
        let mut form = SettingsForm::from_config(Config::default());
        form.edited.control_port = 1800;
        form.saved = form.edited.clone();
        form.edited.streaming_port = 4800;
        form.undo();
        assert_eq!(form.edited, form.saved, "the edit is undone");
        assert!(form.restart_needed(), "the saved change still waits");
        assert_eq!(
            form.running().control_port,
            Config::default().control_port,
            "the server still runs what it read"
        );
    }

    #[test]
    fn saved_settings_with_a_problem_show_the_bar_unedited() {
        let mut saved = Config::default();
        saved.streaming_port = saved.control_port;
        let form = SettingsForm::from_config(saved);
        assert!(!form.dirty());
        assert!(
            form.shows_save_bar(),
            "a hand-edited config's problem is said"
        );
        assert!(!SettingsForm::from_config(Config::default()).shows_save_bar());
    }

    #[test]
    fn hooks_are_one_event_and_command_per_line() {
        let mut form = SettingsForm::from_config(Config::default());
        form.hooks_text =
            " file_received = notify-send \"a = b\" \n\nsession_started=echo hi".into();
        form.apply_text_fields();
        assert!(form.problems().is_empty(), "{:?}", form.problems());
        assert_eq!(
            form.edited.hooks.get("file_received").map(String::as_str),
            Some("notify-send \"a = b\""),
            "the command keeps its own equals signs"
        );
        assert_eq!(form.edited.hooks.len(), 2);
        let back = SettingsForm::from_config(form.edited.clone());
        assert_eq!(parse_hooks(&back.hooks_text).0, form.edited.hooks);
        // An event this version does not know is kept, and said.
        form.hooks_text = "a_newer_event = echo".into();
        assert!(form.problems().is_empty());
        form.apply_text_fields();
        assert_eq!(
            unknown_hook_kinds(&form.edited.hooks),
            vec!["a_newer_event"]
        );
        // A hook's own report has none: said as never run.
        form.hooks_text = "hook_ran = echo".into();
        form.apply_text_fields();
        assert_eq!(unknown_hook_kinds(&form.edited.hooks), vec!["hook_ran"]);
        for bad in [
            "= x",
            "file_received",
            "file_received =",
            "link_received = a\nlink_received = b",
        ] {
            form.hooks_text = bad.into();
            assert!(
                form.problems().iter().any(|p| p.starts_with("Hooks:")),
                "{bad:?} passed"
            );
        }
    }

    /// Q2: a link rule, a words line or quiet hours that do not read keep
    /// Save off, each under its own key so its section opens.
    #[test]
    fn unread_lines_and_quiet_hours_keep_save_off() {
        let keys = |form: &SettingsForm| -> Vec<&'static str> {
            form.problems_by_key()
                .into_iter()
                .map(|(key, _)| key)
                .collect()
        };
        let mut form = SettingsForm::from_config(Config::default());
        form.link_rules_text = "youtube.com = show\nnot a rule".into();
        form.apply_text_fields();
        assert_eq!(keys(&form), vec!["link_rules"]);
        form.link_rules_text = "youtube.com = show".into();
        form.hold_words_text = "Slack:".into();
        form.apply_text_fields();
        assert_eq!(keys(&form), vec!["hold_words"]);
        form.hold_words_text = "Sale".into();
        form.apply_text_fields();
        form.edited.quiet_hours = true;
        form.edited.quiet_days.clear();
        assert_eq!(keys(&form), vec!["quiet_hours"]);
        form.edited.quiet_hours = false;
        assert!(keys(&form).is_empty());
    }

    /// O4: the lists are read one a line, the usual ones added once, and a
    /// pattern that does not read keeps Save off.
    #[test]
    fn the_never_send_lists_are_read_a_line_each_and_checked() {
        let mut form = SettingsForm::from_config(Config::default());
        add_lines(
            &mut form.never_from_text,
            pocketdesk_core::local::clip_filter::USUAL_PROGRAMS,
        );
        add_lines(
            &mut form.never_from_text,
            pocketdesk_core::local::clip_filter::USUAL_PROGRAMS,
        );
        form.never_like_text = " -----BEGIN \n\n".into();
        form.apply_text_fields();
        assert_eq!(
            form.edited.clipboard_never_from.len(),
            pocketdesk_core::local::clip_filter::USUAL_PROGRAMS.len(),
            "each once"
        );
        assert_eq!(
            form.edited.clipboard_never_like,
            vec!["-----BEGIN".to_string()]
        );
        assert!(form.problems().is_empty());
        form.never_like_text = "(unclosed".into();
        form.apply_text_fields();
        assert!(
            form.problems_by_key()
                .iter()
                .any(|(key, _)| *key == "clipboard_never_like")
        );
    }

    #[test]
    fn relays_are_read_one_per_line_or_comma_and_checked() {
        let mut form = SettingsForm::from_config(Config::default());
        form.relay_urls_text = " https://a.example.org \n\nhttp://192.0.2.1:3340, ".into();
        form.apply_text_fields();
        assert_eq!(
            form.edited.relay_urls,
            vec!["https://a.example.org", "http://192.0.2.1:3340"]
        );
        assert!(form.problems().is_empty());
        form.relay_urls_text = "relay.example.org:3340".into();
        form.apply_text_fields();
        assert!(form.problems().iter().any(|p| p.starts_with("Relay:")));
    }

    #[test]
    fn home_assistant_needs_a_broker_and_applies_without_a_restart() {
        let mut form = SettingsForm::from_config(Config::default());
        form.edited.home_assistant = true;
        assert!(
            form.problems().iter().any(|p| p.contains("Home Assistant")),
            "no broker"
        );
        form.edited.mqtt_broker = "mqtts://broker.example.org".into();
        assert!(form.problems().iter().any(|p| p.contains("TLS")));
        form.edited.mqtt_broker = "mqtt://192.0.2.5".into();
        assert!(form.problems().is_empty(), "{:?}", form.problems());
        assert!(split_changes(&Config::default(), &form.edited).1.is_empty());
    }

    #[test]
    fn video_quality_reads_as_the_phone_says_it() {
        assert_eq!(quality_label(&VideoQualityPreset::Low), "Economy");
        assert_eq!(quality_label(&VideoQualityPreset::Balanced), "Balanced");
        assert_eq!(quality_label(&VideoQualityPreset::High), "Max");
    }

    #[test]
    fn every_setting_has_one_place_on_the_page() {
        for key in Config::KNOWN_KEYS {
            let rows = SETTINGS.iter().filter(|(k, _, _)| k == key).count();
            assert_eq!(rows, 1, "{key} is in {rows} rows");
        }
        assert_eq!(SETTINGS.len(), Config::KNOWN_KEYS.len(), "a row for no key");
        for section in Section::ALL {
            assert!(
                SETTINGS.iter().any(|(_, _, s)| *s == section),
                "{section:?} is empty"
            );
        }
    }

    /// The shared keyboard and mouse has a section of its own, right after
    /// the other computers', with its seven settings; Windows and Linux draw
    /// them all but the files dragged across, which only Windows drives.
    #[test]
    fn the_keyboard_and_mouse_section_holds_its_seven_settings() {
        assert_eq!(Section::SharedInput.title(), "Keyboard and mouse");
        assert!(!Section::SharedInput.summary().is_empty());
        assert!(!Section::SharedInput.opens(), "closed until looked for");
        let place = |wanted| Section::ALL.iter().position(|s| *s == wanted).unwrap();
        assert_eq!(
            place(Section::SharedInput),
            place(Section::Computers) + 1,
            "after the other computers'"
        );
        let rows: Vec<(&str, &str)> = SETTINGS
            .iter()
            .filter(|(_, _, s)| *s == Section::SharedInput)
            .map(|(key, name, _)| (*key, *name))
            .collect();
        assert_eq!(
            rows,
            [
                ("shared_input", "Share my keyboard and mouse"),
                ("shared_input_drive", "Carry this pointer to the others"),
                ("shared_input_hotkey", "Switch computer with a key"),
                ("shared_input_game_lock", "Stay here while a game runs"),
                ("shared_input_lock_programs", "Stay here for these programs"),
                ("shared_input_clipboard", "Clipboard follows the mouse"),
                ("shared_input_files", "Drag files across the edge"),
                ("shared_input_sound", "Hear the computer you're driving"),
                ("shared_input_low_latency", "Keep the connection quick"),
            ]
        );
        for (key, _) in rows
            .iter()
            .filter(|(key, _)| !["shared_input_files", "shared_input_sound"].contains(key))
        {
            assert_eq!(
                drawn_here(key),
                cfg!(any(windows, target_os = "linux")),
                "{key}"
            );
        }
        assert_eq!(drawn_here("shared_input_files"), cfg!(windows));
        assert_eq!(drawn_here("shared_input_sound"), cfg!(windows));
        // Windows' timer is named only on Windows (BK10 review M8).
        assert_eq!(quick_note().contains("Windows' timer"), cfg!(windows));
        assert!(quick_note().contains("byte every 50 ms"));
    }

    /// The Bluetooth fallback is beside "Files over the internet", applies
    /// at once (the server's listener reads it every second), is drawn
    /// everywhere, and says how the road stands while a server says.
    #[test]
    fn the_bluetooth_fallback_applies_at_once_and_says_how_it_stands() {
        let key = "bluetooth_fallback";
        assert!(SETTINGS.iter().any(|(k, n, s)| *k == key
            && *n == "Keep working over Bluetooth when Wi-Fi drops"
            && *s == Section::Connection));
        assert!(applies_live(key));
        assert!(drawn_here(key));
        assert!(row_shown("bluetooth", key));
        assert!(row_shown("wi-fi drops", key));
        assert_eq!(
            bluetooth_line(Some(RoadState::Listening)).as_deref(),
            Some("Bluetooth: listening")
        );
        assert_eq!(
            bluetooth_line(Some(RoadState::NoRadio)).as_deref(),
            Some("Bluetooth: no radio")
        );
        assert_eq!(
            bluetooth_line(Some(RoadState::Off)).as_deref(),
            Some("Bluetooth: off")
        );
        assert_eq!(
            bluetooth_line(Some(RoadState::Unsupported)),
            None,
            "the note says it is not supported here"
        );
        assert_eq!(bluetooth_line(None), None, "no server, nothing said");
    }

    /// A save reads the Bluetooth road again at once, not up to 2 s on.
    #[test]
    fn a_save_reads_the_bluetooth_road_again() {
        let dir = std::env::temp_dir().join(format!("pd-settings-bt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut form = SettingsForm::from_config(Config::default());
        form.bluetooth = Some((std::time::Instant::now(), Some(RoadState::Listening)));
        form.edited.bluetooth_fallback = false;
        form.save_to(&dir.join("config.toml")).unwrap();
        assert!(form.bluetooth.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Item 4: the version hints are with the phones, apply at once and
    /// are drawn everywhere.
    #[test]
    fn the_version_hints_are_with_the_phones() {
        let key = "version_hints";
        assert!(SETTINGS.iter().any(|(k, n, s)| *k == key
            && *n == "Tell me when my devices run different versions"
            && *s == Section::Phones));
        assert!(applies_live(key));
        assert!(drawn_here(key));
    }

    /// PC6: letting the other computers wake this one is with them, and
    /// waits for a restart: the links are told as they come up.
    #[test]
    fn letting_computers_wake_this_one_is_with_the_computers() {
        let key = "computer_wake_facts";
        assert!(SETTINGS.iter().any(|(k, n, s)| *k == key
            && *n == "Let my computers wake this one"
            && *s == Section::Computers));
        assert!(!applies_live(key));
        assert!(drawn_here(key));
    }

    /// Window handoff 1d: showing pictures without waiting for the display is
    /// with the computers, and the app reads it as it starts.
    #[test]
    fn showing_pictures_without_waiting_for_the_display_waits_for_a_restart() {
        let key = "display_no_vsync";
        assert!(SETTINGS.iter().any(|(k, n, s)| *k == key
            && *n == "Show pictures without waiting for the display"
            && *s == Section::Computers));
        assert!(!applies_live(key));
        assert!(drawn_here(key));
    }

    /// BK7: a computer's window's quality and view-only start are with the
    /// other computers, apply as the next window opens, and name the
    /// phone's presets.
    #[test]
    fn a_computers_window_settings_are_with_the_computers() {
        for key in [
            "borrowed_window_follows_size",
            "computer_view_quality",
            "computer_view_only",
            "computer_view_stats",
            "computer_view_clipboard",
            "computer_view_grab_keys",
            "computer_view_hw_decode",
            "computer_view_hevc",
            "computer_view_no_idle_repeats",
            "computer_view_local_cursor",
            "computer_view_lock_on_close",
            "computer_view_fit",
            "computer_view_scancodes",
            "smooth_scrolling",
            "computer_view_mic_device",
        ] {
            assert!(
                SETTINGS
                    .iter()
                    .any(|(k, _, s)| *k == key && *s == Section::Computers),
                "{key}"
            );
            assert!(applies_live(key), "{key}");
            // PC4: the keyboard grab is Windows' alone.
            let here = key != "computer_view_grab_keys" || cfg!(windows);
            assert_eq!(drawn_here(key), here, "{key}");
        }
        assert_eq!(computer_quality_label("auto"), "Auto");
        assert_eq!(computer_quality_label("quality"), "Best");
        assert_eq!(computer_quality_label("economy"), "Economy");
        assert_eq!(computer_quality_label("odd"), "Auto");
    }

    /// Everything but the key is read again by the running server; the key
    /// is read at start, so changing it asks for a restart.
    #[test]
    fn the_keyboard_and_mouse_settings_apply_at_once_but_the_key() {
        for key in [
            "shared_input",
            "shared_input_drive",
            "shared_input_game_lock",
            "shared_input_lock_programs",
            "shared_input_clipboard",
            "shared_input_files",
            "shared_input_sound",
            "shared_input_low_latency",
        ] {
            assert!(applies_live(key), "{key}");
        }
        assert!(!applies_live("shared_input_hotkey"));
        let saved = Config::default();
        let mut edited = saved.clone();
        edited.shared_input = true;
        edited.shared_input_hotkey = "ctrl+alt+left".into();
        edited.shared_input_lock_programs = vec!["gimp".into()];
        let (now, later) = split_changes(&saved, &edited);
        assert_eq!(
            now,
            [
                "Share my keyboard and mouse",
                "Stay here for these programs"
            ]
        );
        assert_eq!(later, ["Switch computer with a key"]);
    }

    /// The programs that keep the pointer are one a line in their box, blank
    /// lines and spaces left out.
    #[test]
    fn the_programs_that_keep_the_pointer_are_one_a_line() {
        let config = Config {
            shared_input_lock_programs: vec!["Blender.exe".into(), "gimp".into()],
            ..Config::default()
        };
        let mut form = SettingsForm::from_config(config);
        assert_eq!(form.lock_programs_text, "Blender.exe\ngimp");
        assert!(!form.dirty());
        form.lock_programs_text = " Blender.exe \n\n krita \n".into();
        form.apply_text_fields();
        assert_eq!(
            form.edited.shared_input_lock_programs,
            ["Blender.exe", "krita"]
        );
        assert!(form.dirty());
        form.undo();
        assert_eq!(form.lock_programs_text, "Blender.exe\ngimp");
    }

    #[test]
    fn the_save_bar_says_what_applies_now_and_what_after_a_restart() {
        let saved = Config::default();
        let mut edited = saved.clone();
        edited.internet_files = !saved.internet_files;
        edited.events = !saved.events;
        edited.control_port = 1800;
        edited.clipboard_push = !saved.clipboard_push;
        let (now, later) = split_changes(&saved, &edited);
        assert_eq!(now, ["Files over the internet", "Event log"]);
        assert_eq!(later, ["Control port (TCP)", "Clipboard to phones"]);
    }

    #[test]
    fn files_over_the_internet_apply_without_a_restart() {
        let dir = std::env::temp_dir().join(format!("pd-settings-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut form = SettingsForm::from_config(Config::default());
        form.edited.internet_files = !form.edited.internet_files;
        form.save_to(&path).unwrap();
        assert!(
            !form.restart_needed(),
            "the server reads it at each transfer"
        );
        form.edited.lan_discovery = !form.edited.lan_discovery;
        form.save_to(&path).unwrap();
        assert!(form.restart_needed());
        assert_eq!(form.restart_names(), ["Visible on this network"]);
        // Saved back to what the server runs: nothing waits any more.
        form.edited.lan_discovery = !form.edited.lan_discovery;
        form.save_to(&path).unwrap();
        assert!(!form.restart_needed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_internet_path_waits_for_a_restart() {
        let dir = std::env::temp_dir().join(format!("pd-settings-internet-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut form = SettingsForm::from_config(Config::default());
        form.edited.internet_path = false;
        form.save_to(&path).unwrap();
        assert!(form.restart_needed(), "the server binds it at start");
        assert_eq!(form.restart_names(), ["Reachable from the internet"]);
        assert!(!Config::load_from(&path).unwrap().internet_path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// I3: Save writes what the form changed, never back what it read.
    #[test]
    fn save_keeps_a_hand_edit_made_while_the_app_ran() {
        let dir = std::env::temp_dir().join(format!("pd-settings-hand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "streaming_port = 4716\n").unwrap();
        let mut form = SettingsForm::from_config(Config::load_from(&path).unwrap());
        std::fs::write(&path, "streaming_port = 5000\n").unwrap();
        form.edited.lan_discovery = !form.edited.lan_discovery;
        form.save_to(&path).unwrap();
        let now = Config::load_from(&path).unwrap();
        assert_eq!(now.streaming_port, 5000, "the hand edit stays");
        assert_eq!(now.lan_discovery, form.edited.lan_discovery);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_problem_opens_its_section() {
        let mut form = SettingsForm::from_config(Config::default());
        assert!(!form.section_has_problem(Section::Connection));
        form.edited.control_port = 80;
        assert!(form.section_has_problem(Section::Connection));
        assert!(!form.section_has_problem(Section::Advanced));
    }

    #[test]
    fn an_untouched_form_is_clean_and_valid() {
        let form = SettingsForm::from_config(Config::default());
        assert!(!form.dirty());
        assert_eq!(form.problems(), Vec::<String>::new());
    }

    #[test]
    fn ports_must_be_unprivileged_and_distinct() {
        let mut form = SettingsForm::from_config(Config::default());
        form.edited.control_port = 80;
        form.edited.streaming_port = 80;
        let problems = form.problems();
        assert!(form.dirty());
        assert!(problems.iter().any(|p| p.contains("1024")), "{problems:?}");
        assert!(
            problems.iter().any(|p| p.contains("different")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_deck_button_changes_kind_keeping_what_was_typed() {
        let mut button = DeckButton {
            label: "Site".into(),
            keys: Some("https://example.org/".into()),
            ..Default::default()
        };
        assert_eq!(deck_kind(&button), "keys");
        set_deck_kind(&mut button, "link");
        assert_eq!(deck_kind(&button), "link");
        assert_eq!(button.link.as_deref(), Some("https://example.org/"));
        assert!(button.keys.is_none(), "one action at a time");
        set_deck_kind(&mut button, "media");
        assert_eq!(button.media.as_deref(), Some("playPause"));
        deck_value_mut(&mut button).replace_range(.., "next");
        assert_eq!(button.media.as_deref(), Some("next"));
        let mut save = DeckButton {
            label: "Save".into(),
            keys: Some("ctrl+s".into()),
            ..Default::default()
        };
        set_deck_kind(&mut save, "steps");
        assert_eq!(save.steps.as_deref(), Some("keys ctrl+s"));
        assert!(save.action().is_ok());
        save.steps = Some("keys ctrl+s\nwait 1".into());
        set_deck_kind(&mut save, "text");
        assert_eq!(save.text.as_deref(), Some("keys ctrl+s"), "one line");
    }

    #[test]
    fn a_renamed_page_keeps_its_buttons_and_takes_no_other_pages() {
        let page = |name: &str| DeckPage {
            name: name.into(),
            app: "code".into(),
        };
        let on = |page: &str| DeckButton {
            page: Some(page.into()),
            ..Default::default()
        };
        let mut buttons = vec![on("Code"), on("Web"), DeckButton::default()];
        let names = ["Code".to_string(), "Web".to_string()];
        let typed = page_buttons(&buttons, &names, 0);
        // Cleared first, then typed through the other page's name.
        for name in ["", "W", "Web", "Web 2"] {
            follow_page_name(&mut buttons, &typed, name);
        }
        assert_eq!(buttons[0].page.as_deref(), Some("Web 2"));
        assert_eq!(buttons[1].page.as_deref(), Some("Web"));
        assert_eq!(buttons[2].page, None);
        // Spaces around a name typed into config.toml do not count.
        assert_eq!(page_buttons(&[on(" Web ")], &names, 1), vec![0]);
        // A second page of the same name has no buttons of its own.
        let twice = ["Web".to_string(), "Web".to_string()];
        assert!(page_buttons(&buttons, &twice, 1).is_empty());
        let many: Vec<_> = (0..=DECK_MAX_PAGES).map(|i| page(&i.to_string())).collect();
        assert_eq!(deck_page_problems(&many).len(), 1);
        assert!(deck_page_problems(&many[1..]).is_empty());
        let problems = deck_page_problems(&[page("Web"), page("Web"), DeckPage::default()]);
        assert_eq!(problems.len(), 2);
        assert!(problems[0].contains("\"Web\"") && problems[1].contains("page 3"));
    }

    #[test]
    fn deck_problems_name_the_button() {
        let good = DeckButton {
            label: "Copy".into(),
            keys: Some("ctrl+c".into()),
            ..Default::default()
        };
        let bad = DeckButton {
            label: "Oops".into(),
            keys: Some("ctrl+banana".into()),
            ..Default::default()
        };
        let unnamed = DeckButton {
            keys: Some("a".into()),
            ..Default::default()
        };
        assert!(deck_problems(std::slice::from_ref(&good)).is_empty());
        let problems = deck_problems(&[good, bad, unnamed]);
        assert_eq!(problems.len(), 2);
        assert!(problems[0].contains("Oops") && problems[0].contains("banana"));
        assert!(problems[1].contains("button 3"));
    }

    #[test]
    fn tasks_need_a_name_of_their_own_and_a_command() {
        let task = |name: &str, command: &str| TaskSpec {
            name: name.into(),
            command: command.into(),
            ask: true,
            deadline_secs: 60,
        };
        let mut form = SettingsForm::from_config(Config::default());
        form.edited.tasks = vec![task("Back up", "backup.sh"), task("Build", "make")];
        assert!(form.problems().is_empty());
        form.edited.tasks.push(task("Back up", "other.sh"));
        assert!(form.problems().iter().any(|p| p.contains("two are named")));
        form.edited.tasks = vec![task("", "x"), task("Empty", " ")];
        let problems = form.problems();
        assert!(
            problems.iter().any(|p| p.contains("needs a name")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("has no command")),
            "{problems:?}"
        );
    }

    #[test]
    fn the_event_settings_apply_without_a_restart() {
        let dir = std::env::temp_dir().join(format!("pd-settings-ev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut form = SettingsForm::from_config(Config::default());
        form.hooks_text = "file_received = echo".into();
        form.edited.events_detail = EventsDetail::Full;
        form.save_to(&path).unwrap();
        assert!(!form.restart_needed(), "events apply at the next event");
        form.edited.allow_hevc = true;
        form.save_to(&path).unwrap();
        assert!(form.restart_needed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_writes_the_edit_and_marks_a_restart_needed() {
        let dir = std::env::temp_dir().join(format!("pd-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut form = SettingsForm::from_config(Config::default());
        form.edited.allow_hevc = true;
        form.edited.kdeconnect_compat = false;
        form.save_to(&path).unwrap();
        assert!(!form.dirty() && form.restart_needed());
        assert!(
            form.running().kdeconnect_compat,
            "the running server read it before the save"
        );
        form.restarted();
        assert!(!form.running().kdeconnect_compat && !form.restart_needed());
        form.edited.kdeconnect_compat = true;
        assert!(Config::load_from(&path).unwrap().allow_hevc);
        form.edited.control_port = 1;
        assert!(form.save_to(&path).is_err(), "an invalid form is not saved");
        assert!(!Config::load_from(&path).unwrap().control_port.eq(&1));
    }

    #[test]
    fn the_hand_back_time_is_3_to_120_seconds() {
        let mut form = SettingsForm::from_config(Config::default());
        form.edited.input_idle_secs = 2;
        assert!(form.problems().iter().any(|p| p.contains("3 to 120")));
        form.edited.input_idle_secs = 120;
        assert!(form.problems().is_empty());
    }

    #[test]
    fn the_outside_wake_port_must_not_be_the_streaming_port() {
        let mut form = SettingsForm::from_config(Config::default());
        form.edited.wake_port = 40009;
        assert!(form.problems().is_empty());
        form.edited.wake_port = form.edited.streaming_port;
        assert!(
            form.problems().iter().any(|p| p.contains("wake port")),
            "{:?}",
            form.problems()
        );
    }

    /// PC10: a blank microphone for computer windows is the system's.
    #[test]
    fn a_blank_window_mic_means_the_default() {
        let mut form = SettingsForm::from_config(Config::default());
        assert_eq!(form.view_mic_text, "");
        form.view_mic_text = "  ".into();
        form.apply_text_fields();
        assert_eq!(form.edited.computer_view_mic_device, None);
        form.view_mic_text = " Headset ".into();
        form.apply_text_fields();
        assert_eq!(
            form.edited.computer_view_mic_device.as_deref(),
            Some("Headset")
        );
        assert!(view_mic_note().contains("Send my mic"));
    }

    #[test]
    fn a_blank_mic_device_means_the_default() {
        let mut form = SettingsForm::from_config(Config::default());
        form.mic_device_text = "   ".into();
        form.apply_text_fields();
        assert_eq!(form.edited.mic_relay_device, None);
        form.mic_device_text = " CABLE-A Input ".into();
        form.apply_text_fields();
        assert_eq!(
            form.edited.mic_relay_device.as_deref(),
            Some("CABLE-A Input")
        );
    }

    /// M9: a phone command's problems name it.
    #[test]
    fn phone_command_problems_name_the_command() {
        let good = PhoneCommandSpec {
            label: "Lights".into(),
            phone: "phone".into(),
            name: "lights".into(),
            text: String::new(),
        };
        assert!(super::command_problems(std::slice::from_ref(&good)).is_empty());
        let unnamed = PhoneCommandSpec {
            name: String::new(),
            ..good.clone()
        };
        let no_phone = PhoneCommandSpec {
            phone: String::new(),
            label: String::new(),
            ..good
        };
        let problems = super::command_problems(&[unnamed, no_phone]);
        assert!(problems[0].contains("\"Lights\"") && problems[0].contains("name"));
        assert!(problems[1].contains("command 2"));
    }
}
