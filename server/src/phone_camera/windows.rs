//! The camera on Windows 11 (F6 part 3): a virtual camera Windows makes
//! from the class setup.exe registered, `pocketdesk_camera.dll`, which its
//! camera service loads; and the pipe that serves it the pictures. Both are
//! this process's: they go when the [`Node`] is dropped, and with the
//! server if it dies.

use std::ffi::c_void;
use std::io;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use pocketdesk_core::local::windows_camera::wire;
use rand::RngCore;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::{oneshot, watch};
use windows::Win32::Foundation::{E_ACCESSDENIED, E_POINTER, HLOCAL, LocalFree};
use windows::Win32::Media::MediaFoundation::{
    IMFVirtualCamera, MF_VERSION, MFSTARTUP_FULL, MFVirtualCameraAccess,
    MFVirtualCameraAccess_CurrentUser, MFVirtualCameraLifetime, MFVirtualCameraLifetime_Session,
    MFVirtualCameraType, MFVirtualCameraType_SoftwareCameraSource,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{GUID, HRESULT, HSTRING, Interface, PCSTR, PCWSTR, s, w};

use super::Latest;

/// How long the camera may take to be there before it is given up on.
const OPEN_WAIT: Duration = Duration::from_secs(15);

/// How long a reader may take to say the secret.
const SAY_WAIT: Duration = Duration::from_secs(5);

/// The readers at once: the camera service opens the pipe for each source
/// it makes, one for all programs, a few while they change.
const READERS: usize = 8;

/// After this long with no new picture the last is sent again: a reader
/// takes a longer silence for a server that hangs.
const AGAIN: Duration = Duration::from_secs(1);

/// Who may open the pipe: its owner (this user) and Windows itself wholly,
/// and the account of the camera service (LocalService) to read and to say
/// the secret (`FILE_GENERIC_READ | FILE_WRITE_DATA`), not to serve it.
const WHO: PCWSTR = w!("D:P(A;;GA;;;OW)(A;;GA;;;SY)(A;;0x12008B;;;LS)");

/// A camera programs of this user see while it lives.
pub(crate) struct Node {
    /// What each reader is told first: the pictures' size.
    hello: watch::Sender<[u8; wire::HELLO]>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Node {
    /// Make the camera `name`, its pictures `latest`'s of `width` by
    /// `height`. Programs choose among the sizes the DLL offers, at the
    /// rate it says.
    pub(crate) fn open(
        name: &str,
        width: usize,
        height: usize,
        _fps: u32,
        latest: Arc<Latest>,
    ) -> io::Result<Self> {
        let hello = wire::hello(width, height)
            .ok_or_else(|| io::Error::other(format!("no camera of {width}x{height}")))?;
        let (hello, said) = watch::channel(hello);
        let (stop, stopped) = oneshot::channel();
        let (opened_tx, opened) = mpsc::channel();
        let name = name.to_string();
        let thread = std::thread::Builder::new()
            .name("camera-node".into())
            .spawn(move || {
                if let Err(e) = run(&name, &said, &latest, stopped, &opened_tx) {
                    let _ = opened_tx.send(Err(e));
                }
            })?;
        let node = Self {
            hello,
            stop: Some(stop),
            thread: Some(thread),
        };
        match opened.recv_timeout(OPEN_WAIT) {
            Ok(Ok(())) => {
                tracing::info!(width, height, "The phone's camera is there for programs");
                Ok(node)
            }
            Ok(Err(e)) => Err(e),
            Err(_) => {
                // Not waited for: Windows may never answer. Its thread ends
                // by itself once it does.
                let mut node = node;
                node.thread = None;
                Err(io::Error::other("Windows did not make the camera in time"))
            }
        }
    }

    /// The same camera with pictures of `width` by `height`: a program that
    /// has it open keeps it, as the phone turns. `false` for no such size.
    pub(crate) fn resize(&self, width: usize, height: usize) -> bool {
        let Some(hello) = wire::hello(width, height) else {
            return false;
        };
        self.hello.send_if_modified(|said| {
            let other = *said != hello;
            *said = hello;
            other
        });
        true
    }

    /// PipeWire's alone: Windows keeps its cameras.
    pub(crate) fn gone(&self) -> bool {
        false
    }

    /// PipeWire's alone.
    pub(crate) fn id(&self) -> Option<u32> {
        None
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
            tracing::info!("The phone's camera is gone");
        }
    }
}

/// The node's thread: the pipe first, then the camera, until stopped.
fn run(
    name: &str,
    hello: &watch::Receiver<[u8; wire::HELLO]>,
    latest: &Arc<Latest>,
    stopped: oneshot::Receiver<()>,
    opened: &mpsc::Sender<io::Result<()>>,
) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    // New for each camera: only who was given the key finds the pictures.
    let mut random = [0; 48];
    rand::rngs::OsRng.fill_bytes(&mut random);
    let key = wire::key(&random);
    let door = wire::door(&key).ok_or_else(|| io::Error::other("no key"))?;
    let first = {
        // Its pipe is tokio's.
        let _inside = runtime.enter();
        instance(&door.pipe, true)?
    };
    let _camera = Camera::start(name, &key).map_err(io::Error::other)?;
    let _ = opened.send(Ok(()));
    runtime.block_on(async {
        tokio::select! {
            () = serve(&door, first, hello, latest) => {}
            _ = stopped => {}
        }
    });
    Ok(())
}

