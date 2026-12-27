//! The Phone tab (T10g): the folders a phone's owner shared, browsed from
//! here. A list or a download is a request the server hands to the phone;
//! the phone's answer is the last listing the server keeps, read again
//! every second while the tab is open.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use pocketdesk_core::local::drive::DriveInfo;
use pocketdesk_core::local::phone_files::{self as store, Kept, Kind};

use crate::icons::Icon;
use crate::model::Device;

const REFRESH: Duration = Duration::from_secs(1);

/// No phone paired, and none linked (UX 4).
pub const NONE_PAIRED: &str = "No phone is paired yet";
pub const NOT_LINKED: &str = "No phone is linked now";
/// How a phone comes to show its folders here, when none is linked.
pub const NOT_LINKED_HOW: &str = "A phone shows its folders here while it is linked: open \
     Pocketdesk on it, or turn on \"Folders the computer may open\" in its Settings to stay linked.";
pub const FILES_OFF_HOW: &str = "Turn it on in Devices to open its folders here.";
pub const NO_REACH_HOW: &str = "It is linked from away: turn on \"Files over the internet\" in \
     Settings, or join the same network.";

/// Why no phone's folders can be opened, from what is known here: none
/// linked; a linked phone's Send files off in Devices; or files cannot
/// reach it (linked from away without Files over the internet). Paired
/// phones only (not computers). The title, and how to fix it.
pub fn why_no_folders(devices: &[Device]) -> (String, &'static str) {
    let linked: Vec<&Device> = devices.iter().filter(|d| !d.computer && d.linked).collect();
    let Some(first) = linked.first() else {
        return (NOT_LINKED.to_string(), NOT_LINKED_HOW);
    };
    let files_off = |d: &Device| {
        !d.permissions
            .allows(pocketdesk_core::protocol::permissions::Capability::Files)
    };
    if let Some(off) = linked.iter().find(|d| files_off(d)) {
        let name = crate::model::device_label(devices, &off.id);
        return (format!("Send files is off for {name}"), FILES_OFF_HOW);
    }
    let name = crate::model::device_label(devices, &first.id);
    (format!("Files can't reach {name} now"), NO_REACH_HOW)
}
/// The button to Devices, where a phone's Send files is.
pub const OPEN_DEVICES: &str = "Open Devices";

/// How long a list request waits for the phone's answer before the tab says so.
const ANSWER_SECS: u64 = 15;

/// A listing older than this says how old it is.
const STALE_SECS: u64 = 30;

#[derive(Default)]
pub struct PhoneFilesView {
    /// The phone browsed.
    phone: Option<String>,
    listings: BTreeMap<String, Kept>,
    read_at: Option<Instant>,
    /// What it said happened, until the app takes it (E5).
    notice: Option<crate::notice::Notice>,
    /// The page an empty state's button asked for (E5).
    go_to: Option<crate::app::Tab>,
    /// The phone and the time of the list request still waiting for an answer.
    waiting: Option<(String, u64)>,
    /// Where the server serves the phones' folders as a drive (D8), while
    /// it does.
    drive: Option<DriveInfo>,
    /// When the drive's address was copied, for "Copied.".
    drive_copied: Option<Instant>,
}

/// The drive's address for this computer's file manager (D8), and how to
/// open it there.
pub fn drive_address(info: &DriveInfo) -> (String, &'static str) {
    if cfg!(windows) {
        (
            info.windows_path(),
            "Paste it in File Explorer's address bar, or map it as a network drive. Windows' WebDAV client opens files of up to 50 MB unless its limit is raised.",
        )
    } else {
        (
            info.dav_url(),
            "Open it in Files, Dolphin or another file manager that speaks WebDAV.",
        )
    }
}

