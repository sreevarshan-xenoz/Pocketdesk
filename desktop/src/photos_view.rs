//! The phone's recent photos on the Phone page (C7): the newest camera
//! photos as thumbnails, with Save, Open and Copy. Refresh and each action
//! are requests the server hands to the phone; a photo is fetched only when
//! asked, through the usual transfer, into the received files, where Open
//! and Copy find it. T4: older pages ("More photos"), the camera's videos
//! among them, several saved at once, and a HEIC photo copied by the phone
//! (it puts a PNG on this computer's clipboard).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use pocketdesk_core::local::phone_photos::{self as store, Ask, Kept};
use pocketdesk_core::local::received::{self, ReceivedFile};

const REFRESH: Duration = Duration::from_secs(1);

/// How long a list waits for the phone's answer before the page says so.
const ANSWER_SECS: u64 = 15;

/// How long a fetched photo is waited for before the page says so.
const FETCH_SECS: u64 = 120;

/// A thumbnail's side on the page, in points.
const TILE: f32 = 120.0;

/// Photos chosen to save together, at most: the phone keeps 20 requests
/// waiting at once (T4 review: more were dropped).
const MAX_CHOSEN: usize = 20;

/// What to do with a photo once it is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    Save,
    Open,
    Copy,
}

/// A photo asked for and not here yet.
struct Pending {
    device: String,
    name: String,
    /// Its size as the phone said, which tells two photos of one name apart.
    size: u64,
    then: Then,
    asked_unix: u64,
}

#[derive(Default)]
pub struct PhotosView {
    kept: std::collections::BTreeMap<String, Kept>,
    read_at: Option<Instant>,
    /// Thumbnails drawn, by phone and photo (T4: kept across pages).
    textures: HashMap<(String, u64), Option<egui::TextureHandle>>,
    /// The phone and the time of the list request still waiting.
    waiting: Option<(String, u64)>,
    pending: Vec<Pending>,
    /// A full image being decoded for Copy.
    copying: Option<mpsc::Receiver<Result<egui::ColorImage, String>>>,
    /// What it said happened, until the app takes it (E5).
    notice: Option<crate::notice::Notice>,
    /// The photos chosen to save together (T4), by phone and id.
    chosen: std::collections::BTreeSet<(String, u64)>,
    /// The phones files reach now (a control link files can ride), read
    /// with the photos: only those can be asked for a photo (F3 review).
    reach: Option<pocketdesk_core::local::sessions::LiveMirror>,
}

/// The phones files reach now, from the live sessions' mirror: those
/// holding a control link files can ride (a remote alone holds none).
fn reachable(
    state_dir: &Path,
    now_unix: u64,
) -> Option<pocketdesk_core::local::sessions::LiveMirror> {
    std::fs::read_to_string(state_dir.join(pocketdesk_core::local::paths::LIVE_FILE))
        .ok()
        .and_then(|raw| pocketdesk_core::local::sessions::parse_mirror(&raw))
        .filter(|m| m.is_fresh(now_unix))
}

/// Where the photo `name` of `size` bytes (0 unknown) from `device`, asked
/// for at `since_unix`, was saved, once it is among the received files
/// (saved as `name`, or as `stem (n).ext` beside another of that name; of
/// that size, so two photos of one name are told apart).
pub fn arrived(
    rows: &[ReceivedFile],
    device: &str,
    name: &str,
    size: u64,
    since_unix: u64,
) -> Option<PathBuf> {
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    rows.iter()
        .rev()
        .filter(|r| {
            r.from == device && r.received_unix + 1 >= since_unix && (size == 0 || r.size == size)
        })
        .find(|r| {
            r.name == name
                || r.name
                    .strip_prefix(stem)
                    .and_then(|rest| rest.strip_suffix(ext))
                    .and_then(|n| n.strip_prefix(" (").and_then(|n| n.strip_suffix(')')))
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        })
        .map(|r| PathBuf::from(&r.path))
}

