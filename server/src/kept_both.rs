//! A phone's folder kept the same on both sides (the phone's "Both ways").
//!
//! The phone decides what goes where: it reads its own folder, asks for what
//! is here, and compares both with what was the same last time, by contents.
//! This side answers, and keeps the one promise that matters: **nothing here
//! is replaced or removed unless it is what the phone last knew**, and what
//! is replaced or removed goes to a hidden folder inside the kept one
//! ([`REMOVED_DIR`]) for [`KEEP_DAYS`] days, never straight away.
//!
//! What a file holds is known by its SHA-256, read once and remembered with
//! the file's size and times ([`Known`]); a file changed since, or changed
//! within the last moments, is read again.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use pocketdesk_core::protocol::kept::{CHANGED, EMPTY_SHA, Listed, Listing, REMOVED_DIR};
use pocketdesk_core::protocol::relpath;

use pocketdesk_core::atomic_file::rename_new;

use crate::kept_folders::{is_link, join, no_links, only_this_spelling, real_top};

/// How many days what was replaced or removed is kept.
const KEEP_DAYS: u64 = 30;

/// The most of it kept in one folder: past this the oldest days go first,
/// but none of the last [`KEEP_AT_LEAST`].
const KEEP_BYTES: u64 = 5 * 1024 * 1024 * 1024;

/// How many days it stays whatever its size.
const KEEP_AT_LEAST: u64 = 7;

/// The most files one listing names; a folder of more is not whole.
const MAX_LISTED: usize = 200_000;

/// A file changed this lately may change again with the same time on it, so
/// what it holds is not remembered (a disk may keep times to two seconds).
const SETTLED: Duration = Duration::from_secs(3);

/// How long an ask for contents waits before it answers with what is known.
/// The reading goes on, and the phone asks again.
pub(crate) const HASH_WAIT: Duration = Duration::from_secs(15);

/// The largest file read before its replacement is sent for: a longer read
/// would hold up everything else on the phone's link.
const READ_FIRST: u64 = 64 * 1024 * 1024;

/// The longest ending kept on a name that is numbered.
const LONGEST_ENDING: usize = 40;

/// What a file held when it was last read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    stamp: Stamp,
    sha: String,
}

/// What tells a file apart from what it was: its size and its times.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    size: u64,
    modified_ns: u64,
    /// When the file's record changed: a file put in its place with the old
    /// one's size and date, or written and dated back, differs here.
    changed_ns: i64,
}

type Folder = HashMap<String, Known>;

/// What is known of each folder's files, by its [`Id::file`]; read from the
/// disk the first time it is asked for.
static KNOWN: LazyLock<Mutex<HashMap<String, Folder>>> = LazyLock::new(Default::default);

/// One reading of contents at a time: several would only slow the disk.
static READING: Mutex<()> = Mutex::new(());

/// Which kept folder: the phone and the folder's id on it, and its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Id {
    pub device: String,
    pub folder: String,
    pub top: PathBuf,
}

impl Id {
    /// The name its record goes by: no phone's id is a file name here.
    fn file(&self) -> String {
        let id = format!("{}\n{}\n{}", self.device, self.folder, self.top.display());
        format!("{:x}.json", Sha256::digest(id.as_bytes()))
    }
}

fn record_dir() -> Option<PathBuf> {
    Some(crate::state::state_dir().ok()?.join("kept_sync"))
}

/// `f` on what is known of `id`'s files.
fn with_known<T>(id: &Id, f: impl FnOnce(&mut Folder) -> T) -> T {
    let name = id.file();
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let folder = known.entry(name.clone()).or_insert_with(|| {
        record_dir()
            .and_then(|dir| std::fs::read(dir.join(name)).ok())
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default()
    });
    f(folder)
}

/// Keep what is known of `id`'s files for the next start. Losing it costs
/// only a new reading.
pub(crate) fn save(id: &Id) {
    let Some(dir) = record_dir() else { return };
    let Ok(json) = with_known(id, |known| serde_json::to_vec(known)) else {
        return;
    };
    let path = dir.join(id.file());
    let tmp = pocketdesk_core::atomic_file::temp_beside(&path);
    let kept = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(&tmp, json))
        .and_then(|()| pocketdesk_core::atomic_file::replace(&tmp, &path));
    if let Err(e) = kept {
        tracing::warn!("Could not keep what a kept folder's files hold: {e}");
    }
}

