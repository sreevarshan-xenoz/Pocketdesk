//! Codes programs send a terminal that the screen reader (`vt100`) does not
//! know, said in ones it does: a character repeated (`CSI b`, which ncurses
//! sends for a run of spaces or bars), the line-drawing characters
//! (`ESC ( 0`), and a few ways to move the cursor. The rest passes as it came.

use vt100::{Callbacks, Parser};

/// The longest a `CSI` or a character set's name is waited for; a longer one
/// passes as it is.
const MAX_CODE: usize = 256;

#[derive(Default)]
enum At {
    #[default]
    Text,
    /// After an ESC, with what came since.
    Escape(Vec<u8>),
    /// In a `CSI`, with what came after the `[`.
    Csi(Vec<u8>),
    /// In a title or another string, until its end; whether an ESC came.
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
    /// Both of those at the last `ESC 7`.
    saved: ([bool; 2], bool),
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
        for &b in bytes {
            match std::mem::take(&mut self.at) {
                At::Text => self.text(b, &mut out),
                At::Escape(since) => self.escape(since, b, &mut out),
                At::Csi(params) => self.csi(params, b, &mut out, parser),
                At::Words(escaped) => {
                    out.push(b);
                    // BEL or `ESC \` ends one, CAN and SUB break it off.
                    if !(matches!(b, 0x07 | 0x18 | 0x1a) || escaped && b == b'\\') {
                        self.at = At::Words(b == 0x1b);
                    }
                }
            }
        }
        parser.process(&out);
    }

    fn text(&mut self, b: u8, out: &mut Vec<u8>) {
        match b {
            0x1b => self.at = At::Escape(Vec::new()),
            0x0e => self.shifted = true,
            0x0f => self.shifted = false,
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
            _ => out.push(b),
        }
    }

    fn escape(&mut self, mut since: Vec<u8>, b: u8, out: &mut Vec<u8>) {
        match (since.first(), b) {
            (_, 0x1b) => {
                self.at = At::Escape(Vec::new());
                return;
            }
            (_, 0x18 | 0x1a) => return,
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
            (None, b']' | b'P' | b'X' | b'^' | b'_') => self.at = At::Words(false),
            (None, b'7') => self.saved = (self.lines, self.shifted),
            (None, b'8') => (self.lines, self.shifted) = self.saved,
            (None, b'c') => *self = Self::default(),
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
            // One in the middle of a code is done as if before it.
            0x00..=0x1f => {
                out.push(b);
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
                let times = times.min(usize::from(rows) * usize::from(cols));
                if std::str::from_utf8(&self.last).is_ok() {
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
        // No more than the screen holds.
        assert_eq!(rows("\x1b[H.\x1b[4000000000b\x1b[H").len(), 4);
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
        assert_eq!(rows("\x1b[3\x18a"), ["a"]);
        assert_eq!(rows("\x1b[1;2Hnaïve"), [" naïve"]);
    }
}
