//! The slideshow running here, for the phone's presenter view
//! ([`pocketdesk_core::protocol::slides`]): which slide, its notes, what
//! comes next, and moving it.
//!
//! Two programs can say so. PowerPoint, on Windows, through its own
//! automation, which a small PowerShell helper reads (`powerpoint.ps1`).
//! LibreOffice Impress, on both, through its UNO interface over a pipe only
//! this user can open: the running LibreOffice is asked to listen on it
//! (`soffice --accept`, which a second start hands to the first) under a
//! name made up for this run, and a Python with LibreOffice's `uno` reads it
//! (`impress.py`). Nothing is asked of either until a phone looks at its
//! presenter view, and a helper ends a minute after the last look.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use pocketdesk_core::error::Result;
use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, Plugin};
use pocketdesk_core::protocol::slides::{SLIDES, Show, Why, Wish};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const IMPRESS: &str = include_str!("impress.py");
const POWERPOINT: &str = include_str!("powerpoint.ps1");

/// How long a helper may take to reach its program.
const OPEN_WITHIN: Duration = Duration::from_secs(8);
/// How long an answer may take: a program with a dialog open says nothing.
const ANSWER_WITHIN: Duration = Duration::from_secs(4);
/// A helper unasked for this long ends.
const IDLE: Duration = Duration::from_secs(60);
/// The longest line a helper may say: the notes, four times over for JSON.
const MAX_LINE: usize = 256 * 1024;

/// A program that shows slides, running here.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Program {
    PowerPoint,
    Impress {
        /// LibreOffice's `program` folder.
        folder: PathBuf,
        /// The user folder it was started with, when it was told one
        /// (`-env:UserInstallation=…`): a second start finds the first by it.
        user: Option<String>,
    },
}

impl Program {
    /// The program behind the executable `exe`, started with `args`.
    fn of(exe: &Path, args: &[String]) -> Option<Self> {
        let name = exe.file_name()?.to_str()?.to_ascii_lowercase();
        match name.as_str() {
            "powerpnt.exe" => Some(Program::PowerPoint),
            "soffice.bin" => Some(Program::Impress {
                folder: exe.parent()?.to_path_buf(),
                user: args
                    .iter()
                    .find(|a| a.starts_with("-env:UserInstallation="))
                    .cloned(),
            }),
            _ => None,
        }
    }
}

/// The programs running here that show slides, each once.
fn running() -> Vec<Program> {
    let mut found: Vec<Program> = Vec::new();
    for program in processes() {
        if !found.contains(&program) {
            found.push(program);
        }
    }
    found
}

#[cfg(target_os = "linux")]
fn processes() -> Vec<Program> {
    let Ok(all) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    all.flatten()
        .filter_map(|process| {
            // Another user's cannot be read, which leaves them out.
            let exe = std::fs::read_link(process.path().join("exe")).ok()?;
            Program::of(&exe, &[])?;
            let args = std::fs::read(process.path().join("cmdline")).ok()?;
            let args: Vec<String> = args
                .split(|b| *b == 0)
                .map(|a| String::from_utf8_lossy(a).into_owned())
                .collect();
            Program::of(&exe, &args)
        })
        .collect()
}

#[cfg(windows)]
fn processes() -> Vec<Program> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    let mut pids = vec![0u32; 4096];
    let mut bytes = 0u32;
    let size = (pids.len() * size_of::<u32>()) as u32;
    if unsafe { EnumProcesses(pids.as_mut_ptr(), size, &mut bytes) }.is_err() {
        return Vec::new();
    }
    pids.truncate(bytes as usize / size_of::<u32>());
    pids.into_iter()
        .filter(|pid| *pid != 0)
        .filter_map(|pid| {
            let process =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
            let mut name = [0u16; 1024];
            let mut length = name.len() as u32;
            let named = unsafe {
                QueryFullProcessImageNameW(
                    process,
                    PROCESS_NAME_WIN32,
                    windows::core::PWSTR(name.as_mut_ptr()),
                    &mut length,
                )
            };
            let _ = unsafe { CloseHandle(process) };
            named.ok()?;
            Program::of(
                Path::new(&String::from_utf16_lossy(&name[..length as usize])),
                &[],
            )
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn processes() -> Vec<Program> {
    Vec::new()
}

/// `command` with no console window of its own.
fn quiet(mut command: Command) -> Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.kill_on_drop(true).stderr(Stdio::null());
    command
}

/// The pipe LibreOffice is asked to listen on: a name no other program knows.
fn pipe_name() -> &'static str {
    static NAME: LazyLock<String> =
        LazyLock::new(|| format!("pocketdesk-{}", uuid::Uuid::new_v4().simple()));
    &NAME
}

