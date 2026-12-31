//! The words in a still of this screen (Peek's "Copy text"): read here, on
//! this computer, by Windows' own text recognition, or on Linux by the
//! `tesseract` program when it is installed. Nothing is sent anywhere to be
//! read: the still goes to the program through a pipe. The pages of a scanned
//! paper are read the same way ([`page`]), with where each word is.

use image::RgbaImage;

use crate::scan_text::Line;

/// The most text one still gives, in bytes: a screen full of small print is
/// a tenth of it.
const MAX_TEXT: usize = 64 * 1024;

/// Why a still gave no text.
#[derive(Debug, PartialEq, Eq)]
pub enum Unread {
    /// This computer has nothing to read it with.
    NoReader,
    /// It was read, and has no words.
    NoText,
    /// The reader failed, with why.
    Failed(String),
}

/// The words in `still`, a line of the screen a line. `turn` is held for as
/// long as the reading goes on, which on Windows may outlive this future.
pub async fn read<T: Send + 'static>(still: RgbaImage, turn: T) -> Result<String, Unread> {
    let text = tidy(&recognise(still, turn).await?);
    if text.is_empty() {
        return Err(Unread::NoText);
    }
    Ok(text)
}

/// The words on a page of paper, a JPEG of `width` by `height` pixels, with
/// where they are on it. `turn` as in [`read`].
pub(crate) async fn page<T: Send + 'static>(
    jpeg: bytes::Bytes,
    width: u32,
    height: u32,
    turn: T,
) -> Result<Vec<Line>, Unread> {
    let mut lines = recognise_page(jpeg, width, height, turn).await?;
    lines.retain(|line| !line.words.is_empty());
    if lines.is_empty() {
        return Err(Unread::NoText);
    }
    Ok(lines)
}

/// The reader's text without the empty lines and spaces it leaves around
/// the words, at most [`MAX_TEXT`]; one empty line between paragraphs stays.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for line in text.lines() {
        let line = line.trim_matches(|c: char| c.is_whitespace() || c.is_control());
        if line.is_empty() {
            gap = !out.is_empty();
            continue;
        }
        if out.len() + line.len() + 2 > MAX_TEXT {
            break;
        }
        if !out.is_empty() {
            out.push_str(if gap { "\n\n" } else { "\n" });
        }
        gap = false;
        out.push_str(line);
    }
    out
}

#[cfg(not(windows))]
mod tesseract {
    use std::process::Stdio;

    use image::RgbaImage;
    use tokio::io::AsyncWriteExt;

    use super::Unread;
    use crate::scan_text::{Line, Word};

    /// A still up to this long is doubled first: the reader is made for
    /// print, and a screen's letters are a third of its size.
    const DOUBLED_TO: u32 = 2560;
    /// Languages read at once, at most: each one more takes longer.
    const MAX_LANGUAGES: usize = 4;

    /// The languages to read, from `tesseract --list-langs`: every installed
    /// one, English first, without the entries that are no language.
    pub(super) fn languages(listed: &str) -> Option<String> {
        let mut found: Vec<&str> = listed
            .lines()
            .map(str::trim)
            .filter(|l| {
                (3..=16).contains(&l.len())
                    && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && !matches!(*l, "osd" | "equ" | "snum")
            })
            .collect();
        found.sort_by_key(|l| (*l != "eng", *l));
        found.dedup();
        found.truncate(MAX_LANGUAGES);
        (!found.is_empty()).then(|| found.join("+"))
    }

    fn command() -> tokio::process::Command {
        let mut command = tokio::process::Command::new("tesseract");
        // Two threads: a peek is not worth the whole processor.
        command.env("OMP_THREAD_LIMIT", "2").kill_on_drop(true);
        command
    }

    fn not_run(e: &std::io::Error) -> Unread {
        if e.kind() == std::io::ErrorKind::NotFound {
            Unread::NoReader
        } else {
            Unread::Failed(format!("tesseract did not start: {e}"))
        }
    }

    pub(super) async fn recognise(still: RgbaImage) -> Result<String, Unread> {
        let languages = installed().await?;
        let picture = tokio::task::spawn_blocking(move || pnm(still))
            .await
            .map_err(|e| Unread::Failed(e.to_string()))?;
        run(picture, &["-l", &languages]).await
    }

