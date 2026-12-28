//! Codes programs send a terminal that the screen reader (`vt100`) does not
//! know, said in ones it does: a character repeated (`CSI b`, which ncurses
//! sends for a run of spaces or bars), the line-drawing characters
//! (`ESC ( 0`), and a few ways to move the cursor. The rest passes as it came.

use vt100::{Callbacks, Parser};

/// The longest a `CSI` or a character set's name is waited for; a longer one
/// passes as it is.
const MAX_CODE: usize = 256;

/// How many screens full of repeated characters one piece of output may
/// hold. A piece is a few KiB, and a repeat takes some ten bytes: without
/// an end, one piece could keep the link's reader busy for seconds.
const REPEATED_SCREENS: usize = 16;
/// How much is gathered for the screen before it is given to it.
const AT_ONCE: usize = 64 * 1024;

#[derive(Default)]
enum At {
    #[default]
    Text,
    /// After an ESC, with what came since.
    Escape(Vec<u8>),
    /// In a `CSI`, with what came after the `[`.
    Csi(Vec<u8>),
    /// In a title or another string, until its end; whether BEL ends it,
    /// as it does a title only.
    Words(bool),
}

/// What is remembered between pieces of a terminal's output.
#[derive(Default)]
pub(crate) struct Codes {
    at: At,
    /// The last character shown, whole or as much of it as came.
    last: Vec<u8>,
    /// Whether G0 and G1 are the line-drawing set, and whether G1 is in use.
    lines: [bool; 2],
    shifted: bool,
    /// Both of those at the last `ESC 7`, on the usual screen and on the
    /// alternate one, and whether that one is shown.
    saved: [([bool; 2], bool); 2],
    alternate: bool,
    /// How many more characters may be repeated in this piece.
    repeats: usize,
}

/// The line-drawing set's character for `b`.
fn line(b: u8) -> Option<char> {
    const FROM_UNDERSCORE: &str = "\u{a0}◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·";
    FROM_UNDERSCORE
        .chars()
        .nth(usize::from(b.checked_sub(b'_')?))
}

/// The number a `CSI` starts with: at least 1.
fn count(params: &[u8]) -> Option<usize> {
    let first = params.split(|b| *b == b';').next()?;
    if first.is_empty() {
        return Some(1);
    }
    std::str::from_utf8(first)
        .ok()?
        .parse()
        .ok()
        .map(|n: usize| n.max(1))
}

impl Codes {
    /// Give `bytes` of a terminal's output to its screen.
    pub(crate) fn feed<C: Callbacks>(&mut self, bytes: &[u8], parser: &mut Parser<C>) {
        let mut out = Vec::with_capacity(bytes.len());
        let (rows, cols) = parser.screen().size();
        self.repeats = REPEATED_SCREENS * usize::from(rows) * usize::from(cols);
        for &b in bytes {
            if out.len() >= AT_ONCE {
                parser.process(&out);
                out.clear();
            }
            match std::mem::take(&mut self.at) {
                At::Text => self.text(b, &mut out),
                At::Escape(since) => self.escape(since, b, &mut out),
                At::Csi(params) => self.csi(params, b, &mut out, parser),
                // Any ESC ends one, `ESC \` or another code's; that code
                // may not be passed on, so the end is said here.
                At::Words(_) if b == 0x1b => {
                    out.extend(b"\x1b\\");
                    self.at = At::Escape(Vec::new());
                }
                At::Words(bell) => {
                    out.push(b);
                    // CAN and SUB break it off.
                    if !(matches!(b, 0x18 | 0x1a) || bell && b == 0x07) {
                        self.at = At::Words(bell);
                    }
                }
            }
        }
        parser.process(&out);
    }

    fn text(&mut self, b: u8, out: &mut Vec<u8>) {
        match b {
            0x1b => self.at = At::Escape(Vec::new()),
            0x20..=0x7e => {
                self.last.clear();
                match line(b).filter(|_| self.lines[usize::from(self.shifted)]) {
                    Some(c) => self.last.extend(c.to_string().bytes()),
                    None => self.last.push(b),
                }
                out.extend(&self.last);
            }
            // The rest of a character begun.
            0x80..=0xbf => {
                if self.last.len() < 4 {
                    self.last.push(b);
                }
                out.push(b);
            }
            0xc0.. => {
                self.last = vec![b];
                out.push(b);
            }
            _ => self.control(b, out),
        }
    }

    fn control(&mut self, b: u8, out: &mut Vec<u8>) {
        match b {
            0x0e => self.shifted = true,
            0x0f => self.shifted = false,
            _ => out.push(b),
        }
    }

    fn save(&mut self) {
        self.saved[usize::from(self.alternate)] = (self.lines, self.shifted);
    }

    fn restore(&mut self) {
        (self.lines, self.shifted) = self.saved[usize::from(self.alternate)];
    }

