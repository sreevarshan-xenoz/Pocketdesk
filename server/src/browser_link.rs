//! The link for a browser ([`pocketdesk_core::local::browser_link`]): a
//! small web page on the home network, made when the owner asks and gone
//! after a few minutes, that gives the files they chose and, if they say so,
//! takes files into the folder received files go to.
//!
//! The address is the key: 10 random characters in its path. It listens on
//! this computer's private addresses only, on a port the firewall rules
//! already let in (KDE Connect's 1739 to 1764), answers a wrong path the
//! same slow way whatever it is, and gives files by their number in the
//! list, never by a path. Plain HTTP: a browser would warn about a
//! certificate made here, so what passes can be read by whoever can read
//! the network, which the app says beside it.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pocketdesk_core::local::browser_link::{self as wire, Action, Given, Status};
use pocketdesk_core::local::paths::{BROWSER_LINK_DIR, BROWSER_LINK_PARTS_DIR};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

use crate::drive::dav;

/// The ports tried, in turn: those the firewall rules let in for KDE
/// Connect's files, which seldom takes more than the first.
const PORTS: std::ops::RangeInclusive<u16> = 1739..=1764;
/// The most one file that comes may hold.
const MAX_UPLOAD: u64 = 8 * 1024 * 1024 * 1024;
/// The most files that may come through one link.
const MAX_UPLOADS: usize = 200;
/// Connections answered at once, in all and for one address.
const MAX_CONNECTIONS: usize = 32;
const MAX_FROM_ONE: usize = 8;
/// How long a request's head may take, and a silence in a file's bytes.
const HEAD_WAIT: Duration = Duration::from_secs(10);
const BYTES_WAIT: Duration = Duration::from_secs(60);
/// How long a wrong address waits for its answer.
const WRONG_WAIT: Duration = Duration::from_millis(500);
/// How long a file already moving may go on once the link's time is up.
const AFTER_END: Duration = Duration::from_secs(10 * 60);
/// How often the status is written while a link is on.
const TICK: Duration = Duration::from_secs(3);

/// A chosen file.
#[derive(Debug)]
struct Shared {
    path: PathBuf,
    name: String,
    size: u64,
    taken: AtomicU32,
}

/// A link that is on.
#[derive(Debug)]
struct Link {
    token: String,
    files: Vec<Shared>,
    receive: bool,
    /// Where files that come are kept until whole, and where they go then.
    parts: PathBuf,
    into: PathBuf,
    /// The names of those that came, and how many were let begin.
    received: Mutex<Vec<String>>,
    begun: AtomicU32,
    until: tokio::time::Instant,
}

fn new_token() -> String {
    use rand::Rng;
    // No i, l, o, 0 or 1: it may be typed by hand.
    const LETTERS: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    (0..10)
        .map(|_| LETTERS[rand::rngs::OsRng.gen_range(0..LETTERS.len())] as char)
        .collect()
}

/// Whether `given` is `token`, in a time that does not say how much of it is.
fn same(token: &str, given: &str) -> bool {
    token.len() == given.len()
        && token
            .bytes()
            .zip(given.bytes())
            .fold(0, |all, (a, b)| all | (a ^ b))
            == 0
}

/// The chosen files as they are now, or why there is no link for them.
fn shared(files: &[PathBuf]) -> Result<Vec<Shared>, String> {
    if files.len() > wire::MAX_FILES {
        return Err(format!("At most {} files in one link.", wire::MAX_FILES));
    }
    files
        .iter()
        .map(|path| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let found = std::fs::metadata(path).map_err(|_| format!("{name} was not found."))?;
            if found.is_dir() {
                return Err(format!(
                    "{name} is a folder: a link gives files, so choose those in it."
                ));
            }
            if !path.is_absolute() || !found.is_file() {
                return Err(format!("{name} is not a file a link can give."));
            }
            Ok(Shared {
                path: path.clone(),
                name,
                size: found.len(),
                taken: AtomicU32::new(0),
            })
        })
        .collect()
}

