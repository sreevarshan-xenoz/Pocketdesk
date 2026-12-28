//! The media source: what a program that opens the camera talks to, through
//! Windows' camera service.

use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard};

use windows::Win32::Foundation::{E_INVALIDARG, E_POINTER, ERROR_SET_NOT_FOUND, S_OK};
use windows::Win32::Media::KernelStreaming::{
    IKsControl, IKsControl_Impl, KSCAMERAPROFILE_Legacy, KSIDENTIFIER,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_core::{
    BOOL, ComObject, GUID, HRESULT, IUnknown, Interface, PCWSTR, Ref, Result, implement, s, w,
};

use crate::dll::InUse;
use crate::stream::{Free, Stream, events};
use crate::wire;

#[implement(IMFMediaSourceEx, IMFGetService, IKsControl)]
pub(crate) struct Source {
    events: Free<IMFMediaEventQueue>,
    attributes: Free<IMFAttributes>,
    presentation: Free<IMFPresentationDescriptor>,
    stream: ComObject<Stream>,
    state: Mutex<State>,
    _in_use: InUse,
}

#[derive(Default)]
struct State {
    shut: bool,
    /// The stream was said to be new once.
    announced: bool,
}

impl Source {
    /// One with what the service set on the activation object, `given`,
    /// which says where its pictures are; black for good without that.
    pub(crate) fn create(given: &IMFAttributes) -> Result<IMFMediaSourceEx> {
        let stream = ComObject::new(Stream::new(door(given))?);
        // SAFETY: objects of our own; the pointers outlive the calls.
        let (events, attributes, presentation) = unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 4)?;
            let attributes = attributes.ok_or(E_POINTER)?;
            given.CopyAllItems(&attributes)?;
            // Not for the programs that ask the source what it is.
            attributes.DeleteItem(&GUID::from_u128(wire::KEY))?;
            // Asked for by some programs; the camera opens without it too.
            if let Ok(profiles) = profiles() {
                attributes.SetUnknown(&MF_DEVICEMFT_SENSORPROFILE_COLLECTION, &profiles)?;
            }
            let presentation = MFCreatePresentationDescriptor(Some(&[Some(stream.descriptor())]))?;
            presentation.SelectStream(0)?;
            (MFCreateEventQueue()?, attributes, presentation)
        };
        let source = ComObject::new(Source {
            events: Free(events),
            attributes: Free(attributes),
            presentation: Free(presentation),
            stream,
            state: Mutex::default(),
            _in_use: InUse::new(),
        });
        let made: IMFMediaSourceEx = source.to_interface();
        // Weakly: the source holds its stream.
        source
            .stream
            .belongs_to(made.cast::<IMFMediaSource>()?.downgrade()?);
        Ok(made)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn alive(&self) -> Result<()> {
        self.alive_state().map(drop)
    }

    /// The state, unless shut down.
    fn alive_state(&self) -> Result<MutexGuard<'_, State>> {
        let state = self.state();
        if state.shut {
            return Err(MF_E_SHUTDOWN.into());
        }
        Ok(state)
    }

    fn event(&self, kind: MF_EVENT_TYPE, value: &PROPVARIANT) -> Result<()> {
        // SAFETY: a live queue; the pointers outlive the call.
        unsafe {
            self.events
                .0
                .QueueEventParamVar(kind.0 as u32, &GUID::zeroed(), S_OK, value)
        }
    }

    fn shut_down(&self) {
        self.state().shut = true;
        self.stream.shut_down();
        // SAFETY: a live queue.
        let _ = unsafe { self.events.0.Shutdown() };
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.shut_down();
    }
}

/// Where the camera's pictures are, as the server set it on the camera.
fn door(given: &IMFAttributes) -> Option<wire::Door> {
    let key = GUID::from_u128(wire::KEY);
    // SAFETY: a live store; the text's place outlives the call, which is
    // told how long it is.
    let text = unsafe {
        let len = given.GetStringLength(&key).ok()?;
        let mut text = vec![0; len as usize + 1];
        given.GetString(&key, &mut text, None).ok()?;
        text.truncate(len as usize);
        text
    };
    wire::door(&String::from_utf16(&text).ok()?)
}

