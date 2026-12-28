//! Whether a phone can be this computer's camera, and why not (F6): on
//! Linux through PipeWire; on Windows 11 through a virtual camera, whose
//! DLL setup.exe registers. The server and the desktop app ask the same.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What the server and that DLL agree on: the class, the key and the pipe.
#[path = "../../../camera/src/wire.rs"]
pub mod wire;

/// The first build of Windows 11, which has virtual cameras.
#[cfg_attr(not(windows), allow(dead_code))]
const WINDOWS_11: u32 = 22000;

/// How long a "no" stands before it is looked at again.
const AGAIN: Duration = Duration::from_secs(5);

/// `Ok` where a phone can be a camera, or why it cannot, for the owner. A
/// "no" is looked at again: setup.exe may come while a copy from the zip
/// runs.
pub fn can_be_here() -> Result<(), &'static str> {
    static HERE: Mutex<Option<(Instant, Result<(), &'static str>)>> = Mutex::new(None);
    let mut here = HERE.lock().unwrap_or_else(|e| e.into_inner());
    match *here {
        Some((_, Ok(()))) => Ok(()),
        Some((at, no)) if at.elapsed() < AGAIN => no,
        _ => {
            let ffmpeg = || crate::streaming::ffmpeg_flags::is_here("ffmpeg");
            here.insert((Instant::now(), look().and_then(|()| decoder(ffmpeg()))))
                .1
        }
    }
}

/// The phone's pictures come as H.264, which the `ffmpeg` program decodes:
/// said before a phone's owner is asked, not after they agreed.
fn decoder(ffmpeg: bool) -> Result<(), &'static str> {
    if ffmpeg {
        Ok(())
    } else {
        Err("The phone's camera needs FFmpeg. Install it, then start Pocketdesk again.")
    }
}

#[cfg(target_os = "linux")]
fn look() -> Result<(), &'static str> {
    Ok(())
}

#[cfg(windows)]
fn look() -> Result<(), &'static str> {
    let build = machine_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    );
    let dll = machine_string(
        &format!(r"SOFTWARE\Classes\CLSID\{}\InprocServer32", wire::CLSID),
        "",
    );
    // What the PC is, not what this program was built for.
    let processor = machine_string(
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        "PROCESSOR_ARCHITECTURE",
    );
    judge(
        build.and_then(|b| b.parse().ok()),
        processor.is_some_and(|p| p.eq_ignore_ascii_case("ARM64")),
        dll.is_some_and(|dll| std::path::Path::new(&dll).is_file()),
    )
}

#[cfg(not(any(target_os = "linux", windows)))]
fn look() -> Result<(), &'static str> {
    Err("A phone can be this computer's camera on Linux and Windows 11 only.")
}

/// Windows of this `build`, on an ARM processor or not, with the camera's
/// DLL registered or not. On ARM the camera service is an ARM program, which
/// cannot load a DLL for Intel and AMD.
#[cfg_attr(not(windows), allow(dead_code))]
fn judge(build: Option<u32>, arm: bool, registered: bool) -> Result<(), &'static str> {
    if build.is_none_or(|build| build < WINDOWS_11) {
        Err("On Windows a phone can be the camera from Windows 11 on; this PC has an older one.")
    } else if arm {
        Err("A phone cannot be the camera of a Windows PC with an ARM processor yet.")
    } else if !registered {
        Err("The camera comes with Pocketdesk's setup.exe; this copy runs without it (the zip).")
    } else {
        Ok(())
    }
}

/// The string `name` of `HKLM\<key>`; its default value for "".
#[cfg(windows)]
fn machine_string(key: &str, name: &str) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;
    let mut text = [0u16; 1024];
    let mut bytes = std::mem::size_of_val(&text) as u32;
    // SAFETY: the names and the buffer outlive the call, which is told the
    // buffer's size.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .ok()
    .ok()?;
    let end = text.iter().position(|unit| *unit == 0)?;
    Some(String::from_utf16_lossy(&text[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pc_without_the_camera_says_what_it_lacks() {
        assert_eq!(judge(Some(22000), false, true), Ok(()));
        assert_eq!(judge(Some(26200), false, true), Ok(()));
        for (build, arm, registered, says) in [
            (Some(19045), false, true, "Windows 11"),
            (None, false, true, "Windows 11"),
            (Some(26100), true, true, "ARM"),
            (Some(26100), false, false, "setup.exe"),
        ] {
            assert!(judge(build, arm, registered).unwrap_err().contains(says));
        }
        #[cfg(target_os = "linux")]
        assert_eq!(look(), Ok(()));
        assert_eq!(decoder(true), Ok(()));
        assert!(decoder(false).unwrap_err().contains("FFmpeg"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_says_its_build() {
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let build = machine_string(key, "CurrentBuildNumber").unwrap();
        assert!(build.parse::<u32>().unwrap() > 7000, "{build}");
        assert_eq!(machine_string(key, "No such value"), None);
    }
}
