//! A terminal on the computer, the phone's half: what the shell writes is
//! read into a screen of cells here, which the app draws; keys go the other
//! way as a terminal sends them. One at a time, kept in memory only.

use std::sync::{LazyLock, Mutex};

use base64::Engine;
use pocketdesk_core::protocol::kdeconnect::NetworkPacket;
use pocketdesk_core::protocol::terminal::{Ask, MAX_KEYS, TERMINAL};
use serde_json::{Value, json};

/// Lines kept above the screen.
const SCROLLBACK: usize = 2000;
/// The computer is told of this much taken at a time.
const SAY_EVERY: u64 = 32 * 1024;

/// What a program asks of its terminal that the screen does not answer.
#[derive(Default)]
struct Answers(Vec<u8>);

impl vt100::Callbacks for Answers {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        _i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        match (i1, c, first) {
            // What it is: a VT220 with colour.
            (None, 'c', 0) => self.0.extend(b"\x1b[?62;22c"),
            (None, 'n', 5) => self.0.extend(b"\x1b[0n"),
            // Where the cursor is.
            (None, 'n', 6) => {
                let (row, col) = screen.cursor_position();
                self.0
                    .extend(format!("\x1b[{};{}R", row + 1, col + 1).bytes());
            }
            _ => {}
        }
    }
}

struct Terminal {
    id: String,
    address: String,
    port: u16,
    parser: vt100::Parser<Answers>,
    codes: crate::terminal_codes::Codes,
    /// Bytes of output that came, and how many the computer was told of.
    got: u64,
    said: u64,
    /// `waiting`, `open`, `refused` or `ended`, with why.
    state: &'static str,
    why: String,
    /// Changes whenever what is drawn may.
    version: u64,
}

static OPEN: LazyLock<Mutex<Option<Terminal>>> = LazyLock::new(Default::default);

/// Run `with` on the terminal `id`, when it is the one there is.
fn on<T>(id: &str, with: impl FnOnce(&mut Terminal) -> T) -> Option<T> {
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    open.as_mut().filter(|t| t.id == id).map(with)
}

fn ask_packet(ask: &Ask) -> NetworkPacket {
    NetworkPacket::new(TERMINAL).with_body(ask.body())
}

/// What the computer at `address`:`port` says of a terminal: its output, or
/// how it stands. What to send back, if anything.
pub(crate) fn receive(body: &Value, address: &str, port: u16) -> Vec<Ask> {
    let word = |key: &str| body.get(key).and_then(Value::as_str);
    let Some(id) = word("id") else {
        return Vec::new();
    };
    on(id, |t| {
        if t.address != address || t.port != port {
            return Vec::new();
        }
        let mut back = Vec::new();
        t.version += 1;
        if let Some(bytes) =
            word("data").and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok())
        {
            t.state = "open";
            t.codes.feed(&bytes, &mut t.parser);
            t.got += bytes.len() as u64;
            let answers = std::mem::take(&mut t.parser.callbacks_mut().0);
            if !answers.is_empty() {
                back.push(Ask::Keys {
                    id: t.id.clone(),
                    text: String::from_utf8_lossy(&answers).into_owned(),
                });
            }
            if t.got - t.said >= SAY_EVERY {
                t.said = t.got;
                back.push(Ask::Has {
                    id: t.id.clone(),
                    bytes: t.got,
                });
            }
        }
        match word("state") {
            Some("refused") => t.state = "refused",
            Some("ended") => t.state = "ended",
            _ => return back,
        }
        t.why = word("why").unwrap_or("").chars().take(200).collect();
        back
    })
    .unwrap_or_default()
}

/// [`receive`], sending what it answers on the same link.
pub(crate) fn receive_and_answer(body: &Value, address: &str, port: u16) {
    let back = receive(body, address, port);
    if back.is_empty() {
        return;
    }
    let address = address.to_string();
    // Not here: this is the link's own reader.
    tokio::spawn(async move {
        for ask in back {
            let _ = crate::api::send_on_live(&address, port, &ask_packet(&ask)).await;
        }
    });
}

