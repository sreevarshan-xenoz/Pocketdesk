//! The camera as a program sees it: made through the DLL's door, read with
//! Media Foundation's own source reader, its pictures from a stand-in for
//! the server on a pipe of the test's own.

use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::sync::{Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, HANDLE, S_FALSE, S_OK};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE};
use windows_core::{ComObject, GUID, HSTRING, IUnknown, Interface, Result};

use crate::activate::Activate;
use crate::dll::{DllCanUnloadNow, DllGetClassObject};
use crate::picture::{Picture, nv12_len};
use crate::wire;

const FIRST_VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// Media Foundation started, and one test at a time: what is in use of the
/// DLL is counted.
fn alone() -> MutexGuard<'static, ()> {
    static START: Once = Once::new();
    static ONE: Mutex<()> = Mutex::new(());
    // SAFETY: no pointers.
    START.call_once(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap() });
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The source of a camera the server gave `key`, if it gave one.
fn source(key: Option<&str>) -> IMFMediaSource {
    let activate: IMFActivate = ComObject::new(Activate::new().unwrap()).into_interface();
    // SAFETY: a live interface; the text outlives the call.
    unsafe {
        if let Some(key) = key {
            activate
                .SetString(&GUID::from_u128(wire::KEY), &HSTRING::from(key))
                .unwrap();
        }
        activate.ActivateObject().unwrap()
    }
}

/// A key of the test's own.
fn key(own: u8) -> String {
    wire::key(&[own; 48])
}

/// The pipe of `key`'s camera, once who reads it has opened it and said the
/// secret, or as it is made.
fn serve(key: &str) -> impl FnOnce() -> File + Send + use<> {
    let door = wire::door(key).unwrap();
    // SAFETY: a name that outlives the call; the handle is the file's.
    let pipe = unsafe {
        let made = CreateNamedPipeW(
            &HSTRING::from(&door.pipe),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE,
            4,
            1 << 16,
            1 << 10,
            0,
            None,
        );
        assert!(!made.is_invalid(), "{}", std::io::Error::last_os_error());
        File::from_raw_handle(made.0)
    };
    move || {
        // One already connected is an error that says so.
        // SAFETY: the open file's handle.
        let _ = unsafe { ConnectNamedPipe(HANDLE(pipe.as_raw_handle()), None) };
        let mut said = [0; wire::SECRET];
        if (&pipe).read_exact(&mut said).is_ok() {
            assert_eq!(said, door.secret);
        }
        pipe
    }
}

/// A picture of one colour, as the server sends it.
fn plain(width: usize, height: usize, [y, u, v]: [u8; 3]) -> Vec<u8> {
    let mut data = vec![y; width * height];
    data.extend([u, v].repeat(width * height / 4));
    data
}

fn reader(source: &IMFMediaSource) -> IMFSourceReader {
    // SAFETY: a live interface.
    unsafe { MFCreateSourceReaderFromMediaSource(source, None).unwrap() }
}

/// The next sample's bytes.
fn next(reader: &IMFSourceReader) -> Vec<u8> {
    for _ in 0..20 {
        let mut sample = None;
        let mut flags = 0;
        // SAFETY: the places outlive the calls; the buffer is read while
        // locked, as long as it says it is.
        unsafe {
            reader
                .ReadSample(
                    FIRST_VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    None,
                    Some(&mut sample),
                )
                .unwrap();
            assert_eq!(flags & MF_SOURCE_READERF_ERROR.0 as u32, 0);
            let Some(sample) = sample else { continue };
            assert_eq!(sample.GetSampleDuration().unwrap(), 333_333);
            let buffer = sample.ConvertToContiguousBuffer().unwrap();
            let (mut at, mut len) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut at, None, Some(&mut len)).unwrap();
            let data = std::slice::from_raw_parts(at, len as usize).to_vec();
            buffer.Unlock().unwrap();
            return data;
        }
    }
    panic!("no sample came");
}

/// Read until a sample is `want`, for up to 10 seconds.
fn until(reader: &IMFSourceReader, want: &[u8]) {
    let since = Instant::now();
    let mut got = Vec::new();
    while since.elapsed() < Duration::from_secs(10) {
        got = next(reader);
        if got == want {
            return;
        }
    }
    let differs = got.iter().zip(want).position(|(a, b)| a != b);
    panic!(
        "the picture never came: {} bytes of {}, other from {differs:?}",
        got.len(),
        want.len()
    );
}

