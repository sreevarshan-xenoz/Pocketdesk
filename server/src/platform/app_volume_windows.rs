//! The programs in Windows' volume mixer: the audio sessions open on every
//! output, each with its program's name, volume and mute.

use windows::Win32::Foundation::{CloseHandle, S_OK};
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, ISimpleAudioVolume, eRender,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{HSTRING, Interface, PWSTR};

use super::audio_windows::enumerator;

/// Windows' own sounds, which belong to no program.
const SYSTEM: &str = "system-sounds";

/// One session of the mixer.
pub(crate) struct Session {
    /// The program's file name in lower case, or [`SYSTEM`].
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) playing: bool,
    volume: ISimpleAudioVolume,
}

impl Session {
    /// `(volume 0..=100, muted)`.
    pub(crate) fn level(&self) -> windows::core::Result<(u32, bool)> {
        let level = unsafe { self.volume.GetMasterVolume() }?;
        let muted = unsafe { self.volume.GetMute() }?.as_bool();
        Ok(((level * 100.0).round().clamp(0.0, 100.0) as u32, muted))
    }

    pub(crate) fn set_volume(&self, percent: u32) -> windows::core::Result<()> {
        let level = percent.min(100) as f32 / 100.0;
        unsafe { self.volume.SetMasterVolume(level, std::ptr::null()) }
    }

    pub(crate) fn set_muted(&self, muted: bool) -> windows::core::Result<()> {
        unsafe { self.volume.SetMute(muted, std::ptr::null()) }
    }
}

/// Every session of every output. An output or a session that ends while it
/// is read is left out.
pub(crate) fn sessions() -> anyhow::Result<Vec<Session>> {
    let outputs = unsafe { enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }?;
    let mut all = Vec::new();
    for index in 0..unsafe { outputs.GetCount() }? {
        let found = unsafe { outputs.Item(index) }.and_then(|output| sessions_of(&output));
        match found {
            Ok(found) => all.extend(found),
            Err(e) => tracing::debug!("audio-control: an output's programs: {e}"),
        }
    }
    Ok(all)
}

fn sessions_of(output: &IMMDevice) -> windows::core::Result<Vec<Session>> {
    let manager: IAudioSessionManager2 = unsafe { output.Activate(CLSCTX_ALL, None) }?;
    let list = unsafe { manager.GetSessionEnumerator() }?;
    let count = unsafe { list.GetCount() }?;
    Ok((0..count)
        .filter_map(|index| {
            let control: IAudioSessionControl2 =
                unsafe { list.GetSession(index) }.ok()?.cast().ok()?;
            let state = unsafe { control.GetState() }.ok()?;
            if state == AudioSessionStateExpired {
                return None;
            }
            let (id, name) = if unsafe { control.IsSystemSoundsSession() } == S_OK {
                (SYSTEM.to_string(), "System sounds".to_string())
            } else {
                program(unsafe { control.GetProcessId() }.ok()?)?
            };
            Some(Session {
                id,
                name,
                playing: state == AudioSessionStateActive,
                volume: control.cast().ok()?,
            })
        })
        .collect())
}

/// The file name of the program `pid` runs, in lower case, and what to call
/// it: what its file says it is, or its file name without the ending.
fn program(pid: u32) -> Option<(String, String)> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    let named = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    };
    let _ = unsafe { CloseHandle(process) };
    named.ok()?;
    let path = String::from_utf16_lossy(&buffer[..len as usize]);
    let file = path.rsplit('\\').next().filter(|f| !f.is_empty())?;
    Some((file.to_lowercase(), name_of(&path)?))
}

/// What to call the program at `path`: what its file says it is, or its
/// file name without the ending.
pub(crate) fn name_of(path: &str) -> Option<String> {
    let file = path.rsplit('\\').next().filter(|f| !f.is_empty())?;
    description(path).or_else(|| {
        let stem = std::path::Path::new(file).file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    })
}

/// The "File description" of the program at `path`, as its properties show.
fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 {
        return None;
    }
    // In words of four bytes, for the alignment of what is read from it.
    let mut block = vec![0u32; (size as usize).div_ceil(4)];
    unsafe { GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()) }.ok()?;
    // Its first language and character set, two numbers of 16 bits.
    let translation = value(&block, "\\VarFileInfo\\Translation")?;
    let (language, charset) = (*translation.first()?, *translation.get(1)?);
    let text = value(
        &block,
        &format!("\\StringFileInfo\\{language:04x}{charset:04x}\\FileDescription"),
    )?;
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    crate::audio_control::shown(&String::from_utf16_lossy(&text[..end]))
}

/// The value called `name` in a file's version block, in units of 16 bits.
fn value(block: &[u32], name: &str) -> Option<Vec<u16>> {
    let mut at = std::ptr::null_mut();
    let mut len = 0u32;
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            &HSTRING::from(name),
            &mut at,
            &mut len,
        )
    };
    if !found.as_bool() || at.is_null() {
        return None;
    }
    // A text's length is in characters, another value's in bytes.
    let units = if name.starts_with("\\StringFileInfo") {
        len as usize
    } else {
        len as usize / 2
    };
    let bytes = size_of_val(block);
    let start = (at as usize).checked_sub(block.as_ptr() as usize)?;
    if start % 2 != 0 || start + units * 2 > bytes {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(at.cast::<u16>(), units) }.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test's own process has a name, and Windows' own programs say
    /// what they are.
    #[test]
    fn a_program_is_named() {
        let (id, name) = program(std::process::id()).unwrap();
        assert!(
            id.starts_with("pocketdesk_server-") && id.ends_with(".exe"),
            "{id}"
        );
        assert!(id.starts_with(&name.to_lowercase()), "{name}");
        assert!(description("C:\\windows\\system32\\kernel32.dll").is_some());
        assert_eq!(description("C:\\no\\such.exe"), None);
        assert!(program(0).is_none());
    }

    /// Live: the mixer is read and changes nothing.
    #[test]
    #[ignore = "needs an audio output device"]
    fn the_mixer_reads() {
        for session in sessions().unwrap() {
            let (volume, muted) = session.level().unwrap();
            println!("{} ({}) {volume} {muted}", session.name, session.id);
            session.set_volume(volume).unwrap();
            session.set_muted(muted).unwrap();
        }
    }
}
