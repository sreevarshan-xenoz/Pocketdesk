//! The words of a paper scanned with the phone's "Scan paper", read here so
//! the PDF can be searched and its text copied. Any single PDF that arrives
//! is looked at, and only one of the scanner's own shape is touched
//! ([`pdf`]). Its text is read on this computer (`screen_text`), nothing is
//! sent anywhere for it, and put in after all that was there. Behind
//! `scan_text`, on by default; without a reader the scan stays as it came.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

mod pdf;

use crate::screen_text::{self, Unread};
use pdf::Scan;
pub(crate) use pdf::{Line, Word};

/// The largest scan read.
const LARGEST: u64 = 300 * 1024 * 1024;

/// How long one page may take.
const A_PAGE_IN: Duration = Duration::from_secs(120);

/// A file arrived at `path`: when it may be a scan, its words are put in,
/// off the caller's time.
pub(crate) fn arrived(path: &Path, size: u64) {
    let is_pdf = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if !is_pdf || size > LARGEST || !crate::events::current_config().scan_text {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let path = path.to_path_buf();
    runtime.spawn(async move {
        // A sender that stopped waiting may still ask whether it arrived,
        // and is told by what the file holds: until then it stays as it came.
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if !crate::plugins::share::may_be_asked_for(&path) {
                break;
            }
        }
        // One at a time: reading takes the processor.
        static ONE_AT_A_TIME: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let Ok(turn) = ONE_AT_A_TIME.acquire().await else {
            return;
        };
        match put_text(path, Arc::new(turn)).await {
            Ok(Done::NoScan) => {}
            Ok(Done::NoWords) => tracing::info!("A scan arrived; no words were found on it"),
            Ok(Done::Words { pages, words }) => {
                tracing::info!("A scan of {pages} page(s) can be searched now: {words} words");
            }
            Err(why) => tracing::info!("A scan stays as it came, without its text: {why}"),
        }
    });
}

/// What came of a file.
#[derive(Debug, PartialEq, Eq)]
enum Done {
    /// It is no scan of ours, or has its text already.
    NoScan,
    NoWords,
    Words {
        pages: usize,
        words: usize,
    },
}

/// Read the scan at `path` and put its words in. `turn` is held until the
/// reader is done, also one that is no longer waited for.
async fn put_text<T: Send + Sync + 'static>(path: PathBuf, turn: Arc<T>) -> Result<Done, String> {
    let from = path.clone();
    let opened = tokio::task::spawn_blocking(move || open(&from)).await;
    let Some((bytes, scan, as_it_was)) = opened.map_err(|e| e.to_string())?? else {
        return Ok(Done::NoScan);
    };
    let mut texts = Vec::new();
    for page in &scan.pages {
        let jpeg = bytes.slice(page.jpeg.clone());
        let read = screen_text::page(jpeg, page.width, page.height, turn.clone());
        let lines = match tokio::time::timeout(A_PAGE_IN, read).await {
            Ok(Ok(lines)) => lines,
            Ok(Err(Unread::NoText)) => Vec::new(),
            Ok(Err(Unread::NoReader)) => {
                return Err("this computer has no text recognition (on Linux, tesseract)".into());
            }
            Ok(Err(Unread::Failed(why))) => return Err(why),
            Err(_) => return Err("a page took too long".into()),
        };
        texts.push(lines);
    }
    let words = texts.iter().flatten().map(|line| line.words.len()).sum();
    let Some(added) = scan.with_text(&texts) else {
        return Ok(Done::NoWords);
    };
    tokio::task::spawn_blocking(move || put(&path, &added, as_it_was))
        .await
        .map_err(|e| e.to_string())??;
    let pages = scan.pages.len();
    Ok(Done::Words { pages, words })
}

/// How long a file is and when it was changed: whether it is the one read.
type Stamp = (u64, std::time::SystemTime);

fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let data = std::fs::metadata(path)?;
    Ok((data.len(), data.modified()?))
}

