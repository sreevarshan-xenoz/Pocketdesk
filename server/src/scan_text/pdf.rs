//! The PDF the phone's "Scan paper" writes (`PdfPages.kt`): a picture a
//! page and nothing else. [`Scan::read`] takes that very shape and no other,
//! so no other PDF is ever touched, and [`Scan::with_text`] gives what goes
//! after it: the words, there to be found and copied but not seen. All of
//! the scan stays as it came, as a PDF is changed by adding to its end.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::ops::Range;

/// The most pages looked at.
const MOST_PAGES: usize = 500;
/// The largest page, in pixels.
const MOST_PIXELS: u64 = 120_000_000;
/// The characters a font of ours has: its codes are one byte, 0 left out.
const A_FONT: usize = 255;
/// The most fonts: 5000 different characters.
const MOST_FONTS: usize = 20;

/// A word and where it is on its page's picture, in pixels.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Word {
    pub text: String,
    pub left: f64,
    pub width: f64,
}

/// A line of words, with its top and height.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub top: f64,
    pub height: f64,
    /// How far the page is turned, in degrees clockwise: the places above
    /// are as if it were turned back about its middle.
    pub tilt: f64,
    pub words: Vec<Word>,
}

/// One page as the scan has it.
#[derive(Debug, PartialEq)]
pub(crate) struct Page {
    /// Its picture, a JPEG, in the file.
    pub jpeg: Range<usize>,
    pub width: u32,
    pub height: u32,
    /// Its size in points, as written.
    across: String,
    down: String,
    picture: usize,
    content: usize,
    page: usize,
}

/// A scan read.
#[derive(Debug, PartialEq)]
pub(crate) struct Scan {
    pub pages: Vec<Page>,
    /// How many objects it has, and where its table is.
    objects: usize,
    table: usize,
    len: usize,
}

/// Where the reading is.
struct At<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> At<'a> {
    fn is(&mut self, text: &str) -> Option<()> {
        self.bytes
            .get(self.at..)?
            .starts_with(text.as_bytes())
            .then(|| self.at += text.len())
    }

    fn while_(&mut self, belongs: impl Fn(u8) -> bool) -> Option<&'a str> {
        let rest = self.bytes.get(self.at..)?;
        let len = rest.iter().take(20).take_while(|b| belongs(**b)).count();
        self.at += len;
        (len > 0)
            .then(|| std::str::from_utf8(&rest[..len]).ok())
            .flatten()
    }

    fn number(&mut self) -> Option<usize> {
        self.while_(|b| b.is_ascii_digit())?.parse().ok()
    }

    /// A size in points: "595.28".
    fn points(&mut self) -> Option<&'a str> {
        let text = self.while_(|b| b.is_ascii_digit() || b == b'.')?;
        text.parse::<f64>()
            .is_ok_and(|n| n > 0.0 && n < 100_000.0)
            .then_some(text)
    }
}

impl Scan {
    /// `bytes` as a scan of ours, or `None` for any other file.
    pub(crate) fn read(bytes: &[u8]) -> Option<Self> {
        let mut at = At { bytes, at: 0 };
        at.is("%PDF-1.4\n%")?;
        at.at += 4;
        at.is("\n")?;
        let mut pages = Vec::new();
        // Where each object begins. 1 and 2 come last; each page is three.
        let mut starts = vec![0, 0];
        while !bytes.get(at.at..)?.starts_with(b"1 0 obj\n") {
            if pages.len() == MOST_PAGES {
                return None;
            }
            pages.push(Self::page(&mut at, &mut starts)?);
        }
        if pages.is_empty() {
            return None;
        }
        // All that is left is told by what was read: it is that or no scan.
        starts[0] = at.at;
        at.is("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n")?;
        starts[1] = at.at;
        let kids: Vec<String> = pages.iter().map(|p| format!("{} 0 R", p.page)).collect();
        at.is(&format!(
            "2 0 obj\n<< /Type /Pages /Count {} /Kids [{}] >>\nendobj\n",
            pages.len(),
            kids.join(" ")
        ))?;
        let table = at.at;
        let size = starts.len() + 1;
        at.is(&format!("xref\n0 {size}\n0000000000 65535 f \n"))?;
        for start in &starts {
            at.is(&format!("{start:010} 00000 n \n"))?;
        }
        at.is(&format!(
            "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n"
        ))?;
        (at.at == bytes.len()).then_some(Self {
            pages,
            objects: starts.len(),
            table,
            len: bytes.len(),
        })
    }