    /// A word is not taken when the reader is less sure of it, in percent:
    /// stains and drawings give such.
    const SURE: f64 = 30.0;

    pub(super) async fn page(
        jpeg: bytes::Bytes,
        width: u32,
        height: u32,
    ) -> Result<Vec<Line>, Unread> {
        let languages = installed().await?;
        // A page is A4 long, or about that: 11.7 inches.
        let dpi = (f64::from(width.max(height)) / 11.7).clamp(70.0, 1200.0) as u32;
        let dpi = dpi.to_string();
        let table = run(jpeg, &["-l", &languages, "--dpi", &dpi, "tsv"]).await?;
        Ok(lines(&table))
    }

    /// The lines in the reader's `table`: a row a piece of the page, its
    /// level first (4 a line, 5 a word), then its place and, last, how sure
    /// the reader is of it and its text.
    pub(super) fn lines(table: &str) -> Vec<Line> {
        let mut lines: Vec<Line> = Vec::new();
        for row in table.lines().skip(1) {
            let cells: Vec<&str> = row.splitn(12, '\t').collect();
            let number = |i: usize| cells.get(i).and_then(|c| c.parse::<f64>().ok());
            let place = (number(6), number(7), number(8), number(9));
            let (Some(left), Some(top), Some(width), Some(height)) = place else {
                continue;
            };
            match cells[0] {
                "4" => lines.push(Line {
                    top,
                    height,
                    tilt: 0.0,
                    words: Vec::new(),
                }),
                "5" if number(10).is_some_and(|sure| sure >= SURE) => {
                    let text = cells.get(11).unwrap_or(&"").trim();
                    if let (Some(line), false) = (lines.last_mut(), text.is_empty()) {
                        line.words.push(Word {
                            text: text.to_string(),
                            left,
                            width,
                        });
                    }
                }
                _ => {}
            }
        }
        lines
    }

    /// The languages to read with, as [`languages`] picks them.
    async fn installed() -> Result<String, Unread> {
        let listed = command()
            .arg("--list-langs")
            .stdin(Stdio::null())
            .output()
            .await
            .map_err(|e| not_run(&e))?;
        // Before 4.1 the list is on stderr.
        let listed = [listed.stdout, listed.stderr].concat();
        languages(&String::from_utf8_lossy(&listed)).ok_or(Unread::NoReader)
    }

    /// What the reader says of `picture` when run with `args`.
    async fn run(
        picture: impl AsRef<[u8]> + Send + 'static,
        args: &[&str],
    ) -> Result<String, Unread> {
        let mut child = command()
            .args(["stdin", "stdout"])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| not_run(&e))?;
        let mut stdin = child.stdin.take().expect("piped");
        // Written beside the wait: a reader that stops early must not leave
        // this side waiting on a full pipe.
        let write = async move {
            let _ = stdin.write_all(picture.as_ref()).await;
        };
        let (output, ()) = tokio::join!(child.wait_with_output(), write);
        let output = output.map_err(|e| Unread::Failed(e.to_string()))?;
        if !output.status.success() {
            let why = String::from_utf8_lossy(&output.stderr);
            let why = why.lines().last().unwrap_or_default();
            return Err(Unread::Failed(format!(
                "tesseract, {}: {why}",
                output.status
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// `still` in grey as a PGM, the plainest picture the reader takes, small
    /// ones doubled.
    fn pnm(still: RgbaImage) -> Vec<u8> {
        let mut grey = image::DynamicImage::ImageRgba8(still).to_luma8();
        let (width, height) = grey.dimensions();
        if width.max(height) <= DOUBLED_TO {
            grey = image::imageops::resize(
                &grey,
                width * 2,
                height * 2,
                image::imageops::FilterType::Triangle,
            );
        }
        let mut out = format!("P5\n{} {}\n255\n", grey.width(), grey.height()).into_bytes();
        out.extend_from_slice(grey.as_raw());
        out
    }
}

/// The program ends with this future, and the turn with it.
#[cfg(not(windows))]
async fn recognise<T>(still: RgbaImage, _turn: T) -> Result<String, Unread> {
    tesseract::recognise(still).await
}

#[cfg(not(windows))]
async fn recognise_page<T>(
    jpeg: bytes::Bytes,
    width: u32,
    height: u32,
    _turn: T,
) -> Result<Vec<Line>, Unread> {
    tesseract::page(jpeg, width, height).await
}

#[cfg(windows)]
async fn recognise_page<T: Send + 'static>(
    jpeg: bytes::Bytes,
    width: u32,
    height: u32,
    turn: T,
) -> Result<Vec<Line>, Unread> {
    let read = move || {
        let _turn = turn;
        windows_ocr::page(&jpeg, width, height)
    };
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|e| Unread::Failed(e.to_string()))?
}

#[cfg(windows)]
async fn recognise<T: Send + 'static>(still: RgbaImage, turn: T) -> Result<String, Unread> {
    let read = move || {
        let _turn = turn;
        windows_ocr::recognise(still)
    };
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|e| Unread::Failed(e.to_string()))?
}

