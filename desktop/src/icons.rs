//! The pages' icons down the left and on the cards, drawn as lines in the
//! colour of the text beside them: no image files, and sharp at any scale.
//! Each is laid out on a grid 24 wide and 24 high.

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, StrokeKind, vec2};

/// The side of an icon beside a line of text.
pub const SIZE: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Home,
    Link,
    Devices,
    Keyboard,
    Eye,
    File,
    Message,
    Bell,
    Folder,
    Grid,
    Clipboard,
    Clock,
    Sliders,
    Pulse,
    Lines,
    Phone,
    Computer,
}

/// The icon of a page.
pub fn of(tab: crate::app::Tab) -> Icon {
    use crate::app::Tab;
    match tab {
        Tab::Status => Icon::Home,
        Tab::Pair => Icon::Link,
        Tab::Devices => Icon::Devices,
        Tab::KeyboardMouse => Icon::Keyboard,
        Tab::Sessions => Icon::Eye,
        Tab::Files => Icon::File,
        Tab::Messages => Icon::Message,
        Tab::Notifications => Icon::Bell,
        Tab::Phone => Icon::Folder,
        Tab::Apps => Icon::Grid,
        Tab::Clipboard => Icon::Clipboard,
        Tab::Activity => Icon::Clock,
        Tab::Settings => Icon::Sliders,
        Tab::Diagnostics => Icon::Pulse,
        Tab::Logs => Icon::Lines,
    }
}

/// Draw `icon` over `rect` in `color`.
pub fn paint(painter: &egui::Painter, icon: Icon, rect: Rect, color: Color32) {
    let scale = rect.width().min(rect.height()) / 24.0;
    let at = |x: f32, y: f32| -> Pos2 { rect.min + vec2(x, y) * scale };
    let stroke = Stroke::new((1.9 * scale).max(1.2), color);
    let line = |points: &[(f32, f32)]| {
        let points: Vec<Pos2> = points.iter().map(|(x, y)| at(*x, *y)).collect();
        painter.line(points, stroke);
    };
    let frame = |x: f32, y: f32, w: f32, h: f32, corner: f32| {
        painter.rect_stroke(
            Rect::from_min_size(at(x, y), vec2(w, h) * scale),
            corner * scale,
            stroke,
            StrokeKind::Middle,
        );
    };
    let ring = |x: f32, y: f32, r: f32| {
        painter.circle_stroke(at(x, y), r * scale, stroke);
    };
    let dot = |x: f32, y: f32| {
        painter.circle_filled(at(x, y), 1.3 * scale, color);
    };
    match icon {
        Icon::Home => {
            line(&[(3.0, 11.5), (12.0, 4.0), (21.0, 11.5)]);
            line(&[(5.5, 9.5), (5.5, 20.0), (18.5, 20.0), (18.5, 9.5)]);
            line(&[(10.0, 20.0), (10.0, 14.0), (14.0, 14.0), (14.0, 20.0)]);
        }
        // Two devices' halves of one link.
        Icon::Link => {
            line(&[(10.0, 7.0), (7.0, 7.0), (4.0, 8.5), (3.0, 12.0)]);
            line(&[(3.0, 12.0), (4.0, 15.5), (7.0, 17.0), (10.0, 17.0)]);
            line(&[(14.0, 7.0), (17.0, 7.0), (20.0, 8.5), (21.0, 12.0)]);
            line(&[(21.0, 12.0), (20.0, 15.5), (17.0, 17.0), (14.0, 17.0)]);
            line(&[(8.5, 12.0), (15.5, 12.0)]);
        }
        Icon::Devices => {
            line(&[
                (12.0, 17.0),
                (3.0, 17.0),
                (3.0, 5.0),
                (19.0, 5.0),
                (19.0, 7.5),
            ]);
            line(&[(8.0, 20.0), (12.0, 20.0)]);
            frame(15.0, 10.5, 6.5, 10.0, 1.5);
        }
        Icon::Keyboard => {
            frame(2.5, 6.0, 19.0, 12.0, 2.0);
            for x in [6.5, 10.2, 13.8, 17.5] {
                dot(x, 10.0);
            }
            line(&[(8.0, 14.2), (16.0, 14.2)]);
        }
        Icon::Eye => {
            line(&[
                (2.5, 12.0),
                (6.0, 8.0),
                (12.0, 6.0),
                (18.0, 8.0),
                (21.5, 12.0),
                (18.0, 16.0),
                (12.0, 18.0),
                (6.0, 16.0),
                (2.5, 12.0),
            ]);
            ring(12.0, 12.0, 2.8);
        }
        Icon::File => {
            line(&[
                (14.0, 3.5),
                (6.0, 3.5),
                (6.0, 20.5),
                (18.5, 20.5),
                (18.5, 8.0),
                (14.0, 3.5),
            ]);
            line(&[(14.0, 3.5), (14.0, 8.0), (18.5, 8.0)]);
        }
        Icon::Message => line(&[
            (4.0, 5.0),
            (20.0, 5.0),
            (20.0, 16.0),
            (10.5, 16.0),
            (6.5, 20.0),
            (6.5, 16.0),
            (4.0, 16.0),
            (4.0, 5.0),
        ]),
        Icon::Bell => {
            line(&[
                (4.5, 17.0),
                (6.5, 14.5),
                (6.5, 10.0),
                (8.5, 6.0),
                (12.0, 4.5),
                (15.5, 6.0),
                (17.5, 10.0),
                (17.5, 14.5),
                (19.5, 17.0),
                (4.5, 17.0),
            ]);
            line(&[(10.0, 20.0), (14.0, 20.0)]);
        }
        Icon::Folder => line(&[
            (3.0, 5.5),
            (9.5, 5.5),
            (12.0, 8.0),
            (21.0, 8.0),
            (21.0, 19.0),
            (3.0, 19.0),
            (3.0, 5.5),
        ]),
        Icon::Grid => {
            for (x, y) in [(4.0, 4.0), (13.5, 4.0), (4.0, 13.5), (13.5, 13.5)] {
                frame(x, y, 6.5, 6.5, 1.5);
            }
        }
        Icon::Clipboard => {
            frame(5.0, 5.0, 14.0, 16.0, 2.0);
            painter.rect_filled(
                Rect::from_min_max(at(9.0, 2.8), at(15.0, 7.0)),
                scale,
                color,
            );
            line(&[(8.5, 12.0), (15.5, 12.0)]);
            line(&[(8.5, 16.0), (13.0, 16.0)]);
        }
        Icon::Clock => {
            ring(12.0, 12.0, 8.5);
            line(&[(12.0, 7.0), (12.0, 12.0), (15.5, 14.0)]);
        }
        Icon::Sliders => {
            for (y, knob) in [(6.0, 15.0), (12.0, 8.0), (18.0, 16.0)] {
                line(&[(3.5, y), (knob - 2.4, y)]);
                line(&[(knob + 2.4, y), (20.5, y)]);
                ring(knob, y, 2.4);
            }
        }
        Icon::Pulse => line(&[
            (2.5, 12.5),
            (7.0, 12.5),
            (9.5, 6.0),
            (14.0, 18.5),
            (16.5, 12.5),
            (21.5, 12.5),
        ]),
        Icon::Lines => {
            for (y, to) in [(6.0, 20.0), (10.0, 16.0), (14.0, 20.0), (18.0, 12.0)] {
                line(&[(4.0, y), (to, y)]);
            }
        }
        Icon::Phone => {
            frame(6.5, 3.0, 11.0, 18.0, 2.5);
            line(&[(10.5, 17.8), (13.5, 17.8)]);
        }
        Icon::Computer => {
            frame(3.0, 4.5, 18.0, 12.0, 2.0);
            line(&[(12.0, 16.5), (12.0, 20.0)]);
            line(&[(8.0, 20.0), (16.0, 20.0)]);
        }
    }
}