    fn page(at: &mut At<'_>, starts: &mut Vec<usize>) -> Option<Page> {
        let picture = starts.len() + 1;
        starts.push(at.at);
        at.is(&format!(
            "{picture} 0 obj\n<< /Type /XObject /Subtype /Image /Width "
        ))?;
        let width = u32::try_from(at.number()?).ok()?;
        at.is(" /Height ")?;
        let height = u32::try_from(at.number()?).ok()?;
        let pixels = u64::from(width) * u64::from(height);
        (pixels > 0 && pixels <= MOST_PIXELS).then_some(())?;
        at.is(" /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ")?;
        let length = at.number()?;
        at.is(" >>\nstream\n")?;
        let jpeg = at.at..at.at.checked_add(length)?;
        at.at = jpeg.end;
        at.is("\nendstream\nendobj\n")?;
        let content = picture + 1;
        starts.push(at.at);
        at.is(&format!("{content} 0 obj\n<< /Length "))?;
        at.number()?;
        at.is(" >>\nstream\nq ")?;
        let across = at.points()?;
        at.is(" 0 0 ")?;
        let down = at.points()?;
        at.is(" 0 0 cm /P Do Q\nendstream\nendobj\n")?;
        let page = picture + 2;
        starts.push(at.at);
        at.is(&format!(
            "{page} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {across} {down}] \
             /Contents {content} 0 R /Resources << /XObject << /P {picture} 0 R >> >> >>\nendobj\n"
        ))?;
        Some(Page {
            jpeg,
            width,
            height,
            across: across.to_string(),
            down: down.to_string(),
            picture,
            content,
            page,
        })
    }

    /// What to add to the end of the scan for `texts`, the lines of each
    /// page, to be in it. `None` when there is not a word.
    pub(crate) fn with_text(&self, texts: &[Vec<Line>]) -> Option<Vec<u8>> {
        let mut fonts = Fonts::default();
        let drawn: Vec<(&Page, String)> = self
            .pages
            .iter()
            .zip(texts)
            .map(|(page, lines)| (page, fonts.write(page, lines)))
            .filter(|(_, text)| !text.is_empty())
            .collect();
        if drawn.is_empty() {
            return None;
        }
        let mut out = Added {
            out: Vec::new(),
            starts_at: self.len,
            offsets: BTreeMap::new(),
        };
        let glyph = self.objects + 1;
        out.stream(glyph, "500 0 0 0 500 1000 d1");
        let mut next = glyph + 1;
        let mut named = String::new();
        for (i, letters) in fonts.fonts.iter().enumerate() {
            let (font, names) = (next, next + 1);
            next += 2;
            write!(named, "/F{i} {font} 0 R ").ok()?;
            let last = letters.len();
            out.object(
                font,
                &format!(
                    "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 500 1000] \
                     /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 1 /LastChar {last} \
                     /Widths [{}] /Encoding << /Type /Encoding /Differences [1{}] >> \
                     /CharProcs << /g {glyph} 0 R >> /Resources << >> /ToUnicode {names} 0 R >>",
                    vec!["500"; last].join(" "),
                    " /g".repeat(last),
                ),
            );
            out.stream(names, &to_unicode(letters));
        }
        for (page, text) in drawn {
            let words = next;
            next += 1;
            out.stream(words, &text);
            let Page {
                across,
                down,
                picture,
                content,
                ..
            } = page;
            out.object(
                page.page,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {across} {down}] \
                     /Contents [{content} 0 R {words} 0 R] /Resources << /XObject << /P {picture} 0 R >> \
                     /Font << {named}>> >> >>"
                ),
            );
        }
        Some(out.end(next, self.table))
    }
}

