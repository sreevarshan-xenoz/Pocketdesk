Pocketdesk is a remote desktop for your own computers: an Android app that streams and controls a Linux or Windows desktop, with files both ways, the clipboard, notifications and sound, one keyboard and mouse across your computers, each of your computers showing and controlling the others in a window, and now your phone's apps, camera and place available on your computer, and one computer's window lent to another.

**This is a beta.** Most features are verified on two Android phones against a Windows host, and many on-device checks are still open. Of what is new in this release, only Bluetooth when Wi-Fi drops has run on a real phone; the rest has run in tests and against servers on Linux (see the end of these notes). See [`docs/device-verification-checklist.md`](https://github.com/sreevarshan-xenoz/Pocketdesk/blob/main/docs/device-verification-checklist.md). Please read [SECURITY.md](https://github.com/sreevarshan-xenoz/Pocketdesk/blob/main/SECURITY.md) before using it on a network you do not control.

## Install

| Platform | File | How |
|---|---|---|
| Windows | `pocketdesk-…-windows-x86_64-setup.exe` | Run it: it installs Pocketdesk, starts it at sign-in with its firewall ports open, puts `pocketdesk` on `PATH` and offers FFmpeg through winget. Uninstall it from Settings → Apps. |
| Windows, portable | `pocketdesk-…-windows-x86_64.zip` | Unzip, then run `pocketdesk.exe install` to start the server at logon and open its firewall ports. `pocketdesk-app.exe` is the desktop app. FFmpeg must be on `PATH` for the encoder. |
| Debian, Ubuntu | `pocketdesk-…-linux-amd64.deb` | `sudo apt install ./pocketdesk-…-linux-amd64.deb` installs the server, the desktop app and the tray, with the libraries they need, and starts the server at every sign-in. `sudo apt remove pocketdesk` takes it out. |
| Linux | `pocketdesk-…-linux-x86_64.tar.gz` | `curl -fsSL https://raw.githubusercontent.com/sreevarshan-xenoz/Pocketdesk/main/scripts/install.sh \| bash` installs the server, the desktop app, the tray and the systemd user service. It needs PipeWire and the `ffmpeg` program. On Arch, `yay -S pocketdesk` installs it from the AUR. |
| Android | `pocketdesk-…-android-arm64*.apk` | Install it on the phone, then pair with the QR code from the desktop app's Pair page. |

`SHA256SUMS` lists every file's checksum (`sha256sum -c SHA256SUMS`).

An APK named `…-debug-signed.apk` is the debug build. It works, but Android will not update it in place from a differently signed build, so uninstall it first when switching to a store or release-signed build.

## What's changed

Pocketdesk 0.9.2 keeps the phone and the computer linked over Bluetooth when Wi-Fi goes, gives the phone power, commands and a terminal on the computer, and lets files wait for a device that is away.

### New

- **Bluetooth when Wi-Fi drops** (a Windows computer and an Android phone bonded in the system's own Bluetooth settings). The clipboard, notifications, small files and the other light features carry on, and the screen comes too at a low setting; files over 8 MiB wait for Wi-Fi. On by default on both, and a phone paired already uses it once it has connected at home after bonding.
- **Power, from the phone:** sleep, hibernate, restart or shut down the computer. Restarting and shutting down ask first.
- **Run a command, and a terminal.** One line with its exit code and output, or your own shell over the whole phone, with Ctrl, Tab, the arrows and the function keys. Both need "Run commands" for that phone in Devices, off until you turn it on; the terminal also needs "Terminal on the phone" in the computer's Settings, off too. It ends with the phone's link.
- **Files sent later.** A file for a phone or computer that is away waits up to a week and goes when it connects. Files lists what waits, each with Cancel; `pocketdesk send --later` does the same.
- **Copy text or a code from the computer's screen.** In Peek, QR and bar codes are found by themselves, and "Get its text" reads the words on the screen, on the computer itself (Windows' own text recognition, or `tesseract` on Linux).
- **Show this window on the phone.** A key you choose, or `pocketdesk window <phone>`, offers the window in front; a tap on the phone opens a session with that window alone. On Windows, Hyprland and Sway.
- **Recent files.** The phone's Files opens with the last files worked with on the computer.
- **A deck that follows the program in front:** tie a page of the phone's deck to a program (Windows and Hyprland).
- **KDE Plasma lends a window,** to look at, to another of your computers.

### Better

- **A dead link is noticed in about 3 seconds,** the picture stays while it is tried again, and home and the internet are dialed together.
- **A lost packet no longer holds up every later frame and the sound.**
- **The desktop app:** calmer device cards, clearer controls, numbers you type or step, and shorter lines. **The phone app:** controls that read over a bright desktop, forms that say what is wrong, and sheets TalkBack reads by themselves.
- **`config.toml.example` lists every setting.**

### Fixed

- "Saved" on a file means it is saved: it was said as the last byte came, before the phone had put it in place.
- A stopped command takes the programs it started with it.
- A large folder whose one file takes over an hour stays one folder, an empty file made on the phone drive arrives, and a queued text is sent once.
- Notification buttons keep working after the desktop's notification server restarts (Linux).
- Transfers end cleanly at Android 15's limit on background work, and a cast no longer ends or loses its notification when a file or an app window opens.

## Upgrade notes

- **The licence is now AGPL-3.0-only,** with a term to keep the attribution (see LICENSE and NOTICE). Releases up to 0.9.1 keep MIT or Apache-2.0.
- **Updates 0.9.1 in place,** on the phone and on the computer. Settings, pairings and saved computers stay.
- **Update both ends** for the new features. An older end ignores or refuses what it does not know.
- **Power is on for a phone you paired as your own,** as it was before, though no app used it until now. Turn it off for a phone in Devices if you do not want it.
- **Bluetooth asks for Android's Nearby devices permission** the first time it is needed. The switch is "Keep working over Bluetooth when Wi-Fi drops", on the phone and on the computer.

## Known issues

- Bluetooth works with a Windows computer only; Linux is not there yet.
- "Show this window" cannot tell which window is in front on GNOME or KDE Plasma, and says so.
- Everything in [0.9.0's known issues](https://github.com/sreevarshan-xenoz/Pocketdesk/releases/tag/v0.9.0) still applies.

## Not yet checked on a device

- **This release's own files:** the signed app has not been started on a phone, nor the programs on a real Windows computer. The release's build installs, checks and removes the Windows installer and the .deb on its own machines. If something does not start, please open an issue with the phone model or the system's version.
- **Power, Run a command and the terminal** (§293, §300), **files sent later** (§297), **text and codes from the screen** (§296), **a window shown on the phone** (§298), **recent files** (§299), **the deck's pages** (§290) and the apps' new look and TalkBack (§294, §301): on a phone, and on Windows.
- **Bluetooth** (§286): the takeover, the clipboard, notifications and the way back ran on an OPPO phone with a Windows laptop. The screen over Bluetooth, the battery, earbuds and the parts done by hand are open.
- Everything 0.9.0's notes list as not yet checked is still open.

The full list is in [the checklist](https://github.com/sreevarshan-xenoz/Pocketdesk/blob/main/docs/device-verification-checklist.md) and, by where each can run, in [docs/owed-checks.md](https://github.com/sreevarshan-xenoz/Pocketdesk/blob/main/docs/owed-checks.md).
