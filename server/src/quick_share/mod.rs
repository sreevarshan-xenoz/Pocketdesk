//! Files taken from phones and computers that share with Google's Quick
//! Share: this computer shows in the sender's list, and each offer waits for
//! the owner's yes on this screen, beside the number the sender shows. Off
//! by default (`quick_share`). Only files are taken, over the home network
//! alone; nothing is sent. From the protocol's public description.
//!
//! In order: the sender's name (plain), the handshake (`secure`), both
//! sides' "connected", then encrypted: who each is (we say "unknown": Google's
//! certificates are not ours to have), the list of files, the owner's answer,
//! and the files in pieces.

mod secure;
mod wire;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use pocketdesk_core::local::paths::QUICK_SHARE_PARTS_DIR;
use pocketdesk_core::local::pin::now_unix;
use pocketdesk_core::local::quick_share::{self, ASK_SECS, NAMES, Offer};
use pocketdesk_core::tailscale::lan::Announced;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use self::secure::{Channel, Handshake, random};
use self::wire::{Message, Out};
use crate::browser_link::{Part, at_home, home_addresses, listen};
use crate::kdeconnect_compat::Slots;

/// The service every Quick Share device looks for.
const SERVICE: &str = "_FC9F5ED42C8A._tcp.local.";
const TICK: Duration = Duration::from_secs(2);
/// How often, in ticks, this computer's addresses are read again.
const ADDRESSES_EVERY: u32 = 5;
/// From the range KDE Connect's firewall rule opens, its last first: the
/// browser's link takes them from the other end.
const PORTS: std::ops::RangeInclusive<u16> = 1739..=1764;

/// Connections at once, and from one address.
static PLACES: Slots = Slots::new(6, 2);

/// The largest message before the keys are agreed, and after.
const FIRST_MESSAGE: usize = 64 * 1024;
const LARGEST_MESSAGE: usize = 8 * 1024 * 1024;
/// The largest list of files, in pieces.
const LARGEST_LIST: usize = 1024 * 1024;
const MOST_FILES: usize = 1000;

const HANDSHAKE_WAIT: Duration = Duration::from_secs(15);
const LIST_WAIT: Duration = Duration::from_secs(30);
/// How long a file may stand still.
const PIECE_WAIT: Duration = Duration::from_secs(60);
/// How long the sender has to close, once all is said.
const END_WAIT: Duration = Duration::from_secs(20);
/// How long an address told no waits before it may ask again.
const AFTER_NO: Duration = Duration::from_secs(20);
/// Android ends a connection it hears nothing on.
const ALIVE_EVERY: Duration = Duration::from_secs(10);
const LOOK_EVERY: Duration = Duration::from_millis(250);

// `V1Frame`'s types, the connection's own.
const CONNECTION_REQUEST: i64 = 1;
const CONNECTION_RESPONSE: i64 = 2;
const PAYLOAD: i64 = 3;
const KEEP_ALIVE: i64 = 5;
const DISCONNECT: i64 = 6;
// The sharing's own, inside payloads.
const INTRODUCTION: i64 = 1;
const RESPONSE: i64 = 2;
const PAIRED_KEY: i64 = 3;
const PAIRED_KEY_RESULT: i64 = 4;
const CANCEL: i64 = 6;

/// What the sender is told of its offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reply {
    Accept = 1,
    Reject = 2,
    Unsupported = 4,
    TimedOut = 5,
}

/// Where a connection's files and questions go.
struct Desk {
    state: PathBuf,
    into: PathBuf,
}

/// Messages over a connection, each after its length. Reading one can be
/// left off and taken up again.
struct Frames<S> {
    stream: S,
    read: Vec<u8>,
    channel: Option<Channel>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Frames<S> {
    fn new(stream: S) -> Self {
        Self {
            stream,
            read: Vec::new(),
            channel: None,
        }
    }

    /// The next message; `None` once the sender has closed.
    async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        let largest = match self.channel {
            Some(_) => LARGEST_MESSAGE,
            None => FIRST_MESSAGE,
        };
        loop {
            if let Some(length) = self.read.first_chunk::<4>() {
                let length = u32::from_be_bytes(*length) as usize;
                ensure!(length <= largest, "a message of {length} bytes");
                if self.read.len() >= 4 + length {
                    let rest = self.read.split_off(4 + length);
                    let mut message = std::mem::replace(&mut self.read, rest);
                    message.drain(..4);
                    return match &mut self.channel {
                        Some(channel) => channel.open(&message).map(Some),
                        None => Ok(Some(message)),
                    };
                }
            }
            if self.stream.read_buf(&mut self.read).await? == 0 {
                return Ok(None);
            }
        }
    }

