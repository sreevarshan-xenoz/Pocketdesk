//! Small pieces the pages share (UX 1): the line that says why a control
//! is off, next to it, with the fix when there is one; and what a page
//! asks the app to do for it (start the server, open a page).

use eframe::egui::{self, RichText};

/// What a page asks the app to do, taken once a frame by the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Start the server, as the Overview's Start does.
    StartServer,
    /// Open this page.
    Go(crate::app::Tab),
    /// Open Diagnostics and run its checks.
    RunDiagnostics,
    /// Open Pair on Computer (UX 2).
    PairComputer,
}

fn ask_id() -> egui::Id {
    egui::Id::new("pocketdesk-app-ask")
}

/// Ask the app for `ask`, at the end of this frame.
pub fn ask(ctx: &egui::Context, ask: Ask) {
    ctx.data_mut(|d| d.insert_temp(ask_id(), ask));
}

/// What a page asked for this frame, once.
pub fn take_ask(ctx: &egui::Context) -> Option<Ask> {
    ctx.data_mut(|d| {
        let ask = d.get_temp::<Ask>(ask_id());
        d.remove::<Ask>(ask_id());
        ask
    })
}

/// A muted line saying why the control before it is off, and a button for
/// its fix (`fix`, by its label); true when the fix was pressed. Hover text
/// alone reaches neither the keyboard nor a touch screen.
pub fn why_off(ui: &mut egui::Ui, reason: &str, fix: Option<&str>) -> bool {
    let mut pressed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(reason).color(crate::theme::muted(ui)));
        if let Some(fix) = fix {
            pressed = ui.button(fix).clicked();
        }
    });
    pressed
}

/// [`why_off`] whose fix the app does: `ask`, under the label `fix`.
pub fn why_off_ask(ui: &mut egui::Ui, reason: &str, fix: &str, ask: Ask) {
    if why_off(ui, reason, Some(fix)) {
        self::ask(ui.ctx(), ask);
    }
}

/// An empty page's card (UX 4): what shows here, as a strong line; how to
/// make it show, as a muted one; then the caller's button, where one
/// action does it.
pub fn empty<R>(
    ui: &mut egui::Ui,
    title: &str,
    how: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    crate::theme::card(ui, |ui| {
        ui.label(
            RichText::new(title)
                .size(crate::theme::CARD_TITLE_TEXT)
                .strong(),
        );
        ui.label(RichText::new(how).color(crate::theme::muted(ui)));
        add(ui)
    })
}

/// The fix for "the server is not running": the words of the bar's button.
pub const START: &str = crate::app::START_SERVER;

/// A text box of one line, as tall as the buttons beside it (egui's own is
/// 18 px to their 26).
pub fn field(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .margin(egui::Margin::symmetric(8, 4))
        .min_size(egui::vec2(0.0, FIELD_HEIGHT))
        .vertical_align(egui::Align::Center)
}

/// A text box of several lines, its words as far in as a [`field`]'s.
pub fn lines(text: &mut dyn egui::TextBuffer) -> egui::TextEdit<'_> {
    egui::TextEdit::multiline(text).margin(egui::Margin::symmetric(8, 4))
}

/// The height of a [`field`]: a button's (`theme::install`).
const FIELD_HEIGHT: f32 = 26.0;

/// A whole number: a box to type it in, with − and + beside it and its `unit`
/// after. What is typed is taken as it comes within `range`, and held to it as
/// the box is left; text that is no number leaves the value as it was.
pub fn number<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    unit: &str,
) -> egui::Response {
    let (low, high) = (range.start().to_f64(), range.end().to_f64());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let step = |ui: &mut egui::Ui, value: &mut N, sign: &str, name: &'static str, by: f64| {
            let next = (value.to_f64() + by).clamp(low, high);
            let can = next != value.to_f64();
            let size = egui::vec2(FIELD_HEIGHT, FIELD_HEIGHT);
            let button = ui.add_enabled(can, egui::Button::new(sign).min_size(size));
            button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, can, name));
            if button.clicked() {
                *value = N::from_f64(next);
            }
        };
        step(ui, value, "−", "Less", -1.0);
        // The text while it is typed: "1" on the way to "15" stays, though
        // the least is 3. Kept from one frame to the next only: a page left
        // half typed comes back with the value.
        let frame = ui.ctx().cumulative_pass_nr();
        // This box's own, as its focus is.
        let id = ui.next_auto_id();
        let typing = id.with("typed");
        let mut text = ui
            .data(|d| d.get_temp::<(String, u64)>(typing))
            .filter(|(_, at)| at + 1 >= frame)
            .map_or_else(|| value.to_f64().to_string(), |(text, _)| text);
        let typed = ui.add(
            field(&mut text)
                .id(id)
                .desired_width(NUMBER_WIDTH)
                .horizontal_align(egui::Align::Center),
        );
        let read = text.trim().parse::<f64>().ok().filter(|n| n.is_finite());
        if typed.changed()
            && let Some(n) = read
            && n.fract() == 0.0
            && (low..=high).contains(&n)
        {
            *value = N::from_f64(n);
        }
        if typed.lost_focus() {
            if let Some(n) = read {
                *value = N::from_f64(n.round().clamp(low, high));
            }
            ui.data_mut(|d| d.remove::<(String, u64)>(typing));
        } else if typed.has_focus() {
            ui.data_mut(|d| {
                d.insert_temp(typing, (text, frame));
                d.insert_temp(egui::Id::new(NUMBER_TYPED), id);
            });
        }
        step(ui, value, "+", "More", 1.0);
        if !unit.is_empty() {
            ui.add_space(2.0);
            ui.label(unit);
        }
        typed
    })
    .inner
}

