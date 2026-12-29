//! "Record a session": what the computer sends, kept as a video while the
//! phone shows it. The session's own reading only hands over copies; a
//! thread writes them, so that slow storage never holds up the picture.

use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pocketdesk_core::streaming::input_packet::InputPacket;
use pocketdesk_core::streaming::recording::{Piece, Recording};

/// The most on its way to the storage: past it, that is too slow.
const MOST_WAITING: usize = 48 << 20;

/// How often a recording asks for a picture that stands on its own: a player
/// can only start at one, and the computer may send them half a minute apart.
const KEYFRAMES: Duration = Duration::from_secs(10);

/// What [`State::error`] says when the storage does not keep up.
const SLOW: &str = "slow";

/// How often the time and size told are brought up to date.
const TELL: Duration = Duration::from_millis(250);

enum Word {
    Piece(Piece),
    File(File),
    Stop,
}

/// What the phone is told of a recording.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct State {
    /// Whether it goes on.
    pub on: bool,
    /// Whether it waits for a file.
    pub wants: bool,
    /// The files that are whole, in the order they were given.
    pub done: u32,
    pub ms: u64,
    /// The bytes in the file being written.
    pub bytes: u64,
    /// Why it ended by itself: `slow`, or what the storage said.
    pub error: Option<String>,
}

struct Active {
    words: Sender<Word>,
    waiting: Arc<AtomicUsize>,
    /// Too much waited, and nothing more is taken.
    slow: Arc<AtomicBool>,
    state: Arc<Mutex<State>>,
    thread: JoinHandle<()>,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);
/// Whether [`ACTIVE`] is there, for the way every frame takes.
static ON: AtomicBool = AtomicBool::new(false);
/// Whether its sound is recorded too.
static SOUND: AtomicBool = AtomicBool::new(true);

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

fn unix() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs())
}

/// Start to record, with the sound the phone plays when `sound`; one
/// already going on goes on.
pub fn start(sound: bool) {
    let mut active = lock(&ACTIVE);
    if active.as_ref().is_some_and(|a| lock(&a.state).on) {
        return;
    }
    let (words, heard) = channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    let slow = Arc::new(AtomicBool::new(false));
    let state = Arc::new(Mutex::new(State {
        on: true,
        ..State::default()
    }));
    let (left, full, told) = (waiting.clone(), slow.clone(), state.clone());
    let thread = std::thread::Builder::new()
        .name("recording".into())
        .spawn(move || {
            let ended = write(&heard, &left, &full, &told);
            let mut told = lock(&told);
            told.on = false;
            told.wants = false;
            told.error = ended.err();
        });
    if let Ok(thread) = thread {
        *active = Some(Active {
            words,
            waiting,
            slow,
            state,
            thread,
        });
        SOUND.store(sound, Ordering::Relaxed);
        ON.store(true, Ordering::Relaxed);
    }
}

fn write(
    heard: &Receiver<Word>,
    waiting: &AtomicUsize,
    slow: &AtomicBool,
    told: &Mutex<State>,
) -> Result<(), String> {
    let mut all = Recording::<File>::default();
    let ended = loop {
        let word = match heard.recv_timeout(TELL) {
            Ok(word) => Some(word),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Word::Stop),
        };
        let now = Instant::now();
        let went = match word {
            Some(Word::Piece(piece)) => {
                waiting.fetch_sub(piece.size(), Ordering::Relaxed);
                all.add(piece, unix())
            }
            Some(Word::File(file)) => all.give(file, unix()),
            Some(Word::Stop) => break all.close(now, unix()),
            None => Ok(()),
        };
        let went = went.and_then(|()| {
            let slow = slow.load(Ordering::Relaxed);
            let why = || std::io::Error::other(SLOW);
            (!slow).then_some(()).ok_or_else(why)
        });
        if let Err(why) = went {
            // What was written so far may still make a whole file.
            let _ = all.close(now, unix());
            break Err(why);
        }
        tell(told, &all, now);
    };
    tell(told, &all, Instant::now());
    ended.map_err(|e| e.to_string())
}

fn tell(told: &Mutex<State>, all: &Recording<File>, now: Instant) {
    let mut told = lock(told);
    told.wants = all.wants();
    told.done = all.done();
    told.ms = all.lasts(now).as_millis() as u64;
    told.bytes = all.bytes();
}

fn hand(piece: impl FnOnce() -> Piece) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    if let Some(active) = &*lock(&ACTIVE) {
        let piece = piece();
        let size = piece.size();
        if active.waiting.fetch_add(size, Ordering::Relaxed) + size > MOST_WAITING {
            // The writer hears of it once the storage lets it go on.
            active.slow.store(true, Ordering::Relaxed);
            ON.store(false, Ordering::Relaxed);
            return;
        }
        if active.words.send(Word::Piece(piece)).is_err() {
            active.waiting.fetch_sub(size, Ordering::Relaxed);
        }
    }
}

