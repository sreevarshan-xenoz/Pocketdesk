# Pocketdesk Development Setup

This guide covers the Rust workspace and the native Android (Kotlin) client.

## 1. Prerequisites

- Rust toolchain (stable, edition 2024) + `cargo-ndk`
- JDK 17+ and Android SDK/NDK (for the Android client)
- FFmpeg, PipeWire, xdg-desktop-portal (for the server/streaming)
- FFmpeg **development** libraries (server build now links `ffmpeg-next`
  in-process): on Debian/Ubuntu `libavcodec-dev libavdevice-dev
  libavfilter-dev libavformat-dev libavutil-dev libswresample-dev
  libswscale-dev`; on Arch, the `ffmpeg` package ships them.
- The desktop app (`desktop/`, built by `cargo build --workspace`) needs no
  extra packages: eframe loads X11/Wayland at runtime, and its Linux tray is a
  StatusNotifierItem over D-Bus (`ksni`, no GTK).

## 2. Rust Workspace Validation

From repository root:

```bash
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p pocketdesk-core --no-default-features --features client -- -D warnings
```

The second clippy command matters: the Android bridge builds `core` with
`default-features = false, features = ["client"]`, and that profile has
code paths the server build never compiles.

### 2a. Fuzzing the parsers

`fuzz/` holds a cargo-fuzz target for each packet Pocketdesk parses: shared input's wire, the computer link's framing, KDE Connect's identity and packets, the pairing link, the clipboard push, and the owner packets (introductions, remote revoke). It is its own workspace, built on nightly with the server's Linux dependencies, and its parsers are reached through `server/src/fuzzing.rs` (compiled only under `cargo fuzz`'s `--cfg fuzzing`).

```bash
rustup toolchain install nightly --profile minimal
cargo install cargo-fuzz
scripts/fuzz.sh 120                 # each target for 2 minutes
scripts/fuzz.sh 600 pair_link       # one target
```

The script copies the workspace's `Cargo.lock` in, builds every target without a sanitizer and with debug assertions (`FUZZ_SANITIZER=address` for ASan), and grows each target's corpus in `fuzz/corpus/<target>` from the seeds in `fuzz/seeds/<target>`. A crash lands in `fuzz/artifacts/<target>/` (`cargo +nightly fuzz run <target> <file>` replays it): make it a unit test beside the parser, then fix it. CI runs each target for 30 s on a pull request and 5 minutes a night (`.github/workflows/fuzz-nightly.yml`, its crashes uploaded). Delete `fuzz/corpus/`, `fuzz/artifacts/` and `fuzz/target/` after a local run.

## 2b. Desktop app tests (C4)

- `cargo test -p pocketdesk-desktop` drives the app headless through AccessKit (`desktop/src/ui_tests.rs`, `egui_kittest`), over throwaway state and config folders that the test binary sets as its own (`paths::use_state_dir`, `use_config_dir`), never this computer's.
- Snapshots of the Overview, Devices and Settings in both themes need a GPU renderer, so they sit behind a feature: `cargo test -p pocketdesk-desktop --features snapshots snapshots`. The committed pictures (`desktop/tests/snapshots/`) are drawn by CI's `snapshots` job with Mesa's software Vulkan; another GPU draws text a little differently, so compare against CI's.
- After a change to how a page looks, take the new pictures from the failed job's `desktop-snapshots` artifact, look at them, and commit them (or draw them with `UPDATE_SNAPSHOTS=1` on a Linux box with `mesa-vulkan-drivers`).

## 3. Server Run

```bash
cargo run --bin pocketdesk -- start
```

Optional config file location:

- `~/.config/pocketdesk/config.toml` (see `config.toml.example`)

Streaming QUIC congestion control can be A/B tested via the `POCKETDESK_CC`
environment variable (`bbr`, `cubic`, or `new_reno`; default `bbr`, since
BG4). It applies to both the server and client endpoints, the home road's
QUIC and every iroh endpoint, except the link between two computers, which
always sends on Cubic (BK11).

```bash
POCKETDESK_CC=cubic cargo run --bin pocketdesk -- start
```

`POCKETDESK_STATE_DIR` moves the state folder (pairings, device keys,
certificates, the PIN, session records) somewhere else, for a portable
setup or a separate set of pairings. It must be an absolute path, in a
folder only you can write (not a shared one such as `/tmp`, where another
user could create it first), and the desktop app needs the same value.
The config file, and so the ports, stay where they are:

```bash
POCKETDESK_STATE_DIR="$HOME/.local/state/pocketdesk-test" cargo run --bin pocketdesk -- start
```

`POCKETDESK_CONFIG_DIR` (also absolute) moves the config folder: `config.toml`
and the iroh identity (`iroh_secret.key`). With both set, a **second server**
runs beside the installed one, for measurements and two-computer tests, without
touching it: give it other ports and keep it off the network's list.

```bash
mkdir -p "$HOME/pd-second/config" "$HOME/pd-second/state"
printf 'control_port = 1816
streaming_port = 4816
lan_discovery = false
' > "$HOME/pd-second/config/config.toml"
export POCKETDESK_CONFIG_DIR="$HOME/pd-second/config" POCKETDESK_STATE_DIR="$HOME/pd-second/state"
cargo run --bin pocketdesk -- start      # its own device id, iroh id and pairings
cargo run --bin pocketdesk -- stop       # with the same variables: stops only this one
```

Its notifications (a PIN, a session) show on your desktop like the installed
server's; tell them apart by the port in its log.

The server's tests point the state and config folders at throwaway ones
(`core::local::paths::use_test_dirs`), so they never read or change your
real pairings or settings. The folders are set once per test process, so
every test that can reach either one calls it first: one that does not uses
your real folders whenever it runs before the others. The core's own tests
panic if they reach a real folder.

### 3a. The portal capture, live (GNOME, KDE)

`core/tests/portal_live.rs` (ignored) starts the portal capture as the
server does and prints its start time, the frames counted in 3 s and which
restore tokens it kept; with `PD_PORTAL_PROBE_INPUT` set it opens the
RemoteDesktop session and sends a click, a wheel notch and keys. Run it
twice with the same folder to see a grant restored with no dialog. Its input
goes to whichever session the portal serves, so point it at a throwaway
desktop (a nested `kwin_wayland --virtual` in a container, a VM), never your
own:

```bash
PD_PORTAL_PROBE_DIR="$XDG_RUNTIME_DIR/pd-grant" PD_PORTAL_PROBE_INPUT=1 \
  cargo test -p pocketdesk-core --test portal_live -- --ignored --nocapture
```

The file lists its other knobs: naming itself as the server does, a list of
clicks and keys, and snapshots of the screen.

### 3a-2. Lending a GNOME window, live (headless GNOME Shell)

`server/tests/lend_window_gnome_live.rs` (ignored) lends a window of a throwaway
headless GNOME Shell and records it. The rig is a throwaway container (an Arch
bootstrap image with gnome-shell, mutter, pipewire, wireplumber, gtk4, wev and
python-gobject, booted with `systemd-nspawn -b --private-network` and only
`/dev/dri/renderD128` bound in, a lingering user with a user unit running
`gnome-shell --headless --wayland --no-x11 --virtual-monitor 1280x720`; the
user manager needs `XDG_CURRENT_DESKTOP=GNOME` and `WAYLAND_DISPLAY` for the
portal and a local target that pulls `graphical-session.target` in, none of
which the lend needs). The test binary is built on the host and reaches the
container's session bus and PipeWire through `/proc/<gnome-shell pid>/root`:

```bash
# The container's Shell, never this desktop's: one in another mount namespace.
rig_shell() {
  for p in $(pgrep -u "$(id -u)" -f '^/usr/bin/gnome-shell'); do
    [ "$(readlink /proc/$p/ns/mnt)" != "$(readlink /proc/self/ns/mnt)" ] && echo "$p" && return
  done
}
P=$(rig_shell)
PD_GNOME_RIG_BUS="unix:path=/proc/$P/root/run/user/$(id -u)/bus" \
PD_GNOME_RIG_RUNTIME="/proc/$P/root/run/user/$(id -u)" \
PD_GNOME_RIG_SHELL=stock \
  cargo test -p pocketdesk-server --test lend_window_gnome_live -- --ignored --nocapture
```

`stock` (the Shell as it ships) checks the refusal of the window list;
`open` (the Shell restarted with `--unsafe-mode`, a stand-in for a Shell
extension) needs one `wev` window in the rig and lends it, counts the frames
and checks they are the window's size; `PD_GNOME_RIG_CLOSE_CMD` closes the
window to try the closed-window rule and `PD_GNOME_RIG_SNAP` writes the frame
as a PPM. The test refuses to run against this process's own session bus.

`extension` (the stock Shell with the Pocketdesk GNOME Shell extension, §283,
copied to the container user's `~/.local/share/gnome-shell/extensions/` and
enabled with `gnome-extensions enable` before the Shell starts; the Shell
needs a system bus too, and with no logind WirePlumber stops at once unless its
Bluetooth part is turned off, and then no picture comes; a headless
Shell opens on its overview, which must be closed: set `OverviewActive` of
`org.gnome.Shell` to false; and it has no mouse or keyboard, so
`PD_GNOME_RIG=1 scripts/rig_desk_devices.py` must run beside the test, or the
first click is lost) lists and lends
as `open` does, and then drives the lent window through the real guard against
overlapping `wev` windows: a click aimed where another window is on top is
dropped while the lent window cannot be raised, is sent and lands in the lent
window once it may be raised, a key reaches only that window, and nothing
reaches the covering one. It needs two or three `wev` windows (user units run
under `stdbuf -oL`, the first started being the lent one, each with its output
in a file) and `PD_GNOME_RIG_LENT_LOG` and `PD_GNOME_RIG_COVER_LOG` naming the
lent window's and the covering window's files as the test process sees them
(through `/proc/<shell pid>/root`). The test also asserts where the click landed: the last `surface_x`/`surface_y`
in the lent window's log must be the aimed pixel less the window frame's
corner, within a pixel and a half (that is what shows whether mutter takes a
window stream's coordinates relative to the window). Run it twice: with `wev`
lent, and with the client-side decorated `scripts/rig_click_logger.py` (GTK4,
header bar and shadows; app id `org.example.RigClicker`) lent and a `wev`
over it, by setting `PD_GNOME_RIG_LENT_APP=org.example.RigClicker`,
`PD_GNOME_RIG_COVER_APP=wev` and `PD_GNOME_RIG_LENT_LOG` to the logger's file.

```bash
P=$(rig_shell)   # again: the Shell was restarted
PD_GNOME_RIG_BUS="unix:path=/proc/$P/root/run/user/$(id -u)/bus" \
PD_GNOME_RIG_RUNTIME="/proc/$P/root/run/user/$(id -u)" \
PD_GNOME_RIG_SHELL=extension \
PD_GNOME_RIG_LENT_LOG="/proc/$P/root/tmp/wev-lent.log" \
PD_GNOME_RIG_COVER_LOG="/proc/$P/root/tmp/wev-cover.log" \
  cargo test -p pocketdesk-server --test lend_window_gnome_live -- --ignored --nocapture
```

### 3a-2b. Lending a KDE window, live (headless KWin)

`server/tests/lend_window_kde_live.rs` (ignored) lends a window of a throwaway
headless KWin, through the KWin script and the screen-sharing portal as the
server runs them. It has run in a GitHub runner's Arch container (2026-11-06,
built and run inside it; see the PR); the recipe here, on the
laptop, has not been run yet (the Linux laptop was off when it
was written); checklist section 284 lists what it should settle first. The rig
is §3a-2's kind of throwaway container (an Arch bootstrap image with `kwin`,
`xdg-desktop-portal`, `xdg-desktop-portal-kde`, pipewire, wireplumber and a
program to put a window up, `wev` or any Qt or GTK one), booted with
`systemd-nspawn -b --private-network`, only `/dev/dri/renderD128` bound in, and
a folder bound in at the same path on both sides (`--bind=/tmp/pd-kde-run`):
the script is written there for KWin to read, as the test process's
`XDG_RUNTIME_DIR`. A lingering user's unit runs `kwin_wayland --virtual`
(with a socket name and a size, and `--no-lockscreen`: the flags are the ones
the research container used, to be copied from it), the user manager needs
`XDG_CURRENT_DESKTOP=KDE` and `WAYLAND_DISPLAY` for the portal, and one test
window is up. The test binary is built on the host and reaches the container's
session bus through `/proc/<kwin pid>/root`:

```bash
P=$(pgrep -u "$(id -u)" -f '^kwin_wayland' | head -1)
PD_KDE_RIG_BUS="unix:path=/proc/$P/root/run/user/$(id -u)/bus" PD_KDE_RIG_RUN=/tmp/pd-kde-run PD_KDE_RIG_MODE=full PD_KDE_RIG_CLASS=wev   cargo test -p pocketdesk-server --test lend_window_kde_live -- --ignored --nocapture
```

`no-portal` (the container's `xdg-desktop-portal` stopped) checks the refusal
in the owner's words; `full` loads the script, lists and lends the test window,
checks the table (size, place, ordinary, shown), that a look makes the script
report again (the global shortcut), the guard's Os over the table, `return`
unloading the script, and, with `PD_KDE_RIG_CLOSE_CMD`, a window closed ending
its lend. `PD_KDE_RIG_CAPTURE=1` also tries the portal capture, which needs the
dialog answered by hand (`PD_KDE_RIG_CAPTURE_WAIT` seconds) or a kept restore
token for the window in `PD_KDE_RIG_GRANTS`. The test refuses to run against
this process's own session bus.

### 3a-3. The PipeWire DMA-BUF capture, live (headless GNOME Shell)

`core/tests/pw_dmabuf_live.rs` (ignored) captures a throwaway headless GNOME
Shell through mutter's ScreenCast (no dialog) into the in-process VA-API
encoder: the keyframe from DMA-BUF buffers, what the capture costs against the
copy (`POCKETDESK_CAPTURE_COPY=1`) and what it leaves open, the switch back to
copies, the setting. The rig is §3a-2's (an Arch bootstrap container with
gnome-shell, mutter, pipewire, wireplumber and gtk4-demos, booted with
`systemd-nspawn -b --private-network` and only `/dev/dri/renderD128` bound in)
with a user unit running `gtk4-demo --run fishbowl` as the moving window. The
test refuses to run unless `PD_PW_RIG=1` and the bus and runtime folder are
under `/proc/<pid>/root` (the container's), and is built in release for the
numbers:

```bash
P=$(pgrep -u "$(id -u)" -f '^/usr/bin/gnome-shell' | head -1)
PD_PW_RIG=1 PD_LIVE_COMPOSITOR_PID=$P POCKETDESK_VAAPI_DEVICE=/dev/dri/renderD128 \
DBUS_SESSION_BUS_ADDRESS="unix:path=/proc/$P/root/run/user/$(id -u)/bus" \
XDG_RUNTIME_DIR="/proc/$P/root/run/user/$(id -u)" \
  cargo test -p pocketdesk-core --release --test pw_dmabuf_live -- --ignored --nocapture --test-threads=1
```

`PD_LIVE_LOG=1` shows the capture's log (the offered modifiers, the one fixed),
`PD_LIVE_OUT=<file>` writes the first keyframe (decode it with `ffmpeg` to look
at it), `POCKETDESK_CAPTURE_DMABUF_MODIFIER=linear|<hex>` offers one modifier.
The rig's user units need no portal: the Shell, `pipewire.socket` and
`wireplumber.service` are enough for mutter's own ScreenCast.

### 3b. The wake helper's packet, live (Linux)

`core/src/streaming/wake_helper_net.rs` has an ignored test that starts a wake
helper on loopback, asks it over iroh as an introduced phone and lets the real
sender send the magic packet to the loopback address of its duty (a broadcast
would meet the firewall's input rules). Run a listener on UDP port 9 first,
as root, that compares the payload with the expected magic packet for the
documentation MAC `02:00:5e:00:53:01` and says only whether it matched, then:

```bash
cargo test -p pocketdesk-core --features wan live_a_real_magic_packet -- --ignored
```

## 4. Windows server (the Windows host)

The server builds and runs on Windows 10 1903+ / 11 with the **GNU** toolchain
(`x86_64-pc-windows-gnu`, MinGW-w64 — e.g. WinLibs via winget). MSVC also
works where the Windows SDK is installed; the dev box this was written on has
no SDK, so GNU is the one that is exercised.

- **ffmpeg on `PATH`**: the encoder runs as a sidecar (`ffmpeg.exe`), and
  hardware encoders are runtime-verified against it (NVENC, AMF, Quick Sync,
  Media Foundation). A "full" build such as `winget install Gyan.FFmpeg` has
  all of them. In-process FFmpeg on Windows is opt-in: see §4a.
- **cmake** (ships with WinLibs) builds the vendored Opus; `.cargo/config.toml`
  sets `CMAKE_POLICY_VERSION_MINIMUM` so CMake 4 accepts it, and passes
  `--exclude-libs,ALL` to the MinGW linker (see the comment there).
- The Android bridge and the iroh spike are not part of the Windows build:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --exclude pocketdesk-android-bridge --exclude iroh-spike -- -D warnings
cargo test --workspace --exclude pocketdesk-android-bridge --exclude iroh-spike
# live tests that need this desktop / GPU (capture, encoders, input, clipboard, toast);
# wgc_resized_… opens a small window of its own and resizes it, no input:
cargo test -p pocketdesk-core --lib -- --ignored wgc_ dxgi_ windows_rung_roundtrip
cargo test -p pocketdesk-server --lib -- --ignored sendinput_drives clipboard_round_trips a_toast_is_shown
# prints the current media session (start something playing first):
cargo test -p pocketdesk-server --lib -- --ignored --nocapture the_current_media_session_is_read
```

Run it with `cargo run --bin pocketdesk -- start`, or register it at logon
with `pocketdesk install`. Config lives in `%APPDATA%\pocketdesk\config.toml`,
state (pairing, trust store, certs, logs) in `%LOCALAPPDATA%\pocketdesk\`.

### 4a. The in-process encoder on Windows (`inproc-windows`, BG8)

With the `inproc-windows` feature, NVENC runs inside the server instead of an
FFmpeg child process:
- a keyframe comes on the frame asked for, not up to 2 s later;
- the bitrate changes in place instead of restarting the encoder (about
  500 ms without frames each time);
- there is no pipe in the way.

A release has it (from the one after 0.9.2). A plain build does not, because
it needs FFmpeg's libraries to build. AMF and Quick Sync stay on the sidecar,
and so does finding the encoders, so `ffmpeg.exe` is still needed on `PATH`.

1. **FFmpeg's libraries**, made by
   `sh packaging/windows/build-ffmpeg.sh C:/dev/pocketdesk-ffmpeg` in an MSYS2
   UCRT64 shell with gcc, make, nasm, pkgconf and diffutils (a few minutes,
   once). They hold NVIDIA's two encoders and nothing else, under the LGPL,
   and are linked into `pocketdesk.exe`: it needs no FFmpeg DLL.
2. **libclang**, for the bindings: `winget install LLVM.LLVM`.
3. **The build environment**, with `<llvm>` for LLVM's folder,
   `<mingw64>` for WinLibs' `mingw64` folder and `<n>` for clang's version
   folder under `<llvm>\lib\clang`:

```sh
export FFMPEG_DIR="C:/dev/pocketdesk-ffmpeg"
export LIBCLANG_PATH="<llvm>/bin"
# MinGW's headers for bindgen. The two defines skip the x86 intrinsics
# headers, whose AMX tile type bindgen cannot lay out.
export BINDGEN_EXTRA_CLANG_ARGS="--target=x86_64-w64-mingw32 -D__IMMINTRIN_H -D__X86INTRIN_H -isystem <llvm>/lib/clang/<n>/include -isystem <mingw64>/x86_64-w64-mingw32/include"
cargo build -p pocketdesk-server --features inproc-windows
```

4. **From Linux** the same script and feature cross-build it, with
   `gcc-mingw-w64-x86-64-posix`, nasm and libclang from the distro and
   `--target x86_64-pc-windows-gnu`; there `BINDGEN_EXTRA_CLANG_ARGS` names
   `/usr/x86_64-w64-mingw32/include`.
5. **The live test**, which needs an NVIDIA GPU:
   `cargo test -p pocketdesk-core --features inproc-windows --lib -- --ignored nvenc`
6. **Frames on the GPU (BG10).** With this feature, a screen on an NVIDIA
   adapter is not read back to the CPU: each captured frame is copied into a
   texture of the capture's own and NVENC encodes it there, a window crop
   included. A screen on another vendor's adapter (a laptop's integrated
   GPU), or any encoder other than in-process NVENC, gets its frames read
   back as before. `POCKETDESK_ZERO_COPY=0` turns it off, for comparing.

The feature's `ffmpeg-next` comes through `ffmpeg-shim/` (`pocketdesk-ffmpeg`),
outside the workspace, since Cargo will not let core name `ffmpeg-next` twice.
A plain `cargo build --workspace` never builds it.

## 5. Android Client (Kotlin + Rust JNI bridge)

- `android/app` — Kotlin/Compose app.
- `android/bridge` — Rust cdylib (`libpocketdesk_android_bridge.so`) loaded via JNI by
  `dev.pocketdesk.android.bridge.RustCore`.

Full local build (SDK Platform 37, Build-Tools 36/37, an NDK of r27 or later, cargo-ndk 4.1.2):

```bash
# 1. Cross-compile the bridge into the app's jniLibs (a stripped release
#    build, as CI, releases and F-Droid make it)
sh android/bridge/build-android.sh
# On a Windows box whose default Rust is the GNU one:
#   POCKETDESK_RUST_TOOLCHAIN=stable-x86_64-pc-windows-gnu sh android/bridge/build-android.sh

# 2. Build the APK (picks the .so up automatically)
cd android
./gradlew assembleDebug   # APK: app/build/outputs/apk/debug/app-debug.apk
```

The script pins the Rust toolchain (`android/bridge/rust-toolchain-version`) and,
for CI and F-Droid, the NDK (`android/bridge/ndk-version`, through
`ANDROID_NDK_HOME`); without `ANDROID_NDK_HOME`, cargo-ndk takes the newest NDK it
finds. It builds with `--locked`, one codegen unit, stripped symbols and the
build's paths mapped away, so the library does not depend on the machine. For a
quicker debug build while working on the bridge,
`cd android/bridge && cargo ndk -t arm64-v8a -o ../app/src/main/jniLibs build`
still works.

Notes:

- Gradle finds the SDK via `android/local.properties` (`sdk.dir=...`, gitignored) or
  `ANDROID_HOME`.
- The generated `.so` under `jniLibs/` is gitignored (`*.so`) — every Android build
  must run step 1 first, or the APK will crash at `System.loadLibrary`.
- The APK holds only the ABIs the bridge is built for: arm64-v8a by default. For an
  emulator, build the bridge with an extra `-t x86_64` and pass
  `-Ppocketdesk.abis=arm64-v8a,x86_64` to Gradle.
- `./gradlew connectedDebugAndroidTest` uninstalls the app when it ends, which wipes
  the phone's pairings. Add `-Pandroid.injected.androidTest.leaveApksInstalledAfterRun=true`.
- The Wear OS app (`android/wear`: a tile, a complication and a short list) is its own
  APK, installed on a watch over adb, never inside the phone's. `./gradlew assembleDebug`
  builds it too; alone, `./gradlew :wear:assembleRelease` (about 1 MB). It needs no
  bridge and no Rust. Its wire with the phone is the `watchlink` module, and
  `./gradlew testDebugUnitTest` runs the tests of every module (CI does too). No Wear
  OS emulator image is installed on this box: the real-watch checks are checklist
  section 264.

### 5b. Device checks by script (N1)

`scripts/device_checks.py` runs the owed checks that need no hands (its `--list`
names them) against a phone on adb and a throwaway server it starts and stops.
Use a phone you test with, never one you use: the runner wakes it, locks it,
types into it and posts notifications on it.

1. Make a throwaway server's folder, `<root>/state` and `<root>/config`, with
   `<root>/config/config.toml` holding a control port that is not your own
   server's (the runner refuses the same port):

   ```toml
   control_port = 1726
   streaming_port = 4726
   ```

2. Pair the phone with it once by hand: start it with
   `POCKETDESK_STATE_DIR=<root>/state POCKETDESK_CONFIG_DIR=<root>/config pocketdesk start`,
   `adb reverse tcp:1716 tcp:1726`, add `127.0.0.1` on the phone and pair. Then stop
   it (`pocketdesk stop` with the same folders) and remove the reverse.
3. Install the fixture app, `cd android && ./gradlew :fixture:installDebug`, open its
   field once (`adb shell am start -n dev.pocketdesk.fixture/.FieldActivity`) and
   allow its notifications.
4. On the phone, turn on what the checks use: Typing from the computer's keyboard,
   Copies by themselves, This phone's notifications for "Pocketdesk fixture" and
   Quiet on the computer while I use the phone. The P cycle's checks also use Let
   the computer open my apps, Alarms on the computer, Ring from the computer and My
   contacts on the computer (the contacts check looks only at the count and deletes
   the list). The O cycle's use Let other apps run the computer's tasks, and for
   `o5-kinds` a fixture kind on the channel `r1-kept` switched off under the fixture
   in This phone's notifications. A check whose switch is off is SKIPped with what to
   turn on.

   The P cycle's checks change the throwaway's `config.toml` while it runs (quiet
   hours, words, putting it back after) and pause it for the alarm, so nothing rings
   here; P11's ring sounds, shakes and flashes the phone for 30 s. O1's add a task
   that runs `echo` on this computer and a deck button for it, never one that types,
   plays or opens a link here.

   The `w1-*` checks (W1) open a session, which shows this computer's screen on the
   phone: they run only with the phone's input off in the throwaway's trust store (the
   runner turns it off at each start). The video cannot ride `adb reverse`, so they
   restart the throwaway without the reverse and wait for the phone to link by the
   internet road (up to 200 s: a road dial that failed during the restart rests 60 s),
   and stay on that road until the run ends. Those reading the HUD need the phone's
   Show connection details on. The `x1-*` checks share from the phone: the fixture app
   (reinstall it after an update) shares one of its own files to Pocketdesk naming the
   throwaway, which needs the phone's Let other apps choose a computer (the adb shell
   cannot grant Pocketdesk a MediaStore file). `w1-hour` runs only when named with
   `--only` (an hour; `POCKETDESK_HOUR_MINUTES` for less).
5. Run `python scripts/device_checks.py --server-root <root> --server-exe <pocketdesk>`
   (`--only ID…` for some, `--serial` with more than one phone). On Git Bash, give
   Windows paths (`C:/…`): with `MSYS_NO_PATHCONV=1`, `/c/…` reaches Python as is.

Each check prints `PASS`, `FAIL`, `SKIP` or `TIMEOUT` with what it saw; the exit code
is 0 with no FAIL or TIMEOUT. The APK must carry a bridge built from the same tree
(step 1 above): an old `.so` fails the typing and dial checks with "No
implementation found" in logcat.

The bridge now exposes the full client session/streaming/input API (ported from
the Flutter-era `android/rust/src/api.rs`) via 34 `native*` JNI functions under
`dev.pocketdesk.android.bridge.RustCore`, with a typed Kotlin facade in
`android/app/.../bridge/RustCore.kt`. Fallible calls return a `{"ok":...}` /
`{"error":...}` JSON envelope; H.264 frames and Opus audio cross the boundary as
big-endian binary blobs. MediaCodec decode (feeding frames to a `Surface`) and
the Compose screens are the next step — see `docs/status-history.md`.
