//! The presenter view: the slideshow running on the computer, shown on the
//! phone with its notes and moved from there.
//!
//! The phone asks ([`Wish`]) and the computer answers with the same packet
//! type: what is showing after it ([`Show::body`]), or `{showing: false,
//! why}` when nothing is.

use serde_json::{Value, json};

pub const SLIDES: &str = "kdeconnect.pocketdesk.slides";

/// The most characters of a slide's notes that go to the phone.
pub const MAX_NOTES: usize = 16 * 1024;
/// The most characters of a title.
const MAX_TITLE: usize = 200;

/// What the phone asks of the slideshow; it is told what shows after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    /// Only to see it.
    Look,
    Next,
    Previous,
    /// The screen black, or back.
    Black,
    End,
    /// To this slide, counted from 1.
    Goto(u32),
}

impl Wish {
    pub fn body(self) -> Value {
        match self {
            Wish::Look => json!({ "do": "" }),
            Wish::Next => json!({ "do": "next" }),
            Wish::Previous => json!({ "do": "previous" }),
            Wish::Black => json!({ "do": "black" }),
            Wish::End => json!({ "do": "end" }),
            Wish::Goto(slide) => json!({ "do": "goto", "slide": slide }),
        }
    }

    /// `None` for what this version does not know, and for no slide.
    pub fn from_body(body: &Value) -> Option<Self> {
        Some(match body.get("do").and_then(Value::as_str).unwrap_or("") {
            "" => Wish::Look,
            "next" => Wish::Next,
            "previous" => Wish::Previous,
            "black" => Wish::Black,
            "end" => Wish::End,
            "goto" => Wish::Goto(
                body.get("slide")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n > 0)?,
            ),
            _ => return None,
        })
    }
}

/// Why no slideshow is shown to the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The computer's own switch.
    Off,
    /// The phone's Input permission.
    NotAllowed,
    /// The computer is paused.
    Paused,
    /// No program that shows slides, or none of them showing any.
    Nothing,
    /// LibreOffice runs, and no Python here can talk to it.
    NoPython,
    /// The program runs and could not be asked.
    NotReached,
}

impl Why {
    pub fn body(self) -> Value {
        json!({ "showing": false, "why": match self {
            Why::Off => "off",
            Why::NotAllowed => "not_allowed",
            Why::Paused => "paused",
            Why::Nothing => "nothing",
            Why::NoPython => "no_python",
            Why::NotReached => "not_reached",
        } })
    }
}

/// A slideshow as it is now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Show {
    /// The document's name.
    pub title: String,
    /// The slide on the screen, counted from 1.
    pub slide: u32,
    pub slides: u32,
    pub black: bool,
    pub notes: String,
    /// The next slide's title; empty for one without, and after the last.
    pub next: String,
}

impl Show {
    pub fn body(&self) -> Value {
        json!({
            "showing": true,
            "title": self.title,
            "slide": self.slide,
            "slides": self.slides,
            "black": self.black,
            "notes": self.notes,
            "next": self.next,
        })
    }

    /// From what a program said, held to its limits; `None` when it shows
    /// nothing.
    pub fn from_body(body: &Value) -> Option<Self> {
        if body.get("showing").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let text = |key: &str, most: usize| -> String {
            body.get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .chars()
                .take(most)
                .collect()
        };
        let number = |key: &str| {
            body.get(key)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0)
        };
        Some(Self {
            title: text("title", MAX_TITLE),
            slide: number("slide"),
            slides: number("slides"),
            black: body.get("black").and_then(Value::as_bool).unwrap_or(false),
            notes: text("notes", MAX_NOTES),
            next: text("next", MAX_TITLE),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_survives_the_trip_and_an_unknown_one_is_none() {
        for wish in [
            Wish::Look,
            Wish::Next,
            Wish::Previous,
            Wish::Black,
            Wish::End,
            Wish::Goto(7),
        ] {
            assert_eq!(Wish::from_body(&wish.body()), Some(wish));
        }
        assert_eq!(Wish::from_body(&json!({})), Some(Wish::Look));
        for wrong in [
            json!({"do": "delete"}),
            json!({"do": "goto"}),
            json!({"do": "goto", "slide": 0}),
            json!({"do": "goto", "slide": -1}),
            json!({"do": "goto", "slide": u64::MAX}),
        ] {
            assert_eq!(Wish::from_body(&wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_show_survives_the_trip_and_is_held_to_its_limits() {
        let show = Show {
            title: "Talk.odp".into(),
            slide: 2,
            slides: 9,
            black: true,
            notes: "Say two\nதமிழ்".into(),
            next: "Three".into(),
        };
        assert_eq!(Show::from_body(&show.body()), Some(show.clone()));
        let long = Show {
            notes: "ñ".repeat(MAX_NOTES + 5),
            title: "t".repeat(MAX_TITLE + 5),
            ..show
        };
        let held = Show::from_body(&long.body()).unwrap();
        assert_eq!(held.notes.chars().count(), MAX_NOTES);
        assert_eq!(held.title.len(), MAX_TITLE);
        assert_eq!(Show::from_body(&Why::Nothing.body()), None);
        assert_eq!(Show::from_body(&json!("x")), None);
    }
}