    /// The modes `params` names, turned on or off: 47 shows the alternate
    /// screen, and 1049 keeps the cursor with it.
    fn modes(&mut self, params: &[u8], on: bool) {
        for mode in params.split(|b| *b == b';') {
            match mode {
                b"47" => self.alternate = on,
                b"1049" if on => {
                    self.save();
                    self.alternate = true;
                }
                b"1049" => {
                    self.alternate = false;
                    self.restore();
                }
                _ => {}
            }
        }
    }

    fn escape(&mut self, mut since: Vec<u8>, b: u8, out: &mut Vec<u8>) {
        match (since.first(), b) {
            (_, 0x1b) => {
                self.at = At::Escape(Vec::new());
                return;
            }
            (_, 0x18 | 0x1a) => return,
            // One in the middle of a code is done as if before it.
            (_, 0x00..=0x1f) => {
                self.control(b, out);
                self.at = At::Escape(since);
                return;
            }
            (None, b'[') => {
                self.at = At::Csi(Vec::new());
                return;
            }
            (_, 0x20..=0x2f) if since.len() < MAX_CODE => {
                since.push(b);
                self.at = At::Escape(since);
                return;
            }
            // A character set, which the reader has none of.
            (Some(set @ (b'(' | b')')), _) if since.len() == 1 => {
                self.lines[usize::from(*set == b')')] = b == b'0';
                return;
            }
            // The end of a string, said when its ESC came.
            (None, b'\\') => return,
            (None, b']' | b'P' | b'X' | b'^' | b'_') => self.at = At::Words(b == b']'),
            (None, b'7') => self.save(),
            (None, b'8') => self.restore(),
            (None, b'c') => {
                *self = Self {
                    repeats: self.repeats,
                    ..Self::default()
                }
            }
            _ => {}
        }
        out.push(0x1b);
        out.extend(since);
        out.push(b);
    }

