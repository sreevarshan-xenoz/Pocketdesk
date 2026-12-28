//! A page's Search box (J4): one look and one set of keys on every page
//! that searches what it lists.

use eframe::egui;

/// The box, filling `query`. Ctrl+F puts the cursor in it, as on
/// Settings (J2); Esc in it empties it, and that press does nothing else
/// on the page.
pub fn show(ui: &mut egui::Ui, query: &mut String) -> egui::Response {
    let response = ui.add(
        crate::widgets::field(query)
            .id_salt("search")
            .hint_text("Search")
            .desired_width(200.0),
    );
    if ui.input_mut(|i| i.consume_shortcut(&crate::keys::FIND)) {
        response.request_focus();
        response.scroll_to_me(Some(egui::Align::TOP));
    }
    if response.lost_focus() && !query.is_empty() && crate::keys::escaped(ui) {
        query.clear();
    }
    response
}
