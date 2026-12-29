//! The brightness of the screens on Windows: a laptop's own through WMI,
//! which its settings use, and another monitor's through the calls that ask
//! the monitor itself (DDC/CI).

use std::collections::HashMap;

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DestroyPhysicalMonitors,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, GetMonitorBrightness,
    GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig, SetMonitorBrightness,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Graphics::Gdi::HMONITOR;

use super::{Screen, percent, value};

const NOT_THERE: &str = "that screen is not there any more";

/// The screens that can be changed, and how bright they are.
pub(super) async fn screens() -> Result<Vec<Screen>, String> {
    tokio::task::spawn_blocking(|| {
        let mut late = None;
        let panels = wmi::panels().unwrap_or_else(|e| {
            if wmi::is_late(&e) {
                late = Some("Windows did not say in time which screens it has");
            }
            // Else as on every desktop PC.
            tracing::debug!("No screen of its own to change: {e}");
            Vec::new()
        });
        let mut all: Vec<Screen> = panels
            .into_iter()
            .map(|(name, percent)| Screen {
                id: format!("panel:{name}"),
                name: String::new(),
                built_in: true,
                percent,
            })
            .collect();
        let names = names();
        each_monitor(|id, device, control| {
            let (least, now, most) = control.read()?;
            all.push(Screen {
                id: format!("ddc:{id}"),
                name: names.get(device).cloned().unwrap_or_default(),
                built_in: false,
                percent: percent(now, least, most),
            });
            None::<()>
        });
        match late {
            Some(why) if all.is_empty() => Err(why.to_string()),
            _ => Ok(all),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(super) async fn set(id: &str, percent: u8) -> Result<(), String> {
    let id = id.to_string();
    let done = tokio::task::spawn_blocking(move || match id.split_once(':') {
        Some(("panel", name)) => match wmi::set(name, percent) {
            Ok(true) => Ok(()),
            Ok(false) => Err(NOT_THERE.to_string()),
            Err(e) => Err(e.message()),
        },
        Some(("ddc", which)) => each_monitor(|id, _, control| {
            (id == which).then(|| {
                let (least, _, most) = control.read().ok_or("the monitor did not answer")?;
                if control.write(value(percent, least, most)) {
                    Ok(())
                } else {
                    Err("the monitor did not take it".to_string())
                }
            })
        })
        .unwrap_or_else(|| Err(NOT_THERE.to_string())),
        _ => Err(NOT_THERE.to_string()),
    });
    done.await.unwrap_or_else(|e| Err(e.to_string()))
}

/// One monitor, for as long as Windows lends it.
struct Control<'a>(&'a PHYSICAL_MONITOR);

impl Control<'_> {
    /// (least, now, most), of one that says.
    fn read(&self) -> Option<(u32, u32, u32)> {
        let handle = self.0.hPhysicalMonitor;
        let (mut least, mut now, mut most) = (0, 0, 0);
        // SAFETY: a monitor lent by Windows until it is given back, and
        // three out values on this stack.
        let read = unsafe { GetMonitorBrightness(handle, &mut least, &mut now, &mut most) };
        (read != 0 && most > least).then_some((least, now, most))
    }

    fn write(&self, to: u32) -> bool {
        // SAFETY: as in `read`.
        unsafe { SetMonitorBrightness(self.0.hPhysicalMonitor, to) != 0 }
    }
}

/// Call `look` with each monitor's id, its display's device name (as
/// `\\.\DISPLAY1`) and the monitor, until it returns something.
fn each_monitor<T>(mut look: impl FnMut(&str, &str, Control<'_>) -> Option<T>) -> Option<T> {
    for (display, info) in crate::windows_desktop::monitor_handles() {
        let monitors = lent(display);
        let found = monitors.iter().enumerate().find_map(|(at, monitor)| {
            // Several show one picture when the display is duplicated.
            look(&format!("{}/{at}", info.name), &info.name, Control(monitor))
        });
        // SAFETY: those Windows lent above, given back once.
        let _ = unsafe { DestroyPhysicalMonitors(&monitors) };
        if found.is_some() {
            return found;
        }
    }
    None
}

fn lent(display: HMONITOR) -> Vec<PHYSICAL_MONITOR> {
    let mut count = 0;
    // SAFETY: a display Windows just listed, and an out value here.
    if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(display, &mut count) }.is_err() {
        return Vec::new();
    }
    let mut all = vec![PHYSICAL_MONITOR::default(); count as usize];
    // SAFETY: as many as Windows said there are.
    if count == 0 || unsafe { GetPhysicalMonitorsFromHMONITOR(display, &mut all) }.is_err() {
        return Vec::new();
    }
    all
}

fn text(wide: &[u16]) -> String {
    let len = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..len]).trim().to_string()
}

