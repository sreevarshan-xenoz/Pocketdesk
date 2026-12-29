//! The brightness of the screens on Linux. KDE's own service knows them all;
//! elsewhere a laptop's screen is in `/sys/class/backlight`, set through
//! logind (the file is root's), and another monitor's is asked of the
//! `ddcutil` program, where it is installed and may use the bus.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use super::{Screen, percent, value};

/// How long one ask of a service may take, one of a monitor, and the look
/// for all of them, which tries each bus there is.
const SERVICE: Duration = Duration::from_secs(3);
const MONITOR: Duration = Duration::from_secs(4);
const LOOK: Duration = Duration::from_secs(10);

const BACKLIGHTS: &str = "/sys/class/backlight";

/// The screens that can be changed, and how bright they are.
pub(super) async fn screens() -> Result<Vec<Screen>, String> {
    if let Ok(bus) = session().await
        && let Some(all) = kde::screens(&bus).await
    {
        return Ok(all);
    }
    let panel = Panel::find(Path::new(BACKLIGHTS)).map(|p| p.screen());
    match ddc::screens().await {
        Ok(others) => Ok(panel.into_iter().chain(others).collect()),
        // The laptop's own is there all the same.
        Err(why) => panel.map(|panel| vec![panel]).ok_or(why),
    }
}

pub(super) async fn set(id: &str, percent: u8) -> Result<(), String> {
    let Some((kind, which)) = id.split_once(':') else {
        return Err(NOT_THERE.to_string());
    };
    match kind {
        "kde" => kde::set(&session().await?, which, percent).await,
        "panel" => match Panel::find(Path::new(BACKLIGHTS)) {
            Some(panel) if panel.name == which => {
                let bus = in_time(zbus::Connection::system()).await?;
                panel.set(&bus, percent).await
            }
            _ => Err(NOT_THERE.to_string()),
        },
        "ddc" => ddc::set(which, percent).await,
        _ => Err(NOT_THERE.to_string()),
    }
}

const NOT_THERE: &str = "that screen is not there any more";

async fn session() -> Result<zbus::Connection, String> {
    in_time(zbus::Connection::session()).await
}

/// What a service answered, if it did in [`SERVICE`].
async fn in_time<T>(ask: impl Future<Output = zbus::Result<T>>) -> Result<T, String> {
    match tokio::time::timeout(SERVICE, ask).await {
        // The service's own words, without its name for the error.
        Ok(done) => done.map_err(|e| {
            let said = e.to_string();
            match said.split_once(": ") {
                Some((name, why)) if name.starts_with("org.") => why.to_string(),
                _ => said,
            }
        }),
        Err(_) => Err("the desktop did not answer".to_string()),
    }
}

/// A laptop's own screen.
#[derive(Debug, PartialEq, Eq)]
struct Panel {
    name: String,
    now: u32,
    most: u32,
}

impl Panel {
    /// The one to use of those in `folder`: one screen often shows up once
    /// from the firmware and again from its graphics card.
    fn find(folder: &Path) -> Option<Self> {
        let mut all: Vec<(u8, Self)> = std::fs::read_dir(folder)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let at = entry.path();
                let read = |file: &str| {
                    let text = std::fs::read_to_string(at.join(file)).ok()?;
                    Some(text.trim().to_string())
                };
                let number = |file: &str| read(file)?.parse::<u32>().ok();
                let rank = match read("type").as_deref() {
                    Some("firmware") => 0,
                    Some("platform") => 1,
                    // The card's: the one whose screen is on, of two cards.
                    _ if read("device/enabled").as_deref() == Some("enabled") => 2,
                    _ => 3,
                };
                let panel = Self {
                    name: entry.file_name().into_string().ok()?,
                    now: number("brightness")?,
                    most: number("max_brightness").filter(|most| *most > 0)?,
                };
                Some((rank, panel))
            })
            .collect();
        all.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        all.into_iter().next().map(|(_, panel)| panel)
    }

    fn screen(&self) -> Screen {
        Screen {
            id: format!("panel:{}", self.name),
            name: String::new(),
            built_in: true,
            percent: percent(self.now, 0, self.most),
        }
    }

    /// Through logind on `bus`, which lets the user of the session do it.
    async fn set(&self, bus: &zbus::Connection, percent: u8) -> Result<(), String> {
        let to = value(percent, 0, self.most);
        in_time(async {
            bus.call_method(
                Some("org.freedesktop.login1"),
                // The caller's session, or its user's on this screen.
                "/org/freedesktop/login1/session/auto",
                Some("org.freedesktop.login1.Session"),
                "SetBrightness",
                &("backlight", self.name.as_str(), to),
            )
            .await
        })
        .await
        .map(drop)
    }
}