/// The one way this camera is used, for `MF_DEVICEMFT_SENSORPROFILE_COLLECTION`:
/// every type it has. Asked of `mfsensorgroup.dll` by name, which not every
/// Windows has (a server without Media Foundation, Wine).
fn profiles() -> Result<IUnknown> {
    type CreateCollection = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
    type CreateProfile =
        unsafe extern "system" fn(*const GUID, u32, PCWSTR, *mut *mut c_void) -> HRESULT;
    // SAFETY: a system library, never freed, and the two functions' own
    // signatures; each gives an interface of its own when it succeeds.
    unsafe {
        let library = LoadLibraryExW(w!("mfsensorgroup.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let find =
            |name| GetProcAddress(library, name).ok_or_else(windows_core::Error::from_thread);
        let create_collection: CreateCollection =
            std::mem::transmute(find(s!("MFCreateSensorProfileCollection"))?);
        let create_profile: CreateProfile = std::mem::transmute(find(s!("MFCreateSensorProfile"))?);
        let mut made = std::ptr::null_mut();
        create_collection(&mut made).ok()?;
        let collection = IMFSensorProfileCollection::from_raw(made);
        let mut made = std::ptr::null_mut();
        create_profile(&KSCAMERAPROFILE_Legacy, 0, PCWSTR::null(), &mut made).ok()?;
        let profile = IMFSensorProfile::from_raw(made);
        profile.AddProfileFilter(0, w!("((RES==;FRT<=30,1;SUT==))"))?;
        collection.AddProfile(&profile)?;
        collection.cast()
    }
}

events!(Source_Impl, |s: &Source_Impl| s.events.0.clone());

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        self.alive()?;
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }

    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        self.alive()?;
        // SAFETY: a live interface.
        unsafe { self.presentation.0.Clone() }
    }

    fn Start(
        &self,
        presentation: Ref<IMFPresentationDescriptor>,
        time_format: *const GUID,
        _from: *const PROPVARIANT,
    ) -> Result<()> {
        let presentation = presentation.ok()?;
        // SAFETY: null, or the caller's GUID.
        if !time_format.is_null() && unsafe { *time_format } != GUID::zeroed() {
            return Err(MF_E_UNSUPPORTED_TIME_FORMAT.into());
        }
        let mut state = self.alive_state()?;
        let (mut chosen, mut descriptor) = (BOOL(0), None);
        // SAFETY: the places outlive the calls.
        let now = unsafe {
            if presentation.GetStreamDescriptorCount()? != 1 {
                return Err(E_INVALIDARG.into());
            }
            presentation.GetStreamDescriptorByIndex(0, &mut chosen, &mut descriptor)?;
            MFGetSystemTime()
        };
        let now = PROPVARIANT::from(now);
        if !chosen.as_bool() {
            self.event(MESourceStarted, &now)?;
            return self.stream.stop_and_say();
        }
        let stream: IUnknown = self.stream.to_interface();
        let said = if state.announced {
            MEUpdatedStream
        } else {
            MENewStream
        };
        // SAFETY: a live queue; the pointers outlive the call.
        unsafe {
            self.events
                .0
                .QueueEventParamUnk(said.0 as u32, &GUID::zeroed(), S_OK, &stream)?
        };
        state.announced = true;
        self.stream
            .start(&descriptor.ok_or(E_INVALIDARG)?, &now, || {
                self.event(MESourceStarted, &now)
            })
    }

    fn Stop(&self) -> Result<()> {
        let _state = self.alive_state()?;
        self.stream.stop_and_say()?;
        self.event(MESourceStopped, &PROPVARIANT::default())
    }

    fn Pause(&self) -> Result<()> {
        self.alive()?;
        // A camera is live.
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }

    fn Shutdown(&self) -> Result<()> {
        self.alive()?;
        self.shut_down();
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        self.alive()?;
        Ok(self.attributes.0.clone())
    }

    fn GetStreamAttributes(&self, stream: u32) -> Result<IMFAttributes> {
        self.alive()?;
        if stream != 0 {
            return Err(MF_E_INVALIDSTREAMNUMBER.into());
        }
        Ok(self.stream.attributes())
    }

    fn SetD3DManager(&self, _manager: Ref<IUnknown>) -> Result<()> {
        // Taken, and not used: pictures are given in ordinary memory.
        self.alive()
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(
        &self,
        _service: *const GUID,
        _iid: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        if object.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: not null; the caller gives a place for one pointer.
        unsafe { *object = std::ptr::null_mut() };
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}

/// No property, method or event of a camera's (no zoom, focus or lamp): the
/// answer a driver gives to a set it does not have.
fn none_such() -> Result<()> {
    Err(ERROR_SET_NOT_FOUND.to_hresult().into())
}

impl IKsControl_Impl for Source_Impl {
    fn KsProperty(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> Result<()> {
        none_such()
    }

    fn KsMethod(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> Result<()> {
        none_such()
    }

    fn KsEvent(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> Result<()> {
        none_such()
    }
}
