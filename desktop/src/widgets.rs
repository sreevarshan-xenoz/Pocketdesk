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

/// An empty page's card (UX 4): the page's icon; what shows here, as a strong line; how to
/// make it show, as a muted one; then the caller's button, where one
/// action does it.
pub fn empty<R>(
    ui: &mut egui::Ui,
    icon: crate::icons::Icon,
    title: &str,
    how: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    crate::theme::card(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = HEAD_GAP;
            crate::icons::plate(ui, icon, PLATE);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                ui.label(
                    RichText::new(title)
                        .size(crate::theme::CARD_TITLE_TEXT)
                        .strong(),
                );
                ui.label(RichText::new(how).color(crate::theme::muted(ui)));
                add(ui)
            })
            .inner
        })
        .inner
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
        // half typed comes back with the value, and so does one whose value
        // was changed beside it: a press of − (or of Undo) comes before the
        // box is drawn, and takes its focus.
        let frame = ui.ctx().cumulative_pass_nr();
        // This box's own, as its focus is.
        let id = ui.next_auto_id();
        let typing = id.with("typed");
        let mut text = ui
            .data(|d| d.get_temp::<(String, u64, f64)>(typing))
            .filter(|(_, at, then)| at + 1 >= frame && *then == value.to_f64())
            .map_or_else(|| value.to_f64().to_string(), |(text, ..)| text);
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
            ui.data_mut(|d| d.remove::<(String, u64, f64)>(typing));
        } else if typed.has_focus() {
            ui.data_mut(|d| {
                d.insert_temp(typing, (text, frame, value.to_f64()));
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

/// A line between the rows of a card, as light as the card's edge.
pub fn thin_line(ui: &mut egui::Ui) {
    let edge = crate::theme::pick(ui, crate::theme::CARD_EDGE);
    ui.scope(|ui| {
        ui.visuals_mut().widgets.noninteractive.bg_stroke.color = edge;
        ui.separator();
    });
}

/// A setting's row: its `name` at the left with the words under it, and its
/// control at the right of both ([`beside`], [`switch_beside`]); what else
/// `add` draws goes below. A line parts it from the row before.
pub fn setting(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui)) {
    if ui.min_rect().height() > 1.0 {
        ui.add_space(3.0);
        thin_line(ui);
    }
    let across = ui.max_rect().x_range();
    let drawn = ui.scope(|ui| {
        let width = ui.available_width() - beside_width(ui) - BESIDE_GAP;
        ui.horizontal(|ui| {
            ui.set_max_width(width.max(BESIDE_LEAST));
            ui.add(egui::Label::new(RichText::new(name).strong()).wrap());
        });
        add(ui);
    });
    let rect = egui::Rect::from_x_y_ranges(across, drawn.response.rect.y_range());
    crate::screen_reader::row(ui.ctx(), name, rect);
}

/// The room between a row's words and its control, and the least the words
/// are left however wide that is.
const BESIDE_GAP: f32 = 16.0;
const BESIDE_LEAST: f32 = 120.0;

fn beside_id(ui: &egui::Ui) -> egui::Id {
    ui.unique_id().with("beside")
}

/// How wide the control beside this row's name was drawn last; a switch's
/// width before there is one.
fn beside_width(ui: &egui::Ui) -> f32 {
    ui.data(|d| d.get_temp(beside_id(ui))).unwrap_or(SWITCH.x)
}

/// A [`setting`]'s control, at the right of its name. First in its row.
pub fn beside<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let id = beside_id(ui);
    let known: Option<f32> = ui.data(|d| d.get_temp(id));
    let title = ui.min_rect();
    let right = title.left() + ui.available_width();
    let left = (right - known.unwrap_or(SWITCH.x)).max(title.left());
    let rect = egui::Rect::from_min_max(
        egui::pos2(left, title.top()),
        egui::pos2(right.max(left), title.bottom()),
    );
    let mut there = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    there.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    let out = add(&mut there);
    let drawn = there.min_rect();
    if known.is_none_or(|w| (w - drawn.width()).abs() > 0.5) {
        // Its width is known once it is drawn: drawn again, in its place.
        ui.data_mut(|d| d.insert_temp(id, drawn.width()));
        ui.ctx()
            .request_discard("a setting's control has a new width");
    }
    // A control taller than the name pushes what follows down.
    let over = drawn.bottom() - title.bottom();
    if over > 0.0 {
        ui.add_space(over);
    }
    out
}

/// The size of a switch.
const SWITCH: egui::Vec2 = egui::vec2(38.0, 22.0);

/// `words` with a switch at their right, one control over the whole row.
pub fn switch(ui: &mut egui::Ui, on: &mut bool, words: &str) -> egui::Response {
    switch_if(ui, true, on, words)
}

/// [`switch`], greyed out unless `enabled`.
pub fn switch_if(ui: &mut egui::Ui, enabled: bool, on: &mut bool, words: &str) -> egui::Response {
    ui.scope(|ui| switch_beside_if(ui, enabled, on, words))
        .inner
}

/// A [`setting`]'s switch, at the right of its name and of the `words` that
/// say what it does. First in its row. To a screen reader it is a checkbox
/// named by the words.
pub fn switch_beside(ui: &mut egui::Ui, on: &mut bool, words: &str) -> egui::Response {
    switch_beside_if(ui, true, on, words)
}

/// [`switch_beside`], greyed out unless `enabled`.
pub fn switch_beside_if(
    ui: &mut egui::Ui,
    enabled: bool,
    on: &mut bool,
    words: &str,
) -> egui::Response {
    let title = ui.min_rect();
    ui.add_enabled_ui(enabled, |ui| draw_switch(ui, title, on, words, words))
        .inner
}

/// A [`setting`]'s switch whose `name` says it all: no words under it.
pub fn switch_alone(ui: &mut egui::Ui, on: &mut bool, name: &str) -> egui::Response {
    let title = ui.min_rect();
    draw_switch(ui, title, on, name, "")
}

/// A switch named `label` at the right of `title` and of the `words` drawn
/// under it.
fn draw_switch(
    ui: &mut egui::Ui,
    title: egui::Rect,
    on: &mut bool,
    label: &str,
    words: &str,
) -> egui::Response {
    let full = ui.available_width();
    if title.height() > 0.0 {
        // The words belong to the name: closer to it than one row to another.
        ui.add_space(-6.0);
    }
    let mut shown = words.chars();
    let shown: String = shown
        .next()
        .map(|first| first.to_uppercase().chain(shown).collect())
        .unwrap_or_default();
    let text = egui::WidgetText::from(shown).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        (full - SWITCH.x - BESIDE_GAP).max(BESIDE_LEAST),
        egui::TextStyle::Body,
    );
    let height = text.size().y.max(SWITCH.y - title.height()).max(0.0);
    let (below, _) = ui.allocate_exact_size(egui::vec2(full, height), egui::Sense::hover());
    // Nothing above: the words are the row.
    let row = if title.height() > 0.0 {
        title.union(below)
    } else {
        below
    };
    let mut response = ui.interact(row, ui.next_auto_id(), egui::Sense::click());
    ui.skip_ahead_auto_ids(1);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, *on, label)
    });
    if ui.is_rect_visible(row) {
        let color = if title.height() > 0.0 {
            crate::theme::muted(ui)
        } else {
            ui.visuals().text_color()
        };
        let top = if title.height() > 0.0 {
            below.top()
        } else {
            below.center().y - text.size().y / 2.0
        };
        ui.painter()
            .galley(egui::pos2(below.left(), top), text, color);
        let track = egui::Rect::from_center_size(
            egui::pos2(row.right() - SWITCH.x / 2.0, row.center().y),
            SWITCH,
        );
        paint_switch(ui, track, *on, &response);
    }
    response
}