    async fn must(&mut self) -> Result<Vec<u8>> {
        self.next().await?.context("it closed")
    }

    async fn send(&mut self, message: &[u8]) -> Result<()> {
        let sealed;
        let message = match &mut self.channel {
            Some(channel) => {
                sealed = channel.seal(message)?;
                &sealed
            }
            None => message,
        };
        let framed = [&(message.len() as u32).to_be_bytes()[..], message].concat();
        tokio::time::timeout(HANDSHAKE_WAIT, self.stream.write_all(&framed))
            .await
            .context("it stopped reading")??;
        Ok(self.stream.flush().await?)
    }

    /// One of the sharing's messages, as the payloads it goes in: its bytes,
    /// then an empty one that ends them.
    async fn say(&mut self, kind: i64, field: u32, inner: Out) -> Result<()> {
        let body = Out::new()
            .int(1, 1)
            .message(2, Out::new().int(1, kind).message(field, inner))
            .done();
        let id = i64::from_be_bytes(random()?) & i64::MAX;
        self.send(&piece(id, 1, body.len(), 0, &body, false))
            .await?;
        self.send(&piece(id, 1, body.len(), body.len(), &[], true))
            .await
    }
}

/// One of the connection's messages.
fn frame(kind: i64, field: u32, inner: Out) -> Vec<u8> {
    Out::new()
        .int(1, 1)
        .message(2, Out::new().int(1, kind).message(field, inner))
        .done()
}

/// A piece of a payload.
fn piece(id: i64, of: i64, size: usize, at: usize, body: &[u8], last: bool) -> Vec<u8> {
    let header = Out::new().int(1, id).int(2, of).int(3, size as i64);
    let mut chunk = Out::new().int(1, i64::from(last)).int(2, at as i64);
    if !body.is_empty() {
        chunk = chunk.bytes(3, body);
    }
    frame(
        PAYLOAD,
        4,
        Out::new().int(1, 1).message(2, header).message(3, chunk),
    )
}

/// A connection's or a sharing's message: its type, and what it holds.
fn unframe(bytes: &[u8]) -> Result<(i64, Message<'_>)> {
    let v1 = Message::read(bytes)
        .and_then(|m| m.message(2))
        .context("not a message")?;
    Ok((v1.int(1).unwrap_or(0), v1))
}

/// A sender's name as shown: no control or direction characters, not long.
fn shown(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
        .take(60)
        .collect();
    match name.trim() {
        "" => "A device".to_string(),
        name => name.to_string(),
    }
}

/// The name in a device's announcement, if it gives one.
fn name_in(info: &[u8]) -> Option<String> {
    let hidden = info.first()? & 0x10 != 0;
    let length = usize::from(*info.get(17)?);
    let name = info.get(18..18 + length)?;
    (!hidden).then(|| String::from_utf8_lossy(name).into_owned())
}

/// A file the owner took, coming in.
struct Coming {
    name: String,
    size: u64,
    written: u64,
    part: Part,
    /// Opened with its first piece: an offer may list a thousand.
    file: Option<tokio::fs::File>,
}

/// A file as it was offered.
struct Offered {
    payload: i64,
    name: String,
    size: u64,
}

/// The files an introduction lists, if they are all it lists.
fn offered(list: Message<'_>) -> Result<Vec<Offered>, Reply> {
    // Text, a Wi-Fi network, an app from a store: not taken.
    if [2, 4, 5, 7].iter().any(|f| list.each(*f).next().is_some()) {
        return Err(Reply::Unsupported);
    }
    let mut files: Vec<Offered> = Vec::new();
    for file in list.each(1) {
        let file = Message::read(file).ok_or(Reply::Reject)?;
        let (Some(payload), Some(size)) = (file.int(3), file.int(4)) else {
            return Err(Reply::Reject);
        };
        let size = u64::try_from(size).map_err(|_| Reply::Reject)?;
        if files.len() >= MOST_FILES || files.iter().any(|f| f.payload == payload) {
            return Err(Reply::Reject);
        }
        files.push(Offered {
            payload,
            name: crate::plugins::share::safe_file_name(&file.text(1).unwrap_or_default()),
            size,
        });
    }
    if files.is_empty() {
        return Err(Reply::Unsupported);
    }
    Ok(files)
}

