//! The pictures, from the server: a thread that keeps the pipe open while a
//! program watches, and the newest picture that came through it.

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows::Win32::System::Pipes::PeekNamedPipe;

use crate::picture::{Picture, nv12_len};
use crate::wire;

/// How long until the pipe is tried again: no phone is a camera yet.
const RETRY: Duration = Duration::from_millis(250);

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
    pub(crate) fn open(pipe: &'static str) -> std::io::Result<Self> {
        let shared = Arc::<Shared>::default();
        let thread = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("camera-link".into())
                .spawn(move || {
                    while !shared.stopped() {
                        if read(pipe, &shared).is_some() {
                            // It had pictures, and ended: none now.
                            shared.put(None);
                        }
                        std::thread::sleep(RETRY);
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
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Read one opening of the pipe to its end; `None` when no picture came.
fn read(pipe: &str, shared: &Shared) -> Option<()> {
    // Only to read, and who serves it may not act as this service with it.
    let mut pipe = OpenOptions::new()
        .read(true)
        .security_qos_flags(SECURITY_IDENTIFICATION.0)
        .open(pipe)
        .ok()?;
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