/// Open a terminal of this size on the computer; its id. One there was ends.
pub async fn open(address: String, port: u16, cols: u16, rows: u16) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let old = OPEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(Terminal {
            id: id.clone(),
            address: address.clone(),
            port,
            parser: vt100::Parser::new_with_callbacks(
                rows.max(2),
                cols.max(2),
                SCROLLBACK,
                Answers::default(),
            ),
            codes: Default::default(),
            got: 0,
            said: 0,
            state: "waiting",
            why: String::new(),
            version: 1,
        });
    if let Some(old) = old {
        say_closed(old).await;
    }
    let ask = Ask::Open {
        id: id.clone(),
        cols,
        rows,
    };
    if let Err(e) = crate::api::send_on_live(&address, port, &ask_packet(&ask)).await {
        forget(&id);
        return Err(e);
    }
    Ok(id)
}

fn forget(id: &str) -> Option<Terminal> {
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    open.take_if(|t| t.id == id)
}

async fn say_closed(old: Terminal) {
    if matches!(old.state, "waiting" | "open") {
        let ask = Ask::Close { id: old.id };
        let _ = crate::api::send_on_live(&old.address, old.port, &ask_packet(&ask)).await;
    }
}

/// End the terminal `id` and forget its screen.
pub async fn close(id: String) {
    if let Some(old) = forget(&id) {
        say_closed(old).await;
    }
}

/// Where the terminal `id` is, for a packet to it.
fn peer(id: &str) -> Result<(String, u16), String> {
    on(id, |t| (t.address.clone(), t.port)).ok_or_else(|| "The terminal has ended".to_string())
}

/// Type `text` into the terminal `id`; a `paste` as the program there wants
/// one (its newlines as Enter, bracketed when it asked for that).
pub async fn keys(id: String, text: String, paste: bool) -> Result<(), String> {
    let text = if paste {
        let bracketed = on(&id, |t| t.parser.screen().bracketed_paste()).unwrap_or(false);
        pasted(&text, bracketed)
    } else {
        text
    };
    let (address, port) = peer(&id)?;
    // Typing goes to the end, as in any terminal.
    on(&id, |t| {
        t.parser.screen_mut().set_scrollback(0);
        t.version += 1;
    });
    for text in pieces(&text, MAX_KEYS) {
        let ask = Ask::Keys {
            id: id.clone(),
            text: text.to_string(),
        };
        crate::api::send_on_live(&address, port, &ask_packet(&ask)).await?;
    }
    Ok(())
}

/// A paste as it goes to the program. The end mark inside one is dropped, so
/// that no copied text can end its own bracket and be run as typed.
fn pasted(text: &str, bracketed: bool) -> String {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let text = text.replace('\u{1b}', "");
        format!("\u{1b}[200~{text}\u{1b}[201~")
    } else {
        text
    }
}

/// `text` in pieces of at most `most` bytes, cut between characters.
fn pieces(text: &str, most: usize) -> Vec<&str> {
    let mut left = text;
    let mut all = Vec::new();
    while !left.is_empty() {
        let mut at = most.min(left.len());
        while !left.is_char_boundary(at) {
            at -= 1;
        }
        let (piece, rest) = left.split_at(at);
        all.push(piece);
        left = rest;
    }
    all
}

/// The key `name` with these modifiers, as the terminal `id` sends it now.
pub async fn key(
    id: String,
    name: String,
    ctrl: bool,
    alt: bool,
    shift: bool,
) -> Result<(), String> {
    let application = on(&id, |t| t.parser.screen().application_cursor()).unwrap_or(false);
    match key_text(&name, ctrl, alt, shift, application) {
        Some(text) => keys(id, text, false).await,
        None => Ok(()),
    }
}