/// The fonts of a text layer: each letter used has a code in one of them.
#[derive(Default)]
struct Fonts {
    codes: BTreeMap<char, (usize, u8)>,
    fonts: Vec<Vec<char>>,
}

impl Fonts {
    fn code(&mut self, letter: char) -> Option<(usize, u8)> {
        if let Some(code) = self.codes.get(&letter) {
            return Some(*code);
        }
        if self.fonts.last().is_none_or(|f| f.len() == A_FONT) {
            if self.fonts.len() == MOST_FONTS {
                return None;
            }
            self.fonts.push(Vec::new());
        }
        let font = self.fonts.len() - 1;
        self.fonts[font].push(letter);
        let code = (font, self.fonts[font].len() as u8);
        self.codes.insert(letter, code);
        Some(code)
    }

    /// `lines` where they are on `page`: each letter half as wide as high,
    /// all of a word's stretched to its width.
    fn write(&mut self, page: &Page, lines: &[Line]) -> String {
        let down: f64 = page.down.parse().unwrap_or_default();
        let scale = down / f64::from(page.height);
        let middle = (f64::from(page.width) * scale / 2.0, down / 2.0);
        let mut out = String::new();
        for line in lines {
            let size = line.height * scale;
            let bottom = down - (line.top + line.height) * scale;
            if !(size > 0.1 && size < down && bottom.is_finite()) {
                continue;
            }
            for word in &line.words {
                let letters: Vec<(usize, u8)> = word
                    .text
                    .chars()
                    .filter(|c| !c.is_control() && !c.is_whitespace())
                    .filter_map(|c| self.code(c))
                    .collect();
                let width = word.width * scale;
                let stretch = 100.0 * width / (letters.len() as f64 * 0.5 * size);
                if letters.is_empty() || !(stretch > 0.1 && stretch < 100_000.0) {
                    continue;
                }
                let left = word.left * scale;
                let place = if line.tilt == 0.0 {
                    format!("1 0 0 1 {left:.2} {bottom:.2}")
                } else {
                    // Turned with the page, clockwise about its middle.
                    let (sin, cos) = line.tilt.to_radians().sin_cos();
                    let (x, y) = (left - middle.0, bottom - middle.1);
                    let left = middle.0 + x * cos + y * sin;
                    let bottom = middle.1 - x * sin + y * cos;
                    format!(
                        "{cos:.5} {:.5} {sin:.5} {cos:.5} {left:.2} {bottom:.2}",
                        -sin
                    )
                };
                let _ = write!(out, "BT {stretch:.2} Tz {place} Tm");
                // A space after it, so that words copied stay apart.
                let mut font = None;
                for (of, code) in letters.into_iter().chain(self.code(' ')) {
                    if font != Some(of) {
                        if font.is_some() {
                            out.push_str("> Tj");
                        }
                        let _ = write!(out, " /F{of} {size:.2} Tf <");
                        font = Some(of);
                    }
                    let _ = write!(out, "{code:02x}");
                }
                out.push_str("> Tj ET\n");
            }
        }
        out
    }
}

/// What a font's codes stand for: `letters`, from 1.
fn to_unicode(letters: &[char]) -> String {
    let mut out = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Pocketdesk def\n/CMapType 2 def\n\
         1 begincodespacerange\n<00> <ff>\nendcodespacerange\n",
    );
    let codes: Vec<(usize, &char)> = letters.iter().enumerate().collect();
    for some in codes.chunks(100) {
        let _ = writeln!(out, "{} beginbfchar", some.len());
        for (i, letter) in some {
            let _ = write!(out, "<{:02x}> <", i + 1);
            for unit in letter.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "{unit:04x}");
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\n");
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend");
    out
}

/// Objects added after a PDF's end.
struct Added {
    out: Vec<u8>,
    /// How long the PDF was.
    starts_at: usize,
    offsets: BTreeMap<usize, usize>,
}

impl Added {
    fn object(&mut self, number: usize, body: &str) {
        self.offsets.insert(number, self.starts_at + self.out.len());
        self.out
            .extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
    }