/// The offers that wait now, per state folder (tests use their own).
static WAITING: Mutex<Vec<(PathBuf, Offer)>> = Mutex::new(Vec::new());

/// An offer's place in the list the desktop app reads, until it is dropped.
struct Listed {
    state: PathBuf,
    id: String,
    until: Instant,
}

fn publish(state: &Path, all: &[(PathBuf, Offer)]) {
    let here: Vec<Offer> = all
        .iter()
        .filter(|(dir, _)| dir == state)
        .map(|(_, offer)| offer.clone())
        .collect();
    if let Err(e) = quick_share::write_offers(state, &here) {
        tracing::warn!("Could not list a Quick Share offer: {e}");
    }
}

impl Listed {
    fn new(state: &Path, offer: Offer) -> Self {
        let id = offer.id.clone();
        let mut all = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        all.push((state.to_path_buf(), offer));
        publish(state, &all);
        Self {
            state: state.to_path_buf(),
            id,
            until: Instant::now() + Duration::from_secs(ASK_SECS),
        }
    }

    fn reply(&self) -> Option<Reply> {
        match quick_share::take_answer(&self.state, &self.id, now_unix()) {
            Some(true) => Some(Reply::Accept),
            Some(false) => Some(Reply::Reject),
            None => (Instant::now() >= self.until).then_some(Reply::TimedOut),
        }
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        let mut all = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|(_, offer)| offer.id != self.id);
        publish(&self.state, &all);
        // One that came too late.
        let _ = quick_share::take_answer(&self.state, &self.id, now_unix());
    }
}

/// How far a connection is.
enum Stage {
    /// The list is still to come.
    Meeting,
    Asking(Listed, Vec<Offered>),
    Taking(HashMap<i64, Coming>),
    /// All is said: the sender closes.
    Ending,
}

/// Agree on keys with who connected: its name, and the number both show.
async fn meet<S: AsyncRead + AsyncWrite + Unpin>(
    frames: &mut Frames<S>,
) -> Result<(String, String)> {
    let first = frames.must().await?;
    let (kind, request) = unframe(&first)?;
    ensure!(kind == CONNECTION_REQUEST, "not a Quick Share connection");
    let request = request.message(2).context("an empty request")?;
    let name = request
        .bytes(6)
        .and_then(name_in)
        .or_else(|| request.text(2));
    let (answer, ours) = Handshake::answer(&frames.must().await?)?;
    frames.send(&answer).await?;
    let (channel, auth) = ours.finish(&frames.must().await?)?;
    let system = Out::new().int(1, if cfg!(windows) { 3 } else { 100 });
    let yes = Out::new().int(1, 0).int(3, 1).message(4, system);
    frames.send(&frame(CONNECTION_RESPONSE, 3, yes)).await?;
    loop {
        let message = frames.must().await?;
        let (kind, said) = unframe(&message)?;
        if kind == CONNECTION_RESPONSE {
            let said = said.message(3).context("an empty answer")?;
            // The newer field, else the older's 0 for yes.
            let yes = match said.int(3) {
                Some(response) => response == 1,
                None => said.int(1).unwrap_or(0) == 0,
            };
            ensure!(yes, "the sender thought better of it");
            break;
        }
    }
    frames.channel = Some(channel);
    Ok((shown(&name.unwrap_or_default()), secure::pin(&auth)))
}