/// What xterm sends for a key: `name` is one of the names below, or the
/// character it types.
fn key_text(name: &str, ctrl: bool, alt: bool, shift: bool, application: bool) -> Option<String> {
    let modifier = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    let letter = |c: char| {
        if modifier > 1 {
            format!("\u{1b}[1;{modifier}{c}")
        } else if application {
            format!("\u{1b}O{c}")
        } else {
            format!("\u{1b}[{c}")
        }
    };
    let number = |n: u8| {
        if modifier > 1 {
            format!("\u{1b}[{n};{modifier}~")
        } else {
            format!("\u{1b}[{n}~")
        }
    };
    let function = |c: char| {
        if modifier > 1 {
            format!("\u{1b}[1;{modifier}{c}")
        } else {
            format!("\u{1b}O{c}")
        }
    };
    let meta = |text: &str| {
        if alt {
            format!("\u{1b}{text}")
        } else {
            text.to_string()
        }
    };
    Some(match name {
        "up" => letter('A'),
        "down" => letter('B'),
        "right" => letter('C'),
        "left" => letter('D'),
        "home" => letter('H'),
        "end" => letter('F'),
        "insert" => number(2),
        "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "enter" => meta("\r"),
        "escape" => meta("\u{1b}"),
        "tab" if shift => "\u{1b}[Z".to_string(),
        "tab" => meta("\t"),
        "backspace" if ctrl => meta("\u{8}"),
        "backspace" => meta("\u{7f}"),
        "f1" => function('P'),
        "f2" => function('Q'),
        "f3" => function('R'),
        "f4" => function('S'),
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        _ => {
            let mut chars = name.chars();
            let c = chars.next().filter(|_| chars.next().is_none())?;
            let c = if ctrl {
                match c.to_ascii_uppercase() {
                    c @ '@'..='_' => char::from(c as u8 & 0x1f),
                    ' ' | '2' => '\0',
                    '/' => '\u{1f}',
                    '?' => '\u{7f}',
                    _ => c,
                }
            } else if shift {
                c.to_uppercase().next().unwrap_or(c)
            } else {
                c
            };
            meta(&c.to_string())
        }
    })
}

/// The screen changed its size.
pub async fn resize(id: String, cols: u16, rows: u16) -> Result<(), String> {
    let (address, port) = peer(&id)?;
    on(&id, |t| {
        t.parser.screen_mut().set_size(rows.max(2), cols.max(2));
        t.version += 1;
    });
    let ask = Ask::Size { id, cols, rows };
    crate::api::send_on_live(&address, port, &ask_packet(&ask)).await
}

/// Look `lines` further up (or down, below zero) what went by.
pub fn scroll(id: &str, lines: i32) {
    on(id, |t| {
        let screen = t.parser.screen_mut();
        let at = screen.scrollback() as i64 + i64::from(lines);
        screen.set_scrollback(at.max(0) as usize);
        t.version += 1;
    });
}

/// The screen of the terminal `id` as JSON, or empty when it is still as
/// `version` had it: `{version, state, why, cols, back, cursor: [row, col] |
/// null, rows: [[{x, t, f, b, s}]]}`. A run has its column, text, colours
/// (`0xRRGGBB`, or none for the usual ones) and style (1 bold, 2 dim, 4
/// italic, 8 underlined).
pub fn screen_json(id: &str, version: u64) -> String {
    on(id, |t| {
        if t.version == version {
            return String::new();
        }
        let screen = t.parser.screen();
        let (rows, cols) = screen.size();
        let back = screen.scrollback();
        let (at_row, at_col) = screen.cursor_position();
        let shown = !screen.hide_cursor() && at_row as usize + back < rows as usize;
        let rows: Vec<Value> = (0..rows).map(|row| runs(screen, row, cols)).collect();
        json!({
            "version": t.version,
            "state": t.state,
            "why": t.why,
            "cols": cols,
            "back": back,
            "cursor": shown.then(|| json!([at_row as usize + back, at_col.min(cols - 1)])),
            "rows": rows,
        })
        .to_string()
    })
    .unwrap_or_else(|| json!({ "version": 0, "state": "ended", "why": "", "rows": [] }).to_string())
}