/// Whether a file named `name` may be opened with the system's viewer or
/// player: a picture or a video only (T4). The name is the phone's; nothing
/// else is opened from it.
pub fn openable(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        ".jpg", ".jpeg", ".png", ".webp", ".heic", ".heif", ".gif", ".bmp", ".mp4", ".mov", ".3gp",
        ".mkv", ".webm",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

/// Whether a photo named `name` is copied by the phone instead (T4): a HEIC
/// one, which this app cannot decode; the phone puts it on this computer's
/// clipboard as a PNG.
pub fn copied_by_phone(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".heic") || lower.ends_with(".heif")
}

/// How long ago a photo taken at `taken_ms` (0 unknown) was, in words.
fn taken_text(taken_ms: u64, now_unix: u64) -> String {
    if taken_ms == 0 {
        String::new()
    } else {
        crate::words::ago(now_unix, taken_ms / 1000)
    }
}

/// A tile's line under its thumbnail: when it was taken, "Video" first
/// for a video (U4: one with no time read "Video ·").
fn caption(video: bool, when: &str) -> String {
    match (video, when.is_empty()) {
        (true, true) => "Video".to_string(),
        (true, false) => format!("Video · {when}"),
        (false, _) => when.to_string(),
    }
}

/// The longest side a copied photo keeps: a phone's 50 or 108 MP photo
/// would hold gigabytes on its way to the clipboard (C7 review).
const MAX_COPY_SIDE: u32 = 4096;

/// Whether a photo named `name` can be copied: a format the app decodes.
pub fn copyable(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".webp"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// The full image at `path` for the clipboard, decoded off the UI thread,
/// turned as the camera's orientation says (a portrait photo is stored on
/// its side) and at most [`MAX_COPY_SIDE`] a side.
fn decode(path: PathBuf) -> mpsc::Receiver<Result<egui::ColorImage, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let read = || -> image::ImageResult<egui::ColorImage> {
            use image::ImageDecoder;
            let mut decoder = image::ImageReader::open(&path)?
                .with_guessed_format()?
                .into_decoder()?;
            let orientation = decoder.orientation()?;
            let mut img = image::DynamicImage::from_decoder(decoder)?;
            img.apply_orientation(orientation);
            if img.width().max(img.height()) > MAX_COPY_SIDE {
                img = img.resize(
                    MAX_COPY_SIDE,
                    MAX_COPY_SIDE,
                    image::imageops::FilterType::Triangle,
                );
            }
            // The decoded image goes as its pixels are taken.
            let rgba = img.into_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            Ok(egui::ColorImage::from_rgba_unmultiplied(
                size,
                rgba.as_raw(),
            ))
        };
        let result = read()
            .map_err(|e| format!("This photo could not be read to copy ({e}): open it instead."));
        let _ = tx.send(result);
    });
    rx
}

impl PhotosView {
    /// What this page said happened since the last call, for the app's one
    /// notice (E5).
    pub fn take_notice(&mut self) -> Option<crate::notice::Notice> {
        self.notice.take()
    }
    fn refresh(&mut self, state_dir: &Path) {
        if self.read_at.is_none_or(|t| t.elapsed() >= REFRESH) {
            self.kept = store::read(state_dir);
            self.reach = reachable(state_dir, pocketdesk_core::local::pin::now_unix());
            self.read_at = Some(Instant::now());
        }
    }

    fn ask(&mut self, state_dir: &Path, device: &str, ask: Ask, now_unix: u64) -> bool {
        match store::request(state_dir, device, ask, now_unix) {
            Ok(_) => true,
            Err(e) => {
                self.notice = crate::notice::Notice::error(format!("Could not ask the phone: {e}"));
                false
            }
        }
    }

    /// The photos part of the Phone page, for `phone`.
    pub fn show(&mut self, ui: &mut egui::Ui, state_dir: &Path, phone: &str, now_unix: u64) {
        ui.add_space(12.0);
        crate::theme::section(ui, "Recent photos");
        crate::theme::card(ui, |ui| self.photos(ui, state_dir, phone, now_unix));
    }

