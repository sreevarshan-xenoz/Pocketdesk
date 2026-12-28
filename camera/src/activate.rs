//! What Windows' camera service gets from the class: an `IMFActivate`,
//! which carries what the service sets on it and gives the media source.

use std::ffi::c_void;
use std::sync::Mutex;

use windows::Win32::Foundation::{E_NOTIMPL, E_POINTER};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFActivate_Impl, IMFAttributes, IMFAttributes_Impl, IMFMediaSourceEx,
    MF_ATTRIBUTE_TYPE, MF_ATTRIBUTES_MATCH_TYPE, MFCreateAttributes,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_core::{BOOL, GUID, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement};

use crate::dll::InUse;
use crate::source::Source;

#[implement(IMFActivate)]
pub(crate) struct Activate {
    attributes: IMFAttributes,
    /// The source given, the same one until it is shut down, here or by
    /// itself.
    source: Mutex<Option<IMFMediaSourceEx>>,
    _in_use: InUse,
}

impl Activate {
    pub(crate) fn new() -> Result<Self> {
        let mut attributes = None;
        // SAFETY: the place for the store outlives the call.
        unsafe { MFCreateAttributes(&mut attributes, 4)? };
        Ok(Self {
            attributes: attributes.ok_or(E_POINTER)?,
            source: Mutex::new(None),
            _in_use: InUse::new(),
        })
    }
}

impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        if iid.is_null() || object.is_null() {
            return Err(E_POINTER.into());
        }
        let mut held = self.source.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a live interface.
        let live = |source: &IMFMediaSourceEx| unsafe { source.GetCharacteristics() }.is_ok();
        let source = match held.take().filter(live) {
            Some(source) => source,
            None => Source::create(&self.attributes)?,
        };
        *held = Some(source.clone());
        // SAFETY: both pointers were checked.
        unsafe { source.query(iid, object).ok() }
    }

    fn ShutdownObject(&self) -> Result<()> {
        let held = self.source.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(source) = held {
            // SAFETY: a live interface. One shut down already is no error.
            let _ = unsafe { source.Shutdown() };
        }
        Ok(())
    }

    fn DetachObject(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

/// `IMFAttributes`, all of it the store's: each call goes on as it came.
macro_rules! forward {
    ($($name:ident($($arg:ident: $of:ty),*);)*) => {
        $(fn $name(&self, $($arg: $of),*) -> Result<()> {
            // SAFETY: the caller's own arguments, passed on untouched.
            unsafe {
                (Interface::vtable(&self.attributes).$name)(
                    self.attributes.as_raw(),
                    $($arg),*
                )
            }
            .ok()
        })*
    };
}

impl IMFAttributes_Impl for Activate_Impl {
    forward! {
        GetItem(key: *const GUID, value: *mut PROPVARIANT);
        GetString(key: *const GUID, value: PWSTR, size: u32, length: *mut u32);
        GetAllocatedString(key: *const GUID, value: *mut PWSTR, length: *mut u32);
        GetBlob(key: *const GUID, value: *mut u8, size: u32, length: *mut u32);
        GetAllocatedBlob(key: *const GUID, value: *mut *mut u8, length: *mut u32);
        GetUnknown(key: *const GUID, iid: *const GUID, value: *mut *mut c_void);
        SetItem(key: *const GUID, value: *const PROPVARIANT);
        DeleteItem(key: *const GUID);
        DeleteAllItems();
        SetUINT32(key: *const GUID, value: u32);
        SetUINT64(key: *const GUID, value: u64);
        SetDouble(key: *const GUID, value: f64);
        SetGUID(key: *const GUID, value: *const GUID);
        SetBlob(key: *const GUID, value: *const u8, size: u32);
        LockStore();
        UnlockStore();
        GetItemByIndex(index: u32, key: *mut GUID, value: *mut PROPVARIANT);
    }

    fn GetItemType(&self, key: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> {
        // SAFETY: here and below, the caller's own arguments.
        unsafe { self.attributes.GetItemType(key) }
    }

    fn CompareItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<BOOL> {
        unsafe { self.attributes.CompareItem(key, value) }
    }

    fn Compare(&self, theirs: Ref<IMFAttributes>, how: MF_ATTRIBUTES_MATCH_TYPE) -> Result<BOOL> {
        unsafe { self.attributes.Compare(theirs.as_ref(), how) }
    }

    fn GetUINT32(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attributes.GetUINT32(key) }
    }

    fn GetUINT64(&self, key: *const GUID) -> Result<u64> {
        unsafe { self.attributes.GetUINT64(key) }
    }

    fn GetDouble(&self, key: *const GUID) -> Result<f64> {
        unsafe { self.attributes.GetDouble(key) }
    }

    fn GetGUID(&self, key: *const GUID) -> Result<GUID> {
        unsafe { self.attributes.GetGUID(key) }
    }

    fn GetStringLength(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attributes.GetStringLength(key) }
    }

    fn GetBlobSize(&self, key: *const GUID) -> Result<u32> {
        unsafe { self.attributes.GetBlobSize(key) }
    }

    fn SetString(&self, key: *const GUID, value: &PCWSTR) -> Result<()> {
        unsafe { self.attributes.SetString(key, *value) }
    }

    fn SetUnknown(&self, key: *const GUID, value: Ref<IUnknown>) -> Result<()> {
        unsafe { self.attributes.SetUnknown(key, value.as_ref()) }
    }

    fn GetCount(&self) -> Result<u32> {
        unsafe { self.attributes.GetCount() }
    }

    fn CopyAllItems(&self, to: Ref<IMFAttributes>) -> Result<()> {
        unsafe { self.attributes.CopyAllItems(to.as_ref()) }
    }
}
