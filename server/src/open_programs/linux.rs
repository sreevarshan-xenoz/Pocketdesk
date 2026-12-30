//! The programs of a Linux desktop's menu: the `.desktop` files of the
//! system and of the user (Desktop Entry Specification 1.5), opened as the
//! menu would.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::Program;

/// How deep the folders of `.desktop` files are looked into.
const DEEP: usize = 4;

/// How long a program that ends badly has to do so to count as not started.
const STARTS_IN: Duration = Duration::from_millis(700);

/// What a `.desktop` file says of a program.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    program: Program,
    file: PathBuf,
    exec: String,
    icon: String,
    /// The folder it wants to start in.
    path: String,
    in_terminal: bool,
}

pub(super) fn programs() -> Result<Vec<Program>, String> {
    Ok(entries().into_iter().map(|e| e.program).collect())
}

pub(super) fn open(id: &str) -> Result<String, String> {
    let entry = entries()
        .into_iter()
        .find(|e| e.program.id == id)
        .ok_or("the computer has no such program any more")?;
    let args = arguments(&entry).ok_or("its menu entry cannot be read")?;
    let args = if entry.in_terminal {
        in_a_terminal(args, on_path).ok_or("it needs a terminal, and none was found")?
    } else {
        args
    };
    start(args, &entry.path)?;
    Ok(entry.program.name)
}

fn entries() -> Vec<Entry> {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let language = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .map(var)
        .into_iter()
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let languages = wanted_languages(&var("LANGUAGE"), &language);
    let desktops = var("XDG_CURRENT_DESKTOP");
    let desktops: Vec<&str> = desktops.split(':').filter(|d| !d.is_empty()).collect();
    entries_in(&folders(), &languages, &desktops)
}

/// Where the menu's files are, those that count before the others first.
fn folders() -> Vec<PathBuf> {
    let shared = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty());
    let shared = shared.unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    dirs::data_dir()
        .into_iter()
        .chain(shared.split(':').map(PathBuf::from))
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("applications"))
        .collect()
}

/// The languages the owner reads, the first choice first: `LANGUAGE`'s list
/// counts before `language`, but not in the plain "C" one, as gettext has it.
fn wanted_languages(list: &str, language: &str) -> Vec<String> {
    let own = languages(language);
    if own.is_empty() {
        return own;
    }
    let mut all: Vec<String> = list.split(':').flat_map(languages).chain(own).collect();
    let mut seen = HashSet::new();
    all.retain(|l| seen.insert(l.clone()));
    all
}

/// The names of `language` (`ta_IN.UTF-8@x`) in a file, the closest first.
fn languages(language: &str) -> Vec<String> {
    let (rest, modifier) = match language.split_once('@') {
        Some((rest, modifier)) => (rest, Some(modifier)),
        None => (language, None),
    };
    let place = rest.split('.').next().unwrap_or_default();
    let tongue = place.split('_').next().unwrap_or_default();
    let mut names = Vec::new();
    for name in [place, tongue] {
        if let Some(modifier) = modifier {
            names.push(format!("{name}@{modifier}"));
        }
        names.push(name.to_string());
    }
    names.dedup();
    names.retain(|n| !n.is_empty() && n != "C" && n != "POSIX");
    names
}

fn entries_in(folders: &[PathBuf], languages: &[String], desktops: &[&str]) -> Vec<Entry> {
    // The first file of a name counts, also one that only hides the others.
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for folder in folders {
        let mut files = Vec::new();
        files_below(folder, DEEP, &mut files);
        for file in files {
            let Some(id) = id_of(folder, &file) else {
                continue;
            };
            if seen.insert(id.clone())
                && let Ok(text) = std::fs::read_to_string(&file)
                && let Some(entry) = read(&text, id, file, languages, desktops)
                && arguments(&entry).is_some_and(|args| on_path(&args[0]))
            {
                entries.push(entry);
            }
        }
    }
    entries
}

fn files_below(folder: &Path, deep: usize, files: &mut Vec<PathBuf>) {
    let Ok(all) = std::fs::read_dir(folder) else {
        return;
    };
    for path in all.flatten().map(|e| e.path()) {
        if path.is_dir() {
            if deep > 0 {
                files_below(&path, deep - 1, files);
            }
        } else if path.extension().is_some_and(|e| e == "desktop") {
            files.push(path);
        }
    }
}