/// Whether `ip` is of a network at home: never the internet's, nor a VPN's
/// shared range.
pub(crate) fn at_home(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().is_some_and(|v4| at_home(v4.into())),
    }
}

/// This computer's addresses a browser at home reaches.
pub(crate) fn home_addresses() -> Vec<Ipv4Addr> {
    pocketdesk_core::local::network::local_ips()
        .iter()
        .filter_map(|ip| ip.parse().ok())
        .filter(|ip: &Ipv4Addr| ip.is_private())
        .collect()
}

/// Listen on each of `addresses` that takes it, all on the first of `ports`
/// free on the first of them.
pub(crate) async fn listen(
    addresses: &[Ipv4Addr],
    ports: impl IntoIterator<Item = u16>,
) -> Vec<(SocketAddr, TcpListener)> {
    let Some((first, others)) = addresses.split_first() else {
        return Vec::new();
    };
    for port in ports {
        let Ok(listener) = TcpListener::bind((*first, port)).await else {
            continue;
        };
        let Ok(at) = listener.local_addr() else {
            continue;
        };
        let mut all = vec![(at, listener)];
        for other in others {
            if let Ok(listener) = TcpListener::bind((*other, at.port())).await {
                all.push((SocketAddr::from((*other, at.port())), listener));
            }
        }
        return all;
    }
    Vec::new()
}

/// What a request asks of the link.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Page,
    File(usize),
    Upload(String),
    /// The address without its last slash: links on the page need it.
    Slash,
    Wrong,
}

fn asked(token: &str, method: &str, path: &str) -> Asked {
    let Some(parts) = dav::segments(path) else {
        return Asked::Wrong;
    };
    let mut parts = parts.iter().map(String::as_str);
    if !parts.next().is_some_and(|given| same(token, given)) {
        return Asked::Wrong;
    }
    let reads = matches!(method, "GET" | "HEAD");
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (None, ..) if reads && path.ends_with('/') => Asked::Page,
        (None, ..) if reads => Asked::Slash,
        // The name after the number is only for the browser.
        (Some("f"), Some(n), _, None) if reads => n.parse().map_or(Asked::Wrong, Asked::File),
        (Some("up"), Some(name), None, None) if method == "PUT" => Asked::Upload(name.to_string()),
        _ => Asked::Wrong,
    }
}

/// `Content-Disposition` for a file of this name: saved, never shown, so a
/// page among the files runs nothing here.
fn disposition(name: &str) -> String {
    let plain: String = name
        .chars()
        .map(|c| match c {
            '"' | '\\' | '%' => '_',
            c if c.is_ascii_graphic() || c == ' ' => c,
            _ => '_',
        })
        .collect();
    format!(
        "attachment; filename=\"{plain}\"; filename*=UTF-8''{}",
        dav::href(&[name.to_string()], false).trim_start_matches('/')
    )
}