/// One instance of the pipe. The `first` is made only if no other program
/// has a pipe of this name.
fn instance(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let mut who = PSECURITY_DESCRIPTOR::default();
    // SAFETY: a constant string; the descriptor is freed below, after its
    // one use.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(WHO, SDDL_REVISION_1, &mut who, None)?;
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: who.0,
            bInheritHandle: false.into(),
        };
        let made = ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .max_instances(READERS)
            .out_buffer_size(1 << 20)
            .create_with_security_attributes_raw(name, (&raw mut attributes).cast::<c_void>());
        LocalFree(Some(HLOCAL(who.0)));
        made
    }
}

/// Give each reader the pictures. Dropped, it takes them all along.
async fn serve(
    door: &wire::Door,
    first: NamedPipeServer,
    hello: &watch::Receiver<[u8; wire::HELLO]>,
    latest: &Arc<Latest>,
) {
    let mut readers = tokio::task::JoinSet::new();
    let mut next = Some(first);
    loop {
        // One waits for a reader, unless there are too many.
        let waits = match next.take() {
            Some(pipe) => Some(pipe),
            None => instance(&door.pipe, false).ok(),
        };
        let Some(pipe) = waits else {
            tokio::time::sleep(Duration::from_millis(200)).await;
            while readers.try_join_next().is_some() {}
            continue;
        };
        if pipe.connect().await.is_err() {
            // It came and went before it was seen.
            continue;
        }
        let (hello, latest, secret) = (hello.clone(), latest.clone(), door.secret);
        readers.spawn(async move { give(pipe, &secret, hello, &latest).await });
        while readers.try_join_next().is_some() {}
    }
}

/// Write the pictures to one reader that says the `secret`, until it goes,
/// or until they are of another size: it opens the pipe again and is told.
/// One that falls behind gets the newest next, not those it missed.
async fn give(
    mut pipe: NamedPipeServer,
    secret: &[u8; wire::SECRET],
    mut hello: watch::Receiver<[u8; wire::HELLO]>,
    latest: &Latest,
) -> io::Result<()> {
    let mut theirs = [0; wire::SECRET];
    tokio::time::timeout(SAY_WAIT, pipe.read_exact(&mut theirs)).await??;
    if theirs != *secret {
        return Err(io::Error::other("a reader without the camera's key"));
    }
    let said = *hello.borrow_and_update();
    pipe.write_all(&said).await?;
    let size = wire::read_hello(&said).ok_or_else(|| io::Error::other("no size"))?;
    let mut news = latest.news();
    news.mark_changed();
    loop {
        tokio::select! {
            biased;
            _ = hello.changed() => return Ok(()),
            // It says nothing more: it has gone, though no picture was there
            // to notice by.
            _ = pipe.readable() => match pipe.try_read(&mut [0]) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
                _ => return Ok(()),
            },
            _ = news.changed() => {}
            () = tokio::time::sleep(AGAIN) => {}
        }
        if let Some(picture) = latest.take(size) {
            pipe.write_all(&picture).await?;
            latest.note_sent();
        }
    }
}

/// The virtual camera, there until this is dropped.
struct Camera {
    camera: IMFVirtualCamera,
}