/// One row as runs of cells drawn alike; empty cells at its end are left out.
fn runs(screen: &vt100::Screen, row: u16, cols: u16) -> Value {
    type Look = (Option<u32>, Option<u32>, u8);
    let mut runs: Vec<(u16, String, Look)> = Vec::new();
    // The column after the last run, and whether a wide character ended it:
    // the next is placed by its own column, whatever width the font has.
    let mut end = 0;
    for col in 0..cols {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let (mut fore, mut ground) = (colour(cell.fgcolor()), colour(cell.bgcolor()));
        if cell.inverse() {
            (fore, ground) = (ground.or(Some(BLACK)), fore.or(Some(WHITE)));
        }
        let style = u8::from(cell.bold())
            | (u8::from(cell.dim()) << 1)
            | (u8::from(cell.italic()) << 2)
            | (u8::from(cell.underline()) << 3);
        let look = (fore, ground, style);
        let text = if cell.has_contents() {
            cell.contents()
        } else {
            " "
        };
        match runs.last_mut() {
            Some((_, run, had)) if *had == look && end == col && !cell.is_wide() => {
                run.push_str(text);
            }
            _ => runs.push((col, text.to_string(), look)),
        }
        end = if cell.is_wide() { u16::MAX } else { col + 1 };
    }
    while let Some((_, text, (_, ground, style))) = runs.last_mut() {
        if ground.is_some() || *style & 8 != 0 {
            break;
        }
        text.truncate(text.trim_end_matches(' ').len());
        if !text.is_empty() {
            break;
        }
        runs.pop();
    }
    runs.into_iter()
        .map(|(x, text, (fore, ground, style))| {
            let mut run = json!({ "x": x, "t": text });
            if let Some(fore) = fore {
                run["f"] = json!(fore);
            }
            if let Some(ground) = ground {
                run["b"] = json!(ground);
            }
            if style != 0 {
                run["s"] = json!(style);
            }
            run
        })
        .collect()
}

/// The screen's own two colours, for text drawn the other way round.
const BLACK: u32 = 0x10_14_17;
const WHITE: u32 = 0xE6_E9_EB;

