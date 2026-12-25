//! A terminal on the computer, shown on the phone: the packets both ways.
//!
//! The phone asks ([`Ask`]); the computer answers with the same packet type:
//! `{id, data}` for output (base64, since a character may be cut between two
//! packets), `{id, state: "refused", why}` for one that did not open, and
//! `{id, state: "ended", code, why?}` once it ended.

use serde_json::{Value, json};

pub const TERMINAL: &str = "kdeconnect.pocketdesk.terminal";

/// Why the computer refuses: its own switch.
pub const OFF_HERE: &str = "\"Terminal on the phone\" is turned off in the computer's Settings";
/// Why the computer refuses: the phone's permission.
pub const NOT_PERMITTED: &str = "\"Run commands\" is turned off for this phone on the computer";

/// The most text of one `keys` ask: a paste goes in several.
pub const MAX_KEYS: usize = 16 * 1024;

/// The longest name of a terminal.
const MAX_ID: usize = 64;

/// What the phone asks of a terminal, by the `id` it chose for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Open one of this size.
    Open { id: String, cols: u16, rows: u16 },
    /// Type this: text, and keys as a terminal sends them.
    Keys { id: String, text: String },
    /// Its size changed.
    Size { id: String, cols: u16, rows: u16 },
    /// This much of its output, in bytes from its start, has come.
    Has { id: String, bytes: u64 },
    /// End it.
    Close { id: String },
}

impl Ask {
    pub fn body(&self) -> Value {
        match self {
            Ask::Open { id, cols, rows } => {
                json!({ "do": "open", "id": id, "cols": cols, "rows": rows })
            }
            Ask::Keys { id, text } => json!({ "do": "keys", "id": id, "text": text }),
            Ask::Size { id, cols, rows } => {
                json!({ "do": "size", "id": id, "cols": cols, "rows": rows })
            }
            Ask::Has { id, bytes } => json!({ "do": "has", "id": id, "bytes": bytes }),
            Ask::Close { id } => json!({ "do": "close", "id": id }),
        }
    }

    /// The ask in a packet's body; `None` for one that is not sound.
    pub fn from_body(body: &Value) -> Option<Ask> {
        let word = |key: &str| body.get(key).and_then(Value::as_str);
        let id = word("id")
            .filter(|id| !id.is_empty() && id.len() <= MAX_ID)?
            .to_string();
        let side = |key: &str, most: u64| {
            body.get(key)
                .and_then(Value::as_u64)
                .map(|n| n.clamp(2, most) as u16)
        };
        let size = || Some((side("cols", 500)?, side("rows", 300)?));
        Some(match word("do")? {
            "open" => {
                let (cols, rows) = size()?;
                Ask::Open { id, cols, rows }
            }
            "size" => {
                let (cols, rows) = size()?;
                Ask::Size { id, cols, rows }
            }
            "keys" => Ask::Keys {
                id,
                text: word("text")
                    .filter(|text| text.len() <= MAX_KEYS)?
                    .to_string(),
            },
            "has" => Ask::Has {
                id,
                bytes: body.get("bytes")?.as_u64()?,
            },
            "close" => Ask::Close { id },
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_ask_reads_back() {
        let id = || "t1".to_string();
        for ask in [
            Ask::Open {
                id: id(),
                cols: 80,
                rows: 24,
            },
            Ask::Keys {
                id: id(),
                text: "ls\r\u{1b}[A".into(),
            },
            Ask::Size {
                id: id(),
                cols: 120,
                rows: 10,
            },
            Ask::Has {
                id: id(),
                bytes: 1 << 40,
            },
            Ask::Close { id: id() },
        ] {
            assert_eq!(Ask::from_body(&ask.body()), Some(ask));
        }
    }

    #[test]
    fn an_unsound_ask_is_none_and_a_size_is_kept_in_bounds() {
        for bad in [
            json!({}),
            json!({ "do": "open", "id": "t" }),
            json!({ "do": "close", "id": "" }),
            json!({ "do": "close", "id": "x".repeat(65) }),
            json!({ "do": "else", "id": "t" }),
            json!({ "do": "keys", "id": "t", "text": "x".repeat(MAX_KEYS + 1) }),
            json!({ "do": "has", "id": "t", "bytes": -1 }),
        ] {
            assert_eq!(Ask::from_body(&bad), None, "{bad}");
        }
        let huge = json!({ "do": "size", "id": "t", "cols": 100_000, "rows": 0 });
        assert_eq!(
            Ask::from_body(&huge),
            Some(Ask::Size {
                id: "t".into(),
                cols: 500,
                rows: 2
            })
        );
    }
}
