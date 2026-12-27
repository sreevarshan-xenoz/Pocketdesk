//! Tests that need a session bus, on a private one: never the owner's.

use std::process::{Command, Stdio};

/// Set in the copy of the test that runs with the private bus as its own.
const INSIDE: &str = "POCKETDESK_TEST_PRIVATE_BUS";

/// Run `body` in a copy of this test program whose session bus is a new
/// `dbus-daemon` and whose home is an empty folder. The environment is a
/// process's, so the copy runs `test` (its full path) and nothing else.
/// Does nothing where there is no `dbus-daemon`, except in CI, where that
/// fails: a test that never ran must not read as passed.
pub fn on_private_bus(test: &str, body: impl FnOnce()) {
    use std::io::BufRead as _;
    if std::env::var_os(INSIDE).is_some() {
        return body();
    }
    let Ok(mut daemon) = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no dbus-daemon: install the package dbus-daemon"
        );
        return;
    };
    let mut address = String::new();
    let read =
        std::io::BufReader::new(daemon.stdout.take().expect("its output")).read_line(&mut address);
    let home = std::env::temp_dir().join(format!(
        "pocketdesk-bus-test-{}-{}",
        std::process::id(),
        test.replace("::", "-")
    ));
    let made = std::fs::create_dir_all(&home);
    let ran = std::env::current_exe().and_then(|program| {
        Command::new(program)
            .args([test, "--exact", "--nocapture"])
            .env(INSIDE, "1")
            .env("DBUS_SESSION_BUS_ADDRESS", address.trim())
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("share"))
            .output()
    });
    let _ = daemon.kill();
    let _ = daemon.wait();
    let _ = std::fs::remove_dir_all(&home);
    read.expect("the bus's address");
    made.expect("a home");
    let ran = ran.expect("the copy ran");
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// Wait until `ready`, at most ten seconds.
pub fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ready() {
        assert!(std::time::Instant::now() < end, "{what}: not in time");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A runtime for the other side of a test's bus.
pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("a runtime")
}
