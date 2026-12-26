//! The question a Quick Share offer puts: who, what, and the number both
//! screens show. The files are `pocketdesk_core::local::quick_share`.

use std::path::Path;

use eframe::egui::{self, RichText};
use pocketdesk_core::local::quick_share::{self as wire, Offer};

use crate::words::human_size;

pub const TITLE: &str = "Files offered with Quick Share";
pub const TAKE: &str = "Take them";
pub const REFUSE: &str = "No";

/// The offers that wait, between frames.
#[derive(Default)]
pub struct OfferPrompt {
    offers: Vec<Offer>,
    /// Answered, and maybe still listed.
    answered: Vec<String>,
    raised: Vec<String>,
}

impl OfferPrompt {
    pub fn refresh(&mut self, state_dir: &Path, running: bool, now_unix: u64) {
        let offers = if running {
            wire::read_offers(state_dir, now_unix)
        } else {
            Vec::new()
        };
        self.answered
            .retain(|id| offers.iter().any(|o| &o.id == id));
        self.offers = offers;
        self.offers.retain(|o| !self.answered.contains(&o.id));
    }

    /// Whether one came that the window was not yet raised for.
    pub fn any_new(&mut self) -> bool {
        let ids: Vec<String> = self.offers.iter().map(|o| o.id.clone()).collect();
        let new = ids.iter().any(|id| !self.raised.contains(id));
        self.raised = ids;
        new
    }

    /// Ask about the first; what went wrong answering it.
    pub fn show(&mut self, ctx: &egui::Context, state_dir: &Path, now_unix: u64) -> Option<String> {
        let offer = self.offers.first()?.clone();
        let mut answer = None;
        egui::Window::new(TITLE)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(format!(
                    "\"{}\" wants to send {} ({}):",
                    offer.from,
                    match offer.count {
                        1 => "a file".to_string(),
                        n => format!("{n} files"),
                    },
                    human_size(offer.bytes)
                ));
                for name in &offer.names {
                    ui.add(egui::Label::new(name).truncate());
                }
                if offer.count > offer.names.len() {
                    ui.label(format!("and {} more", offer.count - offer.names.len()));
                }
                ui.add_space(8.0);
                ui.label(RichText::new(&offer.pin).monospace().strong().size(28.0));
                ui.label("Take them only if the sending screen shows this number too.");
                ui.label(
                    RichText::new(format!(
                        "Refused in {}s if you do nothing.",
                        offer.remaining(now_unix)
                    ))
                    .color(crate::theme::muted(ui)),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(TAKE).clicked() {
                        answer = Some(true);
                    }
                    if ui.button(REFUSE).clicked() {
                        answer = Some(false);
                    }
                });
            });
        let accept = answer?;
        // Kept until its answer is, so it can be answered again.
        if let Err(e) = wire::answer(state_dir, &offer.id, accept, now_unix) {
            return Some(format!("Could not answer the offer: {e}"));
        }
        self.offers.remove(0);
        self.answered.push(offer.id);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn an_offer_is_asked_about_once_and_answered() {
        let dir = std::env::temp_dir().join(format!("pd-qs-ask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let offer = Offer {
            id: "offer-1".into(),
            from: "Test Phone".into(),
            pin: "0427".into(),
            names: vec!["holiday.jpg".into(), "notes.pdf".into()],
            count: 9,
            bytes: 12_000_000,
            asked_unix: 1000,
        };
        wire::write_offers(&dir, std::slice::from_ref(&offer)).unwrap();
        let mut prompt = OfferPrompt::default();
        prompt.refresh(&dir, false, 1010);
        assert!(!prompt.any_new(), "no server, no offer");
        prompt.refresh(&dir, true, 1010);
        assert!(prompt.any_new());
        assert!(!prompt.any_new(), "the window comes up once");
        let state = dir.clone();
        let mut ui = egui_kittest::Harness::builder()
            .with_size(egui::vec2(720.0, 480.0))
            .build_ui(move |ui| {
                prompt.refresh(&state, true, 1010);
                assert_eq!(prompt.show(ui.ctx(), &state, 1010), None);
            });
        ui.run_steps(3);
        assert!(ui.query_by_label("0427").is_some());
        assert!(ui.query_by_label_contains("Test Phone").is_some());
        assert!(ui.query_by_label("and 7 more").is_some());
        assert!(
            ui.query_by_label("Refused in 50s if you do nothing.")
                .is_some()
        );
        ui.get_by_label(TAKE).click();
        ui.run_steps(3);
        assert!(ui.query_by_label("0427").is_none(), "answered, so gone");
        assert_eq!(wire::take_answer(&dir, "offer-1", 1011), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