fn human(size: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{size} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// The page, its one script allowed by `nonce`.
fn page(link: &Link, host: &str, nonce: &str) -> String {
    let left = link
        .until
        .saturating_duration_since(tokio::time::Instant::now())
        .as_secs();
    let files: String = link
        .files
        .iter()
        .enumerate()
        .map(|(n, file)| {
            format!(
                "<li><a href=\"f/{n}{}\" download>{}</a><span>{}</span></li>",
                dav::href(
                    &[file
                        .name
                        .replace(|c: char| c == '\\' || c.is_control(), "_")],
                    false
                ),
                dav::escape(&file.name),
                human(file.size),
            )
        })
        .collect();
    let give = if files.is_empty() {
        String::new()
    } else {
        format!("<h2>Files for you</h2><ul>{files}</ul>")
    };
    let take = if link.receive {
        "<h2>Send files here</h2><label id=\"drop\"><input id=\"pick\" type=\"file\" multiple>\
         <b>Choose files</b><span>or drop them here</span></label><ul id=\"sent\"></ul>\
         <noscript><p>Sending needs JavaScript.</p></noscript>"
    } else {
        ""
    };
    include_str!("browser_link.html")
        .replace("{{nonce}}", nonce)
        .replace("{{left}}", &left.to_string())
        .replace("{{take}}", take)
        .replace("{{host}}", &dav::escape(host))
        // Last: a file's name is not looked at for the words above.
        .replace("{{give}}", &give)
}

async fn text(
    stream: &mut TcpStream,
    status: u16,
    headers: &[(&str, String)],
    body: &str,
) -> std::io::Result<()> {
    let mut all = vec![
        ("Content-Type", "text/plain; charset=utf-8".to_string()),
        ("Cache-Control", "no-store".to_string()),
        ("Referrer-Policy", "no-referrer".to_string()),
        ("X-Content-Type-Options", "nosniff".to_string()),
    ];
    for (name, value) in headers {
        all.retain(|(n, _)| n != name);
        all.push((name, value.clone()));
    }
    stream
        .write_all(dav::head(status, &all, body.len() as u64).as_bytes())
        .await?;
    stream.write_all(body.as_bytes()).await?;
    stream.flush().await
}

/// Give the file `n` of the link, or the part of it asked for.
async fn give(
    link: &Link,
    stream: &mut TcpStream,
    request: &dav::Request,
    n: usize,
) -> std::io::Result<()> {
    let Some(shared) = link.files.get(n) else {
        return text(stream, 404, &[], "Not found").await;
    };
    let opened = tokio::fs::File::open(&shared.path).await;
    let Ok(mut file) = opened else {
        return text(stream, 404, &[], "This file is no longer there").await;
    };
    let found = file.metadata().await?;
    if !found.is_file() {
        return text(stream, 404, &[], "This file is no longer there").await;
    }
    let size = found.len();
    let (first, end) = match dav::byte_range(request.range.as_deref(), size) {
        None => (0, size),
        Some(Some((first, last))) => (first, last + 1),
        Some(None) => {
            let of = ("Content-Range", format!("bytes */{size}"));
            return text(stream, 416, &[of], "").await;
        }
    };
    let mut headers = vec![
        ("Content-Type", "application/octet-stream".to_string()),
        ("Content-Disposition", disposition(&shared.name)),
        ("Accept-Ranges", "bytes".to_string()),
        ("Cache-Control", "no-store".to_string()),
        ("X-Content-Type-Options", "nosniff".to_string()),
    ];
    let whole = first == 0 && end == size;
    if !whole {
        headers.push(("Content-Range", format!("bytes {first}-{}/{size}", end - 1)));
    }
    let head = dav::head(if whole { 200 } else { 206 }, &headers, end - first);
    stream.write_all(head.as_bytes()).await?;
    if request.method == "HEAD" {
        return stream.flush().await;
    }
    file.seek(std::io::SeekFrom::Start(first)).await?;
    let mut left = end - first;
    let mut chunk = vec![0u8; 128 * 1024];
    while left > 0 {
        let want = chunk.len().min(left as usize);
        let read = file.read(&mut chunk[..want]).await?;
        if read == 0 {
            // It became shorter: the browser sees it broken off.
            return Ok(());
        }
        tokio::time::timeout(BYTES_WAIT, stream.write_all(&chunk[..read]))
            .await
            .map_err(|_| std::io::Error::other("the browser stopped reading"))??;
        left -= read as u64;
    }
    stream.flush().await?;
    if whole {
        shared.taken.fetch_add(1, Ordering::Relaxed);
        tracing::info!("A file was taken through the browser link ({size} bytes)");
    }
    Ok(())
}

/// A file that comes, removed however its request ends: once whole it has
/// been moved to its place.
pub(crate) struct Part(pub(crate) PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Take a file a browser sends, its first bytes in `early`.
async fn take(
    link: &Arc<Link>,
    stream: &mut TcpStream,
    request: &dav::Request,
    early: &[u8],
    name: &str,
) -> std::io::Result<()> {
    if !link.receive {
        return text(stream, 403, &[], "This link does not take files").await;
    }
    if !request.has_length || request.chunked {
        return text(stream, 411, &[], "The file's size is missing").await;
    }
    let size = request.content_length;
    if size > MAX_UPLOAD {
        return text(stream, 413, &[], "Too large: 8 GB at most").await;
    }
    if link.begun.fetch_add(1, Ordering::Relaxed) as usize >= MAX_UPLOADS {
        return text(stream, 403, &[], "This link has taken as many as it may").await;
    }
    tokio::fs::create_dir_all(&link.parts).await?;
    let path = link.parts.join(uuid::Uuid::new_v4().to_string());
    let part = Part(path.clone());
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .await?;
    let early = &early[..early.len().min(size as usize)];
    let mut written = file.write_all(early).await;
    let mut left = size - early.len() as u64;
    let mut chunk = vec![0u8; 128 * 1024];
    while left > 0 && written.is_ok() {
        let want = chunk.len().min(left as usize);
        let read = tokio::time::timeout(BYTES_WAIT, stream.read(&mut chunk[..want]))
            .await
            .map_err(|_| std::io::Error::other("the browser stopped sending"))??;
        if read == 0 {
            return Ok(());
        }
        written = file.write_all(&chunk[..read]).await;
        left -= read as u64;
    }
    if written.is_err() || file.sync_all().await.is_err() {
        return text(stream, 507, &[], "The computer could not keep it").await;
    }
    drop(file);
    let name = crate::plugins::share::safe_file_name(name);
    // Its own task: a link ended now must not stop the move half way, nor
    // leave a file in Downloads that no list has.
    let placed = tokio::spawn({
        let link = link.clone();
        async move {
            let at = crate::plugins::share::place(&part.0, &link.into, &name, None).await?;
            let kept = at
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(name);
            link.received
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(kept);
            crate::plugins::share::on_received(&at, size, "a browser", None);
            anyhow::Ok(())
        }
    });
    match placed.await.unwrap_or_else(|e| Err(e.into())) {
        Ok(()) => text(stream, 201, &[], "Saved").await,
        Err(e) => {
            tracing::warn!("A file from a browser was not kept: {e}");
            text(stream, 507, &[], "The computer could not keep it").await
        }
    }
}

/// Answer one connection's one request.
async fn answer(link: &Arc<Link>, stream: &mut TcpStream) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(1024);
    let by = tokio::time::Instant::now() + HEAD_WAIT;
    let end = loop {
        let mut chunk = [0u8; 2048];
        let read = tokio::time::timeout_at(by, stream.read(&mut chunk))
            .await
            .map_err(|_| std::io::Error::other("no request in time"))??;
        if read == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..read]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > dav::MAX_HEAD {
            return text(stream, 400, &[], "").await;
        }
    };
    let Some(request) = dav::parse_head(&buf[..end]) else {
        return text(stream, 400, &[], "").await;
    };
    let asked = asked(&link.token, &request.method, &request.path);
    if asked == Asked::Wrong {
        tokio::time::sleep(WRONG_WAIT).await;
        return text(stream, 404, &[], "Not found").await;
    }
    // A connection made before the end may ask after it; what moves goes on.
    if link.until <= tokio::time::Instant::now() {
        return text(stream, 410, &[], "This link has ended").await;
    }
    if crate::paused::now() {
        return text(stream, 503, &[], "Pocketdesk is paused on this computer").await;
    }
    match asked {
        Asked::Page => {
            let nonce = uuid::Uuid::new_v4().simple().to_string();
            let headers = [
                ("Content-Type", "text/html; charset=utf-8".to_string()),
                (
                    "Content-Security-Policy",
                    format!(
                        "default-src 'none'; style-src 'nonce-{nonce}'; script-src 'nonce-{nonce}'; \
                         connect-src 'self'; base-uri 'none'; form-action 'none'; \
                         frame-ancestors 'none'"
                    ),
                ),
            ];
            let host = crate::kde::host_device_name();
            let body = page(link, &host, &nonce);
            let body = if request.method == "HEAD" { "" } else { &body };
            text(stream, 200, &headers, body).await
        }
        Asked::File(n) => give(link, stream, &request, n).await,
        Asked::Upload(name) => take(link, stream, &request, &buf[end + 4..], &name).await,
        Asked::Slash => {
            let to = ("Location", format!("/{}/", link.token));
            text(stream, 301, &[to], "").await
        }
        Asked::Wrong => Ok(()),
    }
}

