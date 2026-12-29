//! Printing on Linux: CUPS, through its own programs. The document goes to
//! `lp` on its standard input.

use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use super::{Job, Printer, Sides};

/// How long one of the programs may take. A phone waits thirty seconds for
/// its document to be taken.
const WAIT: Duration = Duration::from_secs(20);

/// The papers by their names in CUPS' drivers, and by those it takes.
const PAPERS: &[(&str, &str, &str)] = &[
    ("A4", "a4", "A4"),
    ("Letter", "letter", "Letter"),
    ("Legal", "legal", "Legal"),
    ("A3", "a3", "A3"),
    ("A5", "a5", "A5"),
    ("A6", "a6", "A6"),
    ("JISB5", "b5", "jis_b5_182x257mm"),
    ("Tabloid", "tabloid", "Tabloid"),
    ("11x17", "tabloid", "Tabloid"),
    ("4x6", "4x6", "na_index-4x6_4x6in"),
    ("5x7", "5x7", "na_5x7_5x7in"),
];

/// Run one of CUPS' programs, `input` on its standard input: what it said.
async fn run(program: &str, args: &[&str], input: &[u8]) -> Result<String, String> {
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "the computer has no print system (CUPS)".to_string())?;
    let stdin = child.stdin.take();
    let done = async {
        // One that ends early says why in its own words, below.
        let write = async {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(input).await;
            }
        };
        tokio::join!(write, child.wait_with_output()).1
    };
    let out = match tokio::time::timeout(WAIT, done).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => return Err(format!("{program}: {e}")),
        Err(_) => return Err("the computer's print system did not answer".to_string()),
    };
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let said = said.lines().next().unwrap_or_default();
    let said = said.trim_start_matches(&format!("{program}: ")).trim();
    Err(if said.is_empty() {
        "the computer's print system refused".to_string()
    } else {
        said.to_string()
    })
}

/// The names of the printers there are, those found on the network too.
async fn names() -> Result<Vec<String>, String> {
    match run("lpstat", &["-e"], b"").await {
        Ok(said) => Ok(said
            .lines()
            .map(str::trim)
            .filter(|name| is_name(name))
            .map(str::to_string)
            .collect()),
        Err(why) if why.contains("No destinations") => Ok(Vec::new()),
        Err(why) => Err(why),
    }
}

/// Whether `name` can be a printer's, and is no option of a program.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains(|c: char| c.is_whitespace() || c.is_control() || "/#'\"".contains(c))
}

pub(super) async fn printers() -> Result<Vec<Printer>, String> {
    let names = names().await?;
    let default = run("lpstat", &["-d"], b"").await.unwrap_or_default();
    let default = default_of(&default).map(str::to_string);
    let asked: Vec<_> = names
        .into_iter()
        .take(super::MOST)
        .map(|name| {
            tokio::spawn(async move {
                let options = run("lpoptions", &["-p", &name], b"").await;
                let choices = run("lpoptions", &["-p", &name, "-l"], b"").await;
                (
                    name,
                    options.unwrap_or_default(),
                    choices.unwrap_or_default(),
                )
            })
        })
        .collect();
    let mut all = Vec::new();
    for one in asked {
        if let Ok((name, options, choices)) = one.await {
            let is_default = default.as_ref() == Some(&name);
            all.push(printer(name, is_default, &options, &choices));
        }
    }
    all.sort_by_key(|p| !p.is_default);
    Ok(all)
}

fn default_of(said: &str) -> Option<&str> {
    let name = said.trim().strip_prefix("system default destination: ")?;
    is_name(name).then_some(name)
}

/// The value of `key` in what `lpoptions -p` says, its quotes taken off.
fn option(options: &str, key: &str) -> Option<String> {
    let mut rest = options.trim();
    while !rest.is_empty() {
        // Up to the next space that is in no quotes.
        let mut quoted = None;
        let mut escaped = false;
        let mut value = String::new();
        let mut end = rest.len();
        for (at, c) in rest.char_indices() {
            match c {
                _ if escaped => {
                    escaped = false;
                    value.push(c);
                }
                '\\' => escaped = true,
                '\'' | '"' if quoted.is_none() => quoted = Some(c),
                _ if quoted == Some(c) => quoted = None,
                ' ' if quoted.is_none() => {
                    end = at;
                    break;
                }
                _ => value.push(c),
            }
        }
        if let Some(value) = value.strip_prefix(key).and_then(|v| v.strip_prefix('=')) {
            return Some(value.to_string());
        }
        rest = rest[end..].trim_start();
    }
    None
}