#[test]
fn com_gets_the_camera_from_the_dll_and_lets_the_dll_go() {
    let _alone = alone();
    assert_eq!(DllCanUnloadNow(), S_OK);
    let mut made = std::ptr::null_mut();
    // SAFETY: pointers that outlive the calls, and interfaces COM gave.
    unsafe {
        let other = GUID::from_u128(1);
        assert_eq!(
            DllGetClassObject(&other, &IClassFactory::IID, &mut made),
            CLASS_E_CLASSNOTAVAILABLE
        );
        let class = GUID::from_u128(wire::CLASS);
        DllGetClassObject(&class, &IClassFactory::IID, &mut made)
            .ok()
            .unwrap();
        let factory = IClassFactory::from_raw(made);
        let activate: IMFActivate = factory.CreateInstance(None).unwrap();
        // What the service sets on it is on the source, but for the key.
        activate.SetUINT32(&GUID::from_u128(7), 77).unwrap();
        let secret = GUID::from_u128(wire::KEY);
        activate.SetString(&secret, &HSTRING::from(key(4))).unwrap();
        assert_eq!(activate.GetCount().unwrap(), 2);
        let source: IMFMediaSourceEx = activate.ActivateObject().unwrap();
        let again: IMFMediaSourceEx = activate.ActivateObject().unwrap();
        assert_eq!(source, again);
        let attributes = source.GetSourceAttributes().unwrap();
        assert_eq!(attributes.GetUINT32(&GUID::from_u128(7)).unwrap(), 77);
        assert!(attributes.GetStringLength(&secret).is_err());
        let stream = source.GetStreamAttributes(0).unwrap();
        assert_eq!(
            stream
                .GetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED)
                .unwrap(),
            1
        );
        assert!(source.GetStreamAttributes(1).is_err());
        assert_eq!(DllCanUnloadNow(), S_FALSE);
        // One shut down by itself is not given again.
        source.Shutdown().unwrap();
        let next: IMFMediaSourceEx = activate.ActivateObject().unwrap();
        assert_ne!(source, next);
        assert!(next.GetCharacteristics().is_ok());
        activate.ShutdownObject().unwrap();
        assert!(next.GetCharacteristics().is_err());
        assert_eq!(
            source.GetCharacteristics().unwrap_err().code(),
            MF_E_SHUTDOWN
        );
    }
    assert_eq!(DllCanUnloadNow(), S_OK);
}

#[test]
fn a_program_gets_the_phones_pictures_in_each_type() {
    let _alone = alone();
    let key = key(1);
    let colour = [180, 90, 160];
    let connect = serve(&key);
    let door = wire::door(&key).unwrap();
    let own = key.clone();
    let (done, ended) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let mut connect = Some(connect);
        while ended.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty) {
            let mut pipe = match connect.take() {
                Some(connect) => connect(),
                None => serve(&own)(),
            };
            let picture = plain(1280, 720, colour);
            let _ = pipe.write_all(&wire::hello(1280, 720).unwrap());
            while pipe.write_all(&picture).is_ok() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    });
    // Opened again for each, as a program does that changes its mind.
    for at in 0..4 {
        let source = source(Some(&key));
        let reader = reader(&source);
        // SAFETY: live interfaces; the reader may have shut the source down.
        let (size, kind) = unsafe {
            assert!(reader.GetNativeMediaType(FIRST_VIDEO, 4).is_err());
            let offered = reader.GetNativeMediaType(FIRST_VIDEO, at).unwrap();
            reader
                .SetCurrentMediaType(FIRST_VIDEO, None, &offered)
                .unwrap();
            (
                offered.GetUINT64(&MF_MT_FRAME_SIZE).unwrap(),
                offered.GetGUID(&MF_MT_SUBTYPE).unwrap(),
            )
        };
        let (width, height) = ((size >> 32) as usize, size as u32 as usize);
        let want = if kind == MFVideoFormat_NV12 {
            plain(width, height, colour)
        } else {
            [colour[0], colour[1], colour[0], colour[2]].repeat(width * height / 2)
        };
        until(&reader, &want);
        drop(reader);
        let _ = unsafe { source.Shutdown() };
    }
    done.send(()).unwrap();
    // Lets a server that waits for one more reader go.
    let _ = File::open(door.pipe);
    server.join().unwrap();
}

#[test]
fn it_is_black_without_a_phone_and_shows_the_next_one() {
    let _alone = alone();
    let key = key(2);
    let source = source(Some(&key));
    let reader = reader(&source);
    let black = Picture::black(1280, 720).nv12().to_vec();
    assert_eq!(next(&reader), black);
    for colour in [[200, 100, 100], [60, 140, 120]] {
        let connect = serve(&key);
        let server = std::thread::spawn(move || {
            let mut pipe = connect();
            pipe.write_all(&wire::hello(1280, 720).unwrap()).unwrap();
            pipe.write_all(&plain(1280, 720, colour)).unwrap();
            pipe
        });
        // The one picture sent, again and again.
        until(&reader, &plain(1280, 720, colour));
        assert_eq!(next(&reader), plain(1280, 720, colour));
        drop(server.join().unwrap());
        until(&reader, &black);
    }
    drop(reader);
    // SAFETY: a live interface.
    let _ = unsafe { source.Shutdown() };
}

