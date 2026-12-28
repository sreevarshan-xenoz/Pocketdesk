//! The DLL's door: COM asks it for the class, and whether it may go.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows_core::{BOOL, ComObject, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

use crate::activate::Activate;
use crate::wire;

/// What is in use, objects and locks: the DLL may be unloaded at none.
static IN_USE: AtomicUsize = AtomicUsize::new(0);

/// Held by each object, so the DLL stays while one lives.
pub(crate) struct InUse(());

impl InUse {
    pub(crate) fn new() -> Self {
        IN_USE.fetch_add(1, Ordering::AcqRel);
        Self(())
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        IN_USE.fetch_sub(1, Ordering::AcqRel);
    }
}

#[implement(IClassFactory)]
struct Factory(#[allow(dead_code)] InUse);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        if iid.is_null() || object.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: not null; COM gives a place for one pointer.
        unsafe { *object = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let made: IUnknown = ComObject::new(Activate::new(wire::PIPE)?).into_interface();
        // SAFETY: both pointers were checked.
        unsafe { made.query(iid, object).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            IN_USE.fetch_add(1, Ordering::AcqRel);
        } else {
            IN_USE.fetch_sub(1, Ordering::AcqRel);
        }
        Ok(())
    }
}

/// COM asks for a class of this DLL: its one is [`wire::CLSID`].
///
/// # Safety
/// As COM calls it: `clsid` and `iid` point at a GUID, `object` at a place
/// for a pointer, or are null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || object.is_null() {
        return E_POINTER;
    }
    // SAFETY: not null, and what COM says they are.
    unsafe {
        *object = std::ptr::null_mut();
        if *clsid != GUID::from_u128(wire::CLASS) {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        IClassFactory::from(Factory(InUse::new())).query(iid, object)
    }
}

/// COM asks whether the DLL may be unloaded.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if IN_USE.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