fn nanos(at: std::io::Result<SystemTime>) -> u64 {
    at.ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

/// The stamp of the file at `target`, whose `meta` this is.
fn stamp(target: &Path, meta: &std::fs::Metadata) -> Stamp {
    Stamp {
        size: meta.len(),
        modified_ns: nanos(meta.modified()),
        changed_ns: changed_ns(target, meta),
    }
}

#[cfg(unix)]
fn changed_ns(_: &Path, meta: &std::fs::Metadata) -> i64 {
    use std::os::unix::fs::MetadataExt;
    meta.ctime()
        .saturating_mul(1_000_000_000)
        .saturating_add(meta.ctime_nsec())
}

/// Windows keeps it too, but only an open file tells it; 0 when it does not.
#[cfg(windows)]
fn changed_ns(target: &Path, _: &std::fs::Metadata) -> i64 {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FileBasicInfo,
        GetFileInformationByHandleEx,
    };
    /// 1601 to 1970, in the 100 ns Windows counts.
    const EPOCH: i64 = 116_444_736_000_000_000;
    let opened = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(target);
    let Ok(file) = opened else { return 0 };
    let mut info = FILE_BASIC_INFO::default();
    let told = unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileBasicInfo,
            std::ptr::from_mut(&mut info).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if told.is_err() || info.ChangeTime <= EPOCH {
        return 0;
    }
    (info.ChangeTime - EPOCH).saturating_mul(100)
}

/// Whether a file with `stamp` was left alone long enough at `now` for its
/// times to tell the next change.
fn settled(stamp: &Stamp, now: SystemTime) -> bool {
    let last = stamp
        .modified_ns
        .max(u64::try_from(stamp.changed_ns).unwrap_or(0));
    // A date ahead of the clock is a phone's or a copy's own, not a change
    // just made; the change's own time is the other one.
    let last = if last > nanos(Ok(now)) {
        u64::try_from(stamp.changed_ns).unwrap_or(0)
    } else {
        last
    };
    nanos(Ok(now)).saturating_sub(last) > u64::try_from(SETTLED.as_nanos()).unwrap_or(u64::MAX)
}

/// The plain file at `target`, never through a link.
fn plain(target: &Path) -> Option<std::fs::Metadata> {
    std::fs::symlink_metadata(target)
        .ok()
        .filter(|m| m.is_file() && !is_link(m))
}

/// The plain file at `target` in the kept folder `top`, opened: the file
/// itself says where it is, so a folder on the way swapped for a link in
/// that moment leads nowhere.
fn open_inside(top: &Path, target: &Path) -> Result<std::fs::File, String> {
    const GONE: &str = "the file is no longer there";
    let real_top = real_top(top)?;
    let mut how = std::fs::OpenOptions::new();
    how.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Nor does it wait for a pipe.
        how.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    let file = how.open(target).map_err(|_| GONE)?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(GONE.to_string());
    }
    if !place_of(&file).is_ok_and(|at| at.starts_with(&real_top)) {
        return Err("the file is not in the kept folder".to_string());
    }
    Ok(file)
}

/// Where an open file is.
#[cfg(unix)]
fn place_of(file: &std::fs::File) -> std::io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

/// Where an open file is, written as `canonicalize` writes it.
#[cfg(windows)]
fn place_of(file: &std::fs::File) -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW};
    let mut name = vec![0u16; 33_000];
    let n = unsafe {
        GetFinalPathNameByHandleW(
            HANDLE(file.as_raw_handle()),
            &mut name,
            FILE_NAME_NORMALIZED,
        )
    } as usize;
    if n == 0 || n > name.len() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&name[..n])))
}

