//! The server's `config.toml`: load, and save without losing what is there.
//!
//! The server reads it once at startup; the desktop app edits it. A save
//! touches only the keys whose values changed, through `toml_edit`, so a
//! person's comments and keys this version does not know survive, and saving
//! an unchanged config rewrites nothing.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::paths;
use crate::DEFAULT_CONTROL_PORT;
use crate::streaming::client::DEFAULT_STREAMING_PORT;
use crate::streaming::{CaptureBackend, VideoQualityPreset};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_control_port")]
    pub control_port: u16,
    #[serde(default = "default_streaming_port")]
    pub streaming_port: u16,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    #[serde(default)]
    pub video_quality: VideoQualityPreset,
    /// Require PIN pairing on the control channel before plugin packets are
    /// dispatched (R3 Tier-2 #11b). Set false in config.toml for open-LAN use.
    #[serde(default = "default_pairing_required")]
    pub pairing_required: bool,
    /// Allow H.265/HEVC when a connecting client declares it can decode it
    /// (R4 C1). Off by default: sessions stay H.264. Turning this on assumes
    /// the box has a working HEVC encoder (libx265 or a HW hevc path) — if
    /// opening it fails at runtime the session still falls back (C2).
    #[serde(default)]
    pub allow_hevc: bool,
    /// Let a slow link lower a session's frame rate (60, 30, 15) so each
    /// frame keeps enough bits to stay readable (R6f). On by default; a
    /// phone's "Full quality" turns it off for its session.
    #[serde(default = "default_true")]
    pub slow_link_frame_rate: bool,
    /// Smooth keyframes: no whole keyframe every two seconds, which is a
    /// hitch in the picture's timing each time (it is several times the size
    /// of any other frame). An encoder that can (libx264, NVENC) spreads it
    /// over the stream instead, the rest send one every ten seconds, and a
    /// viewer that loses a frame still gets a whole one at once. On by
    /// default; off, every encoder sends a whole keyframe every two seconds
    /// as it did before (`streaming::keyframes`). The server reads it at its
    /// start.
    #[serde(default = "default_true")]
    pub smooth_keyframes: bool,
    /// Copy the screen through memory, as every capture did before the
    /// zero-copy capture: on a wlroots desktop, and on GNOME and KDE through
    /// PipeWire, with VA-API the compositor renders into buffers on the
    /// graphics card and the encoder reads them there, with no copy and no
    /// upload. Turn this on to go back to the copy, if that picture ever
    /// misbehaves on a card or driver
    /// (`POCKETDESK_CAPTURE_COPY=1` does the same for one run). Off by
    /// default. The server reads it at its start.
    #[serde(default)]
    pub capture_copy: bool,
    /// Run NVIDIA's encoder through `ffmpeg.exe` on Windows, as every release
    /// up to 0.9.2 did, not inside the server (BG8): a way back if the one
    /// inside ever misbehaves with a driver. Off by default. The server reads
    /// it at its start.
    #[serde(default)]
    pub nvenc_through_ffmpeg: bool,
    /// Draw a phone's laser dot (G4): the air mouse in Remote moves a red
    /// dot on the screen instead of the pointer. On by default; drawn on
    /// Windows and on wlroots compositors (N10).
    #[serde(default = "default_true")]
    pub laser_pointer: bool,
    /// Show what a phone draws over the screen in its session: lines and
    /// arrows, for a talk or to show someone something. On by default;
    /// shown on Windows and on Wayland desktops with the layer shell.
    #[serde(default = "default_true")]
    pub draw_on_screen: bool,
    /// Move files with a phone linked by the internet road (2c), on a
    /// stream of its own control connection. On by default: it shows relays
    /// nothing a session there does not (sizes and timing, never content).
    #[serde(default = "default_true")]
    pub internet_files: bool,
    /// Keep working over Bluetooth when neither the home nor the internet
    /// road reaches this computer: it listens for a bonded phone on an
    /// RFCOMM service while the radio is on. On by default; the system's
    /// bond and Pocketdesk's pairing still decide who gets in.
    #[serde(default = "default_true")]
    pub bluetooth_fallback: bool,
    /// Received files keep the date they were last changed where they came
    /// from, and sent files carry theirs (K1). On by default.
    #[serde(default = "default_true")]
    pub keep_file_dates: bool,
    /// A file sent to a phone or computer that is away waits, up to a week,
    /// and goes when it connects; off, only one connected can be chosen. On
    /// by default: a file waits only where the owner chose a device shown
    /// as away.
    #[serde(default = "default_true")]
    pub send_later: bool,
    /// The phone's Files opens with the files last worked with here, as the
    /// system lists them, of those it may browse to. On by default: it shows
    /// nothing the phone could not already open.
    #[serde(default = "default_true")]
    pub recent_files: bool,
    /// A phone that may browse the home folder may look for a file in it by
    /// name. On by default: it finds nothing the phone could not already open.
    #[serde(default = "default_true")]
    pub find_files: bool,
    /// A phone allowed to run commands may open a terminal here: a shell of
    /// the owner's, on the phone's screen. Off by default.
    #[serde(default)]
    pub phone_terminal: bool,
    /// "Link for a browser" on the Files page: files given to, and taken
    /// from, any browser on the home network at a one-time address. On by
    /// default: nothing listens until the owner makes one.
    #[serde(default = "default_true")]
    pub browser_link: bool,
    /// How many minutes such a link lasts.
    #[serde(default = "default_browser_link_minutes")]
    pub browser_link_minutes: u32,
    /// Files taken from phones and computers nearby that share with Google's
    /// Quick Share, each offer asked about here; this computer shows by name
    /// on the home network meanwhile.
    #[serde(default)]
    pub quick_share: bool,
    /// A phone allowed to use the keyboard sees the slideshow running here
    /// (its slide, notes and next slide) and moves it. Off by default: it
    /// reads the document's notes.
    #[serde(default)]
    pub presenter_view: bool,
    /// Capture backend selection (R4 B3). `"auto"` (default) detects the
    /// display server and falls back (screencopy → portal on Wayland, X11 on
    /// bare X11). `"screencopy"`, `"portal"` or `"x11"` pins the pipeline —
    /// useful to force the portal when screencopy misbehaves, or to stay on
    /// XWayland capture.
    #[serde(default)]
    pub capture_backend: CaptureBackend,
    /// Windows only: the playback device the phone's mic is played into, by
    /// (part of) its name. Default "CABLE Input" — a stock VB-CABLE install.
    /// Apps then record from the cable's other end ("CABLE Output").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mic_relay_device: Option<String>,
    /// Announce this computer on the local network over mDNS, so phones on
    /// the same network list it (roadmap F6). Read at server start.
    #[serde(default = "default_lan_discovery")]
    pub lan_discovery: bool,
    /// GNOME and KDE (N8): keep the screen-sharing portal's grant until the
    /// owner revokes it, so later sessions start with no one at the desk.
    /// Off, the portal asks at every session.
    #[serde(default)]
    pub remember_screen_grant: bool,
    /// GNOME only ("Unattended on GNOME"): start the screen and input
    /// through mutter's own D-Bus API, which asks no one at the desk, instead
    /// of the screen-sharing portal's dialog. Off by default: any program
    /// running as you can make the same calls (SECURITY.md). If mutter's
    /// D-Bus is missing or refuses, the portal is used. Read at each session.
    #[serde(default)]
    pub gnome_unattended: bool,
    /// Offer a direct link: the Pair page's "Make a direct link" makes this
    /// computer's own Wi-Fi for one phone, for where no shared network
    /// works (a train, a café with client isolation). On by default; the
    /// owner starts each link, and it turns itself off. Off, the button is
    /// not shown and the server refuses to make one. Read at each ask.
    #[serde(default = "default_true")]
    pub direct_link: bool,
    /// The band a direct link uses: `"auto"` (2.4 GHz, which every phone
    /// can join), `"2.4"` or `"5"`. A card that keeps one channel for both
    /// connections follows its own connection's band instead.
    #[serde(default = "default_direct_link_band")]
    pub direct_link_band: String,
    /// Minutes with no phone using a direct link before it turns itself off,
    /// 1 to 120.
    #[serde(default = "default_direct_link_idle_minutes")]
    pub direct_link_idle_minutes: u32,
    /// Reachable from the internet (the WAN endpoint): phones away from home
    /// and your other computers connect through a relay, and this computer
    /// keeps a record on the Mainline DHT (`dht_publish`). Off, no relay or
    /// DHT is contacted and no router port is mapped: phones reach this
    /// computer on the same network or through Tailscale only, and your
    /// other computers do not link with it (their link rides this road).
    /// Read at server start.
    #[serde(default = "default_true")]
    pub internet_path: bool,
    /// Your own relays for phones away from home (`pocketdesk relay`), as
    /// URLs (`https://relay.example.org`, or `http://<address>:3340`). Empty
    /// uses n0's public relays. Read at server start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relay_urls: Vec<String>,
    /// What this computer publishes on the Mainline DHT under its WAN id, so
    /// a phone away from home finds it after its relay or address changed
    /// (roadmap N3). Read at server start.
    #[serde(default)]
    pub dht_publish: DhtPublish,
    /// Show the phones' own notifications here, when a phone shares them
    /// (roadmap N5a). Each phone's Notifications permission still applies.
    #[serde(default = "default_true")]
    pub phone_notifications: bool,
    /// The most notifications shown from one phone in a minute.
    #[serde(default = "default_notifications_per_minute")]
    pub notifications_per_minute: u32,
    /// A phone notification that can be answered shows its buttons and a
    /// reply box here (N3); off, it is plain and the Notifications page
    /// still answers.
    #[serde(default = "default_true")]
    pub toast_answers: bool,
    /// A phone notification closed here (its toast's ✕, the Notifications
    /// page's Clear, a Linux notification closed) is cleared on the phone
    /// too (L1). On by default.
    #[serde(default = "default_true")]
    pub clear_on_phone: bool,
    /// A phone notification shows its app's icon and, when the phone sends
    /// one, its picture (K3); off, none is kept or shown. On by default.
    #[serde(default = "default_true")]
    pub notification_pictures: bool,
    /// A phone's ongoing updates (progress, timers) show as one card that
    /// updates in place (N4). On by default; the phone sends them only
    /// with its own switch on.
    #[serde(default = "default_true")]
    pub phone_live_updates: bool,
    /// Where received files land (C2): an absolute folder, or empty for
    /// Downloads. A folder that is gone falls back to Downloads.
    #[serde(default)]
    pub downloads_folder: String,
    /// Phones may keep folders on this computer (the phone's "Folders kept
    /// on my computer"): only an owner phone, into `kept_folders_root`. On
    /// by default; each phone folder is still the owner's own pick.
    #[serde(default = "default_true")]
    pub kept_folders: bool,
    /// Where phones' kept folders land, one folder per phone and per kept
    /// folder: an absolute folder, or empty for `Documents/Pocketdesk
    /// phones`.
    #[serde(default)]
    pub kept_folders_root: String,
    /// The most all kept folders may hold, in GiB; 0 for no limit. A file
    /// that would pass it is refused, and the Files page says so.
    #[serde(default = "default_kept_folders_cap_gb")]
    pub kept_folders_cap_gb: u32,
    /// A phone that mirrors deletions may delete, from its kept folder
    /// here, the files it deleted. Off by default: nothing is ever deleted
    /// here unless this and the phone's own switch are both on.
    #[serde(default)]
    pub kept_folders_allow_delete: bool,

    /// Whether a phone may keep a folder the same on both sides: files
    /// changed here in that kept folder then go to the phone too. On by
    /// default: each folder is chosen for it on the phone.
    #[serde(default = "default_true")]
    pub kept_folders_both_ways: bool,
    /// The window showing a phone's screen controls the phone, when the
    /// phone allows it (C8); off, the window only shows.
    #[serde(default = "default_true")]
    pub cast_control: bool,
    /// The Phone apps page in the desktop app's list (Apps part 1): a
    /// phone's apps, to open one there. Off, the page is not listed; the
    /// phone's own switch still decides whether it may be asked.
    #[serde(default = "default_true")]
    pub phone_apps_page: bool,
    /// The right-click menu on a phone app to pin it to Start (Windows) or
    /// the applications menu (Linux) (Apps part 2). Off, the page offers
    /// no pin; shortcuts already pinned keep working.
    #[serde(default = "default_true")]
    pub phone_apps_pin: bool,
    /// A file dropped on a phone's screen window is also shared into the app
    /// in front on the phone, when that app takes it (Apps part 2). Off, a
    /// dropped file is only sent. The phone's own switch ("Let the computer
    /// open my apps", off by default) decides whether it ever is.
    #[serde(default = "default_true")]
    pub phone_drop_share: bool,
    /// Open a phone's app in a window of its own, several at once, when the
    /// phone says it can (Phone apps tier 2: the phone's "Separate windows
    /// (Shizuku)", off by default there and shown only with Shizuku
    /// running). Off, or with a phone that does not offer it, an app opens
    /// on the phone's own screen as before.
    #[serde(default = "default_true")]
    pub phone_app_windows: bool,
    /// Keys to taps (needs Phone apps tier 2's windows): a phone app's window
    /// can be played from this computer's keyboard and mouse, with a keymap
    /// of the owner's own drawn per app. Off by default: it sends several
    /// fingers at once to a phone, and some online games flag injected input.
    #[serde(default)]
    pub phone_app_keymaps: bool,
    /// Linux, with NetworkManager: after "Use my phone's hotspot" asks a
    /// phone to turn its hotspot on, join the Wi-Fi network of this name, but
    /// only if it is one already saved here (its password stays in
    /// NetworkManager; Pocketdesk never stores or sees it). Empty (the
    /// default): only tell the owner to connect.
    #[serde(default)]
    pub phone_hotspot_network: String,
    /// Offer phones as this computer's camera (F6, Linux and Windows 11): a
    /// phone with the Webcam permission, asked from here, is a camera apps
    /// can open, PipeWire's or Windows'. Off by default: a camera from afar.
    #[serde(default)]
    pub phone_camera: bool,
    /// The phone's camera asked for: `back` or `front`.
    #[serde(default = "default_phone_camera_lens")]
    pub phone_camera_lens: String,
    /// The camera's picture height: 720 or 1080.
    #[serde(default = "default_phone_camera_height")]
    pub phone_camera_height: u32,
    /// The camera's frames a second: 15, 24 or 30.
    #[serde(default = "default_phone_camera_fps")]
    pub phone_camera_fps: u32,
    /// Give this computer's apps the location of a phone, through GeoClue
    /// (Linux): an NMEA source on this computer's own addresses, announced
    /// as `_nmea-0183._tcp` for GeoClue to find. The phone is asked for one
    /// fix when an app wants a place, at most every ten minutes, and only
    /// with its own "Give my computer my location" on. Off by default.
    #[serde(default)]
    pub phone_location: bool,
    /// How close the place is given: `city` (about a kilometre; the
    /// default) or `exact`, which the phone must also allow.
    #[serde(default = "default_phone_location_precision")]
    pub phone_location_precision: String,
    /// The phone asked, by device id; empty is any linked phone of the owner's.
    #[serde(default)]
    pub phone_location_phone: String,
    /// On Linux, the phone's gamepad is a game controller (T7) where uinput
    /// may be used; off, or where it may not, it types keys and moves the
    /// mouse as before.
    #[serde(default = "default_true")]
    pub gamepad_controller: bool,
    /// A notification for each text a phone forwards (roadmap N5b).
    #[serde(default = "default_true")]
    pub sms_notify: bool,
    /// How many texts the Messages history keeps.
    #[serde(default = "default_sms_keep")]
    pub sms_keep: u32,
    /// Keep the contact names phones send with their texts (T8e).
    #[serde(default = "default_true")]
    pub sms_names: bool,
    /// Open a link a phone hands over in the default browser (roadmap T8a);
    /// off, it is shown as a notification instead.
    #[serde(default = "default_true")]
    pub open_links: bool,
    /// Links by site (P8): `site = browser | show | <program>`, one a line.
    #[serde(default)]
    pub link_rules: Vec<String>,
    /// Answer a paired phone's ask for this computer's state: CPU, memory,
    /// disks, battery, uptime (F2).
    #[serde(default = "default_true")]
    pub share_state: bool,
    /// Tell a phone with Power which of the user's programs use the most of
    /// this computer, and end the one it picks.
    #[serde(default)]
    pub end_programs: bool,
    /// Tell a phone with Power how bright this computer's screens are, and
    /// change one.
    #[serde(default = "default_true")]
    pub phone_brightness: bool,
    /// Tell a phone with Input the programs of this computer's menu, and open
    /// one: what it could do with the pointer in a session.
    #[serde(default = "default_true")]
    pub open_programs: bool,
    /// Tell a phone with Input the windows open on this computer, and bring
    /// one to the front, minimize it or ask it to close, with no session.
    #[serde(default = "default_true")]
    pub open_windows: bool,
    /// Type the barcodes and QR codes a phone with Input scans where the
    /// cursor is, with no session.
    #[serde(default = "default_true")]
    pub type_codes: bool,
    /// Type the texts saved on a phone with Input where the cursor is, with no
    /// session.
    #[serde(default = "default_true")]
    pub type_saved_texts: bool,
    /// Offer this computer's printers to a phone with Files, in its own
    /// print dialog, and print what it sends.
    #[serde(default = "default_true")]
    pub phone_printing: bool,
    /// Let a phone with Input add a screen of its own shape (T10j; Sway and Hyprland).
    #[serde(default = "default_true")]
    pub virtual_screens: bool,
    /// Let the owner's other computers (paired both ways, with Input) borrow
    /// this computer's windows: the window moves to a hidden screen of its
    /// own size here, is streamed there, and goes back on return (Sway,
    /// Hyprland; on Windows the window stays where it is and is driven; on
    /// GNOME and KDE Plasma it stays where it is and is only looked at). On by default, and
    /// only for the owner's own computers (paired both ways, with Input); off,
    /// no window leaves the screen it is on.
    #[serde(default = "default_true")]
    pub lend_windows: bool,
    /// A window borrowed from another of the owner's computers takes the
    /// size of the window that shows it here: as that window is resized,
    /// maximised or moved to a screen of another scale, the other computer
    /// sizes the window (and the hidden screen it is on) to the picture area
    /// in pixels, so the picture stays sharp, a pixel to a pixel; until the
    /// new one is in, the old picture is scaled to the window. Read by an
    /// open window at once. On by default; off, a borrowed window keeps the
    /// size it was lent at and its picture is scaled.
    #[serde(default = "default_true")]
    pub borrowed_window_follows_size: bool,
    /// Drag a window past this computer's edge onto another of the owner's
    /// computers (window handoff, phase 4): while the keyboard and mouse are
    /// shared, a floating window dragged to the edge that leads to another
    /// computer is lent to it and shown there where it is dropped (Sway and
    /// Hyprland; needs `lend_windows`). The computer it goes to needs this
    /// on too: it is the one that opens the window. On by default; off, a
    /// drag that crosses an edge only moves the pointer.
    #[serde(default = "default_true")]
    pub drag_windows_across: bool,
    /// What marks such a drag as a window being moved, not a text selection
    /// or a file being dragged: `mod` (the default) wants the compositor's
    /// modifier (Super or Alt) held with the left button, as its move
    /// binding does; `any` takes any left-button drag that reaches the edge
    /// from a floating window, a title-bar drag included.
    #[serde(default = "default_drag_window_trigger")]
    pub drag_window_trigger: String,
    /// Let phones with the Peek permission see this screen as one still,
    /// with no session (BF2). On: the permission, off for every phone until
    /// chosen, is what lets one.
    #[serde(default = "default_true")]
    pub peek: bool,
    /// The Markdown file notes from phones are appended to (BF4); empty: no
    /// notes, each refused with why.
    #[serde(default)]
    pub notes_file: String,
    /// Send what is copied on this computer to connected phones with the
    /// Clipboard permission, as it changes (T10b).
    #[serde(default = "default_true")]
    pub clipboard_push: bool,
    /// With `clipboard_push`, tell those phones of an image copied here too,
    /// for them to fetch (M3). Off by default: a screenshot copied all day
    /// would go to every phone.
    #[serde(default)]
    pub clipboard_images: bool,
    /// An image a phone, a computer or a KDE device sends here (a PNG or a
    /// JPEG, not in a folder) also goes onto this computer's clipboard (O7).
    /// Off by default: a photo sent to keep would replace what was copied.
    #[serde(default)]
    pub received_images_clipboard: bool,
    /// Share what is copied with the owner's other paired computers, both
    /// ways (2g). Off by default: the content crosses machines.
    #[serde(default)]
    pub computer_clipboard: bool,
    /// Let computers nearby ask to pair (a nearby computer's ask shows its
    /// matching code here, and only the owner's Accept pairs). On by
    /// default; off, every ask is turned away unseen.
    #[serde(default = "default_nearby_pairing")]
    pub nearby_pairing: bool,
    /// Let my devices remove others from afar (remote revoke): an owner
    /// device (a phone paired with this computer's own code, or a computer
    /// paired both ways) may list this computer's paired devices and
    /// remove one. On by default; off, both are refused (`off`), and a
    /// device is removed only here (Devices → Unpair, `pocketdesk unpair`).
    #[serde(default = "default_remote_revoke")]
    pub remote_revoke: bool,
    /// Let my computers add my phones here (ecosystem phase 4): another of
    /// the owner's computers paired both ways may introduce a phone paired
    /// with its own code, which then pairs here as an owner phone once its
    /// owner confirmed on it. On by default; it matters only for computers
    /// paired both ways. Off, every introduction is refused (`off`).
    #[serde(default = "default_computer_introductions")]
    pub computer_introductions: bool,
    /// Keep the last this many texts that crossed between this computer and
    /// its phones, either way (D3), and with `clipboard_board` every other
    /// one copied here; 0 keeps none. Off by default: the texts
    /// stay on disk, owner-only.
    #[serde(default)]
    pub clipboard_history: u32,
    /// Read the words of a paper scanned with a phone as it arrives, on this
    /// computer, and put them in its PDF, to be searched and copied.
    #[serde(default = "default_true")]
    pub scan_text: bool,
    /// Show the texts `clipboard_history` keeps to the phones with the
    /// Clipboard permission, and keep every copy made here, also with no
    /// phone connected.
    #[serde(default = "default_true")]
    pub clipboard_board: bool,
    /// Programs whose copies never leave this computer (O4), by their file
    /// name (`KeePassXC.exe`): a copy names its program on Windows only.
    #[serde(default)]
    pub clipboard_never_from: Vec<String>,
    /// Copies matching any of these regular expressions never leave this
    /// computer (O4): a private key, a token.
    #[serde(default)]
    pub clipboard_never_like: Vec<String>,
    /// A key that sends this computer's clipboard to a phone from anywhere
    /// (H3): "win+shift+c" and the like, through the tray program on
    /// Windows. Empty (the default) is off.
    #[serde(default)]
    pub clipboard_hotkey: String,
    /// A key that opens the window typing on a phone from anywhere (N9,
    /// M4 part 2), through the tray program on Windows. Empty is off.
    #[serde(default)]
    pub typing_hotkey: String,
    /// The key that shows the window in front on the phone: it gets a
    /// notification that opens a session with that window alone. Written as
    /// `clipboard_hotkey`; empty is off.
    #[serde(default)]
    pub window_hotkey: String,
    /// Show a phone's player in this computer's own media controls (K7):
    /// Windows' volume flyout and media keys, or an MPRIS player on Linux
    /// (N10), through the tray program.
    /// Off by default.
    #[serde(default)]
    pub phone_media_controls: bool,
    /// Serve the phones' shared folders (T10g) read-only as WebDAV on
    /// loopback, behind a token (D8). Off by default.
    #[serde(default)]
    pub phone_drive: bool,
    /// Whether the drive takes files and folders into a phone's folders its
    /// owner marked (N6). On: nothing is written without the phone's mark.
    #[serde(default = "default_true")]
    pub phone_drive_write: bool,
    /// How long a phone with "Lock this computer when it leaves" on must be
    /// gone before the computer locks (D9), in minutes, 2 to 60.
    #[serde(default = "default_away_lock_minutes")]
    pub away_lock_minutes: u32,
    /// Approve with my phone: sudo and polkit (and the lock screen with
    /// [`Config::phone_approves_lock_screen`]) may be approved on a linked
    /// phone, through `pocketdesk-pam-ask` in PAM as `auth sufficient`, so
    /// the password always stays. Off by default; the owner adds the PAM
    /// lines and pins the phone's key as root.
    #[serde(default)]
    pub phone_approves: bool,
    /// How long a request waits for the phone, 5 to 60 seconds.
    #[serde(default = "default_phone_approves_timeout")]
    pub phone_approves_timeout_secs: u64,
    /// The lock screen too (hyprlock, swaylock, KDE's). Off.
    #[serde(default)]
    pub phone_approves_lock_screen: bool,
    /// polkit too: its own switch, off even with the feature on, as PAM is
    /// told neither polkit's action nor (reliably) who asked, and the
    /// socket-activated agent has no ancestry to judge ssh by.
    #[serde(default)]
    pub phone_approves_polkit: bool,
    /// Only from this desk: refuse a request from an ssh session. On.
    #[serde(default = "default_true")]
    pub phone_approves_local_only: bool,
    /// Which phones may approve (device ids); empty is every phone whose
    /// key root pinned.
    #[serde(default)]
    pub phone_approves_phones: Vec<String>,
    /// Whether phones are told when this computer is in use (N7), so a
    /// phone with "Toast only on the computer I'm using" on keeps its
    /// notifications off the others' screens. On.
    #[serde(default = "default_true")]
    pub tell_in_use: bool,
    /// Work with KDE Connect devices (3a–3c): on by default (the owner's
    /// decision); off, a connection opening with `{` is refused as before.
    #[serde(default = "default_true")]
    pub kdeconnect_compat: bool,
    /// A notification when a phone in a session reports a low battery
    /// (roadmap T8b).
    #[serde(default = "default_true")]
    pub phone_battery_alerts: bool,
    /// Tell me when a phone has charged to this many percent (L3): 0 is
    /// off (the default), else 80, 90 or 100.
    #[serde(default)]
    pub charged_alert: u8,
    /// Whether a phone running out of room is told of once (N9). On.
    #[serde(default = "default_true")]
    pub phone_storage_alerts: bool,
    /// Tell the phones when this computer's battery is low or one of its
    /// disks is almost full. On.
    #[serde(default = "default_true")]
    pub computer_alerts: bool,
    /// Quiet hours (P3): phones' notifications held, as a pause holds them,
    /// from `quiet_from` to `quiet_to` on `quiet_days`. Off.
    #[serde(default)]
    pub quiet_hours: bool,
    /// When quiet hours start, `HH:MM` in this computer's time.
    #[serde(default = "default_quiet_from")]
    pub quiet_from: String,
    /// When quiet hours end; before `quiet_from` for a span past midnight.
    #[serde(default = "default_quiet_to")]
    pub quiet_to: String,
    /// The days quiet hours start on (`mon` to `sun`); every day.
    #[serde(default = "default_quiet_days")]
    pub quiet_days: Vec<String>,
    /// Phones' notifications held while this computer is presenting or
    /// runs something in full screen (P3; Windows). Off.
    #[serde(default)]
    pub quiet_presenting: bool,
    /// Phones' notifications held by their words (P4): one rule a line,
    /// `words` or `App: words`. None.
    #[serde(default)]
    pub hold_words: Vec<String>,
    /// A phone's ringing alarm or finished timer rings here as an alarm
    /// (P5): it stays, with a looping sound, until answered or stopped. On.
    #[serde(default = "default_true")]
    pub phone_alarms: bool,
    /// Tell paired phones how to wake this computer: its adapter's MAC and
    /// broadcast address (roadmap N6).
    #[serde(default = "default_true")]
    pub wake_announce: bool,
    /// The UDP port the home router forwards to this computer for a wake
    /// from outside, told to phones; 0 when none is set up.
    #[serde(default)]
    pub wake_port: u16,
    /// With several phones connected, who drives (roadmap N7).
    #[serde(default)]
    pub input_control: InputControlMode,
    /// Seconds without input after which the driving phone lets go.
    #[serde(default = "default_input_idle_secs")]
    pub input_idle_secs: u32,
    /// Hours an unfinished file from a phone is kept so a retry continues
    /// it (roadmap T6); 0 keeps none, and a retry starts over.
    #[serde(default = "default_transfer_keep_hours")]
    pub transfer_keep_hours: u32,
    /// Keep the event log other programs read (`pocketdesk events`,
    /// ecosystem phase 1a).
    #[serde(default = "default_true")]
    pub events: bool,
    /// How much an event says: metadata, or the content too.
    #[serde(default)]
    pub events_detail: super::events::EventsDetail,
    /// A command line run for each event of a kind, with the event's JSON on
    /// stdin and in `POCKETDESK_EVENT` (`[hooks]` in config.toml).
    #[serde(default)]
    pub hooks: std::collections::BTreeMap<String, String>,
    /// Commands a phone with the Tasks permission may start by name
    /// (`[[tasks]]`, ecosystem 1c).
    #[serde(default)]
    pub tasks: Vec<super::tasks::TaskSpec>,
    /// Buttons a phone shows as its deck and presses (`[[deck]]`, F1).
    #[serde(default)]
    pub deck: Vec<super::deck::DeckButton>,
    /// The deck's pages, each tied to a program (`[[deck_pages]]`, BF5).
    #[serde(default)]
    pub deck_pages: Vec<super::deck::DeckPage>,
    /// Phones may list and press the deck's buttons.
    #[serde(default = "default_true")]
    pub deck_enabled: bool,
    /// Commands for phones' automation apps that Home Assistant may press
    /// (`[[phone_command]]`, M9).
    #[serde(default)]
    pub phone_command: Vec<super::commands::PhoneCommandSpec>,
    /// Publish this computer and its phones to Home Assistant through an
    /// MQTT broker (ecosystem 1e).
    #[serde(default)]
    pub home_assistant: bool,
    /// The broker: `mqtt://host:port`, or `host[:port]`.
    #[serde(default)]
    pub mqtt_broker: String,
    /// The broker's user name and password, when it asks for them.
    #[serde(default)]
    pub mqtt_user: String,
    #[serde(default)]
    pub mqtt_password: String,
    /// Share this computer's keyboard and mouse with the owner's other
    /// paired computers (the shared input): a pointer that leaves one
    /// screen's edge arrives on the next computer. Off by default: each
    /// computer must also have the Keyboard and mouse permission on the
    /// other.
    #[serde(default)]
    pub shared_input: bool,
    /// With `shared_input`, this computer's own keyboard and mouse may move
    /// onto the others (the one that drives). Off, it only takes input.
    #[serde(default = "default_true")]
    pub shared_input_drive: bool,
    /// With `shared_input`, a key that switches to the next computer,
    /// `ctrl+alt+right` and the like, through the tray program. Empty is
    /// off (the pointer's edge still switches). Read at start.
    #[serde(default = "default_shared_input_hotkey")]
    pub shared_input_hotkey: String,
    /// With `shared_input`, the pointer stays on this computer while a game
    /// runs on it, so a game's mouse is never carried off by a flick.
    #[serde(default = "default_true")]
    pub shared_input_game_lock: bool,
    /// With `shared_input`, the pointer stays on this computer while one of
    /// these programs is in front, by file name (`Blender.exe`, `gimp`).
    #[serde(default)]
    pub shared_input_lock_programs: Vec<String>,
    /// With `shared_input`, the clipboard follows the mouse: what is copied
    /// on one computer is on the next when the pointer crosses to it.
    #[serde(default = "default_true")]
    pub shared_input_clipboard: bool,
    /// With `shared_input`, files dragged in Explorer and let go on
    /// another computer are sent to it (Windows driving; BK4).
    #[serde(default = "default_true")]
    pub shared_input_files: bool,
    /// With `shared_input`, the sound of the computer this one drives
    /// plays here while its keyboard and mouse are there (BK6). Off until
    /// chosen.
    #[serde(default)]
    pub shared_input_sound: bool,
    /// With `shared_input`, the link is kept quick while the keyboard and
    /// mouse are on another computer or this one is driven (BK10): on
    /// Windows a 1 ms timer for this process, and on any system a byte to
    /// the other computer every 50 ms so this one's Wi-Fi does not doze
    /// between keys.
    #[serde(default = "default_true")]
    pub shared_input_low_latency: bool,
    /// Another computer's screen in a window here (BK7): the quality its
    /// window starts at, `auto`, `quality`, `balanced` or `economy` (the
    /// phone's presets). The window's own choice then holds for its view.
    #[serde(default = "default_computer_view_quality")]
    pub computer_view_quality: String,
    /// The window that shows another computer's screen starts view-only:
    /// it sends that computer nothing until switched.
    #[serde(default)]
    pub computer_view_only: bool,
    /// The window that shows another computer's screen shows how the
    /// picture comes over it: frames, bitrate, round trip, road and decode
    /// time (PC2). Off until chosen, there or in Settings.
    #[serde(default)]
    pub computer_view_stats: bool,
    /// The clipboard follows the window that shows another computer's
    /// screen while it controls that computer (PC3): this computer's goes
    /// there as the window gains the focus, and that computer's comes back
    /// as it loses it. Taken here too only while on. On by default.
    #[serde(default = "default_true")]
    pub computer_view_clipboard: bool,
    /// On Windows, while the window that shows another computer's screen
    /// controls it, has the focus and fills the screen, the Windows key,
    /// Alt+Tab, Alt+Esc and Ctrl+Esc go to that computer and not this one
    /// (PC4); Ctrl+Alt+Shift takes them back. On by default.
    #[serde(default = "default_true")]
    pub computer_view_grab_keys: bool,
    /// The window that shows another computer's screen decodes on the
    /// graphics card when it can (PC5): Direct3D 11 on Windows, VA-API on
    /// Linux, else what ffmpeg finds, falling back to the processor when the
    /// card gives no picture. Read as each view starts. On by default.
    #[serde(default = "default_true")]
    pub computer_view_hw_decode: bool,
    /// The window that shows another computer's screen asks for HEVC when
    /// both computers can (PC5): this one's ffmpeg decodes it (found as the
    /// server starts) and the other's encoder makes it (its `allow_hevc`).
    /// Read as each view dials. On by default.
    #[serde(default = "default_true")]
    pub computer_view_hevc: bool,
    /// The window that shows another computer's screen asks the other
    /// computer to send nothing while its screen is still: the window keeps
    /// the last picture and the link is held by the connection's own
    /// keepalive, so a still screen costs no bandwidth and no decoding
    /// (`CODEC_CAP_NO_IDLE_REPEATS`, phase 1a of the window handoff). Off,
    /// the other computer repeats a still screen's picture once a second,
    /// as before. Read as each view dials. On by default.
    #[serde(default = "default_true")]
    pub computer_view_no_idle_repeats: bool,
    /// The window that shows another computer's screen draws that computer's
    /// pointer itself, as this computer's own pointer, so it moves with no
    /// wait for the picture (`CODEC_CAP_LOCAL_CURSOR`, the window handoff's
    /// local cursor). The other computer takes its pointer out of the
    /// picture where it can (a wlroots compositor such as Sway or Hyprland,
    /// GNOME, KDE through the screen-sharing portal) and sends the pointer's
    /// shape apart; where it cannot (Windows, X11, an older version) the
    /// picture keeps its pointer, as before. While this computer's pointer
    /// is locked to the window, the pointer is drawn where the other
    /// computer says it is. Off, the pointer stays as the picture has it.
    /// Read as each view starts. On by default.
    #[serde(default = "default_true")]
    pub computer_view_local_cursor: bool,
    /// The other computer is locked as the window that shows its screen
    /// closes (PC8), with that computer's own lock, which its "Lock, sleep,
    /// privacy and wake others" switch for this one allows. Off until
    /// chosen, there or in Settings.
    #[serde(default)]
    pub computer_view_lock_on_close: bool,
    /// A computer's screen window starts with "Fit the screen to this
    /// window": a Linux computer on Hyprland or Sway makes a headless
    /// screen of the window's size, shows that, and resizes it as the
    /// window does (item 8 of the plan after 0.8.3). Read as a window
    /// starts showing a computer; an open window keeps its own switch. Off
    /// until chosen, there or in Settings.
    #[serde(default)]
    pub computer_view_fit: bool,
    /// A computer's screen window starts with "Keys by position" (scancode
    /// mode): every key goes to that computer as the key at its place on
    /// the keyboard, for games, instead of typing text. Each computer's own
    /// choice on the window's bar, kept in `computers.json`, comes first.
    /// Read as each window opens. Off by default.
    #[serde(default)]
    pub computer_view_scancodes: bool,
    /// Smooth scrolling: a touchpad's scroll goes to the other computer in
    /// 120ths of a notch (`wheel120`), as finely as it comes, from a
    /// computer's screen window and from shared input; that computer takes
    /// it as finely as its backend can. Off, the window sends what it sent
    /// before fine scrolling, and shared input whole notches added up as
    /// before.
    /// A computer older than fine scrolling gets whole notches either way.
    /// Read as each window opens, and by shared input within a second or
    /// two. On by default.
    #[serde(default = "default_true")]
    pub smooth_scrolling: bool,
    /// The app's windows show a picture the moment it is drawn, not at the
    /// display's next refresh: the swap does not wait for vsync, so a
    /// computer's screen in a window comes about a frame sooner (elsewhere
    /// than Wayland the picture can tear, and no window draws more than
    /// twice the display's refresh a second). On Wayland it changes
    /// nothing: the swap never waits there. Read as the app starts. Off by
    /// default.
    #[serde(default)]
    pub display_no_vsync: bool,
    /// The microphone a computer's screen window sends to that computer
    /// with "Send my mic" (PC10): part of its name as Windows lists it, or
    /// the source's name on Linux. None (blank) is the system's default
    /// microphone. Read as the mic starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer_view_mic_device: Option<String>,
    /// Tell the owner's paired computers how to wake this one (PC6): the
    /// MAC and broadcast address of the adapter its link leaves by, sent on
    /// each link as it comes up. Off, it tells them to forget what they
    /// were told. On by default.
    #[serde(default = "default_true")]
    pub computer_wake_facts: bool,
    /// Say what to update when a paired phone or computer runs another
    /// Pocketdesk release than this one (item 4): "runs 0.8.1, older than
    /// this one: update it". Off, the release is still shown, plainly.
    /// Read by the desktop app; nothing asks the internet. On by default.
    #[serde(default = "default_true")]
    pub version_hints: bool,
}