/// KDE's own service (Plasma 6.2 and newer), which changes other monitors
/// too and keeps its own slider right.
mod kde {
    use super::*;

    const SERVICE: &str = "org.kde.ScreenBrightness";
    const PATH: &str = "/org/kde/ScreenBrightness";
    const DISPLAY: &str = "org.kde.ScreenBrightness.Display";

    async fn display<'a>(bus: &zbus::Connection, name: &'a str) -> Result<zbus::Proxy<'a>, String> {
        let path = format!("{PATH}/{name}");
        in_time(async {
            zbus::proxy::Builder::new(bus)
                .destination(SERVICE)
                .path(path)
                .interface(DISPLAY)
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await
        })
        .await
    }

    /// None where the service is not there.
    pub(super) async fn screens(bus: &zbus::Connection) -> Option<Vec<Screen>> {
        let names: Vec<String> = in_time(async {
            zbus::proxy::Builder::<zbus::Proxy<'_>>::new(bus)
                .destination(SERVICE)
                .path(PATH)
                .interface(SERVICE)
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await?
                .get_property("DisplaysDBusNames")
                .await
        })
        .await
        .ok()?;
        let mut all = Vec::new();
        for name in names {
            let Ok(display) = display(bus, &name).await else {
                continue;
            };
            let said = in_time(async {
                let now: i32 = display.get_property("Brightness").await?;
                let most: i32 = display.get_property("MaxBrightness").await?;
                let label: String = display.get_property("Label").await?;
                let built_in: bool = display.get_property("IsInternal").await?;
                Ok((now, most, label, built_in))
            });
            if let Ok((now, most, label, built_in)) = said.await
                && most > 0
            {
                all.push(Screen {
                    id: format!("kde:{name}"),
                    name: if built_in { String::new() } else { label },
                    built_in,
                    percent: percent(now.max(0) as u32, 0, most as u32),
                });
            }
        }
        Some(all)
    }

    pub(super) async fn set(bus: &zbus::Connection, name: &str, to: u8) -> Result<(), String> {
        let display = display(bus, name).await?;
        in_time(async {
            let most: i32 = display.get_property("MaxBrightness").await?;
            let to = value(to, 0, most.max(1) as u32) as i32;
            display.call_method("SetBrightness", &(to, 0u32)).await
        })
        .await
        .map(drop)
    }
}

/// Other monitors, through the `ddcutil` program.
mod ddc {
    use super::*;

    /// The buses of the monitors told of last: no other is written to.
    static TOLD: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

