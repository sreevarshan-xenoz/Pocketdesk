//! Names for what a screen reader finds without one. A text box or a list is
//! told apart by eye from the words beside it, which egui does not tie to it:
//! it was read as "edit", whichever it was. As a picture is finished each
//! takes the name of its setting's row ([`row`]) and the words at its left,
//! and the window its title.

use eframe::egui;
use egui::accesskit::{Node, NodeId, Role};

/// How far left of a box the words that name it may end.
const BESIDE: f64 = 24.0;

/// Installed once ([`install`]); does nothing while no reader listens.
#[derive(Default)]
struct Names {
    title: Option<String>,
    rows: Vec<Row>,
}

struct Row {
    name: String,
    rect: egui::Rect,
}

pub fn install(ctx: &egui::Context) {
    ctx.add_plugin(Names::default());
}

/// A setting's row was drawn at `rect` with `name` as its title.
pub fn row(ctx: &egui::Context, name: &str, rect: egui::Rect) {
    ctx.with_plugin::<Names, _>(|names| {
        names.rows.push(Row {
            name: name.to_string(),
            rect,
        });
    });
}

impl egui::Plugin for Names {
    fn debug_name(&self) -> &'static str {
        "screen reader names"
    }

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        self.rows.clear();
        self.title = ui.input(|i| i.viewport().title.clone());
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        let Some(update) = &mut output.platform_output.accesskit_update else {
            return;
        };
        let root = update.tree.as_ref().map(|tree| tree.root);
        let named = names(&update.nodes, &self.rows);
        for (id, node) in &mut update.nodes {
            if Some(*id) == root && node.label().is_none() {
                node.set_label(self.title.as_deref().unwrap_or("Pocketdesk"));
            } else if let Some((_, name)) = named.iter().find(|(to, _)| to == id) {
                node.set_label(name.as_str());
            }
        }
    }
}

fn wants_a_name(node: &Node) -> bool {
    matches!(
        node.role(),
        Role::TextInput
            | Role::MultilineTextInput
            | Role::ComboBox
            | Role::CheckBox
            | Role::Slider
            | Role::SpinButton
    ) && node.label().is_none_or(|l| l.trim().is_empty())
        && node.labelled_by().is_empty()
}

/// The names to give, by node.
fn names(nodes: &[(NodeId, Node)], rows: &[Row]) -> Vec<(NodeId, String)> {
    let nameless: Vec<_> = nodes
        .iter()
        .filter(|(_, node)| wants_a_name(node))
        .filter_map(|(id, node)| {
            let b = node.bounds()?;
            let middle = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            let row = rows.iter().rposition(|row| row.rect.contains(middle));
            Some((*id, node, b, row))
        })
        .collect();
    let mut out = Vec::new();
    for (id, node, b, row) in &nameless {
        let title = row.map(|at| rows[at].name.as_str());
        let middle = (b.y0 + b.y1) / 2.0;
        let words = nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Label)
            .filter_map(|(_, n)| Some((n.bounds()?, n.value()?.trim())))
            .filter(|(at, words)| {
                (at.y0..=at.y1).contains(&middle)
                    && (-1.0..=BESIDE).contains(&(b.x0 - at.x1))
                    && !words.is_empty()
                    && Some(*words) != title
            })
            .max_by(|(a, _), (b, _)| a.x1.total_cmp(&b.x1))
            .map(|(_, words)| words);
        // What the box shows while empty tells several of a row apart; of
        // one alone it is an example, and read as such.
        let alone = row.is_some() && nameless.iter().filter(|n| n.3 == *row).count() == 1;
        let part = words.or_else(|| node.placeholder().filter(|_| !alone));
        let name = match (title, part) {
            (Some(title), Some(part)) => format!("{title}, {part}"),
            (Some(name), None) | (None, Some(name)) => name.to_string(),
            (None, None) => continue,
        };
        out.push((*id, name));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Rect;

    fn node(role: Role, at: [f64; 4]) -> Node {
        let mut node = Node::new(role);
        node.set_bounds(Rect::new(at[0], at[1], at[2], at[3]));
        node
    }

    fn label(words: &str, at: [f64; 4]) -> Node {
        let mut label = node(Role::Label, at);
        label.set_value(words);
        label
    }

    fn named(nodes: Vec<Node>, rows: &[(&str, [f32; 4])]) -> Vec<String> {
        let nodes: Vec<_> = (0..).map(NodeId).zip(nodes).collect();
        let rows: Vec<_> = rows
            .iter()
            .map(|(name, r)| Row {
                name: name.to_string(),
                rect: egui::Rect::from_min_max(egui::pos2(r[0], r[1]), egui::pos2(r[2], r[3])),
            })
            .collect();
        names(&nodes, &rows).into_iter().map(|(_, n)| n).collect()
    }

    #[test]
    fn a_box_takes_its_rows_title_and_the_words_at_its_left() {
        let rows = [
            ("Control port", [0.0, 0.0, 400.0, 30.0]),
            ("Quiet hours", [0.0, 30.0, 400.0, 90.0]),
        ];
        let port = node(Role::TextInput, [300.0, 2.0, 350.0, 28.0]);
        let from = node(Role::TextInput, [60.0, 60.0, 110.0, 86.0]);
        let to = node(Role::TextInput, [140.0, 60.0, 190.0, 86.0]);
        let words = [
            label("Control port", [0.0, 5.0, 295.0, 25.0]),
            label("From", [20.0, 64.0, 56.0, 82.0]),
            label("to", [114.0, 64.0, 136.0, 82.0]),
        ];
        let nodes = [vec![port, from, to], words.to_vec()].concat();
        assert_eq!(
            named(nodes, &rows),
            ["Control port", "Quiet hours, From", "Quiet hours, to"]
        );
    }

    #[test]
    fn what_an_empty_box_shows_names_it_where_nothing_else_does() {
        let mut search = node(Role::TextInput, [0.0, 0.0, 200.0, 26.0]);
        search.set_placeholder("Search");
        let mut mic = node(Role::TextInput, [200.0, 40.0, 390.0, 60.0]);
        mic.set_placeholder("System default");
        assert_eq!(
            named(vec![search, mic], &[("Mic", [0.0, 35.0, 400.0, 65.0])]),
            ["Search", "Mic"]
        );
        assert!(named(vec![node(Role::TextInput, [0.0; 4])], &[]).is_empty());
    }

    #[test]
    fn a_name_there_is_stays() {
        let mut switch = node(Role::CheckBox, [0.0, 0.0, 200.0, 26.0]);
        switch.set_label("only paired phones may connect");
        let button = node(Role::Button, [0.0, 0.0, 20.0, 20.0]);
        let row = [("Pairing", [0.0, 0.0, 400.0, 30.0])];
        assert!(named(vec![switch, button], &row).is_empty());
    }
}
