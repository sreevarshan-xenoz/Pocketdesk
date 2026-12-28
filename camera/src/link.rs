//! The pictures, from the server: a thread that keeps the pipe open while a
//! program watches, and the newest picture that came through it.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_WRITE_DATA, SECURITY_IDENTIFICATION};
use windows::Win32::System::IO::CancelSynchronousIo;
use windows::Win32::System::Pipes::PeekNamedPipe;

use crate::picture::{Picture, nv12_len};
use crate::wire::{self, Door};

/// How long until the pipe is tried again: no phone is a camera yet.
const RETRY: Duration = Duration::from_millis(250);

/// And until it is tried again just after it ended.
const SOON: Duration = Duration::from_millis(20);

/// How long the last picture stands once the pipe has ended: it ends for a
/// moment when the phone turns, and is black when the phone has gone.
const STANDS: Duration = Duration::from_secs(1);

/// How long an empty pipe is left before it is looked at again.
const LOOK: Duration = Duration::from_millis(2);

/// How long a server may say nothing before the picture is taken for gone
/// and the pipe opened again.
const SILENT: Duration = Duration::from_secs(5);

/// The newest picture and how many came before it.
#[derive(Default)]
struct Newest {
    picture: Option<Arc<Picture>>,
    count: u64,
}

#[derive(Default)]
struct Shared {
    newest: Mutex<Newest>,
    came: Condvar,
    stop: AtomicBool,
}

impl Shared {
    fn newest(&self) -> MutexGuard<'_, Newest> {
        self.newest.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn put(&self, picture: Option<Picture>) {
        let mut newest = self.newest();
        newest.picture = picture.map(Arc::new);
        newest.count += 1;
        self.came.notify_all();
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

/// The pipe, read while this lives.
pub(crate) struct Link {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Link {
    /// To the pictures behind `door`; one to nowhere has none.
    pub(crate) fn open(door: Option<Door>) -> std::io::Result<Self> {
        let shared = Arc::<Shared>::default();
        let Some(door) = door else {
            return Ok(Self {
                shared,
                thread: None,
            });
        };
        let thread = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("camera-link".into())
                .spawn(move || {
                    let mut ended: Option<Instant> = None;
                    while !shared.stopped() {
                        if read(&door, &shared).is_some() {
                            ended = Some(Instant::now());
                            std::thread::sleep(LOOK);
                            continue;
                        }
                        if ended.is_some_and(|at| at.elapsed() > STANDS) {
                            shared.put(None);
                            ended = None;
                        }
                        std::thread::sleep(if ended.is_some() { SOON } else { RETRY });
                    }
                })?
        };
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// The newest picture and its number, once there is one after `seen` or
    /// `wait` has passed.
    pub(crate) fn newest(&self, seen: u64, wait: Duration) -> (Option<Arc<Picture>>, u64) {
        let newest = self.shared.newest();
        let (newest, _) = self
            .shared
            .came
            .wait_timeout_while(newest, wait, |n| n.count == seen)
            .unwrap_or_else(|e| e.into_inner());
        (newest.picture.clone(), newest.count)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        let Some(thread) = self.thread.take() else {
            return;
        };
        // Saying the secret waits until whoever made the pipe reads it, and
        // that may be a program that never does: it is broken off, or this
        // would wait with it, and the camera service with this.
        while !thread.is_finished() {
            // SAFETY: the handle is the thread's own, open until it is joined.
            let _ = unsafe { CancelSynchronousIo(HANDLE(thread.as_raw_handle())) };
            std::thread::sleep(LOOK);
        }
        let _ = thread.join();
    }
}

/// Read one opening of the pipe to its end; `None` when no picture came.
fn read(door: &Door, shared: &Shared) -> Option<()> {
    // To read and to say the secret (no more: this service is given no
    // more), and who serves it may not act as this service with it.
    let mut pipe = OpenOptions::new()
        .access_mode(GENERIC_READ.0 | FILE_WRITE_DATA.0)
        .security_qos_flags(SECURITY_IDENTIFICATION.0)
        .open(&door.pipe)
        .ok()?;
    pipe.write_all(&door.secret).ok()?;
    let mut said = [0; wire::HELLO];
    fill(&mut pipe, &mut said, shared)?;
    let (width, height) = wire::read_hello(&said)?;
    let mut any = None;
    loop {
        let mut data = vec![0; nv12_len(width, height)];
        if fill(&mut pipe, &mut data, shared).is_none() {
            return any;
        }
        shared.put(Picture::new(width, height, data));
        any = Some(());
    }
}

/// Fill `out` from the pipe, looking before each read so that it never
/// blocks; `None` at its end, when it is silent, or once stopped.
fn fill(pipe: &mut File, out: &mut [u8], shared: &Shared) -> Option<()> {
    let mut done = 0;
    let mut silent = Duration::ZERO;
    while done < out.len() {
        if shared.stopped() || silent > SILENT {
            return None;
        }
        let mut there = 0;
        // SAFETY: the handle is the open file's; `there` outlives the call.
        unsafe {
            PeekNamedPipe(
                HANDLE(pipe.as_raw_handle()),
                None,
                0,
                None,
                Some(&mut there),
                None,
            )
        }
        .ok()?;
        if there == 0 {
            std::thread::sleep(LOOK);
            silent += LOOK;
            continue;
        }
        silent = Duration::ZERO;
        let end = out.len().min(done + there as usize);
        match pipe.read(&mut out[done..end]).ok()? {
            0 => return None,
            read => done += read,
        }
    }
    Some(())
}
