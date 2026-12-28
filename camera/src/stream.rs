//! The camera's one stream: a program asks for a picture and gets the next
//! that comes from the phone, or the last again when none does.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{E_FAIL, E_POINTER, S_OK};
use windows::Win32::Media::KernelStreaming::PINNAME_VIDEO_CAPTURE;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_core::{GUID, HRESULT, IUnknown, Interface, Ref, Result, Weak, implement};

use crate::dll::InUse;
use crate::link::Link;
use crate::picture::{Picture, nv12_to_yuy2};
use crate::wire::Door;

/// The sizes offered, the first the one a program gets if it does not say.
pub(crate) const SIZES: [(u32, u32); 2] = [(1280, 720), (1920, 1080)];

/// Pictures a second, as the types say: the most a phone is asked for.
pub(crate) const FPS: u32 = 30;

/// A picture's time, in Media Foundation's 100 ns.
const TICKS: i64 = 10_000_000 / FPS as i64;

/// How long a program waits for a new picture before it gets the last one
/// again: a phone that sends 15 a second never makes it wait this long.
const AGAIN: Duration = Duration::from_millis(100);

/// A Media Foundation object used from more than one thread. They are
/// free-threaded, which the `windows` crate does not say of them.
#[derive(Clone)]
pub(crate) struct Free<T>(pub(crate) T);
// SAFETY: only the event queues, attribute stores, descriptors and tokens of
// Media Foundation go in here; its objects may be called from any thread.
unsafe impl<T: Interface> Send for Free<T> {}
// SAFETY: as above.
unsafe impl<T: Interface> Sync for Free<T> {}

/// What a program takes: its size, and NV12 or YUY2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Format {
    width: u32,
    height: u32,
    kind: GUID,
}

impl Format {
    fn of(taken: &IMFMediaType) -> Result<Self> {
        // SAFETY: a live interface.
        let (size, kind) = unsafe {
            (
                taken.GetUINT64(&MF_MT_FRAME_SIZE)?,
                taken.GetGUID(&MF_MT_SUBTYPE)?,
            )
        };
        let (width, height) = ((size >> 32) as u32, size as u32);
        if !SIZES.contains(&(width, height))
            || ![MFVideoFormat_NV12, MFVideoFormat_YUY2].contains(&kind)
        {
            return Err(MF_E_INVALIDMEDIATYPE.into());
        }
        Ok(Self {
            width,
            height,
            kind,
        })
    }

    fn media_type(self) -> Result<IMFMediaType> {
        let two = |high: u32, low: u32| (u64::from(high) << 32) | u64::from(low);
        let (row, all) = if self.kind == MFVideoFormat_YUY2 {
            (self.width * 2, self.width * self.height * 2)
        } else {
            (self.width, self.width * self.height * 3 / 2)
        };
        // SAFETY: plain values set on a store of our own.
        unsafe {
            let made = MFCreateMediaType()?;
            made.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            made.SetGUID(&MF_MT_SUBTYPE, &self.kind)?;
            made.SetUINT64(&MF_MT_FRAME_SIZE, two(self.width, self.height))?;
            made.SetUINT64(&MF_MT_FRAME_RATE, two(FPS, 1))?;
            made.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, two(1, 1))?;
            made.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            made.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            made.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
            made.SetUINT32(&MF_MT_DEFAULT_STRIDE, row)?;
            made.SetUINT32(&MF_MT_SAMPLE_SIZE, all)?;
            made.SetUINT32(&MF_MT_AVG_BITRATE, all * 8 * FPS)?;
            Ok(made)
        }
    }
}

/// What the stream and its thread share.
struct Work {
    events: Free<IMFMediaEventQueue>,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    running: bool,
    shut: bool,
    /// The pictures asked for, each with what the program wants back on it.
    asked: VecDeque<Option<Free<IUnknown>>>,
}