/// What the file at `target` in `top` holds and the stamp it had, read now;
/// `None` when it cannot be read or changed meanwhile.
fn read_sha(top: &Path, target: &Path) -> Option<(String, Stamp)> {
    let before = stamp(target, &plain(target)?);
    let mut file = open_inside(top, target).ok()?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => hash.update(&buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    let after = stamp(target, &plain(target)?);
    (before == after).then(|| (format!("{:x}", hash.finalize()), after))
}

/// What the file `path` of `id` holds, if it was read and is unchanged. One
/// of no bytes needs no reading, but one just made so may be half written.
fn known_sha(id: &Id, path: &[String], now: &Stamp) -> Option<String> {
    if now.size == 0 {
        return settled(now, SystemTime::now()).then(|| EMPTY_SHA.to_string());
    }
    with_known(id, |known| {
        known
            .get(&path.join("/"))
            .filter(|k| k.stamp == *now)
            .map(|k| k.sha.clone())
    })
}

/// What the file `path` of `id` holds and its stamp: known, or read now.
fn sha_of(id: &Id, path: &[String]) -> Option<(String, Stamp)> {
    let target = join(&id.top, path);
    let now = stamp(&target, &plain(&target)?);
    if let Some(sha) = known_sha(id, path, &now) {
        return Some((sha, now));
    }
    let _one = READING.lock().unwrap_or_else(|e| e.into_inner());
    // Another may have read it while this one waited.
    let now = stamp(&target, &plain(&target)?);
    if let Some(sha) = known_sha(id, path, &now) {
        return Some((sha, now));
    }
    let (sha, stamp) = read_sha(&id.top, &target)?;
    if settled(&stamp, SystemTime::now()) {
        with_known(id, |known| {
            known.insert(
                path.join("/"),
                Known {
                    stamp: stamp.clone(),
                    sha: sha.clone(),
                },
            )
        });
    }
    Some((sha, stamp))
}

/// Names no person made: Windows leaves them in folders.
fn is_litter(name: &str) -> bool {
    name.eq_ignore_ascii_case("desktop.ini") || name.eq_ignore_ascii_case("thumbs.db")
}

/// What is in `id`'s folder now. Hidden names (a leading dot) are left out,
/// as on the phone. A name the phone could not have, a link, or a folder too
/// deep is named as left alone, so it is never taken for gone.
pub(crate) fn list(id: &Id, deletes: bool) -> Listing {
    let mut out = Listing {
        deletes,
        ..Listing::default()
    };
    match std::fs::symlink_metadata(&id.top) {
        Ok(m) if m.is_dir() && !is_link(&m) && real_top(&id.top).is_ok() => {}
        _ => return out,
    }
    out.there = true;
    out.whole = true;
    let mut pending: Vec<Vec<String>> = vec![Vec::new()];
    while let Some(within) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(join(&id.top, &within)) else {
            out.whole = false;
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                out.whole = false;
                continue;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') || is_litter(name) {
                continue;
            }
            let mut path = within.clone();
            path.push(name.to_string());
            // A name the phone could never have sent or be sent.
            if relpath::component_problem(name).is_some() {
                continue;
            }
            // Read from the disk, not the folder's own entry, which on
            // Windows can be behind the file.
            let at = join(&id.top, &path);
            let Ok(meta) = std::fs::symlink_metadata(&at) else {
                // Gone since the folder was read, or not readable: unknown.
                out.left.push(path);
                continue;
            };
            if is_link(&meta) || relpath::path_problem(&path).is_some() {
                out.left.push(path);
            } else if meta.is_dir() {
                pending.push(path);
            } else if meta.is_file() {
                if out.files.len() >= MAX_LISTED {
                    out.whole = false;
                    return out;
                }
                let now = stamp(&at, &meta);
                out.files.push(Listed {
                    sha: known_sha(id, &path, &now),
                    size: now.size,
                    modified_ms: now.modified_ns / 1_000_000,
                    path,
                });
            } else {
                out.left.push(path);
            }
        }
    }
    // What is known of files no longer here is not kept for ever.
    if out.whole {
        let here: std::collections::HashSet<String> =
            out.files.iter().map(|f| f.path.join("/")).collect();
        with_known(id, |known| known.retain(|path, _| here.contains(path)));
    }
    out
}

/// Read what `paths` hold, where it is not known; for a thread of its own,
/// as it may take minutes.
pub(crate) fn read_all(id: &Id, paths: &[Vec<String>]) {
    for path in paths {
        read_quietly(id, path);
    }
    save(id);
}