fn paint_switch(ui: &egui::Ui, track: egui::Rect, on: bool, response: &egui::Response) {
    let how = ui.ctx().animate_bool_responsive(response.id, on);
    let visuals = ui.style().interact(response);
    let accent = crate::theme::pick(ui, crate::theme::ACCENT);
    let round = track.height() / 2.0;
    let (fill, edge, knob) = if on {
        (
            accent,
            egui::Stroke::NONE,
            crate::theme::on_chip(ui, accent),
        )
    } else {
        let edge = ui.visuals().widgets.inactive.bg_stroke;
        (visuals.bg_fill, edge, edge.color)
    };
    let painter = ui.painter();
    painter.rect(track, round, fill, edge, egui::StrokeKind::Inside);
    let x = egui::lerp((track.left() + round)..=(track.right() - round), how);
    painter.circle_filled(egui::pos2(x, track.center().y), round - 4.0, knob);
    if response.has_focus() {
        painter.rect_stroke(
            track.expand(2.0),
            round + 2.0,
            egui::Stroke::new(crate::theme::FOCUS_WIDTH, accent),
            egui::StrokeKind::Outside,
        );
    }
}

/// The head of a device's card: its icon on a plate, its name and state
/// (`words`), and what is done with it most (`actions`) at the right; under
/// the words where the card is too narrow for both.
pub fn card_head(
    ui: &mut egui::Ui,
    icon: crate::icons::Icon,
    words: impl FnOnce(&mut egui::Ui),
    actions: impl FnOnce(&mut egui::Ui),
) {
    // How wide the actions are on one line, as drawn last.
    let id = ui.unique_id().with("head");
    let known: Option<f32> = ui.data(|d| d.get_temp(id));
    let full = ui.available_rect_before_wrap();
    let aside = known.unwrap_or(f32::INFINITY);
    let left = full.width() - PLATE - HEAD_GAP;
    let beside = left - aside - HEAD_GAP >= HEAD_LEAST;
    let head = ui
        .horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = HEAD_GAP;
            crate::icons::plate(ui, icon, PLATE);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 1.0);
                ui.set_width(if beside {
                    left - aside - HEAD_GAP
                } else {
                    left
                });
                words(ui);
            });
        })
        .response
        .rect;
    let drawn = if beside {
        let rect = egui::Rect::from_min_max(
            egui::pos2(full.right() - aside, head.top()),
            egui::pos2(full.right(), head.bottom()),
        );
        let mut there = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        actions(&mut there);
        there.min_rect().width()
    } else {
        let line = ui.horizontal_wrapped(actions).response.rect;
        // Over several lines it says nothing of its width on one.
        if line.height() < ui.spacing().interact_size.y * 1.5 {
            line.width()
        } else {
            f32::INFINITY
        }
    };
    if known.is_none_or(|w| w != drawn && (w - drawn).abs() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id, drawn));
        ui.ctx()
            .request_discard("a card's actions have a new width");
    }
}