/// End a connection so that its answer is read: our side closed, then the
/// browser's read to its end, briefly.
async fn close(mut stream: TcpStream) {
    let _ = stream.shutdown().await;
    let mut chunk = [0u8; 4096];
    let drained = async { while stream.read(&mut chunk).await.is_ok_and(|n| n > 0) {} };
    let _ = tokio::time::timeout(Duration::from_secs(2), drained).await;
}

/// The connections open now, by address.
#[derive(Default)]
struct Crowd(Mutex<HashMap<IpAddr, usize>>);

struct Place(Arc<Crowd>, IpAddr);

impl Crowd {
    /// Room for one more from `ip`, held until it is dropped.
    fn enter(self: &Arc<Self>, ip: IpAddr) -> Option<Place> {
        let mut open = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if open.values().sum::<usize>() >= MAX_CONNECTIONS
            || open.get(&ip).is_some_and(|n| *n >= MAX_FROM_ONE)
        {
            return None;
        }
        *open.entry(ip).or_default() += 1;
        Some(Place(self.clone(), ip))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut open = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = open.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                open.remove(&self.1);
            }
        }
    }
}

/// Answer what `listener` takes until `closed`; what is moving goes on until
/// `cut`.
async fn serve(
    listener: TcpListener,
    link: Arc<Link>,
    crowd: Arc<Crowd>,
    closed: CancellationToken,
    cut: CancellationToken,
) {
    loop {
        let accepted = tokio::select! {
            _ = closed.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        let Ok((mut stream, peer)) = accepted else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        if !at_home(peer.ip()) {
            continue;
        }
        let Some(place) = crowd.enter(peer.ip()) else {
            continue;
        };
        let (link, cut) = (link.clone(), cut.clone());
        tokio::spawn(async move {
            let _place = place;
            tokio::select! {
                _ = cut.cancelled() => return,
                done = answer(&link, &mut stream) => {
                    if let Err(e) = done {
                        tracing::debug!("A browser's request ended: {e}");
                    }
                }
            }
            close(stream).await;
        });
    }
}

/// The link that is on, and how it is ended.
struct Active {
    /// The ask that made it.
    request: String,
    link: Arc<Link>,
    urls: Vec<String>,
    until_unix: u64,
    closed: CancellationToken,
    cut: CancellationToken,
}

impl Active {
    async fn start(
        dir: &Path,
        request: &str,
        files: &[PathBuf],
        receive: bool,
        minutes: u32,
        now: u64,
    ) -> Result<Self, String> {
        let files = shared(files)?;
        if files.is_empty() && !receive {
            return Err("Choose files to give, or let files come in.".into());
        }
        let into = crate::plugins::share::download_dir()
            .ok_or("There is no folder for received files.")?;
        let listeners = listen(&home_addresses(), PORTS).await;
        if listeners.is_empty() {
            return Err("This computer has no address on a home network, or no free port.".into());
        }
        let lasts = Duration::from_secs(
            60 * u64::from(minutes.clamp(wire::MIN_MINUTES, wire::MAX_MINUTES)),
        );
        let link = Arc::new(Link {
            token: new_token(),
            files,
            receive,
            parts: dir.join(BROWSER_LINK_PARTS_DIR),
            into,
            received: Mutex::default(),
            begun: AtomicU32::new(0),
            until: tokio::time::Instant::now() + lasts,
        });
        let active = Self {
            request: request.to_string(),
            urls: listeners
                .iter()
                .map(|(at, _)| format!("http://{at}/{}/", link.token))
                .collect(),
            link,
            until_unix: now + lasts.as_secs(),
            closed: CancellationToken::new(),
            cut: CancellationToken::new(),
        };
        let crowd = Arc::new(Crowd::default());
        for (_, listener) in listeners {
            tokio::spawn(serve(
                listener,
                active.link.clone(),
                crowd.clone(),
                active.closed.clone(),
                active.cut.clone(),
            ));
        }
        Ok(active)
    }

    fn status(&self, now: u64) -> Status {
        Status {
            request: self.request.clone(),
            urls: self.urls.clone(),
            files: self
                .link
                .files
                .iter()
                .map(|f| Given {
                    name: f.name.clone(),
                    size: f.size,
                    taken: f.taken.load(Ordering::Relaxed),
                })
                .collect(),
            receive: self.link.receive,
            received: self
                .link
                .received
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            until_unix: self.until_unix,
            updated_unix: now,
            error: None,
        }
    }

    /// No more requests; what is moving is cut now, or in a while.
    fn end(self, now: bool) {
        self.closed.cancel();
        if now {
            self.cut.cancel();
        } else {
            tokio::spawn(async move {
                tokio::time::sleep(AFTER_END).await;
                self.cut.cancel();
            });
        }
    }
}

/// Daemon task: make and end the link as the owner asks, and end it when its
/// time is up or the setting goes off.
pub async fn run() {
    let Ok(dir) = crate::state::state_dir() else {
        return;
    };
    // An earlier server's link is gone, and what was coming through it.
    wire::clear_status(&dir);
    let _ = std::fs::remove_dir_all(dir.join(BROWSER_LINK_PARTS_DIR));
    let mut active: Option<Active> = None;
    loop {
        crate::inbox::wait_at_most(BROWSER_LINK_DIR, TICK, TICK).await;
        let now = pocketdesk_core::local::pin::now_unix();
        let on = crate::events::current_config().browser_link;
        let mut asks = wire::take_all(&dir, now);
        // Only the last of several counts; each other asker is told.
        let last_ask = asks.pop();
        for earlier in &asks {
            wire::note_over(&dir, &earlier.id);
        }
        if let Some(request) = last_ask {
            if let Some(last) = active.take() {
                wire::note_over(&dir, &last.request);
                last.end(true);
                tracing::info!("The browser link ended");
            }
            wire::clear_status(&dir);
            if let Action::Start {
                files,
                receive,
                minutes,
            } = request.action
            {
                let started = if on {
                    Active::start(&dir, &request.id, &files, receive, minutes, now).await
                } else {
                    Err("Links for a browser are turned off in Settings.".into())
                };
                match started {
                    Ok(started) => {
                        tracing::info!(
                            "A browser link is on for {minutes} minutes ({} files, takes files: {receive})",
                            started.link.files.len()
                        );
                        active = Some(started);
                    }
                    Err(why) => {
                        tracing::info!("No browser link: {why}");
                        let _ = wire::write_status(&dir, &Status::failed(&request.id, why, now));
                    }
                }
            } else {
                wire::note_over(&dir, &request.id);
            }
        }
        if active
            .as_ref()
            .is_some_and(|a| !on || a.link.until <= tokio::time::Instant::now())
            && let Some(over) = active.take()
        {
            over.end(!on);
            wire::clear_status(&dir);
            tracing::info!("The browser link ended");
        }
        if let Some(active) = &active {
            let _ = wire::write_status(&dir, &active.status(now));
        }
    }
}

#[cfg(test)]
#[path = "browser_link_tests.rs"]
mod tests;