/// Read what the file `path` of `id` holds, if it is there.
pub(crate) fn read_quietly(id: &Id, path: &[String]) {
    if within_folder(id, path).is_ok() {
        let _ = sha_of(id, path);
    }
}

/// `paths` with what they hold as known now. One that is surely not there is
/// not named; one that cannot be told is named as left alone.
pub(crate) fn listed(id: &Id, paths: &[Vec<String>], deletes: bool) -> Listing {
    let mut out = Listing {
        there: true,
        whole: false,
        deletes,
        ..Listing::default()
    };
    for path in paths {
        let at = join(&id.top, path);
        match within_folder(id, path).ok().and_then(|()| plain(&at)) {
            Some(meta) => {
                let now = stamp(&at, &meta);
                out.files.push(Listed {
                    sha: known_sha(id, path, &now),
                    size: now.size,
                    modified_ms: now.modified_ns / 1_000_000,
                    path: path.clone(),
                });
            }
            None if surely_gone(id, path) => {}
            None => out.left.push(path.clone()),
        }
    }
    out
}

/// Whether nothing is at `path`, because it or a folder on the way is not
/// there; not for one that cannot be looked at, or while the kept folder
/// itself is away.
fn surely_gone(id: &Id, path: &[String]) -> bool {
    if real_top(&id.top).is_err() {
        return false;
    }
    let mut at = id.top.clone();
    for part in path {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
            Ok(m) if m.is_dir() && !is_link(&m) => {}
            Ok(_) => return false,
        }
    }
    false
}

/// Refuse a `path` with a link on the way, or one that leads out.
fn within_folder(id: &Id, path: &[String]) -> Result<(), String> {
    let (_, within) = path.split_last().ok_or("no file name")?;
    if path.iter().any(|p| p.starts_with('.')) {
        return Err("a hidden name is no file of the folder".to_string());
    }
    no_links(&id.top, within)?;
    let real_top = real_top(&id.top)?;
    let real_dir = std::fs::canonicalize(join(&id.top, within)).map_err(|e| e.to_string())?;
    if !real_dir.starts_with(&real_top) {
        return Err("the file's folder leads out of the kept folder".to_string());
    }
    Ok(())
}

/// The file the phone asked for, open, and its size: what is sent is what
/// was looked at here, whatever takes its name meanwhile.
pub(crate) fn file(id: &Id, path: &[String]) -> Result<(PathBuf, std::fs::File, u64), String> {
    within_folder(id, path)?;
    let target = join(&id.top, path);
    plain(&target).ok_or("the file is no longer there")?;
    let (name, within) = path.split_last().ok_or("no file name")?;
    if !only_this_spelling(&join(&id.top, within), name) {
        return Err("another name in that folder differs from this one only by case".to_string());
    }
    let file = open_inside(&id.top, &target)?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    Ok((target, file, size))
}

/// Whether the phone may put a file at `path`: nothing is there, or what is
/// there holds `was`. Asked before its bytes come; a large file not read yet
/// is left to [`put`], which always looks.
pub(crate) fn may_replace(id: &Id, path: &[String], was: &str) -> Result<(), String> {
    let target = join(&id.top, path);
    match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
        Ok(m) if m.is_file() && m.len() > READ_FIRST => {
            if known_sha(id, path, &stamp(&target, &m)).is_none() {
                return Ok(());
            }
        }
        Ok(_) => {}
    }
    match sha_of(id, path) {
        Some((sha, _)) if sha == was => Ok(()),
        _ => Err(CHANGED.to_string()),
    }
}