    /// What `ddcutil` says; None when it is not there or did not do it.
    async fn run(args: &[&str], within: Duration) -> Result<Option<String>, String> {
        let mut command = tokio::process::Command::new("ddcutil");
        command
            .args(args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        match tokio::time::timeout(within, command.output()).await {
            Ok(Ok(out)) if out.status.success() => {
                Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
            }
            Ok(_) => Ok(None),
            Err(_) => Err("the monitor did not answer".to_string()),
        }
    }

    /// Each monitor's bus and name in what `ddcutil detect --brief` says.
    /// One it cannot speak with comes as an "Invalid display".
    /// One on USB has no bus of this kind, and is left out.
    pub(super) fn found(said: &str) -> Vec<(u32, String)> {
        let mut all: Vec<(u32, String)> = Vec::new();
        // Whether the lines are of a display it can speak with, and of the
        // last one in `all`.
        let (mut valid, mut listed) = (false, false);
        for line in said.lines() {
            if !line.starts_with(char::is_whitespace) {
                (valid, listed) = (line.starts_with("Display "), false);
                continue;
            }
            let Some((key, said)) = line.trim().split_once(':').filter(|_| valid) else {
                continue;
            };
            match key {
                "I2C bus" => {
                    let bus = said.trim().strip_prefix("/dev/i2c-");
                    if let Some(bus) = bus.and_then(|b| b.parse().ok()) {
                        all.push((bus, String::new()));
                        listed = true;
                    }
                }
                // Its maker, model and serial number: the model alone.
                "Monitor" if listed => {
                    if let (Some(last), Some(model)) = (all.last_mut(), said.split(':').nth(1)) {
                        last.1 = model.trim().to_string();
                    }
                }
                _ => {}
            }
        }
        all
    }

    /// (now, most) in what `ddcutil getvcp 10 --brief` says.
    pub(super) fn reading(said: &str) -> Option<(u32, u32)> {
        let line = said.lines().find(|l| l.starts_with("VCP 10 C "))?;
        let mut numbers = line.split_whitespace().skip(3).map(|n| n.parse().ok());
        let (now, most) = (numbers.next()??, numbers.next()??);
        (most > 0).then_some((now, most))
    }

    /// None: it cannot be told how bright to be.
    async fn read(bus: u32) -> Result<Option<(u32, u32)>, String> {
        let bus = bus.to_string();
        let said = run(&["getvcp", "10", "--brief", "--bus", &bus], MONITOR).await?;
        Ok(said.and_then(|said| reading(&said)))
    }

    pub(super) async fn screens() -> Result<Vec<Screen>, String> {
        let Some(said) = run(&["detect", "--brief"], LOOK).await? else {
            return Ok(Vec::new());
        };
        let asked: Vec<_> = found(&said)
            .into_iter()
            .map(|(bus, name)| (bus, name, tokio::spawn(read(bus))))
            .collect();
        let mut all = Vec::new();
        let mut told = BTreeSet::new();
        let mut late = None;
        for (bus, name, read) in asked {
            match read.await {
                Ok(Ok(Some((now, most)))) => {
                    told.insert(bus);
                    all.push(Screen {
                        id: format!("ddc:{bus}"),
                        name,
                        built_in: false,
                        percent: percent(now, 0, most),
                    });
                }
                Ok(Err(why)) => late = Some(why),
                Ok(Ok(None)) | Err(_) => {}
            }
        }
        *TOLD.lock().unwrap_or_else(|e| e.into_inner()) = told;
        // Those that answered; that none did is not that there are none.
        match late {
            Some(why) if all.is_empty() => Err(why),
            _ => Ok(all),
        }
    }

    pub(super) async fn set(which: &str, percent: u8) -> Result<(), String> {
        let bus: u32 = which.parse().map_err(|_| NOT_THERE.to_string())?;
        if !TOLD
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&bus)
        {
            return Err(NOT_THERE.to_string());
        }
        let (_, most) = read(bus)
            .await?
            .ok_or("the monitor did not say how bright it is")?;
        let (to, bus) = (value(percent, 0, most).to_string(), bus.to_string());
        run(&["setvcp", "10", &to, "--bus", &bus], MONITOR)
            .await?
            .map(drop)
            .ok_or_else(|| "the monitor did not take it".to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// What stands in for a service: what it was told to set.
    type Told = Arc<Mutex<Vec<(String, u32)>>>;

    struct Displays;

    #[zbus::interface(name = "org.kde.ScreenBrightness")]
    impl Displays {
        #[zbus(property, name = "DisplaysDBusNames")]
        fn names(&self) -> Vec<String> {
            vec!["display0".into(), "display1".into(), "display7".into()]
        }
    }

    struct Display(bool, Told);

    #[zbus::interface(name = "org.kde.ScreenBrightness.Display")]
    impl Display {
        #[zbus(property)]
        fn label(&self) -> &str {
            if self.0 {
                "Built-in Screen"
            } else {
                "Dell U2415"
            }
        }
        #[zbus(property)]
        fn is_internal(&self) -> bool {
            self.0
        }
        #[zbus(property)]
        fn max_brightness(&self) -> i32 {
            200
        }
        #[zbus(property)]
        fn brightness(&self) -> i32 {
            50
        }
        fn set_brightness(&self, brightness: i32, _flags: u32) {
            let mut told = self.1.lock().unwrap();
            told.push(("kde".into(), brightness as u32));
        }
    }

    struct Session(Told);

    #[zbus::interface(name = "org.freedesktop.login1.Session")]
    impl Session {
        fn set_brightness(&self, subsystem: &str, name: &str, to: u32) -> zbus::fdo::Result<()> {
            if name == "locked" {
                return Err(zbus::fdo::Error::AccessDenied("Not in this session".into()));
            }
            let mut told = self.0.lock().unwrap();
            told.push((format!("{subsystem}/{name}"), to));
            Ok(())
        }
    }

    /// A private bus with those services on it, ended with the test.
    struct Bus(std::process::Child, Option<zbus::Connection>);

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// None where there is no `dbus-daemon`.
    async fn services(told: &Told) -> Option<(zbus::Connection, Bus)> {
        use std::io::BufRead;
        let Ok(mut daemon) = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            eprintln!("skipped: no dbus-daemon here");
            return None;
        };
        let said = daemon.stdout.take().unwrap();
        let mut bus = Bus(daemon, None);
        let mut address = String::new();
        std::io::BufReader::new(said)
            .read_line(&mut address)
            .unwrap();
        let on = || zbus::connection::Builder::address(address.trim());
        let path = "/org/kde/ScreenBrightness";
        let there = on()
            .name("org.kde.ScreenBrightness")
            .name("org.freedesktop.login1")
            .serve_at(path, Displays)
            .serve_at(format!("{path}/display0"), Display(true, told.clone()))
            .serve_at(format!("{path}/display1"), Display(false, told.clone()))
            .serve_at(
                "/org/freedesktop/login1/session/auto",
                Session(told.clone()),
            )
            .build();
        bus.1 = Some(there.await.unwrap());
        Some((on().build().await.unwrap(), bus))
    }

    #[tokio::test]
    async fn kdes_service_lists_and_sets_each_screen() {
        let told = Told::default();
        let Some((bus, _services)) = services(&told).await else {
            return;
        };
        let screen = |id: &str, name: &str, built_in| Screen {
            id: id.into(),
            name: name.into(),
            built_in,
            percent: 25,
        };
        // One unplugged meanwhile is left out.
        assert_eq!(
            kde::screens(&bus).await,
            Some(vec![
                screen("kde:display0", "", true),
                screen("kde:display1", "Dell U2415", false),
            ])
        );
        kde::set(&bus, "display1", 80).await.unwrap();
        assert_eq!(*told.lock().unwrap(), [("kde".to_string(), 160)]);
        assert!(kde::set(&bus, "display7", 80).await.is_err());
        assert!(kde::set(&bus, "../else", 80).await.is_err());
    }

    #[tokio::test]
    async fn logind_sets_a_laptops_screen_and_its_no_is_told() {
        let told = Told::default();
        let Some((bus, _services)) = services(&told).await else {
            return;
        };
        let panel = |name: &str| Panel {
            name: name.into(),
            now: 10,
            most: 96_000,
        };
        panel("intel_backlight").set(&bus, 50).await.unwrap();
        let set = ("backlight/intel_backlight".to_string(), 48_000);
        assert_eq!(*told.lock().unwrap(), [set]);
        let no = panel("locked").set(&bus, 50).await;
        assert_eq!(no, Err("Not in this session".to_string()));
    }

    #[test]
    fn of_one_screens_controls_the_systems_is_used() {
        let name = format!("pd-backlights-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        let add = |name: &str, files: &[(&str, &str)]| {
            for (file, said) in files {
                let at = folder.join(name).join(file);
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(at, format!("{said}\n")).unwrap();
            }
        };
        let found = || Panel::find(&folder).map(|p| p.name);
        assert_eq!(found(), None);
        let raw = [
            ("type", "raw"),
            ("brightness", "3"),
            ("max_brightness", "9"),
        ];
        add("a_card", &raw);
        add("b_card", &raw);
        add("b_card", &[("device/enabled", "enabled")]);
        assert_eq!(found().as_deref(), Some("b_card"), "the screen that is on");
        add("z_firmware", &raw);
        add("z_firmware", &[("type", "firmware")]);
        assert_eq!(found().as_deref(), Some("z_firmware"));
        // One that says nothing useful is none.
        add("z_firmware", &[("max_brightness", "0")]);
        let panel = Panel::find(&folder).unwrap();
        assert_eq!(panel.screen().percent, 33);
        assert_eq!(panel.screen().id, "panel:b_card");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_ddcutil_says_is_read() {
        let said = "\
Display 1
   I2C bus:          /dev/i2c-4
   Monitor:          DEL:DELL U2415:7MT0167B2YNL

Invalid display
   I2C bus:          /dev/i2c-6
   Monitor:          AUO::

Display 2
   I2C bus:          /dev/i2c-11
   DRM connector:    card0-DP-2
   Monitor:          GSM::

Display 3
   USB bus:          3:5
   Monitor:          APP:Cinema:1
";
        let found = ddc::found(said);
        assert_eq!(found, [(4, "DELL U2415".into()), (11, String::new())]);
        assert_eq!(ddc::found("No displays found\n"), []);
        assert_eq!(ddc::reading("VCP 10 C 50 80\n"), Some((50, 80)));
        assert_eq!(ddc::reading("VCP 10 ERR\n"), None);
        assert_eq!(ddc::reading("VCP 10 C 5 0\n"), None);
    }

    #[tokio::test]
    async fn a_screen_that_is_not_there_is_said_not_to_be() {
        // A bus not told of is not written to.
        for id in ["panel:none", "ddc:3", "ddc:-1", "ddc:x", "other:1", ""] {
            assert_eq!(set(id, 50).await, Err(NOT_THERE.to_string()), "{id}");
        }
    }
}
