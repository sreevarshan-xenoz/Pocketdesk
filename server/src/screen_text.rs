//! The words in a still of this screen (Peek's "Copy text"): read here, on
//! this computer, by Windows' own text recognition, or on Linux by the
//! `tesseract` program when it is installed. Nothing is sent anywhere to be
//! read: the still goes to the program through a pipe.

use image::RgbaImage;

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
        let listed = command()
            .arg("--list-langs")
            .stdin(Stdio::null())
            .output()
            .await
            .map_err(|e| not_run(&e))?;
        // Before 4.1 the list is on stderr.
        let listed = [listed.stdout, listed.stderr].concat();
        let languages = languages(&String::from_utf8_lossy(&listed)).ok_or(Unread::NoReader)?;

        let picture = tokio::task::spawn_blocking(move || pnm(still))
            .await
            .map_err(|e| Unread::Failed(e.to_string()))?;
        let mut child = command()
            .args(["stdin", "stdout", "-l", &languages])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| not_run(&e))?;
        let mut stdin = child.stdin.take().expect("piped");
        // Written beside the wait: a reader that stops early must not leave
        // this side waiting on a full pipe.
        let write = async move {
            let _ = stdin.write_all(&picture).await;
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
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

    use super::Unread;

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
        let engine =
            OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| Unread::NoReader)?;
        lines(&engine, still).map_err(|e| Unread::Failed(e.message().to_string()))
    }

    fn lines(engine: &OcrEngine, still: RgbaImage) -> windows::core::Result<String> {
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
        let read = engine.RecognizeAsync(&bitmap)?.join()?;
        let mut out = String::new();
        for line in read.Lines()? {
            out.push_str(&line.Text()?.to_string());
            out.push('\n');
        }
        Ok(out)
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
