//! The Files page's "Link for a browser": files given to, or taken from, any
//! browser on the home network, with no Pocketdesk on the other side. This
//! only asks and shows; the server makes the link
//! (`pocketdesk_core::local::browser_link` is the contract).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, TextureHandle, TextureOptions};
use pocketdesk_core::local::browser_link::{self as wire, Action, Request, Status};

use crate::pair_view::{qr_image, qr_modules};
use crate::words::human_size;

pub const MAKE: &str = "Make the link";
pub const END: &str = "End the link";
/// Said beside every link.
pub const OPEN_TO_ALL: &str =
    "Anyone on this network who has the address can open it, and it is not encrypted.";

/// How long the server may take to answer an ask.
const ANSWER_WITHIN: Duration = Duration::from_secs(8);

/// The card between frames.
#[derive(Default)]
pub struct BrowserLinkCard {
    /// Opened by its button, or because a link is on.
    open: bool,
    files: Vec<PathBuf>,
    path: String,
    receive: bool,
    picking: Option<std::thread::JoinHandle<Option<PathBuf>>>,
    status: Option<Status>,
    read: Option<Instant>,
    asked: Option<Asked>,
    error: Option<String>,
    /// The code drawn, and the address it is of.
    code: Option<(String, TextureHandle)>,
}

/// What was asked of the server, until it has answered.
struct Asked {
    /// The ask's own id: the server's word names the one it answers.
    id: String,
    at: Instant,
    start: bool,
}

