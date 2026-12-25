//! A shell in a pseudo-terminal, on Linux.

use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::Mutex;
use std::time::Duration;

/// How long a shell told to hang up has before it is killed.
const HANG_UP: Duration = Duration::from_secs(2);

pub(super) struct Pty {
    master: File,
    child: Mutex<Child>,
    pid: libc::pid_t,
}

/// The terminal's output; a read with nothing to read times out, so that
/// its reader sees the shell end though a program left behind keeps the
/// terminal open.
pub(super) struct Reader(File);

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut poll = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd, for a file that is open.
        match unsafe { libc::poll(&mut poll, 1, 200) } {
            0 => Err(ErrorKind::TimedOut.into()),
            n if n < 0 => Err(io::Error::last_os_error()),
            _ => self.0.read(buffer),
        }
    }
}

fn size(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// The owner's own shell, else `sh`.
fn shell() -> PathBuf {
    std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_file())
        .unwrap_or_else(|| "/bin/sh".into())
}

impl Pty {
    pub(super) fn open(cols: u16, rows: u16) -> io::Result<(Pty, Reader, File)> {
        let (mut master, mut slave) = (-1, -1);
        let size = size(cols, rows);
        // SAFETY: two places for the descriptors, no name, no settings, a
        // valid size.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null(),
                &size,
            )
        };
        if opened != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both are open and nobody else's.
        let (master, slave) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        for fd in [&master, &slave] {
            // No other program the server starts may hold either.
            // SAFETY: an open descriptor.
            if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let mut command = Command::new(shell());
        command
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env_remove("COLUMNS")
            .env_remove("LINES")
            .stdin(slave.try_clone()?)
            .stdout(slave.try_clone()?)
            .stderr(slave);
        if let Some(home) = dirs::home_dir().filter(|home| home.is_dir()) {
            command.current_dir(home);
        }
        // SAFETY: only async-signal-safe calls between fork and exec: a
        // session of its own, with the terminal as its controlling one.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn()?;
        // Its copies of the terminal's end go here, so that it ends with the shell.
        drop(command);
        let master = File::from(master);
        let reader = Reader(master.try_clone()?);
        let writer = master.try_clone()?;
        let pid = child.id() as libc::pid_t;
        let child = Mutex::new(child);
        Ok((Pty { master, child, pid }, reader, writer))
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) {
        // SAFETY: an open terminal and a valid size.
        unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &size(cols, rows)) };
    }

    fn exit(&self) -> Option<std::process::ExitStatus> {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        child.try_wait().ok().flatten()
    }

    pub(super) fn ended(&self) -> bool {
        self.exit().is_some()
    }

    /// Its exit code, once it ended by itself.
    pub(super) fn code(&self) -> Option<i32> {
        self.exit()?.code()
    }

    /// Hang up, as a closed terminal window does; a shell that stays is killed.
    pub(super) fn end(&self) {
        // Held while signalling: the pid is this shell's until it is reaped.
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        // SAFETY: an open terminal; a place for the group in front there.
        let front = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        for group in [front, self.pid] {
            if group > 1 {
                // SAFETY: signals the groups of this shell's own session.
                unsafe { libc::kill(-group, libc::SIGHUP) };
            }
        }
        let until = std::time::Instant::now() + HANG_UP;
        while std::time::Instant::now() < until {
            if child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.end();
    }
}