/// Take one connection to its end: whether the owner took what it offered.
async fn receive<S: AsyncRead + AsyncWrite + Unpin>(stream: S, desk: &Arc<Desk>) -> Result<bool> {
    let mut frames = Frames::new(stream);
    let (from, pin) = tokio::time::timeout(HANDSHAKE_WAIT, meet(&mut frames))
        .await
        .context("no handshake in time")??;
    // Nobody either side knows: Google's certificates say who is whom.
    let unknown = Out::new()
        .bytes(1, &random::<72>()?)
        .bytes(2, &random::<6>()?);
    frames.say(PAIRED_KEY, 4, unknown).await?;

    let mut stage = Stage::Meeting;
    let mut deadline = Instant::now() + LIST_WAIT;
    let mut talk: HashMap<i64, Vec<u8>> = HashMap::new();
    let mut alive = tokio::time::interval_at(Instant::now() + ALIVE_EVERY, ALIVE_EVERY);
    let mut look = tokio::time::interval(LOOK_EVERY);
    let mut beats = 0;
    let mut taken = false;
    loop {
        let message = tokio::select! {
            message = frames.next() => match message? {
                Some(message) => message,
                None if matches!(stage, Stage::Ending) => return Ok(taken),
                None => bail!("it closed"),
            },
            _ = alive.tick() => {
                beats += 1;
                let beat = Out::new().int(1, 0).int(2, beats);
                frames.send(&frame(KEEP_ALIVE, 6, beat)).await?;
                continue;
            }
            _ = look.tick(), if matches!(stage, Stage::Asking(..)) => {
                let Stage::Asking(listed, _) = &stage else { continue };
                // Paused since (K2a): no prompt stays over a shared screen.
                let paused = crate::paused::now().then_some(Reply::Reject);
                let Some(reply) = paused.or_else(|| listed.reply()) else { continue };
                let Stage::Asking(listed, files) = std::mem::replace(&mut stage, Stage::Ending)
                else { continue };
                drop(listed);
                taken = reply == Reply::Accept;
                if taken {
                    let coming = prepare(desk, files).await?;
                    stage = Stage::Taking(coming);
                    deadline = Instant::now() + PIECE_WAIT;
                } else {
                    deadline = Instant::now() + END_WAIT;
                }
                tracing::info!("A Quick Share offer was answered: {reply:?}");
                frames.say(RESPONSE, 3, Out::new().int(1, reply as i64)).await?;
                continue;
            }
            _ = tokio::time::sleep_until(deadline), if !matches!(stage, Stage::Asking(..)) => {
                if matches!(stage, Stage::Ending) {
                    let _ = frames.send(&frame(DISCONNECT, 7, Out::new())).await;
                    return Ok(taken);
                }
                bail!("nothing came in time");
            }
        };
        let (kind, said) = unframe(&message)?;
        match kind {
            KEEP_ALIVE => {
                let beat = said.message(6);
                if beat.and_then(|b| b.int(1)).unwrap_or(0) == 0 {
                    let number = beat.and_then(|b| b.int(2)).unwrap_or(0);
                    let answer = Out::new().int(1, 1).int(2, number);
                    frames.send(&frame(KEEP_ALIVE, 6, answer)).await?;
                }
                continue;
            }
            DISCONNECT if matches!(stage, Stage::Ending) => return Ok(taken),
            DISCONNECT => bail!("the sender ended it"),
            PAYLOAD => {}
            _ => continue,
        }
        let payload = said.message(4).context("an empty payload")?;
        if payload.int(1) == Some(2) {
            // Its own word on a payload: failed, or cancelled.
            let event = payload.message(4).and_then(|c| c.int(1));
            ensure!(!matches!(event, Some(1 | 2)), "the sender cancelled");
            continue;
        }
        let (Some(header), Some(chunk)) = (payload.message(2), payload.message(3)) else {
            continue;
        };
        let id = header.int(1).unwrap_or(0);
        let last = chunk.int(1).unwrap_or(0) & 1 != 0;
        let at = u64::try_from(chunk.int(2).unwrap_or(0)).unwrap_or(u64::MAX);
        let body = chunk.bytes(3).unwrap_or_default();
        if header.int(2) == Some(2) {
            let Stage::Taking(coming) = &mut stage else {
                bail!("a file nobody asked for");
            };
            let file = coming.get_mut(&id).context("a file that was not offered")?;
            file.write(at, body).await?;
            // An empty piece is no progress: it buys no more time.
            if last || !body.is_empty() {
                deadline = Instant::now() + PIECE_WAIT;
            }
            if last {
                let file = coming.remove(&id).context("a file twice")?;
                file.keep(desk, &from).await?;
            }
            if coming.is_empty() {
                stage = Stage::Ending;
                deadline = Instant::now() + END_WAIT;
            }
            continue;
        }
        ensure!(header.int(2) == Some(1), "a payload of another kind");
        let so_far = talk.entry(id).or_default();
        ensure!(at == so_far.len() as u64, "a piece out of its place");
        so_far.extend_from_slice(body);
        ensure!(
            talk.len() <= 8 && talk.values().map(Vec::len).sum::<usize>() <= LARGEST_LIST,
            "too much said"
        );
        if !last {
            continue;
        }
        let whole = talk.remove(&id).unwrap_or_default();
        let (kind, said) = unframe(&whole)?;
        match kind {
            PAIRED_KEY => {
                let unable = Out::new().int(1, 3);
                frames.say(PAIRED_KEY_RESULT, 5, unable).await?;
            }
            INTRODUCTION if matches!(stage, Stage::Meeting) => {
                let files = match said.message(2) {
                    // Paused here (K2a): no prompt over a shared screen.
                    Some(_) if crate::paused::now() => Err(Reply::Reject),
                    Some(list) => offered(list),
                    None => Err(Reply::Reject),
                };
                match files {
                    Ok(files) => stage = ask(desk, &from, &pin, files),
                    Err(reply) => {
                        tracing::info!("A Quick Share offer was not taken: {reply:?}");
                        frames
                            .say(RESPONSE, 3, Out::new().int(1, reply as i64))
                            .await?;
                        stage = Stage::Ending;
                        deadline = Instant::now() + END_WAIT;
                    }
                }
            }
            CANCEL => bail!("the sender cancelled"),
            _ => {}
        }
    }
}