/// The Pythons that may have LibreOffice's `uno`: its own first, then the
/// system's, where a distribution's package puts it.
fn pythons(folder: &Path) -> Vec<PathBuf> {
    if cfg!(windows) {
        return vec![folder.join("python.exe")];
    }
    let own = folder.join("python");
    let mut all = vec![PathBuf::from("/usr/bin/python3")];
    if own.is_file() {
        all.insert(0, own);
    }
    all
}

/// The helpers that run, by process number.
static RUNNING: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Whether `pid` is a helper of the presenter view: a Python or PowerShell
/// that is no program of the user's.
pub(crate) fn is_a_helper(pid: u32) -> bool {
    let running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    running.contains(&pid)
}

/// One of [`RUNNING`], until this is dropped.
struct Running(u32);

impl Running {
    fn new(pid: u32) -> Self {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        running.push(pid);
        Self(pid)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = running.iter().position(|pid| *pid == self.0) {
            running.swap_remove(at);
        }
    }
}

/// A helper talking to one program.
struct Helper {
    program: Program,
    /// None for one that has ended already.
    _running: Option<Running>,
    child: Child,
    wishes: ChildStdin,
    answers: Lines<BufReader<ChildStdout>>,
}

impl Helper {
    async fn open(program: &Program) -> std::result::Result<Self, Why> {
        match program {
            Program::PowerPoint => Self::start(program, powerpoint())
                .await
                .map_err(|_| Why::NotReached),
            Program::Impress { folder, user } => {
                let office = folder.join(if cfg!(windows) {
                    "soffice.exe"
                } else {
                    "soffice"
                });
                // A Flatpak's or Snap's, whose files are not here by that path.
                if !office.is_file() {
                    return Err(Why::NotReached);
                }
                let mut listen = quiet(Command::new(office));
                listen
                    .args(user)
                    .args(["--norestore", "--nologo"])
                    .arg(format!("--accept=pipe,name={};urp;", pipe_name()))
                    .stdin(Stdio::null())
                    .stdout(Stdio::null());
                match tokio::time::timeout(OPEN_WITHIN, listen.status()).await {
                    Ok(Ok(_)) => {}
                    Ok(Err(_)) | Err(_) => return Err(Why::NotReached),
                }
                for python in pythons(folder) {
                    let mut command = quiet(Command::new(python));
                    command
                        .current_dir(folder)
                        .args(["-c", IMPRESS, pipe_name()]);
                    match Self::start(program, command).await {
                        Err(Why::NoPython) => {}
                        done => return done,
                    }
                }
                Err(Why::NoPython)
            }
        }
    }

    /// Start `command` and wait until it says it reached its program.
    async fn start(program: &Program, mut command: Command) -> std::result::Result<Self, Why> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| Why::NoPython)?;
        let (Some(wishes), Some(answers)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(Why::NotReached);
        };
        let mut helper = Self {
            program: program.clone(),
            _running: child.id().map(Running::new),
            child,
            wishes,
            answers: BufReader::new(answers).lines(),
        };
        if helper.line(OPEN_WITHIN).await.is_some() {
            return Ok(helper);
        }
        // 3 is the helper's own word for a Python with no `uno`.
        let code = tokio::time::timeout(Duration::from_secs(1), helper.child.wait()).await;
        Err(match code {
            Ok(Ok(status)) if status.code() == Some(3) => Why::NoPython,
            _ => Why::NotReached,
        })
    }

    async fn line(&mut self, within: Duration) -> Option<Value> {
        let line = tokio::time::timeout(within, self.answers.next_line())
            .await
            .ok()?
            .ok()??;
        if line.len() > MAX_LINE {
            return None;
        }
        serde_json::from_str(&line).ok()
    }

    /// Make `wish` and say what shows after it; `None` when the helper no
    /// longer answers.
    async fn ask(&mut self, wish: Wish) -> Option<Option<Show>> {
        let wish = format!("{}\n", wish.body());
        self.wishes.write_all(wish.as_bytes()).await.ok()?;
        self.wishes.flush().await.ok()?;
        self.line(ANSWER_WITHIN)
            .await
            .map(|said| Show::from_body(&said))
    }
}

/// PowerShell with the helper for PowerPoint, on Windows.
fn powerpoint() -> Command {
    #[cfg(windows)]
    let shell = crate::platform::system32(r"WindowsPowerShell\v1.0\powershell.exe");
    #[cfg(not(windows))]
    let shell = PathBuf::from("powershell");
    let mut command = quiet(Command::new(shell));
    command.args(["-NoProfile", "-NonInteractive", "-Command", POWERPOINT]);
    command
}