/// The file at `path` when it is a scan. Blocks.
fn open(path: &Path) -> Result<Option<(bytes::Bytes, Scan, Stamp)>, String> {
    use std::io::Read;
    let why = |e: std::io::Error| format!("it could not be read: {e}");
    let was = stamp(path).map_err(why)?;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(why)?
        .take(LARGEST)
        .read_to_end(&mut bytes)
        .map_err(why)?;
    Ok(Scan::read(&bytes).map(|scan| (bytes.into(), scan, was)))
}

/// Put `added` at the end of the scan at `path`, unless it is not the one
/// that was read any more. Its date stays. Into the file itself, not a copy
/// that takes its place: whatever else is done to it in that moment, nothing
/// of it is replaced, and one deleted does not come back. On Windows no
/// other program can write to it meanwhile. Blocks.
fn put(path: &Path, added: &[u8], as_it_was: Stamp) -> Result<(), String> {
    use std::io::{Seek, SeekFrom, Write};
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    let put = || {
        let mut file = options.open(path)?;
        let data = file.metadata()?;
        if (data.len(), data.modified()?) != as_it_was {
            return Err(std::io::Error::other("it was changed meanwhile"));
        }
        file.seek(SeekFrom::Start(as_it_was.0))?;
        if let Err(e) = file.write_all(added) {
            // The disk is full, say: without a part of it.
            let _ = file.set_len(as_it_was.0);
            let _ = file.set_modified(as_it_was.1);
            return Err(e);
        }
        file.set_modified(as_it_was.1)?;
        file.sync_all()
    };
    put().map_err(|e| format!("its text was not put in: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pd-scan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn only(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn the_text_goes_after_the_scan_and_the_date_stays() {
        let dir = folder("put");
        let path = dir.join("Scan.pdf");
        std::fs::write(&path, b"scan").unwrap();
        let was = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(was)
            .unwrap();
        put(&path, b" and words", stamp(&path).unwrap()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"scan and words");
        assert_eq!(stamp(&path).unwrap().1, was);
        assert_eq!(only(&dir), 1, "nothing else is there");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_changed_or_moved_meanwhile_is_left_alone() {
        let dir = folder("changed");
        let path = dir.join("Scan.pdf");
        std::fs::write(&path, b"scan").unwrap();
        let was = stamp(&path).unwrap();
        std::fs::write(&path, b"another").unwrap();
        assert!(put(&path, b" and words", was).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"another");
        assert_eq!(only(&dir), 1, "nothing else is there");
        std::fs::remove_file(&path).unwrap();
        assert!(put(&path, b" and words", was).is_err());
        assert_eq!(only(&dir), 0, "it does not come back");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn any_other_pdf_is_not_touched() {
        let dir = folder("other");
        let path = dir.join("Letter.pdf");
        let letter = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj\n<< >>\nendobj\n%%EOF\n";
        std::fs::write(&path, letter).unwrap();
        assert_eq!(put_text(path.clone(), Arc::new(())).await, Ok(Done::NoScan));
        assert_eq!(std::fs::read(&path).unwrap(), letter);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A page of real letters, read by the program itself where it is
    /// installed.
    #[cfg(not(windows))]
    #[tokio::test]
    async fn a_scan_gets_its_words_once() {
        if std::process::Command::new("tesseract")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("skipped: tesseract is not installed");
            return;
        }
        let picture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../desktop/tests/snapshots/settings_light.png"
        );
        let picture = image::open(picture).unwrap().to_rgb8();
        let mut jpeg = Vec::new();
        picture
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        let scan = pdf::tests::scan(&[(&jpeg, picture.width(), picture.height())]);
        let dir = folder("real");
        let path = dir.join("Scan.pdf");
        std::fs::write(&path, &scan).unwrap();
        let done = put_text(path.clone(), Arc::new(())).await.unwrap();
        assert!(
            matches!(done, Done::Words { pages: 1, words } if words > 10),
            "{done:?}"
        );
        let now = std::fs::read(&path).unwrap();
        assert!(now.starts_with(&scan) && now.len() > scan.len());
        assert_eq!(put_text(path.clone(), Arc::new(())).await, Ok(Done::NoScan));
        assert_eq!(std::fs::read(&path).unwrap(), now);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