/// A file's id: its place below the folder, with `-` for each `/`.
fn id_of(folder: &Path, file: &Path) -> Option<String> {
    let place = file.strip_prefix(folder).ok()?.to_str()?;
    Some(place.replace('/', "-"))
}

/// The program a `.desktop` file is of, when the menu shows it.
fn read(
    text: &str,
    id: String,
    file: PathBuf,
    languages: &[String],
    desktops: &[&str],
) -> Option<Entry> {
    let keys: HashMap<&str, &str> = text
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect();
    let of = |key: &str| keys.get(key).copied().unwrap_or_default();
    let is = |key: &str| of(key) == "true";
    let named = |key: &str| {
        languages
            .iter()
            .find_map(|l| keys.get(format!("{key}[{l}]").as_str()).copied())
            .unwrap_or_else(|| of(key))
    };
    let names = |key: &str, desktop: &str| of(key).split(';').any(|d| d == desktop);
    // The first of the desktop's names that either key has decides.
    let here = desktops
        .iter()
        .find_map(|d| {
            let only = names("OnlyShowIn", d).then_some(true);
            only.or_else(|| names("NotShowIn", d).then_some(false))
        })
        .unwrap_or(!keys.contains_key("OnlyShowIn"));
    let shown = of("Type") == "Application"
        && !is("NoDisplay")
        && !is("Hidden")
        && here
        && (of("TryExec").is_empty() || on_path(&unescaped(of("TryExec"))));
    if !shown || of("Exec").is_empty() {
        return None;
    }
    Some(Entry {
        program: Program {
            id,
            name: unescaped(named("Name")),
            about: unescaped(named("GenericName")),
        },
        file,
        exec: unescaped(of("Exec")),
        icon: unescaped(named("Icon")),
        path: unescaped(of("Path")),
        in_terminal: is("Terminal"),
    })
}

/// A value's text: `\s`, `\n`, `\t`, `\r` and `\\` stand for others.
fn unescaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

/// The program and its arguments of an entry's `Exec`, opened with no file:
/// `None` when a quote is not closed or there is nothing to run.
fn arguments(entry: &Entry) -> Option<Vec<String>> {
    let mut args = Vec::new();
    // The argument being read, and whether any of it was quoted.
    let mut arg = String::new();
    let mut quoted = false;
    let mut chars = entry.exec.chars();
    // Ends an argument: a field code of a file leaves none.
    let mut end = |arg: &mut String, quoted: &mut bool| {
        if !arg.is_empty() || *quoted {
            args.push(std::mem::take(arg));
        }
        *quoted = false;
    };
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' => end(&mut arg, &mut quoted),
            '"' => {
                quoted = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => arg.push(chars.next()?),
                        // "%%" is one here too; field codes are not read.
                        '%' if chars.as_str().starts_with('%') => {
                            chars.next();
                            arg.push('%');
                        }
                        c => arg.push(c),
                    }
                }
            }
            '%' => match chars.next()? {
                '%' => arg.push('%'),
                'c' => arg.push_str(&entry.program.name),
                'k' => arg.push_str(&entry.file.display().to_string()),
                'i' if !entry.icon.is_empty() => {
                    end(&mut arg, &mut quoted);
                    arg.push_str("--icon");
                    end(&mut arg, &mut quoted);
                    arg.push_str(&entry.icon);
                }
                // A file or link to open, of which there is none.
                _ => {}
            },
            c => arg.push(c),
        }
    }
    end(&mut arg, &mut quoted);
    (!args.is_empty() && !args[0].is_empty()).then_some(args)
}

/// Whether `program` can be run: by its path, or found on `PATH`.
fn on_path(program: &str) -> bool {
    let runs = |file: &Path| {
        std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return runs(Path::new(program));
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| runs(&dir.join(program))))
}

/// `args` run in the first terminal there is.
fn in_a_terminal(args: Vec<String>, there: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    const TERMINALS: [(&str, Option<&str>); 12] = [
        ("xdg-terminal-exec", None),
        ("foot", None),
        ("kitty", None),
        ("ghostty", Some("-e")),
        ("alacritty", Some("-e")),
        ("wezterm", Some("start")),
        ("konsole", Some("-e")),
        ("ptyxis", Some("--")),
        ("kgx", Some("--")),
        ("gnome-terminal", Some("--")),
        ("xfce4-terminal", Some("-x")),
        ("xterm", Some("-e")),
    ];
    let (terminal, before) = TERMINALS.into_iter().find(|(name, _)| there(name))?;
    let start = [Some(terminal), before].into_iter().flatten();
    Some(start.map(str::to_string).chain(args).collect())
}

