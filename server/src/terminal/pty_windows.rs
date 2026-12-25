//! A shell in a pseudo-console (ConPTY), on Windows 10 1809 and later.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Arc, Condvar, Mutex};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

/// The pseudo-console, closed once: closing it ends what still runs in it
/// and ends its output, which must be read until then.
struct Console(Mutex<Option<HPCON>>);

// SAFETY: a handle, used by one thread at a time under the lock.
unsafe impl Send for Console {}
unsafe impl Sync for Console {}

impl Console {
    fn close(&self) {
        let console = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(console) = console {
            // SAFETY: open, and taken, so closed once.
            unsafe { ClosePseudoConsole(console) };
        }
    }
}

/// The exit code, once the shell ended.
#[derive(Default)]
struct Exit {
    code: Mutex<Option<u32>>,
    said: Condvar,
}

pub(super) struct Pty {
    console: Arc<Console>,
    process: Arc<OwnedHandle>,
    exit: Arc<Exit>,
}

/// The shell: Windows PowerShell, which every Windows has.
fn shell() -> std::path::PathBuf {
    crate::platform::system32(r"WindowsPowerShell\v1.0\powershell.exe")
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: two places for the handles, which are this process's alone
    // and not inherited; then each is owned once.
    unsafe {
        CreatePipe(&mut read, &mut write, None, 0)?;
        Ok((
            OwnedHandle::from_raw_handle(read.0),
            OwnedHandle::from_raw_handle(write.0),
        ))
    }
}

fn handle(of: &OwnedHandle) -> HANDLE {
    HANDLE(of.as_raw_handle())
}

fn coord(cols: u16, rows: u16) -> COORD {
    COORD {
        X: cols.min(i16::MAX as u16) as i16,
        Y: rows.min(i16::MAX as u16) as i16,
    }
}

/// Start the shell attached to `console`.
fn start(console: HPCON) -> io::Result<OwnedHandle> {
    let mut size = 0;
    // SAFETY: asks for the size alone, which it says by failing.
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut size) };
    // Of pointers, so that it is aligned as the list needs.
    let mut list = vec![0usize; size.div_ceil(size_of::<usize>())];
    let attributes = LPPROC_THREAD_ATTRIBUTE_LIST(list.as_mut_ptr().cast());
    // SAFETY: a list of the size asked for, alive until it is deleted; the
    // attribute's value is the console's handle itself, as ConPTY wants.
    unsafe {
        InitializeProcThreadAttributeList(Some(attributes), 1, None, &mut size)?;
    }
    let mut about = STARTUPINFOEXW::default();
    about.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // No standard handles of the server's: else a server whose output is a
    // file or a pipe would hand it to the shell in place of the console.
    about.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    about.lpAttributeList = attributes;
    let program = shell();
    let program_wide = wide(program.as_os_str());
    let mut line = wide(OsStr::new(&format!("\"{}\" -NoLogo", program.display())));
    let folder = dirs::home_dir()
        .filter(|home| home.is_dir())
        .map(|home| wide(home.as_os_str()));
    let folder = folder
        .as_ref()
        .map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()));
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: every pointer is to something alive across the call; the
    // command line is this function's own to write in; nothing is inherited.
    let started = unsafe {
        UpdateProcThreadAttribute(
            attributes,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            Some(console.0 as *const core::ffi::c_void),
            size_of::<HPCON>(),
            None,
            None,
        )
        .and_then(|()| {
            CreateProcessW(
                PCWSTR(program_wide.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                None,
                folder,
                &about.StartupInfo,
                &mut made,
            )
        })
    };
    // SAFETY: initialised above, and used no more.
    unsafe { DeleteProcThreadAttributeList(attributes) };
    started?;
    // SAFETY: both handles are new and this process's; the thread's is not kept.
    unsafe {
        drop(OwnedHandle::from_raw_handle(made.hThread.0));
        Ok(OwnedHandle::from_raw_handle(made.hProcess.0))
    }
}

impl Pty {
    pub(super) fn open(cols: u16, rows: u16) -> io::Result<(Pty, File, File)> {
        let (keys_read, keys_write) = pipe()?;
        let (out_read, out_write) = pipe()?;
        // SAFETY: a valid size and the pipes' far ends, which the console
        // takes copies of.
        let console = unsafe {
            CreatePseudoConsole(coord(cols, rows), handle(&keys_read), handle(&out_write), 0)?
        };
        // Its copies alone are left, so the output ends as the console closes.
        drop((keys_read, out_write));
        let closing = Arc::new(Console(Mutex::new(Some(console))));
        let process = match start(console) {
            Ok(process) => Arc::new(process),
            Err(e) => {
                // Read by nobody: nothing was written that could hold it up.
                drop(out_read);
                closing.close();
                return Err(e);
            }
        };
        let exit = Arc::new(Exit::default());
        let pty = Pty {
            console: closing.clone(),
            process: process.clone(),
            exit: exit.clone(),
        };
        std::thread::Builder::new()
            .name("terminal-exit".into())
            .spawn(move || {
                let mut code = 0u32;
                // SAFETY: a process handle held for as long.
                unsafe {
                    if WaitForSingleObject(handle(&process), INFINITE) == WAIT_OBJECT_0 {
                        let _ = GetExitCodeProcess(handle(&process), &mut code);
                    }
                }
                // Its last words are read before this returns, on some versions.
                closing.close();
                *exit.code.lock().unwrap_or_else(|e| e.into_inner()) = Some(code);
                exit.said.notify_all();
            })?;
        Ok((pty, File::from(out_read), File::from(keys_write)))
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) {
        let console = self.console.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(console) = *console {
            // SAFETY: open while the lock is held.
            let _ = unsafe { ResizePseudoConsole(console, coord(cols, rows)) };
        }
    }

    pub(super) fn ended(&self) -> bool {
        self.code().is_some()
    }

    pub(super) fn code(&self) -> Option<i32> {
        self.exit
            .code
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map(|code| code as i32)
    }

    /// End the shell; the console then closes, which ends the rest.
    pub(super) fn end(&self) {
        // SAFETY: a process handle held by this.
        let _ = unsafe { TerminateProcess(handle(&self.process), 1) };
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if !self.ended() {
            self.end();
        }
    }
}