/// What a list request waiting since `asked_unix` has come to, given the
/// phone's kept listing time: `Some(true)` answered, `Some(false)` given
/// up on, `None` still waiting.
fn answered(asked_unix: u64, kept_unix: Option<u64>, now_unix: u64) -> Option<bool> {
    if kept_unix.is_some_and(|at| at >= asked_unix) {
        Some(true)
    } else if now_unix.saturating_sub(asked_unix) > ANSWER_SECS {
        Some(false)
    } else {
        None
    }
}

impl PhoneFilesView {
    /// The page its empty state's button asked for, since the last call (E5).
    pub fn take_go_to(&mut self) -> Option<crate::app::Tab> {
        self.go_to.take()
    }
    /// What this page said happened since the last call, for the app's one
    /// notice (E5).
    pub fn take_notice(&mut self) -> Option<crate::notice::Notice> {
        self.notice.take()
    }
    fn refresh(&mut self, state_dir: &Path) {
        if self.read_at.is_some_and(|at| at.elapsed() < REFRESH) {
            return;
        }
        self.listings = store::read(state_dir);
        self.drive = pocketdesk_core::local::drive::read(state_dir);
        self.read_at = Some(Instant::now());
    }

    fn ask(
        &mut self,
        state_dir: &Path,
        phone: &str,
        kind: Kind,
        root: u32,
        path: Vec<String>,
        now_unix: u64,
    ) {
        match store::request(state_dir, phone, kind, root, &path, now_unix) {
            Ok(_) => {
                // A fetch leaves a listing's wait as it is (I3 review: it
                // dropped its spinner and its "did not answer").
                if kind == Kind::List {
                    self.waiting = Some((phone.to_string(), now_unix));
                }
                self.notice = match kind {
                    // A listing's ask shows as a spinner until it answers (I3).
                    Kind::List => None,
                    Kind::Fetch => crate::notice::Notice::done(format!(
                        "Asked the phone to send {}; it arrives where received files land.",
                        path.last().map(String::as_str).unwrap_or("it")
                    )),
                };
                self.read_at = None;
            }
            Err(e) => self.notice = crate::notice::Notice::error(format!("Not asked: {e}")),
        }
    }

    /// The phone the page shows (C7: its recent photos follow it).
    pub fn phone(&self) -> Option<&str> {
        self.phone.as_deref()
    }