/// A page's row down the left: its icon, its `label`, and the fill behind
/// both while it is `selected`. To the keyboard and a screen reader it is
/// the button a selectable label is.
pub fn page_row(
    ui: &mut egui::Ui,
    icon: Icon,
    selected: bool,
    label: impl Into<egui::WidgetText>,
) -> egui::Response {
    let slot = egui::Id::new("page-icon");
    let row = egui::Button::selectable(
        selected,
        (egui::Atom::custom(slot, vec2(SIZE, SIZE)), label.into()),
    )
    .gap(10.0)
    .atom_ui(ui);
    if let Some(rect) = row.rect(slot) {
        let color = ui
            .style()
            .interact_selectable(&row.response, selected)
            .text_color();
        paint(ui.painter(), icon, rect, color);
    }
    row.response
}

/// An icon in the muted colour, before a name in a list.
pub fn small(ui: &mut egui::Ui, icon: Icon) {
    let (rect, _) = ui.allocate_exact_size(vec2(SIZE, SIZE), egui::Sense::hover());
    paint(ui.painter(), icon, rect, crate::theme::muted(ui));
}

/// An icon on a round plate, at the head of a device's card.
pub fn plate(ui: &mut egui::Ui, icon: Icon, side: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
    let fill = crate::theme::pick(ui, crate::theme::ACCENT_FILL);
    let color = crate::theme::pick(ui, crate::theme::ACCENT);
    ui.painter().circle_filled(rect.center(), side / 2.0, fill);
    let inner = Rect::from_center_size(rect.center(), vec2(side, side) * 0.55);
    paint(ui.painter(), icon, inner, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Tab;

    /// No two pages share an icon: it is what the eye finds first.
    #[test]
    fn every_page_has_an_icon_of_its_own() {
        for (i, a) in Tab::ALL.iter().enumerate() {
            for b in &Tab::ALL[i + 1..] {
                assert_ne!(of(*a), of(*b), "{a:?} and {b:?}");
            }
        }
    }

    /// Each icon stays on its grid, so none touches the name beside it.
    #[test]
    fn no_icon_is_drawn_outside_its_square() {
        let cards = [Icon::Phone, Icon::Computer];
        for icon in Tab::ALL.map(of).into_iter().chain(cards) {
            let ctx = egui::Context::default();
            let square = Rect::from_min_size(Pos2::ZERO, vec2(24.0, 24.0));
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                paint(ui.painter(), icon, square, Color32::WHITE);
            });
            assert!(!output.shapes.is_empty(), "{icon:?} draws something");
            output.textures_delta.clear();
            for shape in output.shapes {
                let drawn = shape.shape.visual_bounding_rect();
                assert!(square.contains_rect(drawn), "{icon:?}: {drawn:?}");
            }
        }
    }
}