/// Put the offer before the owner.
fn ask(desk: &Desk, from: &str, pin: &str, files: Vec<Offered>) -> Stage {
    let offer = Offer {
        id: uuid::Uuid::new_v4().to_string(),
        from: from.to_string(),
        pin: pin.to_string(),
        names: files.iter().take(NAMES).map(|f| shown(&f.name)).collect(),
        count: files.len(),
        bytes: files.iter().fold(0, |all, f| all.saturating_add(f.size)),
        asked_unix: now_unix(),
    };
    let what = match offer.count {
        1 => "a file".to_string(),
        n => format!("{n} files"),
    };
    let summary = format!("{from} wants to send you {what}");
    let body = format!("Open Pocketdesk to take it. Both screens show {pin}.");
    tokio::task::spawn_blocking(move || {
        crate::platform::notify(&summary, &body, Duration::from_secs(ASK_SECS));
    });
    Stage::Asking(Listed::new(&desk.state, offer), files)
}

/// A place for each file the owner took.
async fn prepare(desk: &Desk, files: Vec<Offered>) -> Result<HashMap<i64, Coming>> {
    let parts = desk.state.join(QUICK_SHARE_PARTS_DIR);
    tokio::fs::create_dir_all(&parts).await?;
    let place = |file: Offered| {
        let coming = Coming {
            name: file.name,
            size: file.size,
            written: 0,
            part: Part(parts.join(uuid::Uuid::new_v4().to_string())),
            file: None,
        };
        (file.payload, coming)
    };
    Ok(files.into_iter().map(place).collect())
}

impl Coming {
    async fn opened(&mut self) -> std::io::Result<&mut tokio::fs::File> {
        let file = match self.file.take() {
            Some(file) => file,
            None => {
                tokio::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&self.part.0)
                    .await?
            }
        };
        Ok(self.file.insert(file))
    }

    /// Never more than was offered, nor out of order.
    async fn write(&mut self, at: u64, body: &[u8]) -> Result<()> {
        if body.is_empty() {
            return Ok(());
        }
        ensure!(at == self.written, "a piece out of its place");
        let written = self.written + body.len() as u64;
        ensure!(written <= self.size, "more than was offered");
        self.opened().await?.write_all(body).await?;
        self.written = written;
        Ok(())
    }

    /// Whole, to its place, in a task of its own: a connection cut now must
    /// not stop the move half way, nor leave a file in Downloads that no
    /// list has.
    async fn keep(mut self, desk: &Arc<Desk>, from: &str) -> Result<()> {
        ensure!(self.written == self.size, "less than was offered");
        self.opened().await?.sync_all().await?;
        self.file = None;
        let desk = desk.clone();
        // Never a bare name, which a sender could choose to be a phone's id.
        let from = format!("{from} (Quick Share)");
        tokio::spawn(async move {
            let at =
                crate::plugins::share::place(&self.part.0, &desk.into, &self.name, None).await?;
            crate::plugins::share::on_received(&at, self.size, &from, None);
            Ok(())
        })
        .await?
    }
}

/// What this computer says of itself: a laptop, by this name.
fn endpoint_info(name: &str) -> Result<Vec<u8>> {
    // The record has room for 131 bytes in all.
    let mut end = name.len().min(100);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let name = &name.as_bytes()[..end];
    let mut info = vec![3 << 1];
    info.extend(random::<16>()?);
    info.push(name.len() as u8);
    info.extend(name);
    Ok(info)
}

/// The name of this computer's record, by an id new each time.
fn instance() -> Result<String> {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let id = random::<4>()?.map(|n| LETTERS[usize::from(n) % LETTERS.len()]);
    let name = [&[0x23][..], &id, &[0xfc, 0x9f, 0x5e, 0, 0]].concat();
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(name))
}