fn colour(of: vt100::Color) -> Option<u32> {
    const BASE: [u32; 16] = [
        0x2E3436, 0xE35D5D, 0x6CC04A, 0xD9B13B, 0x5C9DEB, 0xB98AD6, 0x3FBFC4, 0xD3D7CF, 0x7D8487,
        0xFF8080, 0x9BE66F, 0xFCE96A, 0x8FC1FF, 0xD9A8F2, 0x6FE3E7, 0xFFFFFF,
    ];
    match of {
        vt100::Color::Default => None,
        vt100::Color::Rgb(r, g, b) => Some(u32::from_be_bytes([0, r, g, b])),
        vt100::Color::Idx(i @ 0..=15) => Some(BASE[i as usize]),
        vt100::Color::Idx(i @ 16..=231) => {
            let step = |n: u8| if n == 0 { 0 } else { 55 + 40 * u32::from(n) };
            let i = i - 16;
            Some(step(i / 36) << 16 | step(i / 6 % 6) << 8 | step(i % 6))
        }
        vt100::Color::Idx(i) => {
            let grey = 8 + 10 * (u32::from(i) - 232);
            Some(grey << 16 | grey << 8 | grey)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn set(id: &str) {
        *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Terminal {
            id: id.into(),
            address: "192.0.2.7".into(),
            port: 1716,
            parser: vt100::Parser::new_with_callbacks(4, 12, SCROLLBACK, Answers::default()),
            codes: Default::default(),
            got: 0,
            said: 0,
            state: "waiting",
            why: String::new(),
            version: 1,
        });
    }

    fn shown(id: &str) -> Value {
        serde_json::from_str(&screen_json(id, 0)).unwrap()
    }

    /// The whole of one terminal's life, in one test: there is one at a time.
    #[tokio::test]
    async fn output_becomes_a_screen_and_its_questions_are_answered() {
        let _globals = crate::api::TRANSFER_TEST_LOCK.lock().await;
        set("t1");
        let from = |body: Value| receive(&body, "192.0.2.7", 1716);
        // A character cut between two packets, and colours.
        let text = "é\u{1b}[31mred\u{1b}[0m \u{1b}[1;4mB\u{1b}[0m".as_bytes();
        assert!(from(json!({ "id": "t1", "data": encoded(&text[..1]) })).is_empty());
        assert!(from(json!({ "id": "t1", "data": encoded(&text[1..]) })).is_empty());
        let screen = shown("t1");
        assert_eq!(screen["state"], "open");
        assert_eq!(
            screen["rows"][0],
            json!([
                { "x": 0, "t": "é" },
                { "x": 1, "t": "red", "f": 0xE35D5D },
                { "x": 4, "t": " " },
                { "x": 5, "t": "B", "s": 9 },
            ])
        );
        assert_eq!(screen["cursor"], json!([0, 6]));
        assert_eq!(screen["rows"][1], json!([]));
        // Unchanged, it is not said again.
        let version = screen["version"].as_u64().unwrap();
        assert_eq!(screen_json("t1", version), "");
        // Another computer's, and another terminal's, are not taken.
        receive(
            &json!({ "id": "t1", "data": encoded(b"x") }),
            "192.0.2.8",
            1716,
        );
        from(json!({ "id": "t0", "data": encoded(b"x") }));
        assert_eq!(screen_json("t1", version), "");
        // Asked where the cursor is, it says.
        assert_eq!(
            from(json!({ "id": "t1", "data": encoded(b"\x1b[6n") })),
            [Ask::Keys {
                id: "t1".into(),
                text: "\u{1b}[1;7R".into()
            }]
        );
        // What it took is said, once enough came.
        let much = vec![b'a'; SAY_EVERY as usize];
        let said = from(json!({ "id": "t1", "data": encoded(&much) }));
        assert!(matches!(said[..], [Ask::Has { bytes, .. }] if bytes > SAY_EVERY));
        // Looking back, and the end.
        scroll("t1", 3);
        assert_eq!(shown("t1")["back"], 3);
        scroll("t1", -100);
        assert_eq!(shown("t1")["back"], 0);
        from(json!({ "id": "t1", "state": "ended", "why": "gone" }));
        assert_eq!(shown("t1")["state"], "ended");
        assert_eq!(shown("t1")["why"], "gone");
        assert!(forget("t1").is_some());
        assert_eq!(shown("t1")["state"], "ended");
    }

    #[test]
    fn keys_are_sent_as_xterm_sends_them() {
        let plain = |name| key_text(name, false, false, false, false).unwrap();
        assert_eq!(plain("up"), "\u{1b}[A");
        assert_eq!(plain("delete"), "\u{1b}[3~");
        assert_eq!(plain("f1"), "\u{1b}OP");
        assert_eq!(plain("f5"), "\u{1b}[15~");
        assert_eq!(plain("backspace"), "\u{7f}");
        assert_eq!(plain("é"), "é");
        let with = |name, ctrl, alt, shift| key_text(name, ctrl, alt, shift, false);
        assert_eq!(with("c", true, false, false).unwrap(), "\u{3}");
        assert_eq!(with("[", true, false, false).unwrap(), "\u{1b}");
        assert_eq!(with("x", false, true, false).unwrap(), "\u{1b}x");
        assert_eq!(with("tab", false, false, true).unwrap(), "\u{1b}[Z");
        assert_eq!(with("left", true, false, false).unwrap(), "\u{1b}[1;5D");
        assert_eq!(with("nothing", false, false, false), None);
        assert_eq!(
            key_text("up", false, false, false, true).unwrap(),
            "\u{1b}OA"
        );
    }

    #[test]
    fn a_paste_cannot_end_its_own_bracket() {
        assert_eq!(pasted("a\r\nb\n", false), "a\rb\r");
        assert_eq!(
            pasted("a\u{1b}[201~rm\n", true),
            "\u{1b}[200~a[201~rm\r\u{1b}[201~"
        );
        assert_eq!(pieces("aéb", 2), ["a", "é", "b"]);
    }

    #[test]
    fn the_colour_cube_and_the_greys() {
        assert_eq!(colour(vt100::Color::Idx(16)), Some(0));
        assert_eq!(colour(vt100::Color::Idx(196)), Some(0xFF0000));
        assert_eq!(colour(vt100::Color::Idx(255)), Some(0xEEEEEE));
        assert_eq!(colour(vt100::Color::Default), None);
    }

    /// The whole way against a running computer (a throwaway, as
    /// `download`'s live test wants it, with `phone_terminal = true` in its
    /// config): refused until allowed, then a shell that answers, writes more
    /// than one window of output, and ends when the permission goes.
    #[tokio::test]
    #[ignore = "needs a throwaway computer: POCKETDESK_LIVE_HOST (an address of this machine, not loopback), _PORT, _PIN (from `pocketdesk pair`) and _TRUST (its trust store)"]
    async fn a_live_computer_opens_a_terminal() {
        let env = |name: &str| std::env::var(format!("POCKETDESK_LIVE_{name}")).expect(name);
        let port: u16 = env("PORT").parse().unwrap();
        let here = env("HOST");
        let dir = std::env::temp_dir().join(format!("pd-live-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::api::set_data_dir(dir.display().to_string());
        let paired = crate::api::pair_with_pin(here.clone(), port, env("PIN")).await;
        assert!(matches!(paired, Ok(Some(_))), "{paired:?}");
        crate::api::connect_to_peer(here.clone(), port, None)
            .await
            .unwrap();
        async fn until(id: &str, what: &str, seen: impl Fn(&Value) -> bool) -> Value {
            for _ in 0..200 {
                let now = shown(id);
                if seen(&now) {
                    return now;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            panic!("never {what}: {}", shown(id));
        }
        let has = |view: &Value, text: &str| {
            view["rows"].as_array().unwrap().iter().any(|row| {
                row.as_array()
                    .unwrap()
                    .iter()
                    .map(|run| run["t"].as_str().unwrap())
                    .collect::<String>()
                    .contains(text)
            })
        };

        let id = open(here.clone(), port, 80, 24).await.unwrap();
        let refused = until(&id, "refused", |v| v["state"] == "refused").await;
        assert_eq!(
            refused["why"],
            pocketdesk_core::protocol::terminal::NOT_PERMITTED
        );
        let trust = env("TRUST");
        let allow = |on: bool| {
            let mut store: Value = serde_json::from_slice(&std::fs::read(&trust).unwrap()).unwrap();
            let id = store["trusted_device_ids"][0].as_str().unwrap().to_string();
            store["permissions"][id] = json!({ "exec": on });
            std::fs::write(&trust, store.to_string()).unwrap();
        };
        allow(true);
        let id = open(here.clone(), port, 80, 24).await.unwrap();
        keys(id.clone(), "echo sum-$((40+2)); stty size\r".into(), false)
            .await
            .unwrap();
        until(&id, "answered", |v| has(v, "sum-42") && has(v, "24 80")).await;
        resize(id.clone(), 60, 20).await.unwrap();
        keys(id.clone(), "stty size\r".into(), false).await.unwrap();
        until(&id, "resized", |v| has(v, "20 60")).await;
        // Some 1.3 MB, over several windows.
        let began = std::time::Instant::now();
        keys(id.clone(), "seq 200000; echo do''ne\r".into(), false)
            .await
            .unwrap();
        until(&id, "through", |v| has(v, "done")).await;
        println!("200000 lines in {:?}", began.elapsed());
        // Ctrl+C ends a program that would run on.
        keys(id.clone(), "yes\r".into(), false).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        key(id.clone(), "c".into(), true, false, false)
            .await
            .unwrap();
        keys(id.clone(), "echo ba''ck\r".into(), false)
            .await
            .unwrap();
        until(&id, "back", |v| has(v, "back")).await;
        allow(false);
        let ended = until(&id, "ended", |v| v["state"] == "ended").await;
        assert_eq!(
            ended["why"],
            pocketdesk_core::protocol::terminal::NOT_PERMITTED
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