type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Create = unsafe extern "system" fn(
    MFVirtualCameraType,
    MFVirtualCameraLifetime,
    MFVirtualCameraAccess,
    PCWSTR,
    PCWSTR,
    *const GUID,
    u32,
    *mut *mut c_void,
) -> HRESULT;

impl Camera {
    fn start(name: &str, key: &str) -> Result<Self, String> {
        let made = || -> windows::core::Result<Self> {
            // By name: a server linked to them would not start on Windows
            // 10, nor on one without Media Foundation.
            // SAFETY: the two functions' own signatures; the strings and
            // the place for the camera outlive the calls.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let start: Start = std::mem::transmute(system(w!("mfplat.dll"), s!("MFStartup"))?);
                let create: Create = std::mem::transmute(system(
                    w!("mfsensorgroup.dll"),
                    s!("MFCreateVirtualCamera"),
                )?);
                // Once for the server's life: each start wants its own end.
                static STARTED: Mutex<bool> = Mutex::new(false);
                {
                    let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
                    if !*started {
                        start(MF_VERSION, MFSTARTUP_FULL).ok()?;
                        *started = true;
                    }
                }
                let mut camera = std::ptr::null_mut();
                create(
                    MFVirtualCameraType_SoftwareCameraSource,
                    MFVirtualCameraLifetime_Session,
                    MFVirtualCameraAccess_CurrentUser,
                    PCWSTR(HSTRING::from(name).as_ptr()),
                    PCWSTR(HSTRING::from(wire::CLSID).as_ptr()),
                    std::ptr::null(),
                    0,
                    &mut camera,
                )
                .ok()?;
                if camera.is_null() {
                    return Err(E_POINTER.into());
                }
                let made = Self {
                    camera: IMFVirtualCamera::from_raw(camera),
                };
                made.camera
                    .SetString(&GUID::from_u128(wire::KEY), &HSTRING::from(key))?;
                made.camera.Start(None)?;
                Ok(made)
            }
        };
        made().map_err(|e| {
            if e.code() == E_ACCESSDENIED {
                "Windows keeps the camera from desktop apps (Settings, Privacy & security, Camera)"
                    .to_string()
            } else {
                format!("Windows did not make the camera: {e}")
            }
        })
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: a live interface; one that never started says so.
        unsafe {
            let _ = self.camera.Stop();
            let _ = self.camera.Remove();
            let _ = self.camera.Shutdown();
        }
    }
}