/// A picture of the session, on its way to the screen.
pub(crate) fn picture(unit: &[u8], key: bool, came: Instant) {
    hand(|| Piece::Picture {
        unit: unit.to_vec(),
        key,
        came,
    });
}

/// A packet of its sound.
pub(crate) fn sound(number: u64, packet: &[u8], came: Instant) {
    if !SOUND.load(Ordering::Relaxed) {
        return;
    }
    hand(|| Piece::Sound {
        number,
        packet: packet.to_vec(),
        came,
    });
}

/// How it goes. A recording that ended by itself says so until the next.
pub fn state() -> State {
    let active = lock(&ACTIVE);
    active.as_ref().map_or_else(State::default, |a| {
        let mut state = lock(&a.state).clone();
        // One that broke off did not say so itself.
        state.on &= !a.thread.is_finished();
        state
    })
}

/// The file it waits for.
pub fn give(file: File) {
    if let Some(active) = &*lock(&ACTIVE) {
        let _ = active.words.send(Word::File(file));
    }
}

/// End it, and wait for its last file to be whole.
pub fn stop() -> State {
    ON.store(false, Ordering::Relaxed);
    let Some(active) = lock(&ACTIVE).take() else {
        return State::default();
    };
    let _ = active.words.send(Word::Stop);
    let _ = active.thread.join();
    lock(&active.state).clone()
}

/// Ask the computer for pictures that stand on their own while it records:
/// one to start with, and the others for a player to go to.
pub async fn ask_keyframes() {
    // One recording's, though another starts soon after it.
    let ours = || {
        lock(&ACTIVE)
            .as_ref()
            .map(|a| Arc::as_ptr(&a.state) as usize)
    };
    let first = ours();
    while first.is_some() && ours() == first && ON.load(Ordering::Relaxed) {
        ask_keyframe().await;
        tokio::time::sleep(KEYFRAMES).await;
    }
}

async fn ask_keyframe() {
    let connection = {
        let guard = crate::session::STREAMING_HANDLE.lock().await;
        guard.as_ref().map(|h| h.connection.clone())
    };
    let Some(connection) = connection else {
        return;
    };
    if let Ok(mut stream) = connection.open_uni().await {
        let _ = stream
            .write_all(&InputPacket::RequestKeyframe.encode())
            .await;
        let _ = stream.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A keyframe with real parameter sets, 1366x768.
    const KEY: &[u8] = &[
        0, 0, 0, 1, 0x67, 0x64, 0, 0x20, 0xac, 0xd9, 0x40, 0x56, 0x06, 0x1e, 0x6f, 0x01, 0x10, 0,
        0, 3, 0, 0x10, 0, 0, 3, 1, 0x40, 0xf1, 0x83, 0x19, 0x60, 0, 0, 0, 1, 0x68, 0xeb, 0xe3,
        0xcb, 0x22, 0xc0, 0, 0, 0, 1, 0x65, 1, 2, 3,
    ];

    #[test]
    fn a_session_is_recorded_from_its_start_to_its_stop() {
        let now = Instant::now;
        picture(KEY, true, now());
        assert_eq!(state(), State::default(), "nothing before it is asked");
        start(true);
        picture(KEY, true, now());
        sound(1, &[0xfc], now());
        let until = now() + Duration::from_secs(10);
        while !state().wants {
            assert!(now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        let path = std::env::temp_dir().join(format!("pocketdesk-rec-{}.mp4", std::process::id()));
        give(File::create(&path).unwrap());
        picture(&[0, 0, 0, 1, 0x41, 5, 6], false, now());
        let ended = stop();
        assert_eq!((ended.on, ended.done, ended.error), (false, 1, None));
        assert_eq!(state(), State::default());
        let file = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(file.windows(4).any(|w| w == b"moov"));

        // A file that takes nothing ends it, and it says so.
        start(true);
        picture(KEY, true, now());
        give(File::open("/dev/null").unwrap());
        while state().on {
            assert!(now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        let ended = stop();
        assert!(ended.error.is_some() && ended.done == 0, "{ended:?}");

        // More than the storage takes is not kept in memory for it.
        start(true);
        let lot = vec![0; 1 << 20];
        let active = lock(&ACTIVE);
        let a = active.as_ref().unwrap();
        a.waiting.store(MOST_WAITING, Ordering::Relaxed);
        drop(active);
        picture(&lot, false, now());
        assert!(!ON.load(Ordering::Relaxed));
        while state().on {
            assert!(now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(stop().error.as_deref(), Some(SLOW));
    }
}