/// The choices of `key` in what `lpoptions -l` says, the one it has first.
fn choices<'a>(said: &'a str, key: &str) -> Vec<&'a str> {
    let line = said.lines().find_map(|line| {
        let (named, choices) = line.split_once(':')?;
        (named.split('/').next() == Some(key)).then_some(choices)
    });
    let mut all: Vec<&str> = line.unwrap_or_default().split_whitespace().collect();
    all.sort_by_key(|choice| !choice.starts_with('*'));
    all.iter().map(|c| c.trim_start_matches('*')).collect()
}

fn printer(id: String, is_default: bool, options: &str, said: &str) -> Printer {
    // CUPS' own bits for what a printer can do.
    const COLOUR: u32 = 0x8;
    const BOTH_SIDES: u32 = 0x10;
    let kind = option(options, "printer-type");
    let kind: u32 = kind.and_then(|k| k.parse().ok()).unwrap_or(0);
    let mut papers = Vec::new();
    for size in choices(said, "PageSize") {
        let known = PAPERS.iter().find(|(driver, _, _)| *driver == size);
        if let Some((_, paper, _)) = known
            && !papers.contains(paper)
        {
            papers.push(*paper);
        }
    }
    let info = option(options, "printer-info").filter(|info| !info.trim().is_empty());
    let duplex = choices(said, "Duplex");
    Printer {
        name: info.unwrap_or_else(|| id.replace('_', " ")),
        is_default,
        colour: kind & COLOUR != 0,
        both_sides: kind & BOTH_SIDES != 0 || duplex.iter().any(|c| c.starts_with("Duplex")),
        papers,
        id,
    }
}

/// Give `pdf` to the printer's queue.
pub(super) async fn print(job: &Job, pdf: Vec<u8>) -> Result<(), String> {
    if !is_name(&job.printer) || !names().await?.contains(&job.printer) {
        return Err("that printer is not there any more".to_string());
    }
    let copies = job.copies.to_string();
    let title = format!("-t{}", job.title);
    let mut args = vec!["-d", &job.printer, "-n", &copies, &title];
    let sides = match job.sides {
        Sides::One => "sides=one-sided",
        Sides::LongEdge => "sides=two-sided-long-edge",
        Sides::ShortEdge => "sides=two-sided-short-edge",
    };
    args.extend(["-o", sides]);
    if !job.colour {
        // The standard's word, and the drivers'.
        args.extend(["-o", "print-color-mode=monochrome", "-o", "ColorModel=Gray"]);
    }
    let paper = PAPERS
        .iter()
        .find(|(_, paper, _)| Some(*paper) == job.paper);
    let paper = paper.map(|(_, _, cups)| format!("media={cups}"));
    if let Some(paper) = &paper {
        args.extend(["-o", paper]);
    }
    run("lp", &args, &pdf).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: &str = "copies=1 device-uri=ipp://10.0.0.9/ printer-info='Ana\\'s \"big\" HP' \
                           printer-location printer-make-and-model='HP (w/ options)' printer-type=8425500";
    const CHOICES: &str = "\
PageSize/Media Size: Letter Custom.WIDTHxHEIGHT 11x17 Tabloid *A4 A2 4x6
Resolution/Output Resolution: *600dpi
Duplex/2-Sided Printing: *None DuplexNoTumble DuplexTumble
";

    #[test]
    fn a_printer_is_read_as_cups_tells_it() {
        assert_eq!(
            printer("Office_HP".into(), true, OPTIONS, CHOICES),
            Printer {
                id: "Office_HP".into(),
                name: "Ana's \"big\" HP".into(),
                is_default: true,
                colour: true,
                both_sides: true,
                papers: vec!["a4", "letter", "tabloid", "4x6"],
            }
        );
        let bare = printer("Old_one".into(), false, "", "");
        assert_eq!(bare.name, "Old one");
        assert!(!bare.colour && !bare.both_sides && bare.papers.is_empty());
        assert_eq!(
            option("a=1 printer-info=", "printer-info").as_deref(),
            Some("")
        );
    }

    #[test]
    fn a_name_is_no_option() {
        assert_eq!(default_of("system default destination: HP\n"), Some("HP"));
        assert_eq!(default_of("no system default destination\n"), None);
        assert!(is_name("HP_LaserJet-4.local"));
        for wrong in ["", "-o", "a b", "a/b", "a'b", "a\nb"] {
            assert!(!is_name(wrong), "{wrong:?}");
        }
    }

    #[test]
    fn every_paper_is_one_of_the_protocols() {
        for (_, paper, _) in PAPERS {
            assert!(pocketdesk_core::protocol::print::paper(paper).is_some());
        }
    }
}