impl BrowserLinkCard {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        state_dir: &Path,
        offered: bool,
        minutes: u32,
        server_running: bool,
        now_unix: u64,
    ) {
        if !offered {
            return;
        }
        if self
            .read
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
        {
            self.read = Some(Instant::now());
            self.status = wire::read_status(state_dir);
        }
        crate::theme::section(ui, "Link for a browser");
        self.answered(state_dir);
        // While an ask waits, the status is still an earlier link's.
        let on = self
            .status
            .clone()
            .filter(|s| self.asked.is_none() && server_running && s.is_on(now_unix));
        crate::theme::card(ui, |ui| {
            if let Some(status) = on {
                self.open = true;
                self.draw_on(ui, state_dir, &status, now_unix);
            } else {
                self.code = None;
                self.draw_off(ui, state_dir, minutes, server_running, now_unix);
            }
        });
        ui.add_space(12.0);
    }

    /// Leave the ask for the server; `false`, with why shown, when it could
    /// not be.
    fn ask(&mut self, state_dir: &Path, action: Action, now_unix: u64) -> bool {
        let start = matches!(action, Action::Start { .. });
        let request = Request::new(action, now_unix);
        if let Err(e) = wire::request(state_dir, &request) {
            self.error = Some(format!("Could not ask the server: {e}"));
            return false;
        }
        self.error = None;
        self.asked = Some(Asked {
            id: request.id,
            at: Instant::now(),
            start,
        });
        true
    }

    /// See whether the server has answered the ask, or not in time.
    fn answered(&mut self, state_dir: &Path) {
        let Some(asked) = &self.asked else {
            return;
        };
        let answer = self.status.as_ref().filter(|s| s.request == asked.id);
        let over = answer.is_none() && wire::take_over(state_dir, &asked.id);
        let done = if asked.start {
            answer.is_some()
        } else {
            self.status.is_none() && !wire::is_waiting(state_dir, &asked.id)
        };
        if done || over {
            self.error = if over && asked.start {
                Some(wire::REPLACED.into())
            } else {
                answer.and_then(|s| s.error.clone())
            };
        } else if asked.at.elapsed() >= ANSWER_WITHIN {
            self.error = Some("The server did not answer.".into());
        } else {
            return;
        }
        self.asked = None;
    }

    fn draw_off(
        &mut self,
        ui: &mut egui::Ui,
        state_dir: &Path,
        minutes: u32,
        server_running: bool,
        now_unix: u64,
    ) {
        ui.label(
            RichText::new(
                "For a device with no Pocketdesk: any browser on this network opens the link, to take files from here or send some.",
            )
            .color(crate::theme::muted(ui)),
        );
        if !self.open {
            if self.asked.is_some() {
                ui.ctx().request_repaint_after(Duration::from_millis(300));
            }
            if ui.button("Link for a browser…").clicked() {
                self.open = true;
            }
            return;
        }
        if self.picking.as_ref().is_some_and(|p| p.is_finished())
            && let Some(Ok(Some(path))) = self.picking.take().map(|p| p.join())
        {
            self.add(path);
        }
        let mut remove = None;
        for (n, file) in self.files.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.button("Remove").clicked() {
                    remove = Some(n);
                }
                ui.label(name_of(file))
                    .on_hover_text(file.display().to_string());
            });
        }
        if let Some(n) = remove {
            self.files.remove(n);
        }
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(
                crate::widgets::field(&mut self.path)
                    .id_salt("browser-link-path")
                    .hint_text("Path to a file to give")
                    .desired_width(360.0),
            );
            let entered = crate::keys::entered(ui, &field);
            if (ui.button("Add").clicked() || entered) && !self.path.trim().is_empty() {
                let path = PathBuf::from(self.path.trim());
                self.path.clear();
                self.add(path);
            }
            if crate::pick_file::AVAILABLE
                && ui
                    .add_enabled(self.picking.is_none(), egui::Button::new("Choose a file…"))
                    .clicked()
            {
                self.picking = Some(crate::pick_file::spawn(false));
            }
        });
        ui.checkbox(&mut self.receive, "let the browser send files here too");
        ui.label(RichText::new(OPEN_TO_ALL).color(crate::theme::muted(ui)));
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(crate::theme::bad(ui)));
        }
        if !server_running {
            ui.label("Start the server to make a link.");
            return;
        }
        let ready = self.receive || !self.files.is_empty();
        ui.horizontal(|ui| {
            let make = ui
                .add_enabled(ready && self.asked.is_none(), egui::Button::new(MAKE))
                .on_disabled_hover_text("Add a file, or let the browser send some");
            if make.clicked() {
                let action = Action::Start {
                    files: self.files.clone(),
                    receive: self.receive,
                    minutes,
                };
                self.ask(state_dir, action, now_unix);
            }
            if self.asked.is_some() {
                ui.spinner();
            } else if ui.button("Close").clicked() {
                self.open = false;
                self.error = None;
            }
            ui.label(
                RichText::new(format!("It ends by itself after {minutes} min."))
                    .color(crate::theme::muted(ui)),
            );
        });
        if self.asked.is_some() || self.picking.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(300));
        }
    }

    fn add(&mut self, path: PathBuf) {
        self.error = None;
        if path.is_dir() {
            self.error = Some("A link gives files, not a folder: add those in it.".into());
        } else if !path.is_file() || !path.is_absolute() {
            self.error = Some(format!("There is no file at {}", path.display()));
        } else if self.files.len() >= wire::MAX_FILES {
            self.error = Some(format!("At most {} files in one link.", wire::MAX_FILES));
        } else if !self.files.contains(&path) {
            self.files.push(path);
        }
    }

    fn draw_on(&mut self, ui: &mut egui::Ui, state_dir: &Path, status: &Status, now_unix: u64) {
        let Some(url) = status.urls.first() else {
            return;
        };
        ui.label("Open this in a browser on the same network, or scan it with a phone's camera:");
        for url in &status.urls {
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(url).strong().monospace()).wrap());
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(url.clone());
                }
            });
        }
        if self.code.as_ref().is_none_or(|(of, _)| of != url)
            && let Ok(modules) = qr_modules(url)
        {
            let image = qr_image(&modules, 6);
            let texture = ui
                .ctx()
                .load_texture("browser-link", image, TextureOptions::NEAREST);
            self.code = Some((url.clone(), texture));
        }
        if let Some((_, texture)) = &self.code {
            ui.add(egui::Image::new(texture).alt_text("The link as a code to scan"));
        }
        for file in &status.files {
            ui.label(format!(
                "{} ({}){}",
                file.name,
                human_size(file.size),
                match file.taken {
                    0 => String::new(),
                    1 => ", taken".to_string(),
                    n => format!(", taken {n} times"),
                }
            ));
        }
        if status.receive {
            ui.label(match status.received.len() {
                0 => "It takes files too: none came yet.".to_string(),
                1 => "It takes files too: 1 came, below.".to_string(),
                n => format!("It takes files too: {n} came, below."),
            });
        }
        ui.label(RichText::new(OPEN_TO_ALL).color(crate::theme::muted(ui)));
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(crate::theme::bad(ui)));
        }
        ui.horizontal(|ui| {
            if ui.button(END).clicked() && self.ask(state_dir, Action::Stop, now_unix) {
                self.files.clear();
                self.open = false;
            }
            let left = status.until_unix.saturating_sub(now_unix);
            ui.label(
                RichText::new(format!("It ends in {}:{:02}.", left / 60, left % 60))
                    .color(crate::theme::muted(ui)),
            );
        });
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_added_once_and_a_folder_or_nothing_says_why() {
        let dir = std::env::temp_dir().join(format!("pd-blink-card-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let mut card = BrowserLinkCard::default();
        card.add(file.clone());
        card.add(file.clone());
        assert_eq!(card.files, [file]);
        assert_eq!(card.error, None);
        card.add(dir.clone());
        assert!(card.error.as_deref().unwrap().contains("folder"));
        card.add(dir.join("gone"));
        assert!(card.error.as_deref().unwrap().contains("no file"));
        assert_eq!(card.files.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The whole way: a file by its path, the ask, the link shown with its
    /// address and code, and its end.
    #[test]
    fn a_link_is_asked_for_shown_and_ended() {
        use egui_kittest::kittest::Queryable;
        let dir = std::env::temp_dir().join(format!("pd-blink-way-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.pdf");
        std::fs::write(&file, "x").unwrap();
        let now = pocketdesk_core::local::pin::now_unix();
        let mut card = BrowserLinkCard {
            files: vec![file.clone()],
            ..Default::default()
        };
        let state = dir.clone();
        let mut ui = egui_kittest::Harness::builder()
            .with_size(egui::vec2(720.0, 900.0))
            .build_ui(move |ui| card.show(ui, &state, true, 10, true, now));
        ui.run_steps(2);
        ui.get_by_label("Link for a browser…").click();
        ui.run_steps(2);
        ui.get_by_label("let the browser send files here too")
            .click();
        ui.run_steps(2);
        ui.get_by_label(MAKE).click();
        ui.run_steps(2);
        let asked = wire::take_all(&dir, now);
        assert!(
            matches!(&asked[..], [Request { action: Action::Start { files, receive: true, minutes: 10 }, .. }] if *files == [file.clone()]),
            "{} asks",
            asked.len()
        );
        // An earlier link's word is not this ask's answer.
        let mut status = Status {
            request: "earlier".into(),
            urls: vec!["http://192.0.2.10:1739/abcdefghjk/".into()],
            files: vec![wire::Given {
                name: "notes.pdf".into(),
                size: 1,
                taken: 1,
            }],
            receive: true,
            received: vec!["photo.jpg".into()],
            until_unix: now + 600,
            updated_unix: now,
            error: None,
        };
        wire::write_status(&dir, &status).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        ui.run_steps(3);
        assert!(ui.query_by_label(&status.urls[0]).is_none());
        status.request = asked[0].id.clone();
        wire::write_status(&dir, &status).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        ui.run_steps(3);
        assert!(ui.query_by_label(&status.urls[0]).is_some());
        assert!(ui.query_by_label("The link as a code to scan").is_some());
        assert!(ui.query_by_label_contains("notes.pdf").is_some());
        assert!(ui.query_by_label_contains("1 came").is_some());
        assert!(ui.query_by_label(OPEN_TO_ALL).is_some());
        ui.get_by_label(END).click();
        ui.run_steps(2);
        let asked = wire::take_all(&dir, now);
        assert!(matches!(
            &asked[..],
            [Request {
                action: Action::Stop,
                ..
            }]
        ));
        assert!(ui.query_by_label(&status.urls[0]).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Another ask took the link's place before its address was seen.
    #[test]
    fn a_link_ended_before_it_was_shown_says_so() {
        let dir = std::env::temp_dir().join(format!("pd-blink-over-{}", std::process::id()));
        let start = Action::Start {
            files: Vec::new(),
            receive: true,
            minutes: 10,
        };
        let mut card = BrowserLinkCard::default();
        for (action, why) in [
            (start, Some(wire::REPLACED.to_string())),
            (Action::Stop, None),
        ] {
            assert!(card.ask(&dir, action, 100));
            card.answered(&dir);
            let id = card.asked.as_ref().expect("not answered yet").id.clone();
            wire::note_over(&dir, &id);
            card.answered(&dir);
            assert!(card.asked.is_none());
            assert_eq!(card.error, why);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