fn default_phone_location_precision() -> String {
    "city".to_string()
}

fn default_phone_camera_lens() -> String {
    "back".to_string()
}

fn default_phone_camera_height() -> u32 {
    720
}

fn default_phone_camera_fps() -> u32 {
    30
}

fn default_drag_window_trigger() -> String {
    "mod".to_string()
}

fn default_computer_view_quality() -> String {
    "auto".to_string()
}

/// The quality presets a computer's window offers, as the config names
/// them, with the preset id each sends (BK7).
pub const COMPUTER_VIEW_QUALITIES: [(&str, u8); 4] = [
    ("auto", crate::streaming::input_packet::PRESET_AUTO),
    ("quality", crate::streaming::input_packet::PRESET_QUALITY),
    ("balanced", crate::streaming::input_packet::PRESET_BALANCED),
    ("economy", crate::streaming::input_packet::PRESET_ECONOMY),
];

impl Config {
    /// The preset id a computer's window starts at: `auto` for a name it
    /// does not know.
    pub fn computer_view_preset(&self) -> u8 {
        let named = self.computer_view_quality.trim().to_ascii_lowercase();
        COMPUTER_VIEW_QUALITIES
            .iter()
            .find(|(name, _)| *name == named)
            .map_or(crate::streaming::input_packet::PRESET_AUTO, |(_, id)| *id)
    }
}