/// The helpers that run, and when one was last asked.
struct Open {
    helpers: Vec<Helper>,
    asked: Instant,
}

static OPEN: LazyLock<tokio::sync::Mutex<Open>> = LazyLock::new(|| {
    tokio::sync::Mutex::new(Open {
        helpers: Vec::new(),
        asked: Instant::now(),
    })
});

/// End the helpers once nobody has asked for [`IDLE`].
async fn end_when_idle() {
    loop {
        tokio::time::sleep(IDLE / 4).await;
        let mut open = OPEN.lock().await;
        if open.helpers.is_empty() {
            return;
        }
        if open.asked.elapsed() >= IDLE {
            open.helpers.clear();
            return;
        }
    }
}

/// What came of asking one helper.
#[derive(Debug, PartialEq, Eq)]
enum Said {
    Shows(Show),
    /// Its program shows nothing.
    Nothing,
    /// It did, until the wish ended it.
    Ended,
    /// Not asked: no phone may have it now.
    Held(Why),
    /// It no longer answers; `true` when the wish may have been made.
    Lost(bool),
}

/// Make `wish` of the slideshow `helper` finds, once it is seen to be there:
/// a wish goes to one program only, whatever comes of it. `held` is asked
/// before each word to the helper, since getting here may have taken long.
async fn drive(helper: &mut Helper, wish: Wish, held: &(dyn Fn() -> Option<Why> + Sync)) -> Said {
    if let Some(why) = held() {
        return Said::Held(why);
    }
    let show = match helper.ask(Wish::Look).await {
        Some(Some(show)) => show,
        Some(None) => return Said::Nothing,
        None => return Said::Lost(false),
    };
    if wish == Wish::Look {
        return Said::Shows(show);
    }
    if let Some(why) = held() {
        return Said::Held(why);
    }
    match helper.ask(wish).await {
        Some(Some(show)) => Said::Shows(show),
        Some(None) => Said::Ended,
        None => Said::Lost(true),
    }
}

/// Make `wish` of the slideshow that runs here and say what shows after it,
/// unless `held` says why not.
async fn ask(
    wish: Wish,
    held: &(dyn Fn() -> Option<Why> + Sync),
) -> std::result::Result<Show, Why> {
    let mut open = OPEN.lock().await;
    open.asked = Instant::now();
    let mut asked = Vec::new();
    // A helper that stopped answering may have made the wish or not: after
    // it, only a look, so a slide is never passed twice.
    let mut wish = wish;
    let mut at = 0;
    while at < open.helpers.len() {
        match drive(&mut open.helpers[at], wish, held).await {
            Said::Shows(show) => return Ok(show),
            Said::Ended => return Err(Why::Nothing),
            Said::Held(why) => return Err(why),
            Said::Nothing => {
                asked.push(open.helpers[at].program.clone());
                at += 1;
            }
            Said::Lost(maybe_made) => {
                open.helpers.remove(at);
                if maybe_made {
                    wish = Wish::Look;
                }
            }
        }
    }
    let programs = tokio::task::spawn_blocking(running)
        .await
        .unwrap_or_default();
    let mut why = Why::Nothing;
    for program in programs {
        if asked.contains(&program) {
            continue;
        }
        let mut helper = match Helper::open(&program).await {
            Ok(helper) => helper,
            Err(e) => {
                why = e;
                continue;
            }
        };
        let said = drive(&mut helper, wish, held).await;
        // One that did not answer is ended here: its late word would be
        // taken for the answer to the next ask.
        if let Said::Lost(maybe_made) = said {
            if maybe_made {
                wish = Wish::Look;
            }
            why = Why::NotReached;
            continue;
        }
        if open.helpers.is_empty() {
            tokio::spawn(end_when_idle());
        }
        open.helpers.push(helper);
        match said {
            Said::Shows(show) => return Ok(show),
            Said::Ended => return Err(Why::Nothing),
            Said::Held(why) => return Err(why),
            Said::Nothing | Said::Lost(_) => {}
        }
    }
    Err(why)
}

/// Why no phone may have it now, if none may.
fn held(on: bool, paused: bool) -> Option<Why> {
    if !on {
        Some(Why::Off)
    } else if paused {
        Some(Why::Paused)
    } else {
        None
    }
}

/// The answer to `asked`, naming it, so that one that comes late is not
/// taken for the next ask's.
fn answer(asked: Option<&str>, mut body: Value) -> NetworkPacket {
    if let Some(request) = asked {
        body["request"] = request.into();
    }
    NetworkPacket::new(SLIDES).with_body(body)
}