    /// The card's content: its buttons, and the photos the phone last named.
    fn photos(&mut self, ui: &mut egui::Ui, state_dir: &Path, phone: &str, now_unix: u64) {
        self.refresh(state_dir);
        let kept = self.kept.get(phone).cloned();
        if let Some((asking, asked)) = self.waiting.clone()
            && asking == phone
        {
            if kept.as_ref().is_some_and(|k| k.at_unix >= asked) {
                self.waiting = None;
            } else if now_unix.saturating_sub(asked) > ANSWER_SECS {
                self.waiting = None;
                self.notice = crate::notice::Notice::error(
                    "The phone did not answer. Turn on \"Recent photos on the computer\" in \
                     Pocketdesk's Settings on the phone, and \"Send files\" for it in Devices.",
                );
            }
        }
        self.finish(ui.ctx(), state_dir, now_unix);
        ui.horizontal_wrapped(|ui| {
            let label = if kept.is_some() {
                "Refresh photos"
            } else {
                "Show the phone's recent photos"
            };
            if ui.button(label).clicked() && self.ask(state_dir, phone, Ask::List, now_unix) {
                self.waiting = Some((phone.to_string(), now_unix));
                self.chosen.retain(|(p, _)| p != phone);
                self.notice = crate::notice::Notice::done("Asked the phone for its recent photos…");
            }
            if self.waiting.as_ref().is_some_and(|(p, _)| p == phone) {
                ui.spinner();
            }
            // F3: a new photo, taken on the phone, lands with the received files.
            let reaches = self.reach.as_ref().is_some_and(|m| m.files_reach(phone));
            let take = ui
                .add_enabled(reaches, egui::Button::new("Take a photo with the phone"))
                .on_hover_text("The phone shows a notification that opens its camera; the photo comes here as a received file.")
                .on_disabled_hover_text("The phone is not linked now with \"Send files\": open Pocketdesk on the phone, with \"Photos the computer asks for\" on in its Settings.");
            if take.clicked() && self.ask(state_dir, phone, Ask::Take, now_unix)
            {
                self.notice = crate::notice::Notice::done(
                    "Asked the phone: tap its notification to take the photo.",
                );
            }
        });
        let Some(kept) = kept else {
            return;
        };
        if let Some(error) = &kept.error {
            ui.label(RichText::new(error).color(crate::theme::bad(ui)));
        }
        if kept.photos.is_empty() && kept.error.is_none() {
            ui.label(
                RichText::new("No camera photos on the phone.").color(crate::theme::muted(ui)),
            );
            return;
        }
        // T4: several saved at once.
        let chosen: Vec<_> = kept
            .photos
            .iter()
            .filter(|p| self.chosen.contains(&(phone.to_string(), p.id)))
            .map(|p| (p.id, p.name.clone(), p.size))
            .collect();
        if !chosen.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(format!("Save the {} chosen", chosen.len()))
                    .clicked()
                {
                    for (id, name, size) in &chosen {
                        self.act(
                            state_dir,
                            phone,
                            *id,
                            name.clone(),
                            *size,
                            Then::Save,
                            now_unix,
                        );
                    }
                    self.notice = crate::notice::Notice::done(format!(
                        "Asked the phone for {} photos…",
                        chosen.len()
                    ));
                    self.chosen.retain(|(p, _)| p != phone);
                }
                if ui.button("Choose none").clicked() {
                    self.chosen.retain(|(p, _)| p != phone);
                }
            });
        }
        let mut action = None;
        for row in kept.photos.chunks(columns(ui)) {
            ui.horizontal_top(|ui| {
                for photo in row {
                    ui.vertical(|ui| {
                        ui.set_width(CELL);
                        let key = (phone.to_string(), photo.id);
                        let texture = self
                            .textures
                            .entry(key)
                            .or_insert_with(|| {
                                thumbnail(ui.ctx(), state_dir, phone, photo.id, photo.thumb)
                            })
                            .clone();
                        match texture {
                            Some(texture) => {
                                ui.add_sized(
                                    [CELL, TILE],
                                    egui::Image::new(&texture)
                                        .fit_to_exact_size(egui::vec2(CELL, TILE))
                                        // Its name for a screen reader (E5).
                                        .alt_text(&photo.name),
                                )
                                .on_hover_text(&photo.name);
                            }
                            None => {
                                ui.add_sized(
                                    [CELL, TILE],
                                    egui::Label::new(
                                        RichText::new("No preview").color(crate::theme::muted(ui)),
                                    ),
                                );
                            }
                        }
                        ui.horizontal(|ui| {
                            // T4: chosen to save with others.
                            let mark = (phone.to_string(), photo.id);
                            let mut on = self.chosen.contains(&mark);
                            let room =
                                self.chosen.iter().filter(|(p, _)| p == phone).count() < MAX_CHOSEN;
                            let choose = ui
                                .add_enabled(on || room, egui::Checkbox::new(&mut on, ""))
                                .on_disabled_hover_text(format!(
                                    "At most {MAX_CHOSEN} at once: save these first."
                                ));
                            let label = format!("Choose {}", photo.name);
                            choose.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::Checkbox,
                                    true,
                                    on,
                                    &label,
                                )
                            });
                            if choose.changed() {
                                if on {
                                    self.chosen.insert(mark);
                                } else {
                                    self.chosen.remove(&mark);
                                }
                            }
                            let text = caption(photo.video, &taken_text(photo.taken, now_unix));
                            ui.label(RichText::new(text).small().color(crate::theme::muted(ui)))
                                .on_hover_text(&photo.name);
                        });
                        ui.horizontal(|ui| {
                            // Each says which photo to a screen reader (E5):
                            // a page of "Save" said nothing of which.
                            let named = |response: egui::Response, what: &str| {
                                let label = format!("{what} {}", photo.name);
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        true,
                                        &label,
                                    )
                                });
                                response
                            };
                            if named(ui.small_button("Save"), "Save").clicked() {
                                action =
                                    Some((photo.id, photo.name.clone(), photo.size, Then::Save));
                            }
                            if openable(&photo.name)
                                && named(ui.small_button("Open"), "Open").clicked()
                            {
                                action =
                                    Some((photo.id, photo.name.clone(), photo.size, Then::Open));
                            }
                            if (copyable(&photo.name) || copied_by_phone(&photo.name))
                                && !photo.video
                                && named(ui.small_button("Copy"), "Copy").clicked()
                            {
                                action =
                                    Some((photo.id, photo.name.clone(), photo.size, Then::Copy));
                            }
                        });
                    });
                }
            });
            ui.add_space(6.0);
        }
        // T4: the next page, older than the last one shown.
        if let Some(before) = kept.next_before() {
            ui.horizontal(|ui| {
                if ui.button("More photos").clicked()
                    && self.ask(state_dir, phone, Ask::ListBefore(before), now_unix)
                {
                    self.waiting = Some((phone.to_string(), now_unix));
                }
                if self.waiting.as_ref().is_some_and(|(p, _)| p == phone) {
                    ui.spinner();
                }
            });
        }
        if let Some((id, name, size, then)) = action {
            self.act(state_dir, phone, id, name, size, then, now_unix);
        }
        // Thumbnails of photos no longer kept are not drawn again.
        let ids: std::collections::HashSet<u64> = kept.photos.iter().map(|p| p.id).collect();
        self.textures
            .retain(|(p, id), _| p != phone || ids.contains(id));
        self.chosen.retain(|(p, id)| p != phone || ids.contains(id));
    }

    /// Ask for a photo, unless it is already here for Open or Copy.
    #[allow(clippy::too_many_arguments)]
    fn act(
        &mut self,
        state_dir: &Path,
        phone: &str,
        id: u64,
        name: String,
        size: u64,
        then: Then,
        now_unix: u64,
    ) {
        // T4: a HEIC photo is copied by the phone, onto this computer's clipboard.
        if then == Then::Copy && copied_by_phone(&name) {
            if self.ask(state_dir, phone, Ask::Copy(id), now_unix) {
                self.notice = crate::notice::Notice::done(format!(
                    "Asked the phone to put {name} on this computer's clipboard: it is there in a few seconds, with \"Send files\" and the clipboard allowed for the phone."
                ));
            }
            return;
        }
        let rows = received::read(state_dir);
        // A photo saved earlier in this run (since the answer came) is used as it is.
        let since = self.kept.get(phone).map_or(now_unix, |k| k.at_unix);
        if then != Then::Save
            && let Some(path) = arrived(&rows, phone, &name, size, since)
        {
            self.then(path, &name, then);
            return;
        }
        if self.ask(state_dir, phone, Ask::Fetch(id), now_unix) {
            self.notice = crate::notice::Notice::done(format!("Asked the phone for {name}…"));
            self.pending.push(Pending {
                device: phone.to_string(),
                name,
                size,
                then,
                asked_unix: now_unix,
            });
        }
    }

    /// Do what a photo was fetched for, now it is at `path`.
    fn then(&mut self, path: PathBuf, name: &str, then: Then) {
        match then {
            Then::Save => {
                self.notice =
                    crate::notice::Notice::done(format!("Saved {name} to {}.", path.display()))
            }
            Then::Open => {
                self.notice = match crate::reveal::open_file(&path) {
                    Ok(()) => crate::notice::Notice::done(format!("Opened {name}.")),
                    Err(e) => crate::notice::Notice::error(format!("Could not open {name}: {e}")),
                };
            }
            Then::Copy => {
                self.notice = crate::notice::Notice::done(format!("Copying {name}…"));
                self.copying = Some(decode(path));
            }
        }
    }

    /// Photos that arrived, or waited too long; a decoded copy put on the clipboard.
    fn finish(&mut self, ctx: &egui::Context, state_dir: &Path, now_unix: u64) {
        if !self.pending.is_empty() {
            let rows = received::read(state_dir);
            let mut done = Vec::new();
            for (i, p) in self.pending.iter().enumerate() {
                // Past its time it is dropped even if it came since: Open or
                // Copy long after the click (the page left and come back to)
                // would surprise the owner (C7 review).
                if now_unix.saturating_sub(p.asked_unix) > FETCH_SECS {
                    done.push((i, None));
                } else if let Some(path) = arrived(&rows, &p.device, &p.name, p.size, p.asked_unix)
                {
                    done.push((i, Some(path)));
                }
            }
            for (i, path) in done.into_iter().rev() {
                let p = self.pending.remove(i);
                match path {
                    Some(path) => self.then(path, &p.name, p.then),
                    None => {
                        self.notice = crate::notice::Notice::error(format!(
                            "{} did not arrive. Is the phone connected, with Recent photos on?",
                            p.name
                        ))
                    }
                }
            }
            ctx.request_repaint_after(REFRESH);
        }
        if let Some(rx) = &self.copying {
            match rx.try_recv() {
                Ok(Ok(image)) => {
                    ctx.copy_image(image);
                    self.notice = crate::notice::Notice::done("Copied.");
                    self.copying = None;
                }
                Ok(Err(e)) => {
                    self.notice = crate::notice::Notice::error(e);
                    self.copying = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100))
                }
                Err(mpsc::TryRecvError::Disconnected) => self.copying = None,
            }
        }
    }
}