/// The monitors' own names by their display's device name.
fn names() -> HashMap<String, String> {
    let (mut paths, mut modes) = (0, 0);
    // SAFETY: two out values on this stack.
    let sized =
        unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) };
    if sized != ERROR_SUCCESS {
        return HashMap::new();
    }
    let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    // SAFETY: both have room for as many as their counts say.
    let read = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path.as_mut_ptr(),
            &mut modes,
            mode.as_mut_ptr(),
            None,
        )
    };
    if read != ERROR_SUCCESS {
        return HashMap::new();
    }
    path.truncate(paths as usize);
    let mut all: HashMap<String, String> = HashMap::new();
    for path in path {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        // SAFETY: each header is the first field of a struct of the size and
        // kind it says.
        let read = unsafe {
            DisplayConfigGetDeviceInfo((&raw mut source).cast()) == 0
                && DisplayConfigGetDeviceInfo((&raw mut target).cast()) == 0
        };
        let name = text(&target.monitorFriendlyDeviceName);
        if read && !name.is_empty() {
            // Of a duplicated display the names together.
            all.entry(text(&source.viewGdiDeviceName))
                .and_modify(|all| *all = format!("{all}, {name}"))
                .or_insert(name);
        }
    }
    all
}

/// A laptop's own screen, as `root\wmi` has it.
mod wmi {
    use windows::Win32::Foundation::{E_FAIL, E_UNEXPECTED, ERROR_TIMEOUT};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
    };
    use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
    use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VT_I4, VT_UI1};
    use windows::Win32::System::Wmi::{
        IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
        WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_S_TIMEDOUT, WbemLocator,
    };
    use windows::core::{BSTR, HRESULT, HSTRING, Result};

    /// How long Windows may take for one answer.
    const WAIT_MS: i32 = 3_000;

    const LATE: HRESULT = HRESULT::from_win32(ERROR_TIMEOUT.0);

    /// Whether `e` is that Windows took too long.
    pub(super) fn is_late(e: &windows::core::Error) -> bool {
        e.code() == LATE
    }

    /// Windows' own management data under `namespace`.
    fn service(namespace: &str) -> Result<IWbemServices> {
        // SAFETY: plain COM calls; each out object is kept by its wrapper.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let (of, none) = (BSTR::from(namespace), BSTR::new());
            let service = locator.ConnectServer(&of, &none, &none, &none, 0, &none, None)?;
            CoSetProxyBlanket(
                &service,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            Ok(service)
        }
    }

    fn all(service: &IWbemServices, query: &str) -> Result<Vec<IWbemClassObject>> {
        let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
        let mut found = Vec::new();
        // SAFETY: `one` has room for the one object asked for at a time.
        unsafe {
            let rows = service.ExecQuery(&"WQL".into(), &query.into(), flags, None)?;
            loop {
                let (mut one, mut count) = ([None], 0);
                let said = rows.Next(WAIT_MS, &mut one, &mut count);
                said.ok()?;
                match one {
                    [Some(object)] if count == 1 => found.push(object),
                    _ if said.0 == WBEM_S_TIMEDOUT.0 => return Err(LATE.into()),
                    _ => return Ok(found),
                }
            }
        }
    }

    fn get(object: &IWbemClassObject, name: &str) -> Result<VARIANT> {
        let mut value = VARIANT::default();
        // SAFETY: an out value on this stack, freed as it is dropped.
        unsafe { object.Get(&HSTRING::from(name), 0, &mut value, None, None)? };
        Ok(value)
    }

    fn text(object: &IWbemClassObject, name: &str) -> Result<String> {
        let value = get(object, name)?;
        // SAFETY: the field its kind names, read while `value` lives.
        unsafe {
            let said = &value.Anonymous.Anonymous;
            if said.vt == VT_BSTR {
                return Ok(said.Anonymous.bstrVal.to_string());
            }
        }
        Err(E_UNEXPECTED.into())
    }

    /// A number, which comes as a byte or as four.
    fn number(object: &IWbemClassObject, name: &str) -> Result<u32> {
        let value = get(object, name)?;
        // SAFETY: as in `text`.
        unsafe {
            let said = &value.Anonymous.Anonymous;
            match said.vt {
                VT_UI1 => Ok(u32::from(said.Anonymous.bVal)),
                VT_I4 => Ok(said.Anonymous.lVal as u32),
                _ => Err(E_UNEXPECTED.into()),
            }
        }
    }

    /// Call `method` of `object`, one of `class`, with `values`.
    fn call(
        service: &IWbemServices,
        (class, object): (&str, &str),
        method: &str,
        values: &[(&str, VARIANT)],
    ) -> Result<()> {
        let method = BSTR::from(method);
        // SAFETY: out objects on this stack, each kept by its wrapper.
        unsafe {
            let mut of = None;
            service.GetObject(&class.into(), Default::default(), None, Some(&mut of), None)?;
            let of = of.ok_or_else(windows::core::Error::empty)?;
            let mut takes = None;
            of.GetMethod(&method, 0, &mut takes, &mut None)?;
            let takes = takes.ok_or_else(windows::core::Error::empty)?;
            let takes = takes.SpawnInstance(0)?;
            for (name, value) in values {
                takes.Put(&HSTRING::from(*name), 0, value, 0)?;
            }
            let mut gives = None;
            service.ExecMethod(
                &object.into(),
                &method,
                Default::default(),
                None,
                &takes,
                Some(&mut gives),
                None,
            )?;
            // Not every method says how it went; one that does says 0 for well.
            match gives.map(|gives| number(&gives, "ReturnValue")) {
                Some(Ok(1..)) => Err(E_FAIL.into()),
                _ => Ok(()),
            }
        }
    }

    const NAMESPACE: &str = "ROOT\\WMI";

    /// Each screen's name for itself and its percent.
    pub(super) fn panels() -> Result<Vec<(String, u8)>> {
        let service = service(NAMESPACE)?;
        let query = "SELECT InstanceName, CurrentBrightness FROM WmiMonitorBrightness \
                     WHERE Active = TRUE";
        all(&service, query)?
            .iter()
            .map(|one| {
                let percent = number(one, "CurrentBrightness")?;
                Ok((text(one, "InstanceName")?, percent.min(100) as u8))
            })
            .collect()
    }

    /// Whether the screen `name` was there to set.
    pub(super) fn set(name: &str, percent: u8) -> Result<bool> {
        const CLASS: &str = "WmiMonitorBrightnessMethods";
        let service = service(NAMESPACE)?;
        let query = format!("SELECT * FROM {CLASS} WHERE Active = TRUE");
        for one in all(&service, &query)? {
            if text(&one, "InstanceName")? == name {
                // At once: seconds to take over it.
                let values = [
                    ("Timeout", VARIANT::from(0i32)),
                    ("Brightness", VARIANT::from(percent)),
                ];
                let path = text(&one, "__PATH")?;
                call(&service, (CLASS, &path), "WmiSetBrightness", &values)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// What the screens are read with, on something every Windows has.
        #[test]
        fn windows_own_data_is_read() {
            let service = service("ROOT\\CIMV2").unwrap();
            let rows = all(&service, "SELECT Name, ProcessId FROM Win32_Process").unwrap();
            let own = std::process::id();
            let mut us = rows
                .iter()
                .filter(|row| number(row, "ProcessId").unwrap() == own);
            assert!(!text(us.next().unwrap(), "Name").unwrap().is_empty());
        }

        /// And what they are set with.
        #[test]
        fn a_method_is_called_with_its_values() {
            let service = service("ROOT\\DEFAULT").unwrap();
            // HKEY_CURRENT_USER.
            let values = |key: &str| {
                [
                    ("hDefKey", VARIANT::from(0x8000_0001u32 as i32)),
                    ("sSubKeyName", VARIANT::from(BSTR::from(key))),
                ]
            };
            let key = format!("Software\\PocketdeskTest{}", std::process::id());
            let registry = ("StdRegProv", "StdRegProv");
            call(&service, registry, "CreateKey", &values(&key)).unwrap();
            let there = windows_registry_has(&key);
            call(&service, registry, "DeleteKey", &values(&key)).unwrap();
            assert!(there);
            assert!(!windows_registry_has(&key));
        }

        fn windows_registry_has(key: &str) -> bool {
            use windows::Win32::System::Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW,
            };
            let mut open = HKEY::default();
            // SAFETY: an out key, closed when it was opened.
            unsafe {
                let key = HSTRING::from(key);
                let there = RegOpenKeyExW(HKEY_CURRENT_USER, &key, None, KEY_READ, &mut open);
                if there.is_ok() {
                    let _ = RegCloseKey(open);
                }
                there.is_ok()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On any PC, a virtual one included: nothing to change is no error.
    #[tokio::test]
    async fn a_screen_that_is_not_there_is_said_not_to_be() {
        for screen in screens().await.unwrap() {
            assert!(screen.percent <= 100);
        }
        for id in ["ddc:none/0", "other:1", ""] {
            assert_eq!(set(id, 50).await, Err(NOT_THERE.to_string()), "{id}");
        }
    }

    #[test]
    fn a_name_ends_at_its_end() {
        assert_eq!(text(&[0x44, 0x45, 0, 0x46]), "DE");
        assert_eq!(text(&[0x44, 0x45]), "DE");
    }
}