impl Work {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn event(&self, kind: MF_EVENT_TYPE, status: HRESULT, value: &PROPVARIANT) -> Result<()> {
        // SAFETY: a live queue; the pointers outlive the call.
        unsafe {
            self.events
                .0
                .QueueEventParamVar(kind.0 as u32, &GUID::zeroed(), status, value)
        }
    }

    /// Give a picture for each asked for, until stopped.
    fn give(&self, link: &Link, format: Format) {
        let (width, height) = (format.width as usize, format.height as usize);
        let mut seen = 0;
        let mut made: Option<Picture> = None;
        loop {
            let token = {
                let mut state = self
                    .changed
                    .wait_while(self.state(), |s| s.running && s.asked.is_empty())
                    .unwrap_or_else(|e| e.into_inner());
                if !state.running {
                    return;
                }
                state.asked.pop_front().flatten()
            };
            let (picture, count) = link.newest(seen, AGAIN);
            if count != seen {
                seen = count;
                made = picture.map(|p| p.fitted(width, height));
            }
            let picture = made.get_or_insert_with(|| Picture::black(width, height));
            let given = sample(picture, format, token).and_then(|sample| {
                // SAFETY: as in `event`.
                unsafe {
                    self.events.0.QueueEventParamUnk(
                        MEMediaSample.0 as u32,
                        &GUID::zeroed(),
                        S_OK,
                        &sample,
                    )
                }
            });
            if let Err(e) = given {
                // Shut down meanwhile, or no memory: the program is told.
                let _ = self.event(MEError, e.code(), &PROPVARIANT::default());
                // And asks in vain no more.
                let mut state = self.state();
                state.running = false;
                state.asked.clear();
                return;
            }
        }
    }
}

/// `picture` as a sample in `format`, taken now.
fn sample(picture: &Picture, format: Format, token: Option<Free<IUnknown>>) -> Result<IMFSample> {
    // SAFETY: the buffer is written while locked, within what it says it is.
    unsafe {
        let buffer = MFCreate2DMediaBuffer(format.width, format.height, format.kind.data1, false)?;
        let flat: IMF2DBuffer2 = buffer.cast()?;
        let (mut top, mut pitch) = (std::ptr::null_mut(), 0);
        let (mut start, mut len) = (std::ptr::null_mut(), 0);
        flat.Lock2DSize(
            MF2DBuffer_LockFlags_Write,
            &mut top,
            &mut pitch,
            &mut start,
            &mut len,
        )?;
        let wrote = usize::try_from(pitch).is_ok_and(|pitch| {
            let before = top.offset_from(start);
            let Some(room) = usize::try_from(before)
                .ok()
                .and_then(|before| (len as usize).checked_sub(before))
            else {
                return false;
            };
            write(
                picture,
                format.kind,
                std::slice::from_raw_parts_mut(top, room),
                pitch,
            )
        });
        flat.Unlock2D()?;
        if !wrote {
            return Err(E_FAIL.into());
        }
        buffer.SetCurrentLength(flat.GetContiguousLength()?)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(MFGetSystemTime())?;
        sample.SetSampleDuration(TICKS)?;
        if let Some(token) = token {
            sample.SetUnknown(&MFSampleExtension_Token, &token.0)?;
        }
        Ok(sample)
    }
}

/// `picture` into `out`, its rows `pitch` apart; `false` when it is too
/// small for it.
fn write(picture: &Picture, kind: GUID, out: &mut [u8], pitch: usize) -> bool {
    let (width, height) = picture.size();
    let (row, rows) = if kind == MFVideoFormat_YUY2 {
        (width * 2, height)
    } else {
        (width, height * 3 / 2)
    };
    if pitch < row || out.len() < pitch * (rows - 1) + row {
        return false;
    }
    if kind == MFVideoFormat_YUY2 {
        nv12_to_yuy2(picture.nv12(), width, height, out, pitch);
    } else {
        for (to, from) in out.chunks_mut(pitch).zip(picture.nv12().chunks(width)) {
            to[..width].copy_from_slice(from);
        }
    }
    true
}