    fn stream(&mut self, number: usize, text: &str) {
        self.object(
            number,
            &format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()),
        );
    }

    /// The table of what was added, which names the one before it.
    fn end(mut self, size: usize, before: usize) -> Vec<u8> {
        let table = self.starts_at + self.out.len();
        let mut text = String::from("xref\n");
        for (number, offset) in &self.offsets {
            let _ = write!(text, "{number} 1\n{offset:010} 00000 n \n");
        }
        let _ = write!(
            text,
            "trailer\n<< /Size {size} /Root 1 0 R /Prev {before} >>\nstartxref\n{table}\n%%EOF\n"
        );
        self.out.extend_from_slice(text.as_bytes());
        self.out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A scan as `PdfPages.kt` writes it, of these pictures.
    pub(crate) fn scan(pictures: &[(&[u8], u32, u32)]) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets = vec![0, 0];
        for (jpeg, width, height) in pictures {
            let scale = 841.89 / f64::from(*width.max(height));
            let across = format!("{:.2}", f64::from(*width) * scale);
            let down = format!("{:.2}", f64::from(*height) * scale);
            let n = offsets.len() + 1;
            offsets.push(out.len());
            out.extend(format!("{n} 0 obj\n<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", jpeg.len()).bytes());
            out.extend_from_slice(jpeg);
            out.extend(b"\nendstream\nendobj\n");
            let drawing = format!("q {across} 0 0 {down} 0 0 cm /P Do Q");
            offsets.push(out.len());
            out.extend(
                format!(
                    "{} 0 obj\n<< /Length {} >>\nstream\n{drawing}\nendstream\nendobj\n",
                    n + 1,
                    drawing.len()
                )
                .bytes(),
            );
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {across} {down}] /Contents {} 0 R /Resources << /XObject << /P {n} 0 R >> >> >>\nendobj\n", n + 2, n + 1).bytes());
        }
        offsets[0] = out.len();
        out.extend(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        offsets[1] = out.len();
        let kids: Vec<String> = (0..pictures.len())
            .map(|i| format!("{} 0 R", 5 + 3 * i))
            .collect();
        out.extend(
            format!(
                "2 0 obj\n<< /Type /Pages /Count {} /Kids [{}] >>\nendobj\n",
                pictures.len(),
                kids.join(" ")
            )
            .bytes(),
        );
        let table = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
        for offset in &offsets {
            out.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
                offsets.len() + 1
            )
            .bytes(),
        );
        out
    }

    fn line(words: &[&str]) -> Line {
        let words = words.iter().enumerate();
        Line {
            top: 100.0,
            height: 40.0,
            tilt: 0.0,
            words: words
                .map(|(i, text)| Word {
                    text: text.to_string(),
                    left: 100.0 + 300.0 * i as f64,
                    width: 250.0,
                })
                .collect(),
        }
    }

    #[test]
    fn a_scan_is_read_and_nothing_else_is() {
        let bytes = scan(&[(b"one\nendstream", 1000, 1414), (b"two", 1414, 1000)]);
        let read = Scan::read(&bytes).unwrap();
        assert_eq!(read.pages.len(), 2);
        assert_eq!(&bytes[read.pages[0].jpeg.clone()], b"one\nendstream");
        assert_eq!((read.pages[1].width, read.pages[1].height), (1414, 1000));
        assert_eq!(read.objects, 8);

        assert_eq!(Scan::read(b""), None);
        assert_eq!(Scan::read(b"%PDF-1.4\n%"), None);
        assert_eq!(Scan::read(&scan(&[])), None);
        for cut in [1, 40, 200, bytes.len() / 2, bytes.len() - 20] {
            assert_eq!(Scan::read(&bytes[..bytes.len() - cut]), None, "{cut} short");
        }
        let text = |from: &str, to: &str| {
            let changed = String::from_utf8_lossy(&bytes[15..]).replace(from, to);
            Scan::read(&[&bytes[..15], changed.as_bytes()].concat())
        };
        assert!(text("two", "two").is_some());
        assert_eq!(text("/Length 3 ", "/Length 99999999999999999999 "), None);
        assert_eq!(text("/Length 3 ", "/Length 18446744073709551615 "), None);
        assert_eq!(text("/Width 1000 ", "/Width 0 "), None);
        assert_eq!(text("/Width 1000 ", "/Width 4000000000 "), None);
        assert_eq!(text("/Count 2", "/Count 3"), None);
        // Made of the same pieces, but not a scan of ours.
        assert_eq!(text("/Kids [5 0 R 8 0 R]", "/Kids [5 0 R 9 0 R]"), None);
        assert_eq!(text("/Size 9 ", "/Size 8 "), None);
        assert_eq!(text("65535 f \n00", "65535 f \n10"), None);
        assert_eq!(
            text("endobj\nxref", "endobj\n9 0 obj\n<< >>\nendobj\nxref"),
            None
        );
    }

    #[test]
    fn words_of_a_tilted_page_lie_along_its_lines() {
        // A page as many pixels as points, 600 wide, its words read as if it
        // were upright; one starts at its middle and one a line above it.
        let page = Page {
            jpeg: 0..0,
            width: 600,
            height: 800,
            across: "600".into(),
            down: "800".into(),
            picture: 3,
            content: 4,
            page: 5,
        };
        let word = |left, top| Line {
            top,
            height: 20.0,
            tilt: 90.0,
            words: vec![Word {
                text: "ab".into(),
                left,
                width: 20.0,
            }],
        };
        let text = Fonts::default().write(&page, &[word(300.0, 380.0), word(400.0, 380.0)]);
        // A quarter clockwise: what ran to the right runs down.
        let down = "0.00000 -1.00000 1.00000 0.00000";
        assert!(text.contains(&format!("{down} 300.00 400.00 Tm")), "{text}");
        assert!(text.contains(&format!("{down} 300.00 300.00 Tm")), "{text}");
        let mut upright = word(300.0, 380.0);
        upright.tilt = 0.0;
        let text = Fonts::default().write(&page, &[upright]);
        assert!(text.contains(" 1 0 0 1 300.00 400.00 Tm"), "{text}");
    }

    #[test]
    fn one_that_has_its_text_is_left_as_it_is() {
        let bytes = scan(&[(b"x", 1000, 1414)]);
        let added = Scan::read(&bytes)
            .unwrap()
            .with_text(&[vec![line(&["Hello"])]]);
        assert_eq!(Scan::read(&[bytes, added.unwrap()].concat()), None);
    }

    #[test]
    fn a_scan_without_a_word_gets_nothing() {
        let bytes = scan(&[(b"x", 1000, 1414)]);
        let read = Scan::read(&bytes).unwrap();
        assert_eq!(read.with_text(&[vec![]]), None);
        assert_eq!(read.with_text(&[vec![line(&[" ", "\n"])]]), None);
        let mut flat = line(&["Hello"]);
        flat.height = 0.0;
        assert_eq!(read.with_text(&[vec![flat]]), None);
    }

    #[test]
    fn each_added_object_is_where_the_table_says() {
        let bytes = scan(&[(b"x", 1000, 1414), (b"y", 1000, 1414)]);
        let many: String = (0..300)
            .filter_map(|i| char::from_u32(0x4e00 + i))
            .collect();
        let texts = [
            vec![],
            vec![line(&["Hello", "வணக்கம்", "👍"]), line(&[&many])],
        ];
        let added = Scan::read(&bytes).unwrap().with_text(&texts).unwrap();
        let whole = [bytes.clone(), added.clone()].concat();
        let text = String::from_utf8(added).unwrap();
        let table = text.find("xref\n").unwrap();
        let mut entries = 0;
        let mut lines = text[table..].lines().skip(1);
        while let Some(number) = lines.next().and_then(|l| l.strip_suffix(" 1")) {
            let at: usize = lines.next().unwrap()[..10].parse().unwrap();
            assert!(whole[at..].starts_with(format!("{number} 0 obj\n").as_bytes()));
            entries += 1;
        }
        // The glyph, two fonts with their names, the words, and the page.
        assert_eq!(entries, 7);
        assert!(text.contains("/F1 "));
        assert!(text.contains("> <d83ddc4d>"), "an emoji is a pair");
        assert!(text.contains(&format!("startxref\n{}\n", bytes.len() + table)));
    }
}