/// Move the file at `path` to [`REMOVED_DIR`], if it is there and holds
/// `was` (`None`: whatever it holds); where it went, if there was one. Its
/// place is then free. An edit that comes between the look and the move is
/// seen after it, and the file is put back.
pub(crate) fn make_room(
    id: &Id,
    path: &[String],
    was: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    let target = join(&id.top, path);
    match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
        Ok(_) => {}
    }
    within_folder(id, path)?;
    let (name, within) = path.split_last().ok_or("no file name")?;
    if !only_this_spelling(&join(&id.top, within), name) {
        return Err("another name in that folder differs from this one only by case".to_string());
    }
    let before = match was {
        Some(was) => sha_of(id, path)
            .filter(|(sha, _)| sha == was)
            .map(|(_, stamp)| stamp),
        None => plain(&target).map(|m| stamp(&target, &m)),
    };
    let Some(before) = before else {
        return Err(CHANGED.to_string());
    };
    let aside = aside(id, path, SystemTime::now())?;
    rename_new(&target, &aside)
        .map_err(|e| format!("the older copy could not be put aside: {e}"))?;
    let after = plain(&aside).map(|m| stamp(&aside, &m));
    if after.is_none_or(|a| (a.size, a.modified_ns) != (before.size, before.modified_ns)) {
        // Changed in that moment: back it goes, unless its name was taken,
        // and then it stays where it is, whole.
        let _ = rename_new(&aside, &target);
        return Err(CHANGED.to_string());
    }
    with_known(id, |known| known.remove(&path.join("/")));
    Ok(Some(aside))
}

/// Move the file `from`, which is on the same disk, to `path`, `to` being
/// that place: what is there is put aside as in [`make_room`], and a file
/// that comes there in that moment stays. On an error everything is as it was.
pub(crate) fn put(
    id: &Id,
    path: &[String],
    was: Option<&str>,
    from: &Path,
    to: &Path,
) -> Result<(), String> {
    let aside = make_room(id, path, was)?;
    rename_new(from, to).map_err(|e| {
        if let Some(aside) = aside {
            let _ = rename_new(&aside, to);
        }
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            CHANGED.to_string()
        } else {
            e.to_string()
        }
    })
}

/// A free place for `path` below today's folder of [`REMOVED_DIR`], made.
fn aside(id: &Id, path: &[String], now: SystemTime) -> Result<PathBuf, String> {
    let (name, within) = path.split_last().ok_or("no file name")?;
    let mut under = vec![REMOVED_DIR.to_string(), day(now)];
    under.extend(within.iter().cloned());
    no_links(&id.top, &under)?;
    let dir = join(&id.top, &under);
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && extension.len() <= LONGEST_ENDING => {
            (stem, format!(".{extension}"))
        }
        _ => (name.as_str(), String::new()),
    };
    (1u32..)
        .map(|n| match n {
            1 => name.clone(),
            // Shortened, so a name as long as a disk takes still has room.
            n => format!("{} ({n}){extension}", shortened(stem, 200)),
        })
        .map(|name| dir.join(name))
        .find(|at| std::fs::symlink_metadata(at).is_err())
        .ok_or_else(|| "no free name for the older copy".to_string())
}