/// Listening and shown, until it is dropped.
struct Open {
    addresses: Vec<Ipv4Addr>,
    closed: CancellationToken,
    _shown: Announced,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.closed.cancel();
    }
}

async fn open(addresses: &[Ipv4Addr], desk: Arc<Desk>, cut: CancellationToken) -> Result<Open> {
    let listeners = listen(addresses, PORTS.rev()).await;
    let port = listeners.first().context("no free port")?.0.port();
    let at: Vec<String> = listeners
        .iter()
        .map(|(at, _)| at.ip().to_string())
        .collect();
    let info = endpoint_info(&crate::kde::host_device_name())?;
    let info = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(info);
    let shown = Announced::start(SERVICE, &instance()?, &at, port, &[("n", &info)])?;
    let closed = CancellationToken::new();
    for (_, listener) in listeners {
        let (desk, closed, cut) = (desk.clone(), closed.clone(), cut.clone());
        tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    _ = closed.cancelled() => return,
                    accepted = listener.accept() => accepted,
                };
                let Ok((stream, peer)) = accepted else {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                take(stream, peer, &desk, &cut);
            }
        });
    }
    Ok(Open {
        addresses: addresses.to_vec(),
        closed,
        _shown: shown,
    })
}

/// Who was told no, and when: it may not ask again at once.
static REFUSED: Mutex<Vec<(IpAddr, Instant)>> = Mutex::new(Vec::new());

fn refused(ip: IpAddr) {
    let mut all = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    all.push((ip, Instant::now()));
}

fn may_ask(ip: IpAddr) -> bool {
    let mut all = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(_, at)| at.elapsed() < AFTER_NO);
    !all.iter().any(|(who, _)| *who == ip)
}

fn take(
    stream: tokio::net::TcpStream,
    peer: SocketAddr,
    desk: &Arc<Desk>,
    cut: &CancellationToken,
) {
    if !at_home(peer.ip()) || !may_ask(peer.ip()) {
        return;
    }
    let Some(place) = PLACES.take(peer.ip()) else {
        return;
    };
    let (desk, cut) = (desk.clone(), cut.clone());
    tokio::spawn(async move {
        let _place = place;
        tokio::select! {
            _ = cut.cancelled() => {}
            done = receive(stream, &desk) => match done {
                Ok(true) => tracing::info!("Files came through Quick Share"),
                Ok(false) => refused(peer.ip()),
                Err(e) => tracing::info!("A Quick Share connection ended: {e:#}"),
            }
        }
    });
}

/// Daemon task: show this computer to Quick Share while `quick_share` is on
/// and the computer is not paused, on whatever home network it is on.
pub async fn run() {
    let Ok(state) = crate::state::state_dir() else {
        return;
    };
    quick_share::clear(&state);
    let _ = std::fs::remove_dir_all(state.join(QUICK_SHARE_PARTS_DIR));
    let mut now: Option<Open> = None;
    // Ends every transfer, whichever listener took it: one is replaced when
    // the computer is paused or its addresses change, and what it took goes on.
    let mut cut = CancellationToken::new();
    let mut addresses = Vec::new();
    let mut said = false;
    let mut ticks = 0u32;
    loop {
        tokio::time::sleep(TICK).await;
        if !crate::events::current_config().quick_share {
            std::mem::take(&mut cut).cancel();
            if now.take().is_some() {
                tracing::info!("Quick Share is off");
            }
            (ticks, said) = (0, false);
            continue;
        }
        if crate::paused::now() {
            // What the owner already took goes on.
            now = None;
            continue;
        }
        if ticks.is_multiple_of(ADDRESSES_EVERY) {
            addresses = tokio::task::spawn_blocking(|| {
                let mut found = home_addresses();
                found.sort();
                found
            })
            .await
            .unwrap_or_default();
        }
        ticks = ticks.wrapping_add(1);
        if now.as_ref().is_some_and(|open| open.addresses != addresses) {
            now = None;
        }
        if now.is_some() || addresses.is_empty() {
            continue;
        }
        let Some(into) = crate::plugins::share::download_dir() else {
            continue;
        };
        let desk = Arc::new(Desk {
            state: state.clone(),
            into,
        });
        match open(&addresses, desk, cut.clone()).await {
            Ok(open) => {
                tracing::info!("Quick Share is on: this computer shows to senders nearby");
                now = Some(open);
                said = false;
            }
            Err(e) if !std::mem::replace(&mut said, true) => {
                tracing::warn!("Quick Share cannot start: {e:#}");
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests;