fn default_shared_input_hotkey() -> String {
    "ctrl+alt+right".to_string()
}

fn default_transfer_keep_hours() -> u32 {
    24
}

fn default_quiet_from() -> String {
    "22:00".to_string()
}

fn default_quiet_to() -> String {
    "07:00".to_string()
}

fn default_quiet_days() -> Vec<String> {
    super::quiet_hours::DAYS
        .iter()
        .map(|d| d.to_string())
        .collect()
}

fn default_direct_link_band() -> String {
    "auto".to_string()
}

fn default_direct_link_idle_minutes() -> u32 {
    super::direct_link::DEFAULT_IDLE_MINUTES
}

fn default_browser_link_minutes() -> u32 {
    super::browser_link::DEFAULT_MINUTES
}

fn default_away_lock_minutes() -> u32 {
    5
}

fn default_phone_approves_timeout() -> u64 {
    crate::protocol::approve::DEFAULT_TIMEOUT_SECS
}

fn default_input_idle_secs() -> u32 {
    10
}

/// Who drives when several phones are connected (roadmap N7).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputControlMode {
    /// One phone at a time: the first to send input, until it goes quiet.
    #[default]
    One,
    /// Every phone with the Input permission.
    Shared,
}

fn default_true() -> bool {
    true
}

/// GiB all kept folders may hold by default.
fn default_kept_folders_cap_gb() -> u32 {
    50
}