/// A camera of this class that another account had Windows make.
#[test]
fn it_is_black_for_a_camera_the_server_did_not_make() {
    let _alone = alone();
    let _theirs = serve(&key(5));
    let source = source(None);
    let reader = reader(&source);
    let black = Picture::black(1280, 720).nv12().to_vec();
    for _ in 0..3 {
        assert_eq!(next(&reader), black);
    }
    drop(reader);
    // SAFETY: a live interface.
    let _ = unsafe { source.Shutdown() };
}

/// Whoever serves the pipe need not be the server: one that takes the
/// secret from nobody leaves the camera saying it, and the program that
/// has the camera open must still be able to close it.
#[test]
fn a_pipe_that_is_never_read_does_not_hold_the_camera() {
    let _alone = alone();
    let key = key(6);
    let door = wire::door(&key).unwrap();
    // SAFETY: a name that outlives the call; the handle is the file's. No
    // room for what is written: a write waits for its reader.
    let _never_read = unsafe {
        let made = CreateNamedPipeW(
            &HSTRING::from(&door.pipe),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE,
            4,
            0,
            0,
            0,
            None,
        );
        assert!(!made.is_invalid(), "{}", std::io::Error::last_os_error());
        File::from_raw_handle(made.0)
    };
    let link = crate::link::Link::open(wire::door(&key)).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let (done, closed) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(link);
        done.send(()).unwrap();
    });
    closed
        .recv_timeout(Duration::from_secs(5))
        .expect("the link closes");
}

#[test]
fn a_phone_that_turns_is_never_black_between() {
    let _alone = alone();
    let key = key(3);
    let (flat, upright) = ([200, 100, 100], [60, 140, 120]);
    let connect = serve(&key);
    let own = key.clone();
    let server = std::thread::spawn(move || {
        let mut pipe = connect();
        pipe.write_all(&wire::hello(1280, 720).unwrap()).unwrap();
        pipe.write_all(&plain(1280, 720, flat)).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        drop(pipe);
        let mut pipe = serve(&own)();
        pipe.write_all(&wire::hello(720, 1280).unwrap()).unwrap();
        pipe.write_all(&plain(720, 1280, upright)).unwrap();
        pipe
    });
    let source = source(Some(&key));
    let reader = reader(&source);
    let turned = Picture::new(720, 1280, plain(720, 1280, upright)).unwrap();
    let turned = turned.fitted(1280, 720).nv12().to_vec();
    until(&reader, &plain(1280, 720, flat));
    loop {
        let now = next(&reader);
        if now == turned {
            break;
        }
        assert!(now == plain(1280, 720, flat), "the last picture stands");
    }
    drop(reader);
    drop(server.join().unwrap());
    // SAFETY: a live interface.
    let _ = unsafe { source.Shutdown() };
}

