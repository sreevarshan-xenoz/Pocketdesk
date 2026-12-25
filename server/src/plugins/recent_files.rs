//! The files last worked with on this computer, for the phone's Files sheet
//! ("continue where I left off"): what the desktop's own list of recent
//! files names, read when the phone asks and kept nowhere. Linux desktops
//! and their programs share `recently-used.xbel`; Windows keeps a shortcut
//! to each in the user's Recent folder. The caller drops everything the
//! phone may not browse to.

use std::path::{Path, PathBuf};

/// The most of a recent-files list that is read: a runaway one is left alone.
#[cfg(not(windows))]
const MAX_LIST_BYTES: u64 = 8 * 1024 * 1024;

/// The most files looked at, newest first: many are gone or out of reach.
const LOOKED_AT: usize = 200;

/// The files the system's list names, the newest first; whether each is still
/// there is the caller's to check. `home` is the folder the phone browses:
/// the list is that home's own, so a test server never reads its owner's.
pub(crate) fn listed(home: &Path) -> Vec<PathBuf> {
    #[cfg(windows)]
    let mut files = from_shortcuts(&home.join("AppData/Roaming/Microsoft/Windows/Recent"));
    #[cfg(not(windows))]
    let mut files = from_xbel(&data_dir(home).join("recently-used.xbel"));
    files.truncate(LOOKED_AT);
    files
}

/// Where `home`'s programs keep their data: the user's own place for it, which
/// `XDG_DATA_HOME` may move, only when `home` is the user's.
#[cfg(not(windows))]
fn data_dir(home: &Path) -> PathBuf {
    dirs::data_dir()
        .filter(|_| dirs::home_dir().as_deref() == Some(home))
        .unwrap_or_else(|| home.join(".local/share"))
}

#[cfg(not(windows))]
fn from_xbel(list: &Path) -> Vec<PathBuf> {
    let fits = std::fs::metadata(list).is_ok_and(|m| m.is_file() && m.len() <= MAX_LIST_BYTES);
    if !fits {
        return Vec::new();
    }
    std::fs::read_to_string(list)
        .map(|text| xbel_files(&text))
        .unwrap_or_default()
}

/// The local files an XBEL list's bookmarks name, the last used first.
#[cfg_attr(windows, allow(dead_code))]
fn xbel_files(text: &str) -> Vec<PathBuf> {
    let mut found: Vec<((String, String), PathBuf)> = text
        .split("<bookmark ")
        .skip(1)
        .filter_map(|rest| {
            let tag = rest.split('>').next()?;
            let path = url::Url::parse(&attribute(tag, "href")?)
                .ok()
                .filter(|url| url.scheme() == "file")?
                .to_file_path()
                .ok()?;
            let used = ["visited", "modified", "added"]
                .iter()
                .filter_map(|name| attribute(tag, name))
                .map(|time| in_order(&time))
                .max()
                .unwrap_or_default();
            Some((used, path))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, path)| path).collect()
}

/// A list's time so that it sorts as text: all are UTC in one form, some
/// with a fraction of the second, which counts apart ("00Z" is before "00.5Z").
#[cfg_attr(windows, allow(dead_code))]
fn in_order(time: &str) -> (String, String) {
    let time = time.trim_end_matches('Z');
    let (whole, fraction) = time.split_once('.').unwrap_or((time, ""));
    (whole.to_string(), fraction.to_string())
}

/// The attribute `name` of a tag's inside, its entities read.
#[cfg_attr(windows, allow(dead_code))]
fn attribute(tag: &str, name: &str) -> Option<String> {
    let (_, rest) = tag.split_once(&format!("{name}=\""))?;
    let (value, _) = rest.split_once('"')?;
    Some(
        value
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    )
}

#[cfg(windows)]
fn from_shortcuts(folder: &Path) -> Vec<PathBuf> {
    /// A shortcut is a few kilobytes; more is something else.
    const MAX_SHORTCUT_BYTES: u64 = 256 * 1024;
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut links: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
        })
        .filter_map(|e| {
            let about = e.metadata().ok()?;
            (about.is_file() && about.len() <= MAX_SHORTCUT_BYTES)
                .then(|| Some((about.modified().ok()?, e.path())))?
        })
        .collect();
    links.sort_by_key(|link| std::cmp::Reverse(link.0));
    links.truncate(LOOKED_AT);
    links
        .into_iter()
        .filter_map(|(_, link)| shortcut_target(&std::fs::read(link).ok()?))
        .collect()
}