fn default_notifications_per_minute() -> u32 {
    20
}

fn default_sms_keep() -> u32 {
    1000
}

/// What the desktop's signed DHT record holds (roadmap N3). Private, LAN and
/// tailnet addresses are never in it, whatever the value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DhtPublish {
    /// The relay URLs only.
    #[default]
    Relay,
    /// The relay URLs and this computer's public IP addresses.
    Addresses,
    /// Nothing is published.
    Off,
}

impl DhtPublish {
    /// The config value, as written in config.toml and `wan_status.json`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Relay => "relay",
            Self::Addresses => "addresses",
            Self::Off => "off",
        }
    }
}

fn default_lan_discovery() -> bool {
    true
}

fn default_nearby_pairing() -> bool {
    true
}

fn default_remote_revoke() -> bool {
    true
}

fn default_computer_introductions() -> bool {
    true
}

fn default_pairing_required() -> bool {
    true
}

const fn default_control_port() -> u16 {
    DEFAULT_CONTROL_PORT
}

const fn default_streaming_port() -> u16 {
    DEFAULT_STREAMING_PORT
}

fn default_log_level() -> String {
    "info".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            control_port: DEFAULT_CONTROL_PORT,
            streaming_port: DEFAULT_STREAMING_PORT,
            log_level: default_log_level(),
            video_quality: VideoQualityPreset::Balanced,
            pairing_required: true,
            allow_hevc: false,
            slow_link_frame_rate: true,
            smooth_keyframes: true,
            capture_copy: false,
            nvenc_through_ffmpeg: false,
            laser_pointer: true,
            draw_on_screen: true,
            internet_files: true,
            bluetooth_fallback: true,
            keep_file_dates: true,
            send_later: true,
            recent_files: true,
            find_files: true,
            phone_terminal: false,
            browser_link: true,
            browser_link_minutes: default_browser_link_minutes(),
            quick_share: false,
            presenter_view: false,
            capture_backend: CaptureBackend::Auto,
            mic_relay_device: None,
            lan_discovery: true,
            remember_screen_grant: false,
            gnome_unattended: false,
            direct_link: true,
            direct_link_band: default_direct_link_band(),
            direct_link_idle_minutes: default_direct_link_idle_minutes(),
            internet_path: true,
            relay_urls: Vec::new(),
            dht_publish: DhtPublish::Relay,
            phone_notifications: true,
            toast_answers: true,
            clear_on_phone: true,
            phone_live_updates: true,
            notification_pictures: true,
            downloads_folder: String::new(),
            kept_folders: true,
            kept_folders_root: String::new(),
            kept_folders_cap_gb: default_kept_folders_cap_gb(),
            kept_folders_allow_delete: false,
            kept_folders_both_ways: true,
            cast_control: true,
            phone_apps_page: true,
            phone_apps_pin: true,
            phone_drop_share: true,
            phone_app_windows: true,
            phone_app_keymaps: false,
            phone_hotspot_network: String::new(),
            phone_camera: false,
            phone_camera_lens: default_phone_camera_lens(),
            phone_camera_height: default_phone_camera_height(),
            phone_camera_fps: default_phone_camera_fps(),
            phone_location: false,
            phone_location_precision: default_phone_location_precision(),
            phone_location_phone: String::new(),
            gamepad_controller: true,
            notifications_per_minute: default_notifications_per_minute(),
            sms_notify: true,
            sms_keep: default_sms_keep(),
            sms_names: true,
            open_links: true,
            link_rules: Vec::new(),
            share_state: true,
            end_programs: false,
            phone_brightness: true,
            open_programs: true,
            open_windows: true,
            type_codes: true,
            type_saved_texts: true,
            phone_printing: true,
            virtual_screens: true,
            lend_windows: true,
            borrowed_window_follows_size: true,
            drag_windows_across: true,
            drag_window_trigger: default_drag_window_trigger(),
            peek: true,
            notes_file: String::new(),
            clipboard_push: true,
            clipboard_images: false,
            received_images_clipboard: false,
            computer_clipboard: false,
            nearby_pairing: true,
            remote_revoke: true,
            computer_introductions: true,
            clipboard_history: 0,
            clipboard_board: true,
            scan_text: true,
            clipboard_never_from: Vec::new(),
            clipboard_never_like: Vec::new(),
            clipboard_hotkey: String::new(),
            typing_hotkey: String::new(),
            window_hotkey: String::new(),
            phone_media_controls: false,
            phone_drive: false,
            phone_drive_write: true,
            away_lock_minutes: default_away_lock_minutes(),
            phone_approves: false,
            phone_approves_timeout_secs: default_phone_approves_timeout(),
            phone_approves_lock_screen: false,
            phone_approves_polkit: false,
            phone_approves_local_only: true,
            phone_approves_phones: Vec::new(),
            tell_in_use: true,
            kdeconnect_compat: true,
            phone_battery_alerts: true,
            charged_alert: 0,
            phone_storage_alerts: true,
            computer_alerts: true,
            quiet_hours: false,
            quiet_from: default_quiet_from(),
            quiet_to: default_quiet_to(),
            quiet_days: default_quiet_days(),
            quiet_presenting: false,
            hold_words: Vec::new(),
            phone_alarms: true,
            wake_announce: true,
            wake_port: 0,
            input_control: InputControlMode::One,
            input_idle_secs: default_input_idle_secs(),
            transfer_keep_hours: default_transfer_keep_hours(),
            events: true,
            events_detail: super::events::EventsDetail::Metadata,
            hooks: std::collections::BTreeMap::new(),
            tasks: Vec::new(),
            deck: Vec::new(),
            deck_pages: Vec::new(),
            deck_enabled: true,
            phone_command: Vec::new(),
            home_assistant: false,
            mqtt_broker: String::new(),
            mqtt_user: String::new(),
            mqtt_password: String::new(),
            shared_input: false,
            shared_input_drive: true,
            shared_input_hotkey: default_shared_input_hotkey(),
            shared_input_game_lock: true,
            shared_input_lock_programs: Vec::new(),
            shared_input_clipboard: true,
            shared_input_files: true,
            shared_input_sound: false,
            shared_input_low_latency: true,
            computer_view_quality: default_computer_view_quality(),
            computer_view_only: false,
            computer_view_stats: false,
            computer_view_clipboard: true,
            computer_view_grab_keys: true,
            computer_view_hw_decode: true,
            computer_view_hevc: true,
            computer_view_no_idle_repeats: true,
            computer_view_local_cursor: true,
            computer_view_lock_on_close: false,
            computer_view_fit: false,
            computer_view_scancodes: false,
            smooth_scrolling: true,
            display_no_vsync: false,
            computer_view_mic_device: None,
            computer_wake_facts: true,
            version_hints: true,
        }
    }
}