#[cfg(windows)]
mod windows_ocr {
    use image::RgbaImage;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::{OcrEngine, OcrResult};
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

    use super::Unread;
    use crate::scan_text::{Line, Word};

    /// This thread's use of the Windows Runtime, given back when dropped.
    struct Runtime;

    impl Runtime {
        /// `None` on a thread that has it another way, which serves too.
        fn enter() -> Option<Self> {
            // SAFETY: no preconditions; each success is balanced in `drop`.
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
                .ok()
                .map(|()| Self)
        }
    }

    impl Drop for Runtime {
        fn drop(&mut self) {
            // SAFETY: balances the `RoInitialize` that made this, on its thread.
            unsafe { RoUninitialize() };
        }
    }

    /// Windows' own text recognition, in the languages of the user's
    /// profile that have it.
    pub(super) fn recognise(still: RgbaImage) -> Result<String, Unread> {
        // First, so it goes after everything made with it.
        let _runtime = Runtime::enter();
        let read = || {
            let mut out = String::new();
            for line in result(&engine()?, still)?.Lines()? {
                out.push_str(&line.Text()?.to_string());
                out.push('\n');
            }
            Ok(out)
        };
        read().map_err(failed)
    }

    /// The words of a page and where they are.
    pub(super) fn page(jpeg: &[u8], width: u32, height: u32) -> Result<Vec<Line>, Unread> {
        let _runtime = Runtime::enter();
        let engine = engine().map_err(failed)?;
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(jpeg), image::ImageFormat::Jpeg);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(width);
        limits.max_image_height = Some(height);
        reader.limits(limits);
        let still = reader
            .decode()
            .map_err(|e| Unread::Failed(e.to_string()))?
            .into_rgba8();
        lines(&engine, still, f64::from(width)).map_err(|e| failed(Trouble::Windows(e)))
    }

    /// Why Windows did not read.
    enum Trouble {
        NoReader,
        Windows(windows::core::Error),
    }

    impl From<windows::core::Error> for Trouble {
        fn from(e: windows::core::Error) -> Self {
            Self::Windows(e)
        }
    }

    fn failed(trouble: Trouble) -> Unread {
        match trouble {
            Trouble::NoReader => Unread::NoReader,
            Trouble::Windows(e) => Unread::Failed(e.message().to_string()),
        }
    }

    fn engine() -> Result<OcrEngine, Trouble> {
        OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| Trouble::NoReader)
    }

    /// The lines of `still`, their places as on a page `wide` pixels wide.
    fn lines(engine: &OcrEngine, still: RgbaImage, wide: f64) -> windows::core::Result<Vec<Line>> {
        let longest = OcrEngine::MaxImageDimension()?.max(1);
        let read_at =
            pocketdesk_core::protocol::peek::fit(still.width(), still.height(), longest).0;
        let back = wide / f64::from(read_at.max(1));
        let mut lines = Vec::new();
        let read = result(engine, still)?;
        // Told only when it is known; the places are then of the page turned
        // back by it about its middle.
        let tilt = read.TextAngle().and_then(|angle| angle.Value());
        let tilt = tilt.ok().filter(|a| a.is_finite()).unwrap_or(0.0);
        for line in read.Lines()? {
            let (mut top, mut bottom) = (f64::MAX, 0f64);
            let mut words = Vec::new();
            for word in line.Words()? {
                let place = word.BoundingRect()?;
                top = top.min(f64::from(place.Y) * back);
                bottom = bottom.max(f64::from(place.Y + place.Height) * back);
                words.push(Word {
                    text: word.Text()?.to_string(),
                    left: f64::from(place.X) * back,
                    width: f64::from(place.Width) * back,
                });
            }
            lines.push(Line {
                top,
                height: bottom - top,
                tilt,
                words,
            });
        }
        Ok(lines)
    }

    /// `still` read, made smaller when it is larger than Windows reads.
    fn result(engine: &OcrEngine, still: RgbaImage) -> windows::core::Result<OcrResult> {
        let longest = OcrEngine::MaxImageDimension()?.max(1);
        let (width, height) =
            pocketdesk_core::protocol::peek::fit(still.width(), still.height(), longest);
        let mut still = if (width, height) == still.dimensions() {
            still
        } else {
            image::imageops::resize(&still, width, height, image::imageops::FilterType::Triangle)
        };
        for pixel in still.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let writer = DataWriter::new()?;
        writer.WriteBytes(still.as_raw())?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
        )?;
        engine.RecognizeAsync(&bitmap)?.join()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readers_empty_lines_and_form_feed_go_paragraphs_stay() {
        assert_eq!(
            tidy("\n  Settings \n\n\n \nPort 1716\nSave\n\u{c}"),
            "Settings\n\nPort 1716\nSave"
        );
        assert_eq!(tidy(" \n\u{c}\n"), "");
    }

    #[test]
    fn a_wall_of_text_is_cut_at_a_line() {
        let line = "ä".repeat(1000);
        let text = tidy(&format!("{line}\n").repeat(100));
        assert!(text.len() <= MAX_TEXT);
        assert!(text.lines().all(|l| l == line), "no line cut in two");
    }

    #[cfg(not(windows))]
    #[test]
    fn a_pages_words_are_read_with_their_places() {
        let table = "level\tpage\tblock\tpar\tline\tword\tleft\ttop\twidth\theight\tconf\ttext\n\
            1\t1\t0\t0\t0\t0\t0\t0\t900\t1200\t-1\t\n\
            4\t1\t1\t1\t1\t0\t10\t20\t300\t40\t-1\t\n\
            5\t1\t1\t1\t1\t1\t10\t22\t100\t30\t96.5\tHello\n\
            5\t1\t1\t1\t1\t2\t120\t22\t90\t30\t12.0\tsmudge\n\
            5\t1\t1\t1\t1\t3\t220\t22\t90\t30\t95\t \n\
            4\t1\t1\t1\t2\t0\t10\t80\t300\t40\t-1\t\n\
            broken\n";
        let lines = tesseract::lines(table);
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].top, lines[0].height), (20.0, 40.0));
        assert_eq!(lines[0].words.len(), 1);
        assert_eq!(lines[0].words[0].text, "Hello");
        assert_eq!(
            (lines[0].words[0].left, lines[0].words[0].width),
            (10.0, 100.0)
        );
        assert!(lines[1].words.is_empty());
    }

    #[cfg(not(windows))]
    #[test]
    fn every_installed_language_is_read_english_first() {
        let listed =
            "List of available languages in \"/usr/share/tessdata/\" (4):\ndeu\neng\nosd\ntam\n";
        assert_eq!(tesseract::languages(listed).as_deref(), Some("eng+deu+tam"));
        assert_eq!(tesseract::languages("List (1):\nosd\n"), None);
        assert_eq!(
            tesseract::languages("deu\nfra\nita\nspa\ntam\neng").as_deref(),
            Some("eng+deu+fra+ita")
        );
    }

    /// The whole way through the real program, where it is installed.
    #[cfg(not(windows))]
    #[tokio::test]
    async fn the_words_of_a_real_page_are_read() {
        if std::process::Command::new("tesseract")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("skipped: tesseract is not installed");
            return;
        }
        let page = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../desktop/tests/snapshots/settings_light.png"
        );
        let still = image::open(page).unwrap().to_rgba8();
        let text = read(still, ()).await.unwrap();
        assert!(text.contains("Settings"), "{text}");
        assert!(text.contains("Streaming port"), "{text}");

        let blank = RgbaImage::from_pixel(400, 300, image::Rgba([255, 255, 255, 255]));
        assert_eq!(read(blank, ()).await, Err(Unread::NoText));
    }
}