    pub fn show(&mut self, ui: &mut egui::Ui, state_dir: &Path, devices: &[Device], now_unix: u64) {
        self.refresh(state_dir);
        ui.ctx().request_repaint_after(REFRESH);
        if let Some(info) = &self.drive {
            let (address, how) = drive_address(info);
            crate::theme::section(ui, "As a drive");
            crate::theme::card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(&address);
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(address.clone());
                        self.drive_copied = Some(Instant::now());
                    }
                    crate::notice::copied(ui, &mut self.drive_copied);
                });
                ui.label(RichText::new(how).small().color(crate::theme::muted(ui)));
                // N6: where a copy onto it may go.
                ui.label(
                RichText::new(
                    "Files copied onto it go only into a folder whose \"The computer may add files\" \
                     is on in Pocketdesk's Settings on the phone, with \"The phone's folders take files\" \
                     on here; elsewhere it is read-only.",
                )
                .small()
                .color(crate::theme::muted(ui)),
            );
            });
            ui.add_space(8.0);
        }
        let phones: Vec<&Device> = devices.iter().filter(|d| d.takes_files).collect();
        if phones.is_empty() {
            // The next step, with its button (E5).
            // UX 4: a card each, with its button.
            if devices.is_empty() {
                if crate::widgets::empty(
                    ui,
                    crate::icons::Icon::Folder,
                    NONE_PAIRED,
                    "The folders a paired phone shares show here.",
                    |ui| crate::widgets::primary(ui, "Pair a phone").clicked(),
                ) {
                    self.go_to = Some(crate::app::Tab::Pair);
                }
            } else {
                // PR #567 review: words for what was seen, not one cause.
                let (title, how) = why_no_folders(devices);
                if crate::widgets::empty(ui, crate::icons::Icon::Folder, &title, how, |ui| {
                    ui.button(OPEN_DEVICES).clicked()
                }) {
                    self.go_to = Some(crate::app::Tab::Devices);
                }
            }
            return;
        }
        if self
            .phone
            .as_ref()
            .is_none_or(|p| !phones.iter().any(|d| &d.id == p))
        {
            self.phone = Some(phones[0].id.clone());
        }
        let phone = self.phone.clone().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            for d in &phones {
                if ui
                    .selectable_label(d.id == phone, crate::model::device_label(devices, &d.id))
                    .clicked()
                {
                    self.phone = Some(d.id.clone());
                }
            }
        });
        if let Some((asking, asked_unix)) = self.waiting.clone() {
            let kept_unix = self.listings.get(&asking).map(|k| k.at_unix);
            match answered(asked_unix, kept_unix, now_unix) {
                Some(true) => {
                    // The listing shows: nothing to say (E5 review).
                    self.waiting = None;
                }
                Some(false) => {
                    self.waiting = None;
                    self.notice = crate::notice::Notice::error(
                        "The phone did not answer. Is it connected, with \"Send files\" on in Devices, \
                         and Pocketdesk allowed to run in the background on it?",
                    );
                }
                None => {
                    // Said while it waits (I3): a folder, Up or Refresh had
                    // shown nothing for seconds.
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!(
                            "Asking {}…",
                            crate::model::device_label(devices, &asking)
                        ));
                    });
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(250));
                }
            }
        }
        ui.add_space(6.0);
        crate::theme::section(ui, "Folders");
        crate::theme::card(ui, |ui| self.folders(ui, state_dir, &phone, now_unix));
    }

    /// The folders `phone` shares, and what the one open holds.
    fn folders(&mut self, ui: &mut egui::Ui, state_dir: &Path, phone: &str, now_unix: u64) {
        let kept = self.listings.get(phone).cloned();
        let Some(Kept { listing, at_unix }) = kept else {
            if ui.button("Show the phone's shared folders").clicked() {
                self.ask(state_dir, phone, Kind::List, 0, Vec::new(), now_unix);
            }
            return;
        };
        let age = now_unix.saturating_sub(at_unix);
        if age > STALE_SECS {
            ui.label(
                RichText::new(format!(
                    "Listed {}: Refresh to see the phone as it is now.",
                    crate::words::ago(now_unix, at_unix)
                ))
                .color(crate::theme::muted(ui)),
            );
        }
        if let Some(error) = &listing.error {
            ui.label(RichText::new(error).color(crate::theme::bad(ui)));
        }
        if listing.roots.is_empty() {
            ui.label(
                RichText::new(
                    "The phone shares no folder yet: add one in Pocketdesk's Settings on the phone, \"Folders the computer may open\".",
                )
                .color(crate::theme::muted(ui)),
            );
        }
        ui.horizontal_wrapped(|ui| {
            for root in &listing.roots {
                let here = listing.root == Some(root.id) && listing.path.is_empty();
                if ui.selectable_label(here, &root.name).clicked() {
                    self.ask(state_dir, phone, Kind::List, root.id, Vec::new(), now_unix);
                }
            }
            if ui.button("Refresh folders").clicked()
                && let Some(root) = listing.root
            {
                self.ask(
                    state_dir,
                    phone,
                    Kind::List,
                    root,
                    listing.path.clone(),
                    now_unix,
                );
            }
        });
        let Some(root) = listing.root else {
            return;
        };
        let root_name = listing
            .roots
            .iter()
            .find(|r| r.id == root)
            .map(|r| r.name.clone())
            .unwrap_or_default();
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.strong(
                std::iter::once(root_name.as_str())
                    .chain(listing.path.iter().map(String::as_str))
                    .collect::<Vec<_>>()
                    .join(" / "),
            );
            if !listing.path.is_empty() && ui.button("Up").clicked() {
                let mut up = listing.path.clone();
                up.pop();
                self.ask(state_dir, phone, Kind::List, root, up, now_unix);
            }
        });
        if listing.truncated {
            ui.label(
                RichText::new(format!(
                    "Showing the first {} entries: the folder holds more.",
                    listing.entries.len()
                ))
                .color(crate::theme::muted(ui)),
            );
        }
        // The page scrolls as a whole (E5): a scroll area of its own here
        // filled the page and pushed the photos below out of reach.
        if listing.entries.is_empty() {
            ui.label(RichText::new("This folder is empty.").color(crate::theme::muted(ui)));
        }
        for entry in &listing.entries {
            crate::widgets::thin_line(ui);
            let mut path = listing.path.clone();
            path.push(entry.name.clone());
            // The size and Download at the right; a long name goes on
            // under itself, short of them.
            let (open, fetch) = egui::Sides::new()
                .shrink_left()
                .wrap_mode(egui::TextWrapMode::Wrap)
                .show(
                    ui,
                    |ui| {
                        crate::icons::small(ui, if entry.dir { Icon::Folder } else { Icon::File });
                        if entry.dir {
                            ui.link(format!("{}/", entry.name)).clicked()
                        } else {
                            ui.label(&entry.name);
                            false
                        }
                    },
                    |ui| {
                        if entry.dir {
                            return false;
                        }
                        let fetch = ui.button("Download").clicked();
                        ui.label(
                            RichText::new(crate::words::human_size(entry.size))
                                .color(crate::theme::muted(ui)),
                        );
                        fetch
                    },
                );
            if open {
                self.ask(state_dir, phone, Kind::List, root, path, now_unix);
            } else if fetch {
                self.ask(state_dir, phone, Kind::Fetch, root, path, now_unix);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ANSWER_SECS, answered};

    /// PR #567 review: the empty card names what it saw: none linked, a
    /// linked phone's Send files off, or files that cannot reach it.
    #[test]
    fn no_folders_says_why_from_what_it_saw() {
        use super::{FILES_OFF_HOW, NO_REACH_HOW, NOT_LINKED, NOT_LINKED_HOW, why_no_folders};
        use crate::model::Device;
        use pocketdesk_core::protocol::permissions::Capability;
        let mut phone = Device {
            id: "phone-a".to_string(),
            name: Some("Pixel 8".to_string()),
            ..Default::default()
        };
        assert_eq!(
            why_no_folders(std::slice::from_ref(&phone)),
            (NOT_LINKED.to_string(), NOT_LINKED_HOW)
        );
        phone.linked = true;
        assert_eq!(
            why_no_folders(std::slice::from_ref(&phone)),
            ("Files can't reach Pixel 8 now".to_string(), NO_REACH_HOW)
        );
        phone.permissions.set(Capability::Files, false);
        assert_eq!(
            why_no_folders(std::slice::from_ref(&phone)),
            ("Send files is off for Pixel 8".to_string(), FILES_OFF_HOW)
        );
        // A computer linked is no phone.
        let computer = Device {
            id: "desk".to_string(),
            linked: true,
            computer: true,
            ..Default::default()
        };
        assert_eq!(why_no_folders(&[computer]).0, NOT_LINKED);
    }

    #[test]
    fn a_list_request_is_answered_by_a_newer_listing_or_given_up() {
        assert_eq!(answered(100, Some(100), 101), Some(true));
        assert_eq!(
            answered(100, Some(99), 101),
            None,
            "an older listing is no answer"
        );
        assert_eq!(answered(100, None, 100 + ANSWER_SECS), None);
        assert_eq!(answered(100, Some(50), 101 + ANSWER_SECS), Some(false));
    }

    #[test]
    fn sizes_read_as_people_say_them() {
        // The one way every page says a size (E5).
        let size_text = crate::words::human_size;
        assert_eq!(size_text(512), "512 B");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(5 * 1024 * 1024), "5.0 MB");
    }
}