/// Why a config could not be read or written.
#[derive(Debug)]
pub enum ConfigError {
    Io { path: PathBuf, source: io::Error },
    Parse { path: PathBuf, message: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Parse { path, message } => {
                write!(f, "invalid TOML in {}: {message}", path.display())
            }
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse { .. } => None,
        }
    }
}

impl Config {
    /// `<config dir>/pocketdesk/config.toml`.
    pub fn path() -> io::Result<PathBuf> {
        Ok(paths::config_dir()?.join(paths::CONFIG_FILE))
    }

    /// The config at its usual place; defaults when there is no file.
    pub fn load() -> Result<Self, ConfigError> {
        let path = Self::path().map_err(|source| ConfigError::Io {
            path: PathBuf::from(paths::CONFIG_FILE),
            source,
        })?;
        Self::load_from(&path)
    }

    /// Save to the usual place (see [`Config::save_to`]).
    pub fn save(&self) -> Result<(), ConfigError> {
        let path = Self::path().map_err(|source| ConfigError::Io {
            path: PathBuf::from(paths::CONFIG_FILE),
            source,
        })?;
        self.save_to(&path)
    }

    /// The config at `path`; defaults when the file does not exist. A file
    /// that exists but does not parse is an error, never silently defaults.
    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(ConfigError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        toml::from_str(&raw).map_err(|e| ConfigError::Parse {
            path: path.to_path_buf(),
            message: e.to_string(),
        })
    }

    /// Write this config to `path`, changing only keys whose value differs
    /// from what the file already says. Writes nothing when nothing changed.
    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        self.save_filtered(path, None)
    }

    /// Write only `keys` of this config to `path`, as [`Config::save_to`]
    /// does, leaving every other key as the file has it now (I3: the desktop
    /// app writes what its form changed, so a hand edit to the file made
    /// while it ran is kept).
    pub fn save_keys_to(&self, path: &Path, keys: &[&str]) -> Result<(), ConfigError> {
        self.save_filtered(path, Some(keys))
    }

    fn save_filtered(&self, path: &Path, only: Option<&[&str]>) -> Result<(), ConfigError> {
        let wanted_key = |key: &str| only.is_none_or(|keys| keys.contains(&key));
        let parse_error = |message: String| ConfigError::Parse {
            path: path.to_path_buf(),
            message,
        };
        let io_error = |source: io::Error| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        };
        let original = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(source) => return Err(io_error(source)),
        };
        let mut doc: toml_edit::DocumentMut = original
            .parse()
            .map_err(|e: toml_edit::TomlError| parse_error(e.to_string()))?;
        let wanted = toml::Table::try_from(self).map_err(|e| parse_error(e.to_string()))?;
        let current: toml::Table =
            toml::from_str(&original).map_err(|e| parse_error(e.to_string()))?;
        // What the file means today, defaults filled in: a key the file leaves
        // out but whose default is the wanted value is not a change.
        let effective: Config =
            toml::from_str(&original).map_err(|e| parse_error(e.to_string()))?;
        let effective =
            toml::Table::try_from(&effective).map_err(|e| parse_error(e.to_string()))?;
        for (key, value) in &wanted {
            if !wanted_key(key) || effective.get(key) == Some(value) {
                continue;
            }
            // Render the one value through toml, then hand it to toml_edit,
            // so the rest of the document keeps its exact formatting.
            let rendered = toml::Value::to_string(value);
            let item: toml_edit::Value = rendered
                .parse()
                .map_err(|e: toml_edit::TomlError| parse_error(e.to_string()))?;
            match doc.get_mut(key).and_then(|i| i.as_value_mut()) {
                Some(existing) => {
                    let decor = existing.decor().clone();
                    *existing = item;
                    *existing.decor_mut() = decor;
                }
                None => doc[key.as_str()] = toml_edit::Item::Value(item),
            }
        }
        // A key this config no longer sets (an option cleared to `None`) goes.
        for key in current.keys() {
            if Self::KNOWN_KEYS.contains(&key.as_str())
                && wanted_key(key)
                && !wanted.contains_key(key)
            {
                doc.remove(key);
            }
        }
        let updated = doc.to_string();
        if updated == original {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io_error)?;
        }
        crate::secure_fs::write_private(path, updated.as_bytes()).map_err(io_error)
    }

    /// The keys whose values differ between `self` and `other`, in
    /// [`Self::KNOWN_KEYS`] order: what a save would change (U5: the
    /// desktop app says which of them apply at once).
    pub fn changed_keys(&self, other: &Config) -> Vec<&'static str> {
        let a = toml::Table::try_from(self).unwrap_or_default();
        let b = toml::Table::try_from(other).unwrap_or_default();
        Self::KNOWN_KEYS
            .iter()
            .copied()
            .filter(|key| a.get(*key) != b.get(*key))
            .collect()
    }

    /// Every key this version reads; others in the file are left alone.
    pub const KNOWN_KEYS: &'static [&'static str] = &[
        "control_port",
        "streaming_port",
        "log_level",
        "video_quality",
        "pairing_required",
        "allow_hevc",
        "slow_link_frame_rate",
        "smooth_keyframes",
        "capture_copy",
        "nvenc_through_ffmpeg",
        "laser_pointer",
        "draw_on_screen",
        "internet_files",
        "bluetooth_fallback",
        "keep_file_dates",
        "send_later",
        "recent_files",
        "find_files",
        "phone_terminal",
        "browser_link",
        "browser_link_minutes",
        "quick_share",
        "presenter_view",
        "capture_backend",
        "mic_relay_device",
        "lan_discovery",
        "remember_screen_grant",
        "gnome_unattended",
        "direct_link",
        "direct_link_band",
        "direct_link_idle_minutes",
        "internet_path",
        "relay_urls",
        "dht_publish",
        "phone_notifications",
        "toast_answers",
        "clear_on_phone",
        "phone_live_updates",
        "notification_pictures",
        "downloads_folder",
        "kept_folders",
        "kept_folders_root",
        "kept_folders_cap_gb",
        "kept_folders_allow_delete",
        "kept_folders_both_ways",
        "cast_control",
        "phone_apps_page",
        "phone_apps_pin",
        "phone_drop_share",
        "phone_app_windows",
        "phone_app_keymaps",
        "phone_hotspot_network",
        "phone_camera",
        "phone_camera_lens",
        "phone_camera_height",
        "phone_camera_fps",
        "phone_location",
        "phone_location_precision",
        "phone_location_phone",
        "gamepad_controller",
        "notifications_per_minute",
        "sms_notify",
        "open_links",
        "link_rules",
        "share_state",
        "end_programs",
        "phone_brightness",
        "open_programs",
        "open_windows",
        "type_codes",
        "type_saved_texts",
        "phone_printing",
        "virtual_screens",
        "lend_windows",
        "borrowed_window_follows_size",
        "drag_windows_across",
        "drag_window_trigger",
        "peek",
        "notes_file",
        "clipboard_push",
        "clipboard_images",
        "received_images_clipboard",
        "clipboard_hotkey",
        "typing_hotkey",
        "window_hotkey",
        "phone_media_controls",
        "computer_clipboard",
        "nearby_pairing",
        "remote_revoke",
        "computer_introductions",
        "clipboard_history",
        "clipboard_board",
        "scan_text",
        "clipboard_never_from",
        "clipboard_never_like",
        "phone_drive",
        "phone_drive_write",
        "away_lock_minutes",
        "phone_approves",
        "phone_approves_timeout_secs",
        "phone_approves_lock_screen",
        "phone_approves_polkit",
        "phone_approves_local_only",
        "phone_approves_phones",
        "tell_in_use",
        "kdeconnect_compat",
        "phone_battery_alerts",
        "charged_alert",
        "phone_storage_alerts",
        "computer_alerts",
        "quiet_hours",
        "quiet_from",
        "quiet_to",
        "quiet_days",
        "quiet_presenting",
        "hold_words",
        "phone_alarms",
        "sms_keep",
        "sms_names",
        "wake_announce",
        "wake_port",
        "input_control",
        "input_idle_secs",
        "transfer_keep_hours",
        "events",
        "events_detail",
        "hooks",
        "tasks",
        "deck",
        "deck_pages",
        "deck_enabled",
        "phone_command",
        "home_assistant",
        "mqtt_broker",
        "mqtt_user",
        "mqtt_password",
        "shared_input",
        "shared_input_drive",
        "shared_input_hotkey",
        "shared_input_game_lock",
        "shared_input_lock_programs",
        "shared_input_clipboard",
        "shared_input_files",
        "shared_input_sound",
        "shared_input_low_latency",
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
        "display_no_vsync",
        "computer_view_mic_device",
        "computer_wake_facts",
        "version_hints",
    ];
}