/// The side of a card's plate, the room beside it, and the least its words
/// are given with the actions at their right.
const PLATE: f32 = 38.0;
const HEAD_GAP: f32 = 12.0;
const HEAD_LEAST: f32 = 200.0;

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

    /// − and a change from elsewhere (Undo) hold when the pointer takes them
    /// from the box while it is typed in.
    #[test]
    fn a_press_beside_the_box_is_not_undone_by_it() {
        use egui::accesskit::Role;
        for (label, after) in [("Less", 44), ("Undo", 10), ("More", 46)] {
            let mut harness = egui_kittest::Harness::new_ui_state(
                |ui, value: &mut u32| {
                    if ui.button("Undo").clicked() {
                        *value = 10;
                    }
                    number(ui, value, 3..=120, "s");
                },
                10,
            );
            harness.run();
            harness.get_by_role(Role::TextInput).click();
            harness.run();
            harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
            harness.run();
            harness.get_by_role(Role::TextInput).type_text("45");
            harness.run();
            assert_eq!(*harness.state(), 45);
            harness.get_by_label(label).click();
            harness.run();
            assert_eq!(*harness.state(), after, "{label}");
            harness.run();
            assert_eq!(
                harness.get_by_role(Role::TextInput).value(),
                Some(after.to_string()),
                "{label}, in the box"
            );
        }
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

    /// A switch turns over from anywhere on its row, its name's end too,
    /// and by the keyboard; off, it does not.
    #[test]
    fn a_switch_is_its_whole_row() {
        use egui::accesskit::Toggled;
        use egui_kittest::kittest::NodeT;
        let mut harness = egui_kittest::Harness::new_ui_state(
            |ui, (on, enabled): &mut (bool, bool)| {
                setting(ui, "Send files later", |ui| {
                    switch_beside_if(ui, *enabled, on, "a file waits");
                });
            },
            (false, true),
        );
        harness.run();
        let shown = |harness: &egui_kittest::Harness<'_, (bool, bool)>| {
            harness
                .get_by_label("a file waits")
                .accesskit_node()
                .toggled()
        };
        assert_eq!(shown(&harness), Some(Toggled::False));
        harness.get_by_label("a file waits").click();
        harness.run();
        assert!(harness.state().0);
        assert_eq!(shown(&harness), Some(Toggled::True));
        harness.get_by_label("a file waits").focus();
        harness.run();
        harness.key_press(egui::Key::Space);
        harness.run();
        assert!(!harness.state().0, "by the keyboard");
        harness.state_mut().1 = false;
        harness.run();
        harness.get_by_label("a file waits").click();
        harness.run();
        assert!(!harness.state().0, "greyed out");
    }

    /// A row's control ends at the row's right edge, on its name's line.
    #[test]
    fn a_control_stands_at_the_right_of_its_name() {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(500.0, 200.0))
            .build_ui_state(
                |ui, value: &mut u32| {
                    // The app's own heights: a name's line is a control's.
                    crate::theme::install(ui.ctx());
                    setting(ui, "Turn off after", |ui| {
                        beside(ui, |ui| number(ui, value, 3..=120, "min"));
                    });
                    ui.label("below");
                },
                45,
            );
        harness.run();
        let name = harness.get_by_label("Turn off after").rect();
        let unit = harness.get_by_label("min").rect();
        assert!((name.center().y - unit.center().y).abs() < 2.0);
        assert!(unit.right() > 470.0 && unit.right() < 500.0, "{unit:?}");
        assert!(harness.get_by_label("below").rect().top() >= unit.bottom());
    }
}