/// The local file a Windows shortcut leads to ([MS-SHLLINK]: the header, the
/// item list, then the link information with its base path); `None` for one
/// to a network place or anything unsound.
#[cfg_attr(not(windows), allow(dead_code))]
fn shortcut_target(bytes: &[u8]) -> Option<PathBuf> {
    const HEADER: usize = 0x4C;
    const HAS_ITEM_LIST: u32 = 1;
    const HAS_LINK_INFO: u32 = 2;
    const LOCAL_PATH: u32 = 1;
    let u32_at = |data: &[u8], at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(
            data.get(at..at.checked_add(4)?)?.try_into().ok()?,
        ))
    };
    if u32_at(bytes, 0)? as usize != HEADER {
        return None;
    }
    let flags = u32_at(bytes, 0x14)?;
    if flags & HAS_LINK_INFO == 0 {
        return None;
    }
    let mut at = HEADER;
    if flags & HAS_ITEM_LIST != 0 {
        at += 2 + u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize;
    }
    let info = bytes.get(at..)?;
    let info = info.get(..u32_at(info, 0)? as usize)?;
    if u32_at(info, 8)? & LOCAL_PATH == 0 {
        return None;
    }
    // A header this long has the paths in UTF-16 too; else only in the
    // system's code page, of which plain ASCII alone is sure.
    let wide = u32_at(info, 4)? >= 0x24;
    let text = |offset: usize| -> Option<String> {
        let data = info.get(offset..)?;
        if wide {
            let units: Vec<u16> = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|unit| u16::from_le_bytes(*unit))
                .take_while(|u| *u != 0)
                .collect();
            String::from_utf16(&units).ok()
        } else {
            let end = data.iter().position(|b| *b == 0)?;
            let text = &data[..end];
            text.is_ascii()
                .then(|| String::from_utf8_lossy(text).into_owned())
        }
    };
    let (base, rest) = if wide { (0x1C, 0x20) } else { (0x10, 0x18) };
    let path = text(u32_at(info, base)? as usize)? + &text(u32_at(info, rest)? as usize)?;
    (!path.is_empty()).then(|| PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn an_xbel_list_reads_newest_first_and_only_local_files() {
        let text = r#"<?xml version="1.0"?><xbel version="1.0">
  <bookmark href="file:///home/u/old.txt" added="2026-01-01T10:00:00Z" modified="2026-01-01T10:00:00Z" visited="2026-01-01T10:00:00Z"><info/></bookmark>
  <bookmark href="https://example.org/a" added="2026-03-01T10:00:00Z" visited="2026-03-01T10:00:00Z"/>
  <bookmark href="file:///home/u/Q&amp;A%20%C3%A9.odt" added="2026-01-02T10:00:00Z" modified="2026-02-01T10:00:00.5Z" visited="2026-01-03T10:00:00Z"/>
  <bookmark added="2026-01-02T10:00:00Z"/>
  <bookmark href="file:///home/u/same-second.txt" visited="2026-02-01T10:00:00Z"/>
</xbel>"#;
        assert_eq!(
            xbel_files(text),
            [
                PathBuf::from("/home/u/Q&A é.odt"),
                PathBuf::from("/home/u/same-second.txt"),
                PathBuf::from("/home/u/old.txt")
            ]
        );
        assert!(xbel_files("").is_empty());
    }

    /// Another home's list is its own, wherever the user's is.
    #[cfg(not(windows))]
    #[test]
    fn a_home_that_is_not_the_users_keeps_its_own_list() {
        let home = std::env::temp_dir().join(format!("ll-recent-{}", std::process::id()));
        let place = home.join(".local/share");
        std::fs::create_dir_all(&place).unwrap();
        let list = r#"<bookmark href="file:///home/u/a.txt" visited="2026-01-01T10:00:00Z"/>"#;
        std::fs::write(place.join("recently-used.xbel"), list).unwrap();
        assert_eq!(listed(&home), [PathBuf::from("/home/u/a.txt")]);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A shortcut as Windows writes one, with its base path in both forms.
    fn shortcut(path: &str, wide: bool, flags: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x4C];
        bytes[0] = 0x4C;
        bytes[0x14..0x18].copy_from_slice(&3u32.to_le_bytes());
        bytes.extend([4, 0, 9, 9, 9, 9]);
        let header: u32 = if wide { 0x24 } else { 0x1C };
        let ansi = b"C:\\plain.txt\0\0";
        let base = header;
        let suffix = header + ansi.len() as u32 - 1;
        let utf16: Vec<u8> = path
            .encode_utf16()
            .chain([0, 0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let wide_base = header + ansi.len() as u32;
        let wide_suffix = wide_base + utf16.len() as u32 - 2;
        let mut info = Vec::new();
        for word in [0, header, flags, 0, base, 0, suffix] {
            info.extend(u32::to_le_bytes(word));
        }
        if wide {
            info.extend(wide_base.to_le_bytes());
            info.extend(wide_suffix.to_le_bytes());
        }
        info.extend(ansi);
        if wide {
            info.extend(&utf16);
        }
        let size = (info.len() as u32).to_le_bytes();
        info[..4].copy_from_slice(&size);
        bytes.extend(info);
        bytes
    }

    #[test]
    fn a_shortcut_leads_to_its_local_file() {
        let target = |b: &[u8]| shortcut_target(b).map(|p| p.display().to_string());
        assert_eq!(
            target(&shortcut("C:\\Users\\u\\é.docx", true, 1)).as_deref(),
            Some("C:\\Users\\u\\é.docx")
        );
        assert_eq!(
            target(&shortcut("", false, 1)).as_deref(),
            Some("C:\\plain.txt")
        );
        // A network place's, and one cut short anywhere, never a panic.
        assert_eq!(target(&shortcut("C:\\x", true, 2)), None);
        let whole = shortcut("C:\\x", true, 1);
        for end in 0..whole.len() {
            assert_eq!(target(&whole[..end]), None, "{end}");
        }
    }
}