/// Why `url` cannot be a relay in `relay_urls`, or `None` when it can.
pub fn relay_url_problem(url: &str) -> Option<String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    let Some(rest) = ["http://", "https://"]
        .iter()
        .find_map(|scheme| lower.starts_with(scheme).then(|| &url[scheme.len()..]))
    else {
        return Some(format!(
            "{url:?} is not an http:// or https:// address of a relay"
        ));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.starts_with(':') {
        return Some(format!("{url:?} names no host"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streaming::CaptureBackend;

    #[test]
    fn changed_keys_name_what_differs_and_nothing_else() {
        let a = Config::default();
        assert!(a.changed_keys(&a).is_empty());
        let mut b = a.clone();
        b.control_port = 1800;
        b.internet_files = !a.internet_files;
        b.mqtt_password = "x".to_string();
        b.tasks.push(crate::local::tasks::TaskSpec {
            name: "n".to_string(),
            command: "c".to_string(),
            ask: true,
            deadline_secs: 60,
        });
        assert_eq!(
            a.changed_keys(&b),
            ["control_port", "internet_files", "tasks", "mqtt_password"]
        );
        // An option cleared to none is a change too.
        let mut c = a.clone();
        c.mic_relay_device = Some("CABLE".to_string());
        assert_eq!(c.changed_keys(&a), ["mic_relay_device"]);
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-local-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.toml")
    }

    /// I3: a form saves what it changed, never what it read before a hand
    /// edit to the file.
    #[test]
    fn saving_some_keys_leaves_the_others_as_the_file_has_them() {
        let path = temp("save-keys");
        std::fs::write(&path, "control_port = 1716\nstreaming_port = 4716\n").unwrap();
        // The app read the file, then the owner set the stream port by hand.
        let read = Config::load_from(&path).unwrap();
        std::fs::write(&path, "control_port = 1716\nstreaming_port = 5000\n").unwrap();
        let mut edited = read.clone();
        edited.control_port = 1800;
        edited
            .save_keys_to(&path, &read.changed_keys(&edited))
            .unwrap();
        let now = Config::load_from(&path).unwrap();
        assert_eq!(now.control_port, 1800, "the form's change is written");
        assert_eq!(now.streaming_port, 5000, "the hand edit stays");
        // Nothing changed in the form: nothing written.
        let before = std::fs::read_to_string(&path).unwrap();
        now.save_keys_to(&path, &[]).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn events_and_hooks_are_saved_and_read_back() {
        let path = temp("events");
        let mut config = Config::default();
        assert!(config.events, "the log is on by default");
        assert_eq!(
            config.events_detail,
            crate::local::events::EventsDetail::Metadata
        );
        config.events_detail = crate::local::events::EventsDetail::Full;
        config
            .hooks
            .insert("file_received".into(), "echo got it".into());
        config.save_to(&path).unwrap();
        let back = Config::load_from(&path).unwrap();
        assert_eq!(back.events_detail, crate::local::events::EventsDetail::Full);
        assert_eq!(
            back.hooks.get("file_received").map(String::as_str),
            Some("echo got it")
        );
        // A [hooks] table written by hand reads as well.
        std::fs::write(&path, "[hooks]\nsession_started = \"echo hi\"\n").unwrap();
        let hand = Config::load_from(&path).unwrap();
        assert_eq!(
            hand.hooks.get("session_started").map(String::as_str),
            Some("echo hi")
        );
        // Saving it again keeps the hook and adds another setting.
        let mut changed = hand.clone();
        changed.open_links = false;
        changed.save_to(&path).unwrap();
        let again = Config::load_from(&path).unwrap();
        assert!(!again.open_links);
        assert_eq!(again.hooks, hand.hooks);
    }

    #[test]
    fn phone_commands_are_saved_and_read_back() {
        let path = temp("phone-command");
        let mut config = Config::default();
        config
            .phone_command
            .push(crate::local::commands::PhoneCommandSpec {
                label: "Lights off".into(),
                phone: "00000000-0000-4000-8000-0000000000c4".into(),
                name: "lights".into(),
                text: "off".into(),
            });
        config.save_to(&path).unwrap();
        let again = Config::load_from(&path).unwrap();
        assert_eq!(again.phone_command, config.phone_command);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn deck_buttons_are_saved_and_read_back() {
        let path = temp("deck");
        let mut config = Config::default();
        assert!(config.deck_enabled, "the deck is on unless turned off");
        config.deck.push(crate::local::deck::DeckButton {
            label: "Mute mic".into(),
            keys: Some("ctrl+shift+m".into()),
            ..Default::default()
        });
        config.deck.push(crate::local::deck::DeckButton {
            label: "Next".into(),
            media: Some("next".into()),
            page: Some("Music".into()),
            ..Default::default()
        });
        config.deck_pages.push(crate::local::deck::DeckPage {
            name: "Music".into(),
            app: "spotify".into(),
        });
        config.deck_enabled = false;
        config.save_to(&path).unwrap();
        let again = Config::load_from(&path).unwrap();
        assert_eq!(again.deck, config.deck);
        assert_eq!(again.deck_pages, config.deck_pages);
        assert!(!again.deck_enabled);
    }

    #[test]
    fn tasks_are_saved_and_read_back_and_a_hand_written_one_reads() {
        let path = temp("tasks");
        let mut config = Config::default();
        config.tasks.push(crate::local::tasks::TaskSpec {
            name: "Back up".into(),
            command: "backup.sh --all".into(),
            ask: false,
            deadline_secs: 600,
        });
        config.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).unwrap().tasks, config.tasks);
        std::fs::write(&path, "[[tasks]]\nname = \"Build\"\ncommand = \"make\"\n").unwrap();
        let hand = Config::load_from(&path).unwrap();
        assert_eq!(hand.tasks.len(), 1);
        assert!(hand.tasks[0].ask, "asks first unless it says not to");
    }

    #[test]
    fn the_example_config_reads_as_it_ships() {
        // docs/guide.md says to copy it; a value it spells that the server refuses
        // stops the server at start.
        let example = concat!(env!("CARGO_MANIFEST_DIR"), "/../config.toml.example");
        let config = Config::load_from(std::path::Path::new(example))
            .unwrap_or_else(|e| panic!("config.toml.example does not read: {e}"));
        assert_eq!(config.video_quality, VideoQualityPreset::Balanced);
    }

    /// Every setting is in config.toml.example, each at its default but the few
    /// given as an example: someone with no desktop app has no other list.
    #[test]
    fn the_example_config_names_every_setting_at_its_default() {
        let example = include_str!("../../../config.toml.example");
        // Those left out of a saved file while unset, given a value here.
        let all = Config {
            mic_relay_device: Some(String::new()),
            computer_view_mic_device: Some(String::new()),
            relay_urls: vec![String::new()],
            ..Config::default()
        };
        let all = toml::Value::try_from(all).unwrap();
        let (mut settings, mut missing) = (String::new(), Vec::new());
        for key in all.as_table().unwrap().keys() {
            let set = format!("{key} = ");
            let line = example
                .lines()
                .map(|line| line.strip_prefix("# ").unwrap_or(line))
                .find(|line| line.starts_with(&set));
            let table = [format!("# [{key}]\n"), format!("# [[{key}]]\n")];
            match line {
                Some(line) => settings += &format!("{line}\n"),
                None if table.iter().any(|t| example.contains(t.as_str())) => {}
                None => missing.push(key),
            }
        }
        assert!(
            missing.is_empty(),
            "not in config.toml.example: {missing:?}"
        );
        let read: Config = toml::from_str(&settings).expect("every line reads");
        let (read, default) = (
            toml::Value::try_from(read).unwrap(),
            toml::Value::try_from(Config::default()).unwrap(),
        );
        let mut differ: Vec<&str> = all
            .as_table()
            .unwrap()
            .keys()
            .map(String::as_str)
            .filter(|key| read.get(key) != default.get(key))
            .collect();
        differ.sort_unstable();
        assert_eq!(
            differ,
            [
                "computer_view_mic_device",
                "home_assistant",
                "mic_relay_device",
                "mqtt_broker",
                "mqtt_user",
                "relay_urls",
                "shared_input",
                "shared_input_lock_programs",
                "shared_input_sound",
            ],
            "only the examples are not the default"
        );
        // The tables read too, uncommented as they stand.
        let tables = example.split("# [hooks]").nth(1).unwrap();
        let tables: String = format!("# [hooks]{tables}")
            .lines()
            .map(|line| line.strip_prefix("# ").unwrap_or(line))
            .filter(|line| line.starts_with('[') || line.contains(" = "))
            .map(|line| format!("{line}\n"))
            .collect();
        let read: Config = toml::from_str(&tables).expect("the tables read");
        assert_eq!(read.tasks[0].deadline_secs, 600);
        assert_eq!((read.deck.len(), read.deck_pages.len()), (1, 1));
        assert_eq!((read.hooks.len(), read.phone_command.len()), (1, 1));
        assert!(super::super::events::KINDS.contains(&read.hooks.keys().next().unwrap().as_str()));
    }

    #[test]
    fn video_quality_reads_in_either_case_and_saves_in_lowercase() {
        let path = temp("video-quality");
        for (text, want) in [
            ("low", VideoQualityPreset::Low),
            ("Low", VideoQualityPreset::Low),
            ("balanced", VideoQualityPreset::Balanced),
            ("High", VideoQualityPreset::High),
        ] {
            std::fs::write(
                &path,
                format!(
                    "video_quality = \"{text}\"
"
                ),
            )
            .unwrap();
            assert_eq!(
                Config::load_from(&path).unwrap().video_quality,
                want,
                "{text}"
            );
        }
        let config = Config {
            video_quality: VideoQualityPreset::High,
            ..Config::default()
        };
        std::fs::write(&path, "").unwrap();
        config.save_to(&path).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("video_quality = \"high\"")
        );
    }

    #[test]
    fn home_assistant_is_off_by_default_and_its_keys_read_back() {
        let path = temp("home-assistant");
        assert!(!Config::default().home_assistant);
        std::fs::write(
            &path,
            "[hooks]
phone_battery = \"x\"
",
        )
        .unwrap();
        let mut config = Config::load_from(&path).unwrap();
        config.home_assistant = true;
        config.mqtt_broker = "mqtt://192.0.2.5:1883".into();
        config.mqtt_user = "pocketdesk".into();
        // Made at run time: a literal here reads as a committed password to
        // secret scanners, and it is only a fixture.
        let fixture = format!("fixture-{}", 7);
        config.mqtt_password = fixture.clone();
        config.save_to(&path).unwrap();
        let again = Config::load_from(&path).unwrap();
        assert!(again.home_assistant);
        assert_eq!(again.mqtt_broker, "mqtt://192.0.2.5:1883");
        assert_eq!(again.mqtt_user, "pocketdesk");
        assert_eq!(again.mqtt_password, fixture);
        assert_eq!(again.hooks.len(), 1, "the table after them still reads");
    }

    #[test]
    fn a_relay_url_needs_http_or_https_and_a_host() {
        for good in [
            "https://relay.example.org",
            "http://192.0.2.10:3340",
            "http://[2001:db8::1]:3340/",
        ] {
            assert_eq!(relay_url_problem(good), None, "{good}");
        }
        for bad in [
            "relay.example.org:3340",
            "localhost:3340",
            "ftp://relay.example.org",
            "https://",
            "http://:3340",
            "",
        ] {
            assert!(relay_url_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn your_own_relays_are_read_from_the_config() {
        let path = temp("relays");
        std::fs::write(&path, "relay_urls = [\"https://relay.example.org\"]\n").unwrap();
        assert_eq!(
            Config::load_from(&path).unwrap().relay_urls,
            vec!["https://relay.example.org".to_string()]
        );
        assert!(
            Config::default().relay_urls.is_empty(),
            "n0's relays unless set"
        );
    }

    #[test]
    fn what_the_dht_record_holds_is_read_from_the_config() {
        assert_eq!(
            Config::default().dht_publish,
            DhtPublish::Relay,
            "relay addresses only, unless set"
        );
        for (text, want) in [
            ("relay", DhtPublish::Relay),
            ("addresses", DhtPublish::Addresses),
            ("off", DhtPublish::Off),
        ] {
            let path = temp(&format!("dht-{text}"));
            std::fs::write(&path, format!("dht_publish = \"{text}\"\n")).unwrap();
            assert_eq!(Config::load_from(&path).unwrap().dht_publish, want);
        }
        let path = temp("dht-bad");
        std::fs::write(&path, "dht_publish = \"everything\"\n").unwrap();
        assert!(
            Config::load_from(&path).is_err(),
            "an unknown value is refused"
        );
    }

    #[test]
    fn several_phones_default_to_one_driver_and_save() {
        let config = Config::default();
        assert_eq!(config.input_control, InputControlMode::One);
        assert_eq!(config.input_idle_secs, 10);
        let path = temp("input-control");
        let mut config = Config::load_from(&path).unwrap();
        config.input_control = InputControlMode::Shared;
        config.input_idle_secs = 30;
        config.save_to(&path).unwrap();
        let back = Config::load_from(&path).unwrap();
        assert_eq!(back.input_control, InputControlMode::Shared);
        assert_eq!(back.input_idle_secs, 30);
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("input_control = \"shared\"")
        );
    }

    #[test]
    fn unfinished_transfers_are_kept_a_day_by_default_and_the_choice_saves() {
        assert_eq!(Config::default().transfer_keep_hours, 24);
        let path = temp("transfer-keep");
        let mut config = Config::load_from(&path).unwrap();
        config.transfer_keep_hours = 0;
        config.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).unwrap().transfer_keep_hours, 0);
    }

    #[test]
    fn wake_settings_default_to_announcing_with_no_outside_port_and_save() {
        let config = Config::default();
        assert!(config.wake_announce);
        assert_eq!(config.wake_port, 0);
        let path = temp("wake-settings");
        let mut config = Config::load_from(&path).unwrap();
        config.wake_announce = false;
        config.wake_port = 40009;
        config.save_to(&path).unwrap();
        let back = Config::load_from(&path).unwrap();
        assert!(!back.wake_announce);
        assert_eq!(back.wake_port, 40009);
    }

    /// Sharing a keyboard and mouse across the owner's computers is off
    /// until chosen, and everything about it is on once it is.
    #[test]
    fn shared_input_defaults() {
        let from_default = Config::default();
        // A file that never names the keys reads the same defaults as the
        // struct's own (the serde defaults and `Default` are two places).
        let path = temp("shared-input-defaults");
        std::fs::write(&path, "").unwrap();
        let from_file = Config::load_from(&path).unwrap();
        for config in [from_default, from_file] {
            assert!(!config.shared_input, "off until the owner turns it on");
            assert!(config.shared_input_drive);
            assert_eq!(config.shared_input_hotkey, "ctrl+alt+right");
            assert!(config.shared_input_game_lock);
            assert!(config.shared_input_lock_programs.is_empty());
            assert!(config.shared_input_clipboard);
            assert!(config.shared_input_files, "BK4: on by default");
            assert!(!config.shared_input_sound, "BK6: off until chosen");
            assert!(config.shared_input_low_latency, "BK10: on by default");
        }
    }

    /// BK7: a computer's window starts at Auto, controlling, unless chosen;
    /// the choice saves and reads back, and a name not known is Auto.
    #[test]
    fn a_computers_window_starts_as_chosen() {
        let path = temp("computer-view");
        std::fs::write(&path, "").unwrap();
        let config = Config::load_from(&path).unwrap();
        assert_eq!(config.computer_view_quality, "auto");
        assert!(!config.computer_view_only);
        assert_eq!(Config::default().computer_view_quality, "auto");
        assert!(!Config::default().computer_view_only);
        let mut chosen = config.clone();
        chosen.computer_view_quality = "economy".to_string();
        chosen.computer_view_only = true;
        chosen.save_to(&path).unwrap();
        let back = Config::load_from(&path).unwrap();
        assert_eq!(back.computer_view_quality, "economy");
        assert!(back.computer_view_only);
        assert_eq!(
            back.computer_view_preset(),
            crate::streaming::input_packet::PRESET_ECONOMY
        );
        assert_eq!(
            Config::default().changed_keys(&back),
            ["computer_view_quality", "computer_view_only"]
        );
        let odd = Config {
            computer_view_quality: "Sharp".to_string(),
            ..Config::default()
        };
        assert_eq!(
            odd.computer_view_preset(),
            crate::streaming::input_packet::PRESET_AUTO
        );
        let upper = Config {
            computer_view_quality: " Balanced ".to_string(),
            ..Config::default()
        };
        assert_eq!(
            upper.computer_view_preset(),
            crate::streaming::input_packet::PRESET_BALANCED
        );
    }

    /// Item 4: the version hints are on until turned off, and the choice
    /// saves and reads back.
    #[test]
    fn version_hints_are_on_until_turned_off() {
        let path = temp("version-hints");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_from(&path).unwrap().version_hints);
        assert!(Config::default().version_hints);
        let chosen = Config {
            version_hints: false,
            ..Config::default()
        };
        chosen.save_keys_to(&path, &["version_hints"]).unwrap();
        assert!(!Config::load_from(&path).unwrap().version_hints);
        assert_eq!(Config::default().changed_keys(&chosen), ["version_hints"]);
        let _ = std::fs::remove_file(path);
    }

    /// PC6: this computer tells its computers how to wake it unless turned
    /// off, and the choice saves and reads back.
    #[test]
    fn telling_computers_how_to_wake_this_one_is_on_until_turned_off() {
        let path = temp("computer-wake-facts");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_from(&path).unwrap().computer_wake_facts);
        assert!(Config::default().computer_wake_facts);
        let chosen = Config {
            computer_wake_facts: false,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_wake_facts"])
            .unwrap();
        assert!(!Config::load_from(&path).unwrap().computer_wake_facts);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_wake_facts"]
        );
    }

    /// PC3: the clipboard follows a computer's window unless turned off,
    /// and the choice saves and reads back.
    #[test]
    fn a_computers_window_clipboard_is_on_until_turned_off() {
        let path = temp("computer-view-clipboard");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_from(&path).unwrap().computer_view_clipboard);
        assert!(Config::default().computer_view_clipboard);
        let chosen = Config {
            computer_view_clipboard: false,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_view_clipboard"])
            .unwrap();
        assert!(!Config::load_from(&path).unwrap().computer_view_clipboard);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_clipboard"]
        );
    }

    /// PC2: the stats over a computer's window are off until chosen, and
    /// the choice saves and reads back.
    #[test]
    fn a_computers_window_stats_are_off_until_chosen() {
        let path = temp("computer-view-stats");
        std::fs::write(&path, "").unwrap();
        assert!(!Config::load_from(&path).unwrap().computer_view_stats);
        assert!(!Config::default().computer_view_stats);
        let chosen = Config {
            computer_view_stats: true,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_view_stats"])
            .unwrap();
        assert!(Config::load_from(&path).unwrap().computer_view_stats);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_stats"]
        );
    }

    /// PC4: the window's keyboard grab is on until turned off, and the
    /// choice saves and reads back.
    #[test]
    fn a_computers_window_grabs_the_keys_until_turned_off() {
        let path = temp("computer-view-grab");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_from(&path).unwrap().computer_view_grab_keys);
        assert!(Config::default().computer_view_grab_keys);
        let chosen = Config {
            computer_view_grab_keys: false,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_view_grab_keys"])
            .unwrap();
        assert!(!Config::load_from(&path).unwrap().computer_view_grab_keys);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_grab_keys"]
        );
    }

    /// Fine scrolling: smooth until turned off, and the choice saves and
    /// reads back.
    #[test]
    fn scrolling_is_smooth_until_turned_off() {
        let path = temp("smooth-scrolling");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_from(&path).unwrap().smooth_scrolling);
        assert!(Config::default().smooth_scrolling);
        let chosen = Config {
            smooth_scrolling: false,
            ..Config::default()
        };
        chosen.save_keys_to(&path, &["smooth_scrolling"]).unwrap();
        assert!(!Config::load_from(&path).unwrap().smooth_scrolling);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["smooth_scrolling"]
        );
    }

    /// The app waits for the display's refresh to show a picture until
    /// told not to, and the choice saves and reads back.
    #[test]
    fn the_app_waits_for_the_displays_refresh_until_told_not_to() {
        let path = temp("display-no-vsync");
        std::fs::write(&path, "").unwrap();
        assert!(!Config::load_from(&path).unwrap().display_no_vsync);
        assert!(!Config::default().display_no_vsync);
        let chosen = Config {
            display_no_vsync: true,
            ..Config::default()
        };
        chosen.save_keys_to(&path, &["display_no_vsync"]).unwrap();
        assert!(Config::load_from(&path).unwrap().display_no_vsync);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["display_no_vsync"]
        );
    }

    /// PC5: the window decodes on the graphics card until turned off, and the
    /// choice saves and reads back.
    #[test]
    fn a_computers_window_decodes_on_the_card_until_turned_off() {
        let path = temp("computer-view-hw-decode");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_from(&path).unwrap().computer_view_hw_decode);
        assert!(Config::default().computer_view_hw_decode);
        let chosen = Config {
            computer_view_hw_decode: false,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_view_hw_decode"])
            .unwrap();
        assert!(!Config::load_from(&path).unwrap().computer_view_hw_decode);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_hw_decode"]
        );
    }

    /// PC5: the window asks for HEVC until turned off, and the choice saves
    /// and reads back.
    #[test]
    fn a_computers_window_asks_for_hevc_until_turned_off() {
        let path = temp("computer-view-hevc");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_from(&path).unwrap().computer_view_hevc);
        assert!(Config::default().computer_view_hevc);
        let chosen = Config {
            computer_view_hevc: false,
            ..Config::default()
        };
        chosen.save_keys_to(&path, &["computer_view_hevc"]).unwrap();
        assert!(!Config::load_from(&path).unwrap().computer_view_hevc);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_hevc"]
        );
    }

    /// Phase 1a of the window handoff: the window asks the other computer
    /// to send nothing while its screen is still until turned off, and the
    /// choice saves and reads back.
    #[test]
    fn a_computers_window_asks_for_no_idle_repeats_until_turned_off() {
        let path = temp("computer-view-no-idle-repeats");
        std::fs::write(&path, "").unwrap();
        assert!(
            Config::load_from(&path)
                .unwrap()
                .computer_view_no_idle_repeats
        );
        assert!(Config::default().computer_view_no_idle_repeats);
        let chosen = Config {
            computer_view_no_idle_repeats: false,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_view_no_idle_repeats"])
            .unwrap();
        assert!(
            !Config::load_from(&path)
                .unwrap()
                .computer_view_no_idle_repeats
        );
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_no_idle_repeats"]
        );
    }

    /// The window draws the other computer's pointer itself until turned
    /// off, and the choice saves and reads back.
    #[test]
    fn a_computers_window_draws_its_pointer_until_turned_off() {
        let path = temp("computer-view-local-cursor");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_from(&path).unwrap().computer_view_local_cursor);
        assert!(Config::default().computer_view_local_cursor);
        let chosen = Config {
            computer_view_local_cursor: false,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_view_local_cursor"])
            .unwrap();
        assert!(!Config::load_from(&path).unwrap().computer_view_local_cursor);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_local_cursor"]
        );
    }

    /// PC8: the window locks the other computer as it closes only once
    /// chosen, and the choice saves and reads back.
    #[test]
    fn a_computers_window_locks_it_on_close_only_once_chosen() {
        let path = temp("computer-view-lock");
        std::fs::write(&path, "").unwrap();
        assert!(
            !Config::load_from(&path)
                .unwrap()
                .computer_view_lock_on_close
        );
        assert!(!Config::default().computer_view_lock_on_close);
        let chosen = Config {
            computer_view_lock_on_close: true,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_view_lock_on_close"])
            .unwrap();
        assert!(
            Config::load_from(&path)
                .unwrap()
                .computer_view_lock_on_close
        );
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_lock_on_close"]
        );
    }

    /// Item 8: a computer's screen window fits the other screen to itself
    /// only once chosen, and the choice saves and reads back.
    #[test]
    fn a_computers_window_fits_the_screen_only_once_chosen() {
        let path = temp("computer-view-fit");
        std::fs::write(&path, "").unwrap();
        assert!(!Config::load_from(&path).unwrap().computer_view_fit);
        assert!(!Config::default().computer_view_fit);
        let chosen = Config {
            computer_view_fit: true,
            ..Config::default()
        };
        chosen.save_keys_to(&path, &["computer_view_fit"]).unwrap();
        assert!(Config::load_from(&path).unwrap().computer_view_fit);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_fit"]
        );
    }

    /// Keys by position: a computer's screen window types text unless
    /// chosen, and the choice saves and reads back.
    #[test]
    fn a_computers_window_sends_keys_by_position_only_once_chosen() {
        let path = temp("computer-view-scancodes");
        std::fs::write(&path, "").unwrap();
        assert!(!Config::load_from(&path).unwrap().computer_view_scancodes);
        assert!(!Config::default().computer_view_scancodes);
        let chosen = Config {
            computer_view_scancodes: true,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_view_scancodes"])
            .unwrap();
        assert!(Config::load_from(&path).unwrap().computer_view_scancodes);
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_scancodes"]
        );
    }

    /// PC10: the screen window's microphone is the system's default until
    /// one is named, and a name saves and reads back.
    #[test]
    fn a_computers_window_mic_is_the_default_until_named() {
        let path = temp("computer-view-mic");
        std::fs::write(&path, "").unwrap();
        assert_eq!(
            Config::load_from(&path).unwrap().computer_view_mic_device,
            None
        );
        assert_eq!(Config::default().computer_view_mic_device, None);
        let chosen = Config {
            computer_view_mic_device: Some("USB Audio".into()),
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["computer_view_mic_device"])
            .unwrap();
        assert_eq!(
            Config::load_from(&path)
                .unwrap()
                .computer_view_mic_device
                .as_deref(),
            Some("USB Audio")
        );
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["computer_view_mic_device"]
        );
    }

    #[test]
    fn shared_input_keys_save_and_read_back() {
        let path = temp("shared-input-keys");
        let mut config = Config::load_from(&path).unwrap();
        config.shared_input = true;
        config.shared_input_drive = false;
        config.shared_input_hotkey = "ctrl+alt+left".to_string();
        config.shared_input_game_lock = false;
        config.shared_input_lock_programs = vec!["Blender.exe".to_string(), "gimp".to_string()];
        config.shared_input_clipboard = false;
        config.shared_input_files = false;
        config.shared_input_sound = true;
        config.shared_input_low_latency = false;
        config.save_to(&path).unwrap();
        let back = Config::load_from(&path).unwrap();
        assert!(back.shared_input);
        assert!(!back.shared_input_drive);
        assert_eq!(back.shared_input_hotkey, "ctrl+alt+left");
        assert!(!back.shared_input_game_lock);
        assert_eq!(back.shared_input_lock_programs, ["Blender.exe", "gimp"]);
        assert!(!back.shared_input_clipboard);
        assert!(!back.shared_input_files);
        assert!(back.shared_input_sound);
        assert!(!back.shared_input_low_latency);
        // An empty key (the switch by key off) saves too, rather than
        // reading back as the default.
        let mut off = back.clone();
        off.shared_input_hotkey = String::new();
        off.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).unwrap().shared_input_hotkey, "");
        // Each key is one the page and `changed_keys` know.
        for key in [
            "shared_input",
            "shared_input_drive",
            "shared_input_hotkey",
            "shared_input_game_lock",
            "shared_input_lock_programs",
            "shared_input_clipboard",
            "shared_input_files",
            "shared_input_sound",
            "shared_input_low_latency",
        ] {
            assert!(Config::KNOWN_KEYS.contains(&key), "{key}");
        }
        assert_eq!(
            Config::default().changed_keys(&back),
            [
                "shared_input",
                "shared_input_drive",
                "shared_input_hotkey",
                "shared_input_game_lock",
                "shared_input_lock_programs",
                "shared_input_clipboard",
                "shared_input_files",
                "shared_input_sound",
                "shared_input_low_latency",
            ]
        );
    }

    #[test]
    fn files_cross_the_internet_road_by_default_and_the_choice_saves() {
        assert!(Config::default().internet_files);
        assert!(Config::default().keep_file_dates, "K1: on by default");
        let path = temp("internet-files");
        let mut config = Config::load_from(&path).unwrap();
        assert!(config.internet_files, "a file without the key");
        config.internet_files = false;
        config.save_to(&path).unwrap();
        assert!(!Config::load_from(&path).unwrap().internet_files);
    }

    #[test]
    fn bluetooth_fallback_defaults_on() {
        assert!(Config::default().bluetooth_fallback);
        assert!(Config::KNOWN_KEYS.contains(&"bluetooth_fallback"));
        let path = temp("bluetooth-fallback");
        let mut config = Config::load_from(&path).unwrap();
        assert!(config.bluetooth_fallback, "a file without the key");
        std::fs::write(&path, "control_port = 1800\n").unwrap();
        assert!(Config::load_from(&path).unwrap().bluetooth_fallback);
        config.bluetooth_fallback = false;
        config.save_to(&path).unwrap();
        assert!(!Config::load_from(&path).unwrap().bluetooth_fallback);
    }

    #[test]
    fn a_slow_link_may_lower_the_frame_rate_by_default_and_the_choice_saves() {
        assert!(Config::default().slow_link_frame_rate);
        let path = temp("slow-link-fps");
        let mut config = Config::load_from(&path).unwrap();
        assert!(config.slow_link_frame_rate, "a file without the key");
        config.slow_link_frame_rate = false;
        config.save_to(&path).unwrap();
        assert!(!Config::load_from(&path).unwrap().slow_link_frame_rate);
        assert!(Config::default().laser_pointer, "G4: on by default");
        assert!(Config::default().draw_on_screen);
    }

    #[test]
    fn smooth_keyframes_are_on_by_default_and_the_choice_saves() {
        assert!(Config::default().smooth_keyframes);
        let path = temp("smooth-keyframes");
        let mut config = Config::load_from(&path).unwrap();
        assert!(config.smooth_keyframes, "a file without the key");
        config.smooth_keyframes = false;
        config.save_to(&path).unwrap();
        assert!(!Config::load_from(&path).unwrap().smooth_keyframes);
        assert!(Config::KNOWN_KEYS.contains(&"smooth_keyframes"));
    }

    #[test]
    fn nvenc_through_ffmpeg_is_off_by_default_and_the_choice_saves() {
        assert!(!Config::default().nvenc_through_ffmpeg);
        let path = temp("nvenc-through-ffmpeg");
        let mut config = Config::load_from(&path).unwrap();
        assert!(!config.nvenc_through_ffmpeg, "a file without the key");
        config.nvenc_through_ffmpeg = true;
        config.save_to(&path).unwrap();
        assert!(Config::load_from(&path).unwrap().nvenc_through_ffmpeg);
        assert!(Config::KNOWN_KEYS.contains(&"nvenc_through_ffmpeg"));
    }

    #[test]
    fn capture_copy_is_off_by_default_and_the_choice_saves() {
        assert!(!Config::default().capture_copy);
        let path = temp("capture-copy");
        let mut config = Config::load_from(&path).unwrap();
        assert!(!config.capture_copy, "a file without the key");
        config.capture_copy = true;
        config.save_to(&path).unwrap();
        assert!(Config::load_from(&path).unwrap().capture_copy);
        assert!(Config::KNOWN_KEYS.contains(&"capture_copy"));
    }

    #[test]
    fn contact_names_are_kept_by_default_and_the_choice_saves() {
        assert!(Config::default().sms_names);
        let path = temp("sms-names");
        let mut config = Config::load_from(&path).unwrap();
        config.sms_names = false;
        config.save_to(&path).unwrap();
        assert!(!Config::load_from(&path).unwrap().sms_names);
    }

    #[test]
    fn low_battery_warnings_are_on_by_default_and_the_choice_saves() {
        assert!(Config::default().phone_battery_alerts);
        let path = temp("battery-alerts");
        let mut config = Config::load_from(&path).unwrap();
        config.phone_battery_alerts = false;
        config.save_to(&path).unwrap();
        assert!(!Config::load_from(&path).unwrap().phone_battery_alerts);
    }

    #[test]
    fn the_clipboard_goes_to_phones_by_default_and_the_choice_saves() {
        assert!(Config::default().clipboard_push);
        let path = temp("clipboard-push");
        let mut config = Config::load_from(&path).unwrap();
        config.clipboard_push = false;
        config.save_to(&path).unwrap();
        assert!(!Config::load_from(&path).unwrap().clipboard_push);
        assert!(
            !Config::default().computer_clipboard,
            "the clipboard crosses to other computers only when asked (2g)"
        );
        assert!(Config::default().kdeconnect_compat, "on by default (3a)");
    }

    #[test]
    fn windows_are_lent_until_turned_off_and_the_choice_saves() {
        assert!(
            Config::default().lend_windows,
            "on by default, for the owner's own computers"
        );
        let path = temp("lend-windows");
        let mut config = Config::load_from(&path).unwrap();
        assert!(config.lend_windows, "a file without the key");
        config.lend_windows = false;
        config.save_to(&path).unwrap();
        assert!(!Config::load_from(&path).unwrap().lend_windows);
        Config::default().save_to(&path).unwrap();
        assert!(
            Config::load_from(&path).unwrap().lend_windows,
            "turned back on"
        );
    }

    #[test]
    fn a_borrowed_window_follows_its_windows_size_until_turned_off() {
        let path = temp("borrowed-follows");
        std::fs::write(&path, "").unwrap();
        assert!(
            Config::load_from(&path)
                .unwrap()
                .borrowed_window_follows_size
        );
        assert!(Config::default().borrowed_window_follows_size);
        let chosen = Config {
            borrowed_window_follows_size: false,
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["borrowed_window_follows_size"])
            .unwrap();
        assert!(
            !Config::load_from(&path)
                .unwrap()
                .borrowed_window_follows_size
        );
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["borrowed_window_follows_size"]
        );
    }

    #[test]
    fn dragging_a_window_across_is_on_until_turned_off_and_the_choices_save() {
        let config = Config::default();
        assert!(
            config.drag_windows_across,
            "on by default (it needs lend_windows and the shared keyboard and mouse too)"
        );
        assert_eq!(config.drag_window_trigger, "mod", "needs the modifier");
        let path = temp("drag-windows");
        std::fs::write(&path, "").unwrap();
        assert!(Config::load_from(&path).unwrap().drag_windows_across);
        assert_eq!(Config::load_from(&path).unwrap().drag_window_trigger, "mod");
        let chosen = Config {
            drag_windows_across: false,
            drag_window_trigger: "any".to_string(),
            ..Config::default()
        };
        chosen
            .save_keys_to(&path, &["drag_windows_across", "drag_window_trigger"])
            .unwrap();
        let read = Config::load_from(&path).unwrap();
        assert!(!read.drag_windows_across);
        assert_eq!(read.drag_window_trigger, "any");
        assert_eq!(
            Config::default().changed_keys(&chosen),
            ["drag_windows_across", "drag_window_trigger"]
        );
    }

    #[test]
    fn links_from_phones_open_by_default_and_the_choice_saves() {
        assert!(Config::default().open_links);
        let path = temp("open-links");
        let mut config = Config::load_from(&path).unwrap();
        config.open_links = false;
        config.save_to(&path).unwrap();
        assert!(!Config::load_from(&path).unwrap().open_links);
    }

    #[test]
    fn notification_and_text_settings_have_safe_defaults_and_save() {
        let config = Config::default();
        assert!(config.phone_notifications && config.sms_notify);
        assert_eq!(
            (config.notifications_per_minute, config.sms_keep),
            (20, 1000)
        );
        let path = temp("notify-settings");
        let mut config = Config::load_from(&path).unwrap();
        config.notifications_per_minute = 5;
        config.sms_notify = false;
        config.dht_publish = DhtPublish::Off;
        config.relay_urls = vec!["https://relay.example.org".into()];
        config.save_to(&path).unwrap();
        let back = Config::load_from(&path).unwrap();
        assert_eq!(back.notifications_per_minute, 5);
        assert!(!back.sms_notify);
        assert_eq!(back.dht_publish, DhtPublish::Off);
        assert_eq!(
            back.relay_urls,
            vec!["https://relay.example.org".to_string()]
        );
        let mut cleared = back;
        cleared.relay_urls.clear();
        cleared.save_to(&path).unwrap();
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("relay_urls"),
            "an emptied list leaves the file"
        );
    }

    #[test]
    fn a_missing_file_is_the_defaults() {
        let path = temp("missing");
        let config = Config::load_from(&path).unwrap();
        assert_eq!(config.control_port, 1716);
        assert!(config.pairing_required);
        assert!(config.lan_discovery, "announced on the network by default");
        assert!(
            config.internet_path,
            "reachable from the internet by default"
        );
    }

    #[test]
    fn saving_changes_only_the_edited_keys_and_keeps_comments() {
        let path = temp("edit");
        let original = "# my notes
control_port = 1800 # keep
future_key = \"x\"
";
        std::fs::write(&path, original).unwrap();
        let mut config = Config::load_from(&path).unwrap();
        config.save_to(&path).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            original,
            "an unchanged save is byte-identical"
        );
        config.allow_hevc = true;
        config.save_to(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("# my notes") && saved.contains("future_key = \"x\""));
        assert!(saved.contains("control_port = 1800 # keep"));
        assert!(saved.contains("allow_hevc = true"));
        assert_eq!(Config::load_from(&path).unwrap().control_port, 1800);
    }

    #[test]
    fn turning_lan_discovery_off_is_saved_and_read_back() {
        let path = temp("lan");
        let mut config = Config::load_from(&path).unwrap();
        config.lan_discovery = false;
        config.save_to(&path).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("lan_discovery = false")
        );
        assert!(!Config::load_from(&path).unwrap().lan_discovery);
    }

    #[test]
    fn turning_the_internet_path_off_is_saved_and_read_back() {
        let path = temp("internet");
        let mut config = Config::load_from(&path).unwrap();
        config.internet_path = false;
        config.save_to(&path).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("internet_path = false")
        );
        assert!(!Config::load_from(&path).unwrap().internet_path);
    }

    #[test]
    fn invalid_toml_is_an_error_not_defaults() {
        let path = temp("bad");
        std::fs::write(&path, "control_port = [").unwrap();
        assert!(matches!(
            Config::load_from(&path),
            Err(ConfigError::Parse { .. })
        ));
    }

    #[test]
    fn capture_backend_defaults_to_auto_and_parses_override() {
        let default: Config = toml::from_str("").unwrap();
        assert!(matches!(default.capture_backend, CaptureBackend::Auto));
        let pinned: Config = toml::from_str("capture_backend = \"portal\"").unwrap();
        assert!(matches!(pinned.capture_backend, CaptureBackend::Portal));
        assert!(toml::from_str::<Config>("capture_backend = \"v4l2\"").is_err());
    }
}