fn shortened(text: &str, bytes: usize) -> &str {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The day `now` is, `2026-12-31` (UTC).
fn day(now: SystemTime) -> String {
    let (year, month, day, ..) = crate::nmea::civil(nanos(Ok(now)) / 1_000_000_000);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Whether `name` is a day as [`day`] writes one: only such folders are ever
/// cleared.
fn is_day(name: &str) -> bool {
    name.len() == 10
        && name.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// Let go of what was put aside over [`KEEP_DAYS`] days ago, and of the
/// oldest days while the rest is over [`KEEP_BYTES`], but never of the last
/// [`KEEP_AT_LEAST`] days.
pub(crate) fn clear_old(top: &Path, now: SystemTime) {
    clear_old_over(top, now, KEEP_BYTES);
}

fn clear_old_over(top: &Path, now: SystemTime, most: u64) {
    let removed = top.join(REMOVED_DIR);
    let real = |at: &Path| std::fs::symlink_metadata(at).is_ok_and(|m| m.is_dir() && !is_link(&m));
    if !real(top) || !real(&removed) || real_top(top).is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&removed) else {
        return;
    };
    let mut days: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| is_day(name) && real(&removed.join(name)))
        .collect();
    days.sort();
    let recent = day(now - Duration::from_secs(KEEP_AT_LEAST * 24 * 3600));
    let oldest = day(now - Duration::from_secs(KEEP_DAYS * 24 * 3600));
    let mut held: Vec<(String, u64)> = days
        .into_iter()
        .filter(|name| {
            let old = *name < oldest;
            if old {
                clear_day(&removed.join(name));
            }
            !old
        })
        .map(|name| {
            let bytes = crate::kept_folders::count(&removed.join(&name)).1;
            (name, bytes)
        })
        .collect();
    let mut total: u64 = held.iter().map(|(_, b)| b).sum();
    while total > most && held.first().is_some_and(|(name, _)| *name < recent) {
        let (name, bytes) = held.remove(0);
        clear_day(&removed.join(name));
        total = total.saturating_sub(bytes);
    }
}

fn clear_day(dir: &Path) {
    if let Err(e) = std::fs::remove_dir_all(dir) {
        tracing::warn!("Older copies of a kept folder could not be cleared: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> (crate::state::TestState, Id) {
        let state = crate::state::use_test_dirs();
        let top = std::env::temp_dir().join(format!("pd-both-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(&top).unwrap();
        let id = Id {
            device: "phone".to_string(),
            folder: "0".repeat(32),
            top,
        };
        (state, id)
    }

    fn path(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|p| p.to_string()).collect()
    }

    fn sha(text: &str) -> String {
        format!("{:x}", Sha256::digest(text.as_bytes()))
    }

    /// Every file set aside, by its contents.
    fn put_aside(id: &Id) -> Vec<String> {
        fn walk(dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if entry.path().is_dir() {
                    walk(&entry.path(), out);
                } else {
                    out.push(std::fs::read_to_string(entry.path()).unwrap());
                }
            }
        }
        let mut out = Vec::new();
        walk(&id.top.join(REMOVED_DIR), &mut out);
        out.sort();
        out
    }

    #[test]
    fn a_listing_names_what_is_there_and_leaves_hidden_names_and_links() {
        let (_state, id) = folder("list");
        std::fs::create_dir_all(id.top.join("a")).unwrap();
        std::fs::create_dir_all(id.top.join(REMOVED_DIR).join("2026-01-01")).unwrap();
        std::fs::write(id.top.join("a").join("b.txt"), "one").unwrap();
        std::fs::write(id.top.join("empty"), "").unwrap();
        std::fs::write(id.top.join(".hidden"), "x").unwrap();
        std::fs::write(id.top.join(REMOVED_DIR).join("2026-01-01").join("z"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hostname", id.top.join("link")).unwrap();
        let mut listing = list(&id, true);
        listing.files.sort_by(|a, b| a.path.cmp(&b.path));
        assert!(listing.there && listing.whole && listing.deletes);
        let names: Vec<_> = listing.files.iter().map(|f| f.path.join("/")).collect();
        assert_eq!(names, ["a/b.txt", "empty"]);
        assert_eq!(listing.files[0].sha, None, "not read yet");
        assert_eq!(listing.files[1].sha, None, "may be half written");
        let old = Stamp {
            size: 0,
            modified_ns: 1,
            changed_ns: 1,
        };
        let empty = known_sha(&id, &path(&["empty"]), &old);
        assert_eq!(empty.as_deref(), Some(EMPTY_SHA));
        #[cfg(unix)]
        assert_eq!(listing.left, vec![path(&["link"])]);
        std::fs::remove_dir_all(&id.top).unwrap();
        let gone = list(&id, true);
        assert!(!gone.there && gone.files.is_empty());
    }

    #[test]
    fn contents_are_remembered_only_once_a_file_was_left_alone() {
        let (_state, id) = folder("known");
        let file = id.top.join("a");
        std::fs::write(&file, "one").unwrap();
        let now = SystemTime::now();
        let at = |ago: u64| Stamp {
            size: 3,
            modified_ns: nanos(Ok(now - Duration::from_secs(ago))),
            changed_ns: 0,
        };
        assert!(settled(&at(10), now));
        assert!(!settled(&at(1), now));
        assert_eq!(sha_of(&id, &path(&["a"])).unwrap().0, sha("one"));
        assert_eq!(list(&id, true).files[0].sha, None, "changed just now");
        // The same size at once after: never taken for the old one.
        std::fs::write(&file, "two").unwrap();
        assert_eq!(sha_of(&id, &path(&["a"])).unwrap().0, sha("two"));
        // Once known, a listing says it, until the file changes.
        let (sum, stamp) = read_sha(&id.top, &file).unwrap();
        with_known(&id, |k| k.insert("a".into(), Known { stamp, sha: sum }));
        assert_eq!(list(&id, true).files[0].sha, Some(sha("two")));
        save(&id);
        KNOWN.lock().unwrap().clear();
        assert_eq!(list(&id, true).files[0].sha, Some(sha("two")), "kept");
        std::fs::write(&file, "three").unwrap();
        assert_eq!(list(&id, true).files[0].sha, None);
        let _ = std::fs::remove_dir_all(&id.top);
    }

    #[test]
    fn only_what_the_phone_knew_makes_room_and_it_is_kept_aside() {
        let (_state, id) = folder("room");
        let a = path(&["d", "a.txt"]);
        std::fs::create_dir_all(id.top.join("d")).unwrap();
        std::fs::write(id.top.join("d").join("a.txt"), "mine").unwrap();
        assert_eq!(may_replace(&id, &a, &sha("other")).unwrap_err(), CHANGED);
        assert_eq!(
            make_room(&id, &a, Some(&sha("other"))).unwrap_err(),
            CHANGED
        );
        assert_eq!(
            make_room(&id, &a, Some("")).unwrap_err(),
            CHANGED,
            "the phone thought nothing was here"
        );
        assert!(id.top.join("d").join("a.txt").exists());
        assert!(put_aside(&id).is_empty());
        assert!(may_replace(&id, &a, &sha("mine")).is_ok());
        assert!(make_room(&id, &a, Some(&sha("mine"))).unwrap().is_some());
        assert!(!id.top.join("d").join("a.txt").exists());
        assert_eq!(put_aside(&id), ["mine"]);
        assert_eq!(make_room(&id, &a, Some("")), Ok(None), "nothing in the way");
        // A second one the same day has a name of its own.
        std::fs::write(id.top.join("d").join("a.txt"), "again").unwrap();
        assert!(make_room(&id, &a, None).unwrap().is_some());
        assert_eq!(put_aside(&id), ["again", "mine"]);
        let _ = std::fs::remove_dir_all(&id.top);
    }

    #[test]
    fn a_file_goes_in_whole_or_everything_is_as_it_was() {
        let (_state, id) = folder("put");
        let a = path(&["a"]);
        let (from, to) = (id.top.join(".new"), id.top.join("a"));
        std::fs::write(&from, "new").unwrap();
        std::fs::write(&to, "old").unwrap();
        assert_eq!(
            put(&id, &a, Some(&sha("x")), &from, &to).unwrap_err(),
            CHANGED
        );
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "old");
        put(&id, &a, Some(&sha("old")), &from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        assert_eq!(put_aside(&id), ["old"]);
        // The new one cannot go in: the old one is back.
        assert!(put(&id, &a, None, &from, &to).is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        assert_eq!(put_aside(&id), ["old"]);
        let _ = std::fs::remove_dir_all(&id.top);
    }

    #[cfg(unix)]
    #[test]
    fn nothing_goes_through_a_link() {
        let (_state, id) = folder("link");
        let outside = id.top.with_extension("out");
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("a"), "secret").unwrap();
        std::os::unix::fs::symlink(&outside, id.top.join("d")).unwrap();
        std::os::unix::fs::symlink(outside.join("a"), id.top.join("l")).unwrap();
        for at in [path(&["d", "a"]), path(&["l"])] {
            assert!(file(&id, &at).is_err());
            assert!(make_room(&id, &at, Some(&sha("secret"))).is_err());
            let told = listed(&id, std::slice::from_ref(&at), true);
            assert!(told.files.is_empty());
            assert_eq!(told.left, [at], "not taken for gone");
        }
        assert!(open_inside(&id.top, &id.top.join("d").join("a")).is_err());
        assert!(open_inside(&id.top, &id.top.join("l")).is_err());
        // Nor is the older copy put aside through one.
        std::fs::write(id.top.join("b"), "mine").unwrap();
        std::os::unix::fs::symlink(&outside, id.top.join(REMOVED_DIR)).unwrap();
        assert!(make_room(&id, &path(&["b"]), Some(&sha("mine"))).is_err());
        assert_eq!(std::fs::read_to_string(id.top.join("b")).unwrap(), "mine");
        clear_old_over(&id.top, SystemTime::now(), 0);
        assert!(outside.join("a").exists());
        let _ = std::fs::remove_dir_all(&id.top);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_led_out_of_its_root_is_not_read() {
        let (_state, mut id) = folder("root");
        let outside = std::env::temp_dir().join(format!("pd-both-away-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(outside.join("Notes")).unwrap();
        std::fs::write(outside.join("Notes").join("a"), "secret").unwrap();
        // The phone's folder under the root is now a link to elsewhere.
        std::os::unix::fs::symlink(&outside, id.top.join("Phone")).unwrap();
        let root = std::mem::take(&mut id.top);
        id.top = root.join("Phone").join("Notes");
        let a = path(&["a"]);
        assert!(!list(&id, true).there);
        assert!(file(&id, &a).is_err());
        assert!(make_room(&id, &a, None).is_err());
        assert_eq!(listed(&id, std::slice::from_ref(&a), true).left, [a]);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn a_file_is_said_to_be_gone_only_when_it_surely_is() {
        let (_state, id) = folder("gone");
        std::fs::create_dir_all(id.top.join("d")).unwrap();
        let asked = [path(&["a"]), path(&["d", "b"]), path(&["no", "c"])];
        let told = listed(&id, &asked, true);
        assert!(told.files.is_empty() && told.left.is_empty());
        // The whole folder away: nothing is known of any.
        std::fs::remove_dir_all(&id.top).unwrap();
        assert_eq!(listed(&id, &asked, true).left, asked);
    }

    #[test]
    fn what_is_sent_is_the_file_that_was_looked_at() {
        let (_state, id) = folder("handle");
        let at = id.top.join("a");
        std::fs::write(&at, "mine").unwrap();
        let (_, mut open, size) = file(&id, &path(&["a"])).unwrap();
        std::fs::rename(&at, id.top.join("b")).unwrap();
        std::fs::write(&at, "another").unwrap();
        let mut text = String::new();
        open.read_to_string(&mut text).unwrap();
        assert_eq!((text.as_str(), size), ("mine", 4));
        let _ = std::fs::remove_dir_all(&id.top);
    }

    #[test]
    fn a_long_name_put_aside_twice_still_fits_the_disk() {
        let (_state, id) = folder("long");
        let long = path(&[&format!("a.{}", "x".repeat(240))]);
        for text in ["one", "two"] {
            std::fs::write(join(&id.top, &long), text).unwrap();
            assert!(make_room(&id, &long, None).unwrap().is_some());
        }
        assert_eq!(put_aside(&id), ["one", "two"]);
        let _ = std::fs::remove_dir_all(&id.top);
    }

    #[test]
    fn a_hidden_name_is_never_sent_nor_moved() {
        let (_state, id) = folder("hidden");
        std::fs::write(id.top.join(".secret"), "x").unwrap();
        assert!(file(&id, &path(&[".secret"])).is_err());
        assert!(make_room(&id, &path(&[".secret"]), None).is_err());
        assert!(id.top.join(".secret").exists());
        let _ = std::fs::remove_dir_all(&id.top);
    }

    #[test]
    fn what_was_put_aside_goes_after_its_days_and_the_oldest_first() {
        let (_state, id) = folder("clear");
        let removed = id.top.join(REMOVED_DIR);
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_675_200);
        assert_eq!(day(now), "2026-12-31");
        for name in [
            "2026-11-01",
            "2026-12-20",
            "2026-12-30",
            "2026-12-31",
            "mine",
        ] {
            std::fs::create_dir_all(removed.join(name)).unwrap();
            std::fs::write(removed.join(name).join("f"), vec![0u8; 100]).unwrap();
        }
        let left = || {
            let mut names: Vec<_> = std::fs::read_dir(&removed)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        clear_old_over(&id.top, now, 1000);
        assert_eq!(left(), ["2026-12-20", "2026-12-30", "2026-12-31", "mine"]);
        clear_old_over(&id.top, now, 0);
        assert_eq!(
            left(),
            ["2026-12-30", "2026-12-31", "mine"],
            "the last days stay whatever their size"
        );
        let _ = std::fs::remove_dir_all(&id.top);
    }
}
