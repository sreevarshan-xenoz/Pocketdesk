//! The programs of Windows' Start menu: what Windows itself keeps as its
//! folder of apps, those of the Store with them.

use std::os::windows::process::CommandExt;

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DONT_VERIFY,
    SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};

use super::Program;

pub(super) fn programs() -> Result<Vec<Program>, String> {
    // The shell's objects live in a thread that says it uses them.
    // SAFETY: undone below, when it was done.
    let begun = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let programs = listed().map_err(|e| format!("Windows did not give its programs: {e}"));
    if begun {
        // SAFETY: as often as it was begun, with nothing of it left.
        unsafe { CoUninitialize() };
    }
    programs
}

fn listed() -> windows::core::Result<Vec<Program>> {
    let mut programs = Vec::new();
    // SAFETY: calls of the shell with what it gave itself; each object is
    // let go of as it goes out of scope.
    unsafe {
        let folder: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DONT_VERIFY, None)?;
        let all: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            let mut got = 0;
            all.Next(&mut next, Some(&mut got))?;
            let [Some(item)] = next else { break };
            if let (Some(name), Some(id)) = (
                called(&item, SIGDN_NORMALDISPLAY),
                called(&item, SIGDN_PARENTRELATIVEPARSING),
            ) && is_a_program(&name, &id)
            {
                programs.push(Program {
                    id,
                    name,
                    about: String::new(),
                });
            }
        }
    }
    Ok(programs)
}

/// A name of `item`, of the kind `how`.
fn called(item: &IShellItem, how: SIGDN) -> Option<String> {
    // SAFETY: the text is the caller's to free, and is copied before.
    unsafe {
        let text = item.GetDisplayName(how).ok()?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        name
    }
}

/// Whether an entry of the Start menu is a program to open: not a link to a
/// page, a text to read, or what removes a program.
fn is_a_program(name: &str, id: &str) -> bool {
    let (name, id) = (name.to_lowercase(), id.to_lowercase());
    let ends = [
        ".url", ".txt", ".html", ".htm", ".pdf", ".chm", ".rtf", ".md",
    ];
    let page = ["http://", "https://"];
    // As an uninstaller calls itself, in Windows' most spoken languages.
    let removes = [
        "uninstall",
        "desinstal",
        "deinstall",
        "désinstall",
        "disinstall",
        "avinstall",
        "odinstal",
        "удалить",
        "卸载",
        "卸載",
        "アンインストール",
        "제거",
        "நிறுவல் நீக்கு",
    ];
    !removes.iter().any(|r| name.contains(r))
        && !page.iter().any(|p| id.starts_with(p))
        && !ends.iter().any(|e| id.ends_with(e))
}

pub(super) fn open(id: &str) -> Result<String, String> {
    let program = programs()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or("the computer has no such program any more")?;
    // Through the desktop's own Explorer, so that it is opened as from the
    // Start menu: with the owner's rights, whatever the server's are, and
    // not as part of the server.
    let explorer = windows_folder().join("explorer.exe");
    std::process::Command::new(explorer)
        .raw_arg(opens(&program.id).ok_or("its name cannot be passed on")?)
        .spawn()
        .map_err(|e| format!("it could not be started: {e}"))?;
    Ok(program.name)
}

/// Explorer's argument for the program `id`.
fn opens(id: &str) -> Option<String> {
    let plain = !id.contains('"') && !id.chars().any(char::is_control);
    plain.then(|| format!("\"shell:AppsFolder\\{id}\""))
}

/// Windows' own folder.
fn windows_folder() -> std::path::PathBuf {
    let mut path = [0u16; 260];
    // SAFETY: a buffer whose length the call takes from it.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut path)) } as usize;
    String::from_utf16_lossy(&path[..length.min(path.len())]).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_told_from_pages_and_uninstallers() {
        assert!(is_a_program(
            "Notepad",
            "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"
        ));
        assert!(is_a_program(
            "Paint",
            r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\mspaint.exe"
        ));
        for (name, id) in [
            ("Uninstall Game", r"C:\Games\unins000.exe"),
            ("Desinstalar Juego", r"C:\Juegos\quitar.exe"),
            ("Spiel deinstallieren", r"C:\Spiele\weg.exe"),
            ("Game on the web", "https://example.com/"),
            ("Read me", r"C:\Games\README.TXT"),
            ("Help", r"C:\Games\help.chm"),
        ] {
            assert!(!is_a_program(name, id), "{name}");
        }
    }

    #[test]
    fn a_programs_id_stays_one_argument() {
        let id = r"C:\My Games\a game.exe";
        assert_eq!(opens(id).unwrap(), format!("\"shell:AppsFolder\\{id}\""));
        assert_eq!(opens("a\" b"), None);
        assert_eq!(opens("a\nb"), None);
    }
}