/// The function `name` of Windows' own `library`, never freed.
unsafe fn system(
    library: PCWSTR,
    name: PCSTR,
) -> windows::core::Result<unsafe extern "system" fn() -> isize> {
    // SAFETY: the caller's constant strings.
    unsafe {
        let library = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        GetProcAddress(library, name).ok_or_else(windows::core::Error::from_thread)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::time::Instant;

    use super::super::PixelFormat;
    use super::*;

    /// The pipe alone, as [`run`] serves it.
    fn served(
        door: &wire::Door,
        latest: &Arc<Latest>,
        hello: watch::Receiver<[u8; wire::HELLO]>,
    ) -> impl Drop + use<> {
        struct Served(Option<oneshot::Sender<()>>, Option<JoinHandle<()>>);
        impl Drop for Served {
            fn drop(&mut self) {
                let _ = self.0.take().map(|stop| stop.send(()));
                let _ = self.1.take().map(JoinHandle::join);
            }
        }
        let (stop, stopped) = oneshot::channel();
        let (ready, there) = mpsc::channel();
        let (latest, door) = (latest.clone(), door.clone());
        let thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let first = instance(&door.pipe, true).unwrap();
                ready.send(()).unwrap();
                tokio::select! {
                    () = serve(&door, first, &hello, &latest) => {}
                    _ = stopped => {}
                }
            });
        });
        there.recv().unwrap();
        Served(Some(stop), Some(thread))
    }

    fn open(door: &wire::Door) -> File {
        let since = Instant::now();
        loop {
            match OpenOptions::new().read(true).write(true).open(&door.pipe) {
                Ok(mut file) => {
                    file.write_all(&door.secret).unwrap();
                    return file;
                }
                Err(e) if since.elapsed() > Duration::from_secs(5) => panic!("{e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    fn picture(value: u8) -> Vec<u8> {
        vec![value; PixelFormat::Nv12.layout(64, 48).1]
    }

    fn read(file: &mut File) -> u8 {
        let mut got = picture(0);
        file.read_exact(&mut got).unwrap();
        assert!(got.iter().all(|b| *b == got[0]), "one picture, whole");
        got[0]
    }

    fn hello(file: &mut File) -> Option<(usize, usize)> {
        let mut said = [0; wire::HELLO];
        file.read_exact(&mut said).unwrap();
        wire::read_hello(&said)
    }

    #[test]
    fn each_reader_gets_the_size_and_the_newest_pictures() {
        let door = wire::door(&wire::key(&[9; 48])).unwrap();
        let latest = Arc::<Latest>::default();
        let (size, sized) = watch::channel(wire::hello(64, 48).unwrap());
        let served = served(&door, &latest, sized);
        latest.put((64, 48), picture(1));
        let mut one = open(&door);
        assert_eq!(hello(&mut one), Some((64, 48)));
        assert_eq!(read(&mut one), 1, "the one there is, at once");
        assert_eq!(read(&mut one), 1, "and again while none comes");
        let mut two = open(&door);
        assert_eq!(hello(&mut two), Some((64, 48)));
        assert_eq!(read(&mut two), 1);
        latest.put((64, 48), picture(2));
        for reader in [&mut one, &mut two] {
            while read(reader) != 2 {}
        }
        // One that goes leaves the other as it was.
        drop(one);
        latest.put((64, 48), picture(3));
        while read(&mut two) != 3 {}
        // Counted once written, which its reader may see first.
        let since = Instant::now();
        while latest.sent() < 6 {
            assert!(since.elapsed() < Duration::from_secs(5), "all are counted");
            std::thread::sleep(Duration::from_millis(5));
        }
        // A picture of another size is never sent.
        latest.put((48, 64), picture(9));
        latest.put((64, 48), picture(4));
        while read(&mut two) != 4 {}
        // The phone turned: the pipe ends, and says the size when opened
        // again.
        size.send(wire::hello(48, 64).unwrap()).unwrap();
        let _ = two.read_to_end(&mut Vec::new());
        let mut two = open(&door);
        assert_eq!(hello(&mut two), Some((48, 64)));
        latest.put((48, 64), picture(5));
        assert_eq!(read(&mut two), 5, "not the one from before the turn");
        drop(served);
        let _ = two.read_to_end(&mut Vec::new());
        assert!(File::open(&door.pipe).is_err(), "gone");
    }

    /// Who found the pipe but was given no key gets nothing, and those that
    /// leave while there is no picture make room.
    #[test]
    fn a_reader_without_the_secret_gets_nothing() {
        let door = wire::door(&wire::key(&[8; 48])).unwrap();
        let latest = Arc::<Latest>::default();
        let (_size, sized) = watch::channel(wire::hello(64, 48).unwrap());
        let _served = served(&door, &latest, sized);
        let other = wire::Door {
            secret: [b'0'; wire::SECRET],
            ..door.clone()
        };
        let mut got = Vec::new();
        let _ = open(&other).read_to_end(&mut got);
        assert!(got.is_empty());
        for _ in 0..3 * READERS {
            assert_eq!(hello(&mut open(&door)), Some((64, 48)));
        }
        latest.put((64, 48), picture(1));
        let mut one = open(&door);
        assert_eq!(hello(&mut one), Some((64, 48)));
        assert_eq!(read(&mut one), 1);
    }

    /// Live, where the camera's DLL is registered: a camera of one colour,
    /// there for `PD_CAMERA_SECONDS`. Another program looks at it meanwhile
    /// (`packaging/windows/camera-test.ps1`). Ignored: it makes a camera.
    #[test]
    #[ignore = "makes a camera on this PC"]
    fn a_camera_of_one_colour_for_a_while() {
        let seconds = std::env::var("PD_CAMERA_SECONDS").map_or(20, |s| s.parse().unwrap());
        let latest = Arc::<Latest>::default();
        let node = Node::open("Pocketdesk camera (test)", 1280, 720, 30, latest.clone()).unwrap();
        let mut picture = vec![180; 1280 * 720];
        picture.extend([90, 160].repeat(1280 * 720 / 4));
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(seconds) {
            latest.put((1280, 720), picture.clone());
            std::thread::sleep(Duration::from_millis(33));
        }
        drop(node);
        assert!(latest.sent() > 0, "nothing looked at it");
    }
}