/// The name a phone gave its ask.
fn request_of(packet: &NetworkPacket) -> Option<String> {
    let request = packet.body.get("request")?.as_str()?;
    (request.len() <= 64).then(|| request.to_string())
}

/// A phone without the Input permission hears so, rather than waiting.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if packet.packet_type == SLIDES {
        let asked = request_of(packet);
        let _ = sender
            .send_packet(&answer(asked.as_deref(), Why::NotAllowed.body()))
            .await;
    }
}

/// The slideshow here, for the phones that may use its keyboard.
pub struct SlidesPlugin;

#[async_trait::async_trait]
impl Plugin for SlidesPlugin {
    fn name(&self) -> &'static str {
        "slides"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[SLIDES]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[SLIDES]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type != SLIDES {
            return Ok(());
        }
        let Some(wish) = Wish::from_body(&packet.body) else {
            return Ok(());
        };
        let asked = request_of(packet);
        let on = crate::events::current_config().presenter_view;
        if let Some(why) = held(on, crate::paused::now()) {
            return sender
                .send_packet(&answer(asked.as_deref(), why.body()))
                .await;
        }
        let device = sender.device_id().to_string();
        let connection = sender.connection_id().to_string();
        // Beside the phone's link, which a slow program must not hold up.
        tokio::spawn(async move {
            // Turned off, paused or no longer allowed while it is asked: the
            // wish is not made, and the notes are not sent.
            let held_now = || {
                let on = crate::events::current_config().presenter_view;
                held(on, crate::paused::now()).or_else(|| {
                    (!crate::plugins::pair::permits(&device, SLIDES)).then_some(Why::NotAllowed)
                })
            };
            let said = ask(wish, &held_now).await;
            let body = match (held_now(), said) {
                (Some(why), _) | (None, Err(why)) => why.body(),
                (None, Ok(show)) => show.body(),
            };
            let answer = answer(asked.as_deref(), body);
            crate::plugins::tasks::send_to(&device, &connection, &answer).await;
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_known_by_its_file_and_its_user_folder_by_its_arguments() {
        let user = "-env:UserInstallation=file:///tmp/p".to_string();
        assert_eq!(
            Program::of(
                Path::new("/usr/lib/libreoffice/program/soffice.bin"),
                &["soffice".into(), user.clone(), "--impress".into()],
            ),
            Some(Program::Impress {
                folder: PathBuf::from("/usr/lib/libreoffice/program"),
                user: Some(user),
            })
        );
        assert_eq!(
            Program::of(Path::new("/x/POWERPNT.EXE"), &[]),
            Some(Program::PowerPoint)
        );
        assert_eq!(Program::of(Path::new("/usr/bin/bash"), &[]), None);
        assert_eq!(Program::of(Path::new("/"), &[]), None);
    }

    #[test]
    fn the_switch_and_the_pause_hold_it_back() {
        assert_eq!(held(false, false), Some(Why::Off));
        assert_eq!(held(false, true), Some(Why::Off));
        assert_eq!(held(true, true), Some(Why::Paused));
        assert_eq!(held(true, false), None);
    }

    #[test]
    fn the_powerpoint_helper_survives_a_command_line() {
        assert!(!POWERPOINT.contains('"'), "handed over as one argument");
        assert!(POWERPOINT.is_ascii());
    }

    /// A stand-in for a helper: `sh` answering as `script` says.
    #[cfg(unix)]
    async fn stand_in(script: &str) -> std::result::Result<Helper, Why> {
        let mut command = quiet(Command::new("sh"));
        command.args(["-c", script]);
        Helper::start(&Program::PowerPoint, command).await
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_helper_is_asked_line_by_line_and_its_end_noticed() {
        let mut helper = stand_in(
            "echo '{\"ready\":true}'; read w; echo '{\"showing\":true,\"slide\":2,\"slides\":3}'; \
             read w; echo '{\"showing\":false}'; read w",
        )
        .await
        .expect("it said it is ready");
        let show = helper.ask(Wish::Next).await.unwrap().expect("a show");
        assert_eq!((show.slide, show.slides), (2, 3));
        assert_eq!(helper.ask(Wish::Look).await, Some(None), "nothing shows");
        assert_eq!(helper.ask(Wish::Look).await, None, "it ended");
    }

    /// A helper of a show of three slides, on its second: it says on file
    /// what it was asked, and ends the show when told to.
    #[cfg(unix)]
    async fn showing(name: &str, more: &str) -> (Helper, PathBuf) {
        let log = std::env::temp_dir().join(format!("pd-slides-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&log);
        let script = format!(
            "echo '{{\"ready\":true}}'; while read w; do echo \"$w\" >> '{}'; case $w in {more} \
             *end*) echo '{{\"showing\":false}}';; \
             *) echo '{{\"showing\":true,\"slide\":2,\"slides\":3}}';; esac; done",
            log.display()
        );
        (stand_in(&script).await.expect("ready"), log)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_wish_is_made_of_a_show_that_is_there_and_only_while_allowed() {
        let (mut helper, log) = showing("wish", "").await;
        let made = |word: &str| {
            let log = std::fs::read_to_string(&log).unwrap_or_default();
            log.lines().filter(|l| l.contains(word)).count()
        };
        let free: &(dyn Fn() -> Option<Why> + Sync) = &|| None;
        assert!(matches!(
            drive(&mut helper, Wish::Next, free).await,
            Said::Shows(_)
        ));
        assert_eq!(made("next"), 1);
        // Paused after the look, before the wish.
        let looks = std::sync::atomic::AtomicU32::new(0);
        let later = || {
            let n = looks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            (n > 0).then_some(Why::Paused)
        };
        assert_eq!(
            drive(&mut helper, Wish::Next, &later).await,
            Said::Held(Why::Paused)
        );
        assert_eq!(made("next"), 1, "not made");
        assert_eq!(
            drive(&mut helper, Wish::Look, &|| Some(Why::NotAllowed)).await,
            Said::Held(Why::NotAllowed)
        );
        // An end that ended it is not a program with nothing to end.
        assert_eq!(drive(&mut helper, Wish::End, free).await, Said::Ended);
        let _ = std::fs::remove_file(&log);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_helper_that_ends_says_whether_the_wish_may_have_been_made() {
        let free: &(dyn Fn() -> Option<Why> + Sync) = &|| None;
        let (mut helper, log) = showing("lost", "*next*) exit;;").await;
        assert_eq!(drive(&mut helper, Wish::Next, free).await, Said::Lost(true));
        assert_eq!(
            drive(&mut helper, Wish::Next, free).await,
            Said::Lost(false)
        );
        let _ = std::fs::remove_file(&log);
    }

    #[test]
    fn an_answer_names_the_ask_it_is_for() {
        let ask = NetworkPacket::new(SLIDES)
            .with_body(serde_json::json!({ "do": "next", "request": "p1" }));
        let asked = request_of(&ask);
        let said = answer(asked.as_deref(), Why::Paused.body());
        assert_eq!(said.body["request"], "p1");
        assert_eq!(said.body["why"], "paused");
        // An older phone's ask has no name, nor has its answer.
        assert_eq!(answer(None, Why::Off.body()).body.get("request"), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_helper_that_does_not_start_says_why() {
        assert_eq!(stand_in("exit 3").await.err(), Some(Why::NoPython));
        assert_eq!(stand_in("exit 4").await.err(), Some(Why::NotReached));
    }

    /// Against a LibreOffice of this user showing a deck of three slides
    /// whose notes start with "Say one", "Say two" and "Say three", on its
    /// first: `cargo test -p pocketdesk-server --lib slides -- --ignored`.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "needs LibreOffice showing a deck"]
    async fn a_real_slideshow_is_read_and_moved() {
        let first = ask(Wish::Look, &|| None).await.expect("a slideshow");
        assert_eq!((first.slide, first.slides, first.black), (1, 3, false));
        assert!(first.notes.starts_with("Say one"), "{first:?}");
        assert_eq!(first.next, "Slide two");
        let second = ask(Wish::Next, &|| None).await.unwrap();
        assert_eq!(second.slide, 2);
        assert!(second.notes.starts_with("Say two"), "{second:?}");
        assert!(ask(Wish::Black, &|| None).await.unwrap().black);
        assert!(!ask(Wish::Black, &|| None).await.unwrap().black);
        assert_eq!(ask(Wish::Goto(3), &|| None).await.unwrap().slide, 3);
        assert_eq!(ask(Wish::Previous, &|| None).await.unwrap().slide, 2);
        let asked = Instant::now();
        assert_eq!(ask(Wish::Look, &|| None).await.unwrap().slide, 2);
        println!("a look takes {:?}", asked.elapsed());
        assert_eq!(ask(Wish::End, &|| None).await, Err(Why::Nothing));
    }

    /// Only while it runs is a process known as a helper: its number may be a
    /// program's after.
    #[test]
    fn a_helper_is_known_while_it_runs() {
        let helper = Running::new(4_000_000_001);
        assert!(is_a_helper(4_000_000_001) && !is_a_helper(4_000_000_002));
        drop(helper);
        assert!(!is_a_helper(4_000_000_001));
    }
}