/// Whether this server runs as a systemd service, whose end ends all it
/// started: from `/proc/self/cgroup`.
fn is_a_service(cgroup: &str) -> bool {
    cgroup
        .lines()
        .any(|line| line.trim_end().ends_with("/pocketdesk.service"))
}

/// Start a program that outlives this server.
fn start(args: Vec<String>, folder: &str) -> Result<(), String> {
    let service = std::fs::read_to_string("/proc/self/cgroup").is_ok_and(|c| is_a_service(&c));
    let args = if service && on_path("systemd-run") {
        // A scope of its own, so that a restart of the server leaves it be.
        [
            "systemd-run",
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            "--",
        ]
        .map(str::to_string)
        .into_iter()
        .chain(args)
        .collect()
    } else {
        args
    };
    let mut command = Command::new(&args[0]);
    command
        .args(&args[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    // The server's own, which mean something else to another program.
    for name in [
        "RUST_LOG",
        "NOTIFY_SOCKET",
        "INVOCATION_ID",
        "JOURNAL_STREAM",
        "MANAGERPID",
        "MANAGERPIDFDID",
        "SYSTEMD_EXEC_PID",
        "MEMORY_PRESSURE_WATCH",
        "MEMORY_PRESSURE_WRITE",
    ] {
        command.env_remove(name);
    }
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("POCKETDESK_") {
            command.env_remove(name);
        }
    }
    let home = dirs::home_dir().filter(|home| home.is_dir());
    let folder = Some(PathBuf::from(folder)).filter(|f| f.is_absolute() && f.is_dir());
    if let Some(folder) = folder.or(home) {
        command.current_dir(folder);
    }
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "what its menu entry starts is not there".to_string(),
        _ => format!("it could not be started: {e}"),
    })?;
    let until = Instant::now() + STARTS_IN;
    while Instant::now() < until {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("it ended at once ({status})")),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    // Its end is waited for, so that it does not stay behind as a zombie.
    let _ = std::thread::Builder::new()
        .name("opened-program".into())
        .stack_size(64 * 1024)
        .spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_as(text: &str, languages: &[&str], desktops: &[&str]) -> Option<Entry> {
        let languages: Vec<String> = languages.iter().map(|l| l.to_string()).collect();
        let file = PathBuf::from("/usr/share/applications/a.desktop");
        read(text, "a.desktop".into(), file, &languages, desktops)
    }

    fn exec(line: &str) -> Option<Vec<String>> {
        let text = format!("[Desktop Entry]\nType=Application\nName=A B\nIcon=pic\nExec={line}\n");
        arguments(&read_as(&text, &[], &[])?)
    }

    #[test]
    fn a_menu_entry_is_read_in_the_owners_language() {
        let text = "# a comment\n[Desktop Entry]\nType=Application\nName=Files\nName[ta]=கோப்புகள்\nName[es]=Archivos\nGenericName = File Manager\nExec=nautilus --new-window %U\nTerminal=false\n\n[Desktop Action x]\nName=Other\nExec=other\n";
        let entry = read_as(text, &["ta_IN", "ta"], &[]).unwrap();
        assert_eq!(entry.program.name, "கோப்புகள்");
        assert_eq!(entry.program.about, "File Manager");
        assert_eq!(arguments(&entry).unwrap(), ["nautilus", "--new-window"]);
        assert_eq!(read_as(text, &["fr"], &[]).unwrap().program.name, "Files");
        assert_eq!(languages("ta_IN.UTF-8"), ["ta_IN", "ta"]);
        assert_eq!(
            languages("sr_RS@latin"),
            ["sr_RS@latin", "sr_RS", "sr@latin", "sr"]
        );
        assert_eq!(languages("C.UTF-8"), Vec::<String>::new());
        let wanted = |list| wanted_languages(list, "en_US.UTF-8");
        assert_eq!(wanted("de:en_US"), ["de", "en_US", "en"]);
        assert_eq!(wanted(""), ["en_US", "en"]);
        assert!(wanted_languages("de", "C.UTF-8").is_empty());
    }

    #[test]
    fn what_the_menu_does_not_show_is_left_out() {
        let with = |line: &str| {
            let text = format!("[Desktop Entry]\nType=Application\nName=A\nExec=a\n{line}\n");
            read_as(&text, &[], &["ubuntu", "GNOME"]).is_some()
        };
        assert!(with(""));
        assert!(with("OnlyShowIn=KDE;GNOME;"));
        assert!(with("NotShowIn=KDE;"));
        assert!(with("TryExec=sh"));
        for hidden in [
            "NoDisplay=true",
            "Hidden=true",
            "OnlyShowIn=KDE;",
            "NotShowIn=GNOME;",
            "TryExec=/no/such/program",
        ] {
            assert!(!with(hidden), "{hidden}");
        }
        // The first of the desktop's own names decides.
        assert!(with("OnlyShowIn=ubuntu;\nNotShowIn=GNOME;"));
        assert!(!with("OnlyShowIn=GNOME;\nNotShowIn=ubuntu;"));
        assert!(read_as("[Desktop Entry]\nType=Link\nName=A\nExec=a", &[], &[]).is_none());
        assert!(read_as("[Desktop Entry]\nType=Application\nName=A", &[], &[]).is_none());
        assert!(read_as("Type=Application\nName=A\nExec=a", &[], &[]).is_none());
    }

    #[test]
    fn a_command_line_is_read_as_the_menu_reads_it() {
        let args = |line| exec(line).unwrap();
        assert_eq!(args("app %f --x"), ["app", "--x"]);
        assert_eq!(
            args(r#""/opt/My App/run" --name=%c 100%%"#),
            ["/opt/My App/run", "--name=A B", "100%"]
        );
        assert_eq!(
            args(r#"sh -c "echo \\"a\\" \\$HOME""#),
            ["sh", "-c", r#"echo "a" $HOME"#]
        );
        assert_eq!(args(r#"app "100%% %f""#), ["app", "100% %f"]);
        assert_eq!(args("app %i end"), ["app", "--icon", "pic", "end"]);
        assert_eq!(args("app %k"), ["app", "/usr/share/applications/a.desktop"]);
        assert_eq!(args(r#"app """#), ["app", ""], "an empty one is one");
        assert_eq!(exec(r#"app "open"#), None);
        assert_eq!(exec("%U"), None);
        // No shell reads it.
        assert_eq!(args("app; rm -rf x"), ["app;", "rm", "-rf", "x"]);
    }

    #[test]
    fn the_first_folder_counts_and_a_hiding_file_hides() {
        let root = std::env::temp_dir().join(format!("pd-menu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (own, shared) = (root.join("own"), root.join("shared"));
        let put = |folder: &Path, file: &str, name: &str, more: &str| {
            let file = folder.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let text = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=sh\n{more}\n");
            std::fs::write(file, text).unwrap();
        };
        put(&own, "both.desktop", "Mine", "");
        put(&own, "gone.desktop", "Gone", "Hidden=true");
        put(&shared, "both.desktop", "Theirs", "");
        put(&shared, "gone.desktop", "Gone", "");
        put(&shared, "kde/deep.desktop", "Deep", "");
        put(&shared, "not-one.txt", "Not one", "");
        put(
            &shared,
            "not-there.desktop",
            "Not there",
            "Exec=/no/such/program",
        );
        let found = entries_in(&[own, shared, root.join("none")], &[], &[]);
        let mut found: Vec<_> = found
            .iter()
            .map(|e| (&*e.program.id, &*e.program.name))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [("both.desktop", "Mine"), ("kde-deep.desktop", "Deep")]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_text_program_gets_the_first_terminal_there_is() {
        let args = || vec!["htop".to_string()];
        let with = |has: &'static [&'static str]| in_a_terminal(args(), |t| has.contains(&t));
        assert_eq!(with(&["xterm", "foot"]).unwrap(), ["foot", "htop"]);
        assert_eq!(with(&["xterm"]).unwrap(), ["xterm", "-e", "htop"]);
        assert_eq!(with(&[]), None);
    }

    #[test]
    fn a_service_is_told_from_a_server_started_by_hand() {
        assert!(is_a_service(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/pocketdesk.service\n"
        ));
        assert!(!is_a_service(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/foot.scope\n"
        ));
        assert!(!is_a_service(""));
    }

    #[test]
    fn a_program_that_fails_at_once_is_told_of() {
        let run = |args: &[&str]| start(args.iter().map(|a| a.to_string()).collect(), "");
        assert_eq!(run(&["true"]), Ok(()));
        assert_eq!(run(&["sleep", "2"]), Ok(()));
        assert!(run(&["false"]).unwrap_err().contains("ended at once"));
        assert!(
            run(&["/no/such/program"])
                .unwrap_err()
                .contains("not there")
        );
    }
}