#[test]
fn its_events_come_as_media_foundation_asks() -> Result<()> {
    let _alone = alone();
    let source = source(None);
    let wait = MF_EVENT_FLAG_NONE;
    let nothing = PROPVARIANT::default();
    // SAFETY: live interfaces, and pointers that outlive the calls.
    unsafe {
        let kind = |event: IMFMediaEvent| event.GetType().map(|t| MF_EVENT_TYPE(t as i32));
        let presentation = source.CreatePresentationDescriptor()?;
        source.Start(&presentation, std::ptr::null(), &nothing)?;
        let new = source.GetEvent(wait)?;
        assert_eq!(new.GetType()?, MENewStream.0 as u32);
        let stream: IMFMediaStream2 = IUnknown::try_from(&new.GetValue()?)?.cast()?;
        assert_eq!(kind(source.GetEvent(wait)?)?, MESourceStarted);
        assert_eq!(kind(stream.GetEvent(wait)?)?, MEStreamStarted);
        assert_eq!(stream.GetStreamState()?, MF_STREAM_STATE_RUNNING);
        assert_eq!(stream.GetMediaSource()?, source);

        let token: IUnknown = MFCreateSample()?.cast()?;
        stream.RequestSample(&token)?;
        let given = stream.GetEvent(wait)?;
        assert_eq!(given.GetType()?, MEMediaSample.0 as u32);
        let sample: IMFSample = IUnknown::try_from(&given.GetValue()?)?.cast()?;
        assert_eq!(
            sample.GetUnknown::<IUnknown>(&MFSampleExtension_Token)?,
            token
        );
        assert_eq!(sample.GetTotalLength()? as usize, nv12_len(1280, 720));

        assert_eq!(
            source.Pause().unwrap_err().code(),
            MF_E_INVALID_STATE_TRANSITION
        );
        source.Stop()?;
        assert_eq!(kind(source.GetEvent(wait)?)?, MESourceStopped);
        assert_eq!(kind(stream.GetEvent(wait)?)?, MEStreamStopped);
        assert_eq!(
            stream.RequestSample(None).unwrap_err().code(),
            MF_E_MEDIA_SOURCE_WRONGSTATE
        );

        // A type the camera has not: refused, and never said to have started.
        let mut chosen = Default::default();
        let mut descriptor = None;
        presentation.GetStreamDescriptorByIndex(0, &mut chosen, &mut descriptor)?;
        let types = descriptor.unwrap().GetMediaTypeHandler()?;
        let (good, bad) = (types.GetCurrentMediaType()?, MFCreateMediaType()?);
        good.CopyAllItems(&bad)?;
        good.SetUINT64(&MF_MT_FRAME_SIZE, (640 << 32) | 480)?;
        let refused = source.Start(&presentation, std::ptr::null(), &nothing);
        assert_eq!(refused.unwrap_err().code(), MF_E_INVALIDMEDIATYPE);
        bad.CopyAllItems(&good)?;
        assert_eq!(kind(source.GetEvent(wait)?)?, MEUpdatedStream);
        assert_eq!(
            source.GetEvent(MF_EVENT_FLAG_NO_WAIT).unwrap_err().code(),
            MF_E_NO_EVENTS_AVAILABLE
        );

        source.Start(&presentation, std::ptr::null(), &nothing)?;
        assert_eq!(kind(source.GetEvent(wait)?)?, MEUpdatedStream);
        // Shut down with a picture asked for: nothing hangs.
        stream.RequestSample(None)?;
        source.Shutdown()?;
        assert_eq!(source.Shutdown().unwrap_err().code(), MF_E_SHUTDOWN);
        assert_eq!(
            stream.RequestSample(None).unwrap_err().code(),
            MF_E_SHUTDOWN
        );
        assert!(stream.GetMediaSource().is_err());
    }
    Ok(())
}

/// Live, while the server's `a_camera_of_one_colour_for_a_while` runs
/// (`packaging/windows/camera-test.ps1`): a program finds the camera in
/// Windows' list and gets its picture, through Windows' camera service.
#[test]
#[ignore = "opens a camera of this PC"]
fn a_program_finds_the_camera_in_windows_own_list() {
    let _alone = alone();
    let want = plain(1280, 720, [180, 90, 160]);
    let since = Instant::now();
    loop {
        if let Some(camera) = listed("Pocketdesk camera (test)") {
            // SAFETY: a live interface.
            let source: IMFMediaSource = unsafe { camera.ActivateObject().unwrap() };
            let reader = reader(&source);
            // SAFETY: live interfaces.
            unsafe {
                let first = reader.GetNativeMediaType(FIRST_VIDEO, 0).unwrap();
                assert_eq!(first.GetGUID(&MF_MT_SUBTYPE).unwrap(), MFVideoFormat_NV12);
                assert_eq!(
                    first.GetUINT64(&MF_MT_FRAME_SIZE).unwrap(),
                    (1280 << 32) | 720
                );
                reader
                    .SetCurrentMediaType(FIRST_VIDEO, None, &first)
                    .unwrap();
            }
            until(&reader, &want);
            return;
        }
        assert!(since.elapsed() < Duration::from_secs(30), "not in the list");
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The camera in Windows' list whose name starts with `name`.
fn listed(name: &str) -> Option<IMFActivate> {
    let mut asked = None;
    let (mut found, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: the places outlive the calls; the array is as long as said,
    // each of its entries taken once.
    unsafe {
        MFCreateAttributes(&mut asked, 1).unwrap();
        let asked = asked.unwrap();
        asked
            .SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
            .unwrap();
        MFEnumDeviceSources(&asked, &mut found, &mut count).unwrap();
        let mut ours = None;
        for at in 0..count as usize {
            let Some(camera) = found.add(at).read() else {
                continue;
            };
            let mut text = [0; 256];
            let _ = camera.GetString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut text, None);
            let end = text.iter().position(|unit| *unit == 0).unwrap_or(0);
            let called = String::from_utf16_lossy(&text[..end]);
            println!("{called}");
            if called.starts_with(name) {
                ours = Some(camera);
            }
        }
        windows::Win32::System::Com::CoTaskMemFree(Some(found.cast_const().cast()));
        ours
    }
}