    fn csi<C: Callbacks>(
        &mut self,
        mut params: Vec<u8>,
        b: u8,
        out: &mut Vec<u8>,
        parser: &mut Parser<C>,
    ) {
        match b {
            0x1b => {
                self.at = At::Escape(Vec::new());
                return;
            }
            0x18 | 0x1a => return,
            0x20..=0x3f if params.len() < MAX_CODE => {
                params.push(b);
                self.at = At::Csi(params);
                return;
            }
            0x00..=0x1f => {
                self.control(b, out);
                self.at = At::Csi(params);
                return;
            }
            _ => {}
        }
        let plain = params.iter().all(|p| p.is_ascii_digit() || *p == b';');
        let number = count(&params).filter(|_| plain);
        match (b, number) {
            (b'b', Some(times)) => {
                let (rows, cols) = parser.screen().size();
                let times = times
                    .min(usize::from(rows) * usize::from(cols))
                    .min(self.repeats);
                if !self.last.is_empty() && std::str::from_utf8(&self.last).is_ok() {
                    self.repeats -= times;
                    out.extend(self.last.repeat(times));
                }
            }
            // A tab back, or some on: where from is the screen's to say.
            (b'Z' | b'I', Some(tabs)) => {
                parser.process(&std::mem::take(out));
                let (_, cols) = parser.screen().size();
                let last = usize::from(cols) - 1;
                let col = usize::from(parser.screen().cursor_position().1).min(last);
                let to = if b == b'Z' {
                    col.div_ceil(8).saturating_sub(tabs) * 8
                } else {
                    (col / 8).saturating_add(tabs).saturating_mul(8).min(last)
                };
                out.extend(format!("\x1b[{}G", to + 1).bytes());
            }
            (b'`', Some(col)) => out.extend(format!("\x1b[{col}G").bytes()),
            (b'a', Some(cols)) => out.extend(format!("\x1b[{cols}C").bytes()),
            (b'e', Some(rows)) => out.extend(format!("\x1b[{rows}B").bytes()),
            (b's', Some(_)) if params.is_empty() => out.extend(b"\x1b7"),
            (b'u', Some(_)) if params.is_empty() => out.extend(b"\x1b8"),
            _ => {
                if let (b'h' | b'l', Some(modes)) = (b, params.strip_prefix(b"?")) {
                    self.modes(modes, b == b'h');
                }
                out.extend(b"\x1b[");
                out.extend(params);
                out.push(b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows of a screen 20 wide after `output`, whole and a byte at a
    /// time: the two must agree.
    fn rows(output: &str) -> Vec<String> {
        let shown = |pieces: Vec<&[u8]>| {
            let mut parser = Parser::new(4, 20, 0);
            let mut codes = Codes::default();
            for piece in pieces {
                codes.feed(piece, &mut parser);
            }
            let rows = parser.screen().rows(0, 20);
            rows.map(|r| r.trim_end().to_string())
                .filter(|r| !r.is_empty())
                .collect::<Vec<_>>()
        };
        let whole = shown(vec![output.as_bytes()]);
        assert_eq!(whole, shown(output.as_bytes().chunks(1).collect()));
        whole
    }

    #[test]
    fn a_repeated_character_is_shown_as_often() {
        assert_eq!(rows("root \x1b[7b20"), ["root        20"]);
        // One of several bytes, with a colour between.
        assert_eq!(rows("[█\x1b[32m\x1b[3b]"), ["[████]"]);
        assert_eq!(rows("a\x1b[b"), ["aa"], "once with no number");
        assert_eq!(rows("\x1b[5bx"), ["x"], "nothing to repeat");
        let nothing = "\x1b[80b".repeat(16);
        assert_eq!(rows(&(nothing + "a\x1b[3b")), ["aaaa"], "nor is it counted");
        // No more than the screen holds.
        assert_eq!(rows("\x1b[H.\x1b[4000000000b\x1b[H").len(), 4);
    }

    /// Output made of nothing but the longest repeats, some thousand
    /// screens in one piece, is read about as fast as any other.
    #[test]
    fn repeats_do_not_grow_without_end() {
        let mut parser = Parser::new(40, 120, 0);
        let mut codes = Codes::default();
        codes.feed("█\x1b[99999b".repeat(1500).as_bytes(), &mut parser);
        assert_eq!(codes.repeats, 0, "all it may repeat in one piece");
        codes.feed("\x1b[H\x1b[J[█\x1b[3b]".as_bytes(), &mut parser);
        let row = parser.screen().rows(0, 120).next().unwrap();
        assert_eq!(row.trim_end(), "[████]", "the next piece repeats again");
    }

    #[test]
    fn boxes_are_lines_not_letters() {
        assert_eq!(
            rows("\x1b(0lq\x1b[3bk\x1b(B lq\r\n\x1b)0\x0ex\x0f x"),
            ["┌────┐ lq", "│ x"]
        );
        // The set comes back with the cursor, and goes with a reset.
        assert_eq!(rows("\x1b(0\x1b7\x1b(Bq\x1b8q"), ["─"]);
        assert_eq!(rows("\x1b(0\x1bcq"), ["q"]);
        assert_eq!(line(b'~'), Some('·'));
        assert_eq!(line(b'^'), None);
    }

    /// A program that leaves the alternate screen with the line-drawing set
    /// on does not leave it to the shell.
    #[test]
    fn the_shells_letters_come_back_with_its_screen() {
        assert_eq!(rows("a\x1b[?1049h\x1b(0q\x1b[?1049lq"), ["aq"]);
        assert_eq!(rows("a\x1b[?25;1049h\x1b(0q\x1b[?1049;25lq"), ["aq"]);
        // What is kept on the other screen is that screen's own.
        assert_eq!(rows("a\x1b[?1049h\x1b(0\x1b7\x1b[?1049lq"), ["aq"]);
        assert_eq!(rows("\x1b(0\x1b[?1049h\x1b(B\x1b7\x1b[?1049lq"), ["─"]);
    }

    #[test]
    fn a_control_in_the_middle_of_a_code_is_done_first() {
        assert_eq!(rows("abc\x1b(\r0q"), ["─bc"]);
        assert_eq!(rows("\x1b)0\x1b[\x0e0mq"), ["─"]);
        assert_eq!(rows("ab\x1b\r[1Cx"), ["ax"]);
    }

    #[test]
    fn the_cursor_moves_by_tabs_and_columns() {
        assert_eq!(rows("0123456789\x1b[Zx"), ["01234567x9"]);
        assert_eq!(rows("0123456789\x1b[2Zx"), ["x123456789"]);
        assert_eq!(rows("\x1b[Ix"), ["        x"]);
        assert_eq!(rows("a\x1b[9Ix"), ["a                  x"]);
        assert_eq!(rows("\x1b[5`x\x1b[2ay"), ["    x  y"]);
        assert_eq!(rows("a\x1b[sbc\x1b[ux"), ["axc"]);
    }

    /// What is not one of these is not touched: a mode, a cursor's shape, a
    /// title with letters like theirs, and a code broken off.
    #[test]
    fn the_rest_passes_as_it_came() {
        assert_eq!(rows("\x1b[?25la\x1b[2 qb"), ["ab"]);
        assert_eq!(rows("\x1b]0;x\x1b[3b\x07a"), ["a"]);
        assert_eq!(rows("\x1b]0;x\x1b\\b"), ["b"]);
        // A string that another code breaks off, passed on or not.
        assert_eq!(rows("\x1b]0;x\x1b[31ma\x1b[3b"), ["aaaa"]);
        assert_eq!(rows("\x1b]0;x\x1b(0q"), ["─"]);
        // BEL ends a title, not a string of another kind.
        assert_eq!(rows("\x1b)0\x1b_a\x07\x0e\x1b\\q"), ["q"]);
        assert_eq!(rows("\x1b[3\x18a"), ["a"]);
        assert_eq!(rows("\x1b[1;2Hnaïve"), [" naïve"]);
    }
}