/// A photo's place in the grid: as wide as its three buttons.
const CELL: f32 = 168.0;

/// How many photos stand beside each other in the width there is.
fn columns(ui: &egui::Ui) -> usize {
    let gap = ui.spacing().item_spacing.x;
    (((ui.available_width() + gap) / (CELL + gap)) as usize).max(1)
}

/// A photo's thumbnail as a texture, if it was kept and reads as a picture.
fn thumbnail(
    ctx: &egui::Context,
    state_dir: &Path,
    phone: &str,
    id: u64,
    kept: bool,
) -> Option<egui::TextureHandle> {
    if !kept {
        return None;
    }
    let path = store::thumb_path(state_dir, phone, id)?;
    let bytes = std::fs::read(path).ok()?;
    // Held to a thumbnail's size before decoding: a few kilobytes can
    // declare a picture the GPU refuses, or gigabytes (C7 review).
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(store::MAX_THUMB_SIDE);
    limits.max_image_height = Some(store::MAX_THUMB_SIDE);
    limits.max_alloc = Some(8 << 20);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(
        format!("photo-{phone}-{id}"),
        color,
        egui::TextureOptions::LINEAR,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, from: &str, at: u64) -> ReceivedFile {
        ReceivedFile {
            name: name.into(),
            path: format!("C:/Downloads/{name}"),
            size: 1,
            received_unix: at,
            from: from.into(),
        }
    }

    #[test]
    fn a_fetched_photo_is_found_by_its_phone_name_and_time() {
        let rows = [
            row("IMG_1.jpg", "phone-a", 90),
            row("IMG_1 (1).jpg", "phone-b", 120),
            row("IMG_1 (2).jpg", "phone-a", 120),
        ];
        assert_eq!(
            arrived(&rows, "phone-a", "IMG_1.jpg", 0, 100),
            Some(PathBuf::from("C:/Downloads/IMG_1 (2).jpg")),
            "the newest, saved beside an older of that name"
        );
        assert_eq!(
            arrived(&rows, "phone-a", "IMG_1.jpg", 0, 130),
            None,
            "none since"
        );
        assert_eq!(
            arrived(&rows, "phone-c", "IMG_1.jpg", 0, 0),
            None,
            "another phone's"
        );
        assert_eq!(
            arrived(&[row("IMG_10.jpg", "p", 5)], "p", "IMG_1.jpg", 0, 0),
            None
        );
        assert_eq!(
            arrived(&[row("IMG_1 (x).jpg", "p", 5)], "p", "IMG_1.jpg", 0, 0),
            None
        );
    }

    #[test]
    fn two_photos_of_one_name_are_told_apart_by_size() {
        assert_eq!(
            arrived(&[row("IMG_1.jpg", "p", 5)], "p", "IMG_1.jpg", 2, 0),
            None
        );
        assert!(arrived(&[row("IMG_1.jpg", "p", 5)], "p", "IMG_1.jpg", 1, 0).is_some());
    }

    #[test]
    fn only_a_picture_is_opened() {
        for name in ["IMG_1.jpg", "a.JPEG", "b.png", "c.heic", "d.webp"] {
            assert!(openable(name), "{name}");
        }
        for name in [
            "setup.exe",
            "photo.jpg.exe",
            "x.lnk",
            "README",
            "a.svg",
            "v.mp4.exe",
        ] {
            assert!(!openable(name), "{name}");
        }
        // T4: the camera's videos open in the player.
        for name in ["VID_1.mp4", "b.MOV", "c.3gp"] {
            assert!(openable(name), "{name}");
        }
        assert!(copied_by_phone("IMG_1.HEIC") && copied_by_phone("a.heif"));
        assert!(!copied_by_phone("IMG_1.jpg"));
    }

    /// The grid from a phone's answer, driven headless (C4's harness): each
    /// photo's thumbnail and its Save, Open and Copy.
    #[test]
    fn the_grid_shows_each_photo_with_its_actions() {
        use egui_kittest::kittest::Queryable;
        use pocketdesk_core::protocol::phone_photos::{Photo, Photos};
        let dir = std::env::temp_dir().join(format!("pd-photos-view-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A real JPEG, so the thumbnail decodes as the page's would.
        let mut jpeg = Vec::new();
        image::RgbImage::from_pixel(8, 6, image::Rgb([200, 80, 40]))
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        use base64::Engine;
        let thumb = base64::engine::general_purpose::STANDARD.encode(&jpeg);
        let photo = |id: u64, name: &str| Photo {
            id,
            name: name.into(),
            taken: 0,
            size: 10,
            thumb: thumb.clone(),
            video: false,
        };
        let answer = Photos {
            photos: vec![
                photo(4, "IMG_4.heic"),
                Photo {
                    video: true,
                    ..photo(3, "VID_3.mp4")
                },
                photo(1, "IMG_1.jpg"),
                photo(2, "clip.mp4.exe"),
            ],
            error: None,
            before: None,
            more: true,
            next: None,
        };
        store::keep(&dir, "phone-a", answer, 100, &|_| true).unwrap();

        let state = dir.clone();
        let mut harness = egui_kittest::Harness::new_ui_state(
            move |ui, view: &mut PhotosView| view.show(ui, &state, "phone-a", 100),
            PhotosView::default(),
        );
        harness.run_steps(3);
        assert!(harness.query_by_label("Refresh photos").is_some());
        // Each button names its photo (E5).
        assert!(harness.query_by_label("Save IMG_1.jpg").is_some());
        assert!(harness.query_by_label("Save clip.mp4.exe").is_some());
        // Only the picture may be opened or copied.
        assert!(harness.query_by_label("Copy IMG_1.jpg").is_some());
        assert!(harness.query_by_label("Open IMG_1.jpg").is_some());
        assert!(harness.query_by_label("Open clip.mp4.exe").is_none());
        assert!(harness.query_by_label("Copy clip.mp4.exe").is_none());
        // T4: a video opens and is never copied; a HEIC photo is copied by
        // the phone; more pages; several chosen are saved together.
        assert!(harness.query_by_label("Open VID_3.mp4").is_some());
        assert!(harness.query_by_label("Copy VID_3.mp4").is_none());
        assert!(harness.query_by_label("Copy IMG_4.heic").is_some());
        assert!(harness.query_by_label("More photos").is_some());
        // One at a time: the row of the chosen appears above the grid.
        harness.get_by_label("Choose IMG_1.jpg").click();
        harness.run_steps(2);
        harness.get_by_label("Choose IMG_4.heic").click();
        harness.run_steps(2);
        harness.get_by_label("Save the 2 chosen").click();
        harness.run_steps(2);
        let asked = store::take_all(&dir, 100);
        let mut fetched: Vec<_> = asked
            .iter()
            .filter_map(|r| match r.ask {
                Ask::Fetch(id) => Some(id),
                _ => None,
            })
            .collect();
        fetched.sort();
        assert_eq!(fetched, [1, 4]);
        harness.get_by_label("Copy IMG_4.heic").click();
        harness.get_by_label("More photos").click();
        harness.run_steps(2);
        let asked: Vec<_> = store::take_all(&dir, 100)
            .into_iter()
            .map(|r| r.ask)
            .collect();
        assert!(asked.contains(&Ask::Copy(4)), "{asked:?}");
        assert!(
            asked.contains(&Ask::ListBefore(2)),
            "older than the last shown: {asked:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every photo is inside the page, on as many lines as that takes.
    #[test]
    fn the_grid_keeps_every_photo_inside_the_page() {
        use egui_kittest::kittest::Queryable;
        use pocketdesk_core::protocol::phone_photos::{Photo, Photos};
        let dir = std::env::temp_dir().join(format!("pd-photos-grid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let photos = (1..=7)
            .map(|id| Photo {
                id,
                name: format!("IMG_{id}.jpg"),
                taken: 0,
                size: 10,
                thumb: String::new(),
                video: false,
            })
            .collect();
        let answer = Photos {
            photos,
            ..Default::default()
        };
        store::keep(&dir, "phone-a", answer, 100, &|_| true).unwrap();
        for width in [200.0, 420.0, 760.0] {
            let state = dir.clone();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 2000.0))
                .build_ui_state(
                    move |ui, view: &mut PhotosView| view.show(ui, &state, "phone-a", 100),
                    PhotosView::default(),
                );
            harness.run_steps(3);
            for id in 1..=7 {
                let copy = harness.get_by_label(&format!("Copy IMG_{id}.jpg")).rect();
                assert!(copy.right() <= width, "photo {id} at {width}: {copy:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_format_the_app_decodes_is_copied() {
        for name in ["IMG_1.jpg", "a.JPEG", "b.png", "c.webp"] {
            assert!(copyable(name), "{name}");
        }
        for name in ["c.heic", "d.gif", "e.bmp", "x.exe"] {
            assert!(!copyable(name), "{name}");
        }
    }

    /// A huge photo is copied at most MAX_COPY_SIDE a side. (Turning by
    /// the camera's orientation is the image crate's, given the tag.)
    #[test]
    fn a_copied_photo_is_bounded() {
        let dir = std::env::temp_dir().join(format!("pd-photos-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wide = dir.join("wide.png");
        image::RgbImage::from_pixel(MAX_COPY_SIDE * 2, 10, image::Rgb([1, 2, 3]))
            .save(&wide)
            .unwrap();
        let copied = decode(wide).recv().unwrap().unwrap();
        assert_eq!(copied.size[0], MAX_COPY_SIDE as usize);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_videos_caption_has_no_dangling_dot() {
        assert_eq!(caption(true, ""), "Video");
        assert_eq!(caption(true, "2 hours ago"), "Video · 2 hours ago");
        assert_eq!(caption(false, "2 hours ago"), "2 hours ago");
        assert_eq!(caption(false, ""), "");
    }

    #[test]
    fn when_a_photo_was_taken_reads_as_how_long_ago() {
        assert_eq!(taken_text(0, 1_000), "");
        assert!(!taken_text(500_000, 1_000).is_empty());
    }
}