#[implement(IMFMediaStream2)]
pub(crate) struct Stream {
    work: Arc<Work>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Where the pictures are, if anywhere.
    door: Option<Door>,
    attributes: Free<IMFAttributes>,
    descriptor: Free<IMFStreamDescriptor>,
    source: Mutex<Weak<IMFMediaSource>>,
    _in_use: InUse,
}

impl Stream {
    pub(crate) fn new(door: Option<Door>) -> Result<Self> {
        let mut types = Vec::new();
        for kind in [MFVideoFormat_NV12, MFVideoFormat_YUY2] {
            for (width, height) in SIZES {
                types.push(Some(
                    Format {
                        width,
                        height,
                        kind,
                    }
                    .media_type()?,
                ));
            }
        }
        // SAFETY: plain values set on objects of our own.
        unsafe {
            let descriptor = MFCreateStreamDescriptor(0, &types)?;
            descriptor
                .GetMediaTypeHandler()?
                .SetCurrentMediaType(types[0].as_ref())?;
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 4)?;
            let attributes = attributes.ok_or(E_POINTER)?;
            for store in [&attributes, &descriptor.cast()?] {
                store.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
                store.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, 0)?;
                store.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
                store.SetUINT32(
                    &MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES,
                    MFFrameSourceTypes_Color.0 as u32,
                )?;
            }
            Ok(Self {
                work: Arc::new(Work {
                    events: Free(MFCreateEventQueue()?),
                    state: Mutex::default(),
                    changed: Condvar::new(),
                }),
                thread: Mutex::new(None),
                door,
                attributes: Free(attributes),
                descriptor: Free(descriptor),
                source: Mutex::new(Weak::new()),
                _in_use: InUse::new(),
            })
        }
    }

    pub(crate) fn belongs_to(&self, source: Weak<IMFMediaSource>) {
        *self.source.lock().unwrap_or_else(|e| e.into_inner()) = source;
    }

    pub(crate) fn attributes(&self) -> IMFAttributes {
        self.attributes.0.clone()
    }

    pub(crate) fn descriptor(&self) -> IMFStreamDescriptor {
        self.descriptor.0.clone()
    }

    /// Give pictures of the type `descriptor` holds from now, `time`. Once
    /// it can, `said` says so of the source, then the stream does; after
    /// that the first picture may come.
    pub(crate) fn start(
        &self,
        descriptor: &IMFStreamDescriptor,
        time: &PROPVARIANT,
        said: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        // SAFETY: a live interface.
        let format =
            Format::of(&unsafe { descriptor.GetMediaTypeHandler()?.GetCurrentMediaType()? })?;
        let mut thread = self.thread.lock().unwrap_or_else(|e| e.into_inner());
        self.end(&mut thread);
        let link = Link::open(self.door.clone()).map_err(|_| E_FAIL)?;
        let (go, gone) = mpsc::channel::<()>();
        let work = self.work.clone();
        *thread = Some(
            std::thread::Builder::new()
                .name("camera-stream".into())
                .spawn(move || {
                    // Nothing to give when the start failed after all.
                    if gone.recv().is_ok() {
                        work.give(&link, format);
                    }
                })
                .map_err(|_| E_FAIL)?,
        );
        let started = self
            .run()
            .and_then(|()| said())
            .and_then(|()| self.work.event(MEStreamStarted, S_OK, time));
        if started.is_ok() {
            let _ = go.send(());
        } else {
            drop(go);
            self.end(&mut thread);
        }
        started
    }

    /// Take asks from now, unless shut down.
    fn run(&self) -> Result<()> {
        let mut state = self.work.state();
        if state.shut {
            return Err(MF_E_SHUTDOWN.into());
        }
        state.running = true;
        Ok(())
    }

    /// Give none from now, those asked for forgotten; whether it gave any.
    pub(crate) fn stop(&self) -> bool {
        let mut thread = self.thread.lock().unwrap_or_else(|e| e.into_inner());
        let ran = self.end(&mut thread);
        self.work.state().asked.clear();
        ran
    }

    /// Stop, and say so.
    pub(crate) fn stop_and_say(&self) -> Result<()> {
        if self.stop() {
            self.work
                .event(MEStreamStopped, S_OK, &PROPVARIANT::default())?;
        }
        Ok(())
    }

    pub(crate) fn shut_down(&self) {
        self.work.state().shut = true;
        self.stop();
        // SAFETY: a live queue.
        let _ = unsafe { self.work.events.0.Shutdown() };
    }

    /// End the thread; whether there was one.
    fn end(&self, thread: &mut Option<JoinHandle<()>>) -> bool {
        self.work.state().running = false;
        self.work.changed.notify_all();
        thread.take().is_some_and(|thread| {
            let _ = thread.join();
            true
        })
    }

    fn alive(&self) -> Result<()> {
        if self.work.state().shut {
            return Err(MF_E_SHUTDOWN.into());
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shut_down();
    }
}

impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        self.alive()?;
        let source = self.source.lock().unwrap_or_else(|e| e.into_inner());
        source.upgrade().ok_or_else(|| MF_E_SHUTDOWN.into())
    }

    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        self.alive()?;
        Ok(self.descriptor())
    }

    fn RequestSample(&self, token: Ref<IUnknown>) -> Result<()> {
        let mut state = self.work.state();
        if state.shut {
            return Err(MF_E_SHUTDOWN.into());
        }
        if !state.running {
            return Err(MF_E_MEDIA_SOURCE_WRONGSTATE.into());
        }
        state.asked.push_back(token.cloned().map(Free));
        self.work.changed.notify_all();
        Ok(())
    }
}

impl IMFMediaStream2_Impl for Stream_Impl {
    fn SetStreamState(&self, state: MF_STREAM_STATE) -> Result<()> {
        self.alive()?;
        match state {
            MF_STREAM_STATE_RUNNING if self.work.state().running => Ok(()),
            MF_STREAM_STATE_RUNNING => {
                // SAFETY: no arguments.
                let now = unsafe { MFGetSystemTime() };
                self.start(&self.descriptor.0, &PROPVARIANT::from(now), || Ok(()))
            }
            MF_STREAM_STATE_STOPPED => self.stop_and_say(),
            _ => Err(MF_E_INVALID_STATE_TRANSITION.into()),
        }
    }

    fn GetStreamState(&self) -> Result<MF_STREAM_STATE> {
        self.alive()?;
        Ok(if self.work.state().running {
            MF_STREAM_STATE_RUNNING
        } else {
            MF_STREAM_STATE_STOPPED
        })
    }
}

/// `IMFMediaEventGenerator`, all of it the event queue's.
macro_rules! events {
    ($for:ty, $queue:expr) => {
        impl IMFMediaEventGenerator_Impl for $for {
            fn GetEvent(
                &self,
                how: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
            ) -> Result<IMFMediaEvent> {
                // It may wait: on the queue alone, with no lock held.
                // SAFETY: here and below, a live queue and the caller's
                // own arguments.
                unsafe { $queue(self).GetEvent(how.0 as u32) }
            }

            fn BeginGetEvent(
                &self,
                callback: Ref<IMFAsyncCallback>,
                state: Ref<IUnknown>,
            ) -> Result<()> {
                unsafe { $queue(self).BeginGetEvent(callback.as_ref(), state.as_ref()) }
            }

            fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
                unsafe { $queue(self).EndGetEvent(result.as_ref()) }
            }

            fn QueueEvent(
                &self,
                kind: u32,
                extended: *const GUID,
                status: HRESULT,
                value: *const PROPVARIANT,
            ) -> Result<()> {
                unsafe { $queue(self).QueueEventParamVar(kind, extended, status, value) }
            }
        }
    };
}
pub(crate) use events;

events!(Stream_Impl, |s: &Stream_Impl| s.work.events.0.clone());