/// Leave the [`number`] being typed, if one is, so that it takes its value
/// when next drawn.
pub fn leave_number(ctx: &egui::Context) {
    let typed = ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::new(NUMBER_TYPED)));
    ctx.memory_mut(|m| {
        if let Some(id) = typed.filter(|id| m.focused() == Some(*id)) {
            m.surrender_focus(id);
        }
    });
}

/// Where the box of the [`number`] typed last is kept.
const NUMBER_TYPED: &str = "number typed";

/// The width of a [`number`]'s box: six digits.
const NUMBER_WIDTH: f32 = 56.0;

/// The one button a page is there for, filled with the accent: Start
/// server, or an empty page's Pair a phone. The others stay grey.
pub fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let accent = crate::theme::pick(ui, crate::theme::ACCENT);
    let on_accent = crate::theme::on_chip(ui, accent);
    let before = ui.visuals().widgets.clone();
    let widgets = &mut ui.visuals_mut().widgets;
    for (state, strength) in [
        (&mut widgets.inactive, 1.0),
        (&mut widgets.hovered, 0.9),
        (&mut widgets.active, 0.9),
    ] {
        state.weak_bg_fill = accent.gamma_multiply(strength);
        state.fg_stroke.color = on_accent;
        state.bg_stroke = egui::Stroke::NONE;
    }
    let button = ui.button(text);
    ui.visuals_mut().widgets = before;
    // The focus ring is the accent's own colour, so it goes round the fill,
    // with a gap.
    if button.has_focus() {
        ui.painter().rect_stroke(
            button.rect.expand(2.0),
            egui::CornerRadius::same(crate::theme::CORNER + 2),
            egui::Stroke::new(crate::theme::FOCUS_WIDTH, accent),
            egui::StrokeKind::Outside,
        );
    }
    button
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    /// A number is typed or stepped, and never leaves its range.
    #[test]
    fn a_number_is_typed_or_stepped_within_its_range() {
        use egui::accesskit::Role;
        let mut harness = egui_kittest::Harness::new_ui_state(
            |ui, value: &mut u32| {
                number(ui, value, 3..=120, "s");
                ui.button("elsewhere").clicked();
            },
            10,
        );
        harness.run();
        harness.get_by_label("More").click();
        harness.run();
        assert_eq!(*harness.state(), 11);
        let mut type_in = |text: &str, meanwhile: u32, after: u32| {
            harness.get_by_role(Role::TextInput).focus();
            harness.run();
            harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
            harness.run();
            harness.get_by_role(Role::TextInput).type_text(text);
            harness.run();
            assert_eq!(*harness.state(), meanwhile, "while {text:?} is typed");
            harness.get_by_label("elsewhere").focus();
            harness.run();
            assert_eq!(*harness.state(), after, "{text:?}, left");
        };
        type_in("45", 45, 45);
        type_in("1", 45, 3);
        type_in("999", 3, 120);
        type_in("ten", 120, 120);
        assert!(harness.query_by_label("s").is_some());
        harness.get_by_label("Less").click();
        harness.run();
        assert_eq!(*harness.state(), 119);
    }

    /// Two side by side: what is typed in one is not shown in the other.
    #[test]
    fn each_number_has_its_own_text() {
        use egui::accesskit::Role;
        let mut harness = egui_kittest::Harness::new_ui_state(
            |ui, (a, b): &mut (u32, u32)| {
                number(ui, a, 3..=120, "");
                number(ui, b, 3..=120, "");
            },
            (45, 60),
        );
        harness.run();
        let shown = |harness: &egui_kittest::Harness<'_, (u32, u32)>| -> Vec<Option<String>> {
            harness
                .get_all_by_role(Role::TextInput)
                .map(|n| n.value())
                .collect()
        };
        harness
            .get_all_by_role(Role::TextInput)
            .next()
            .unwrap()
            .focus();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        harness
            .get_all_by_role(Role::TextInput)
            .next()
            .unwrap()
            .type_text("1");
        harness.run();
        assert_eq!(shown(&harness), [Some("1".into()), Some("60".into())]);
        // Left from outside, as a save does: it takes its value.
        leave_number(&harness.ctx);
        harness.run();
        assert_eq!(*harness.state(), (3, 60));
    }

    /// A number half typed as its page is left is not there on return.
    #[test]
    fn a_number_left_half_typed_comes_back_as_its_value() {
        use egui::accesskit::Role;
        let mut harness = egui_kittest::Harness::new_ui_state(
            |ui, (value, shown): &mut (u32, bool)| {
                if *shown {
                    number(ui, value, 3..=120, "s");
                }
            },
            (45, true),
        );
        harness.run();
        harness.get_by_role(Role::TextInput).focus();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        harness.get_by_role(Role::TextInput).type_text("1");
        harness.run();
        harness.state_mut().1 = false;
        harness.run();
        harness.step();
        harness.state_mut().1 = true;
        harness.run();
        let shown = harness.get_by_role(Role::TextInput).value();
        assert_eq!(shown.as_deref(), Some("45"));
        assert_eq!(harness.state().0, 45);
    }

    /// The reason shows as a line, and its fix asks the app once.
    #[test]
    fn a_reason_shows_with_its_fix() {
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            why_off_ask(ui, "The server is not running.", START, Ask::StartServer);
        });
        harness.run();
        assert!(
            harness
                .query_by_label("The server is not running.")
                .is_some()
        );
        harness.get_by_label(START).click();
        harness.run();
        assert_eq!(take_ask(&harness.ctx), Some(Ask::StartServer));
        assert_eq!(take_ask(&harness.ctx), None, "once");
    }
}
