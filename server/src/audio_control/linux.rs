//! Desktop audio control for the phone (Tier-3 #16).
//!
//! Volume sync + output-device routing for the desktop's default sink.
//! Hyprland IPC (`dispatch setvolume`) is deliberately NOT the mechanism:
//! socket1 write dispatchers are broken upstream since 0.56's Lua IPC
//! rewrite (hyprwm/Hyprland#16224), so we talk to the sound server directly
//! — `wpctl` (wireplumber) first, `pactl` as fallback. Both are spawning
//! CLI tools; every function here blocks, so callers use `spawn_blocking`.

use serde_json::{Value, json};
use std::process::Command;

use super::apps::{self, Change, Stream};

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        // Numbers with a point: in a language with a decimal comma pactl's
        // JSON is not JSON.
        .env("LC_ALL", "C.UTF-8")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{program} {:?}: exit {} {}",
            args,
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Parse `wpctl get-volume` output: `Volume: 0.4516` plus optional `MUTED`.
pub fn parse_wpctl_volume(line: &str) -> Option<(u32, bool)> {
    let muted = line.contains("MUTED");
    let frac = line.split_whitespace().nth(1)?.parse::<f64>().ok()?;
    Some(((frac * 100.0).round().clamp(0.0, 100.0) as u32, muted))
}

/// The outputs in `pactl -f json list sinks`, each with the name a person
/// knows it by; one with none goes by its technical name.
fn parse_sinks_json(out: &str) -> Vec<Value> {
    let Ok(Value::Array(all)) = serde_json::from_str(out) else {
        return Vec::new();
    };
    all.iter()
        .filter_map(|sink| {
            let index = sink.get("index")?.as_u64()?;
            let name = sink.get("name")?.as_str()?;
            let description = sink
                .get("description")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|d| !d.is_empty() && *d != "(null)")
                .unwrap_or(name);
            Some(json!({ "index": index, "name": name, "description": description }))
        })
        .collect()
}

/// Parse one `pactl list short sinks` row: index, name, driver, format and
/// state. It has no name for people (its last column is `RUNNING` or
/// `SUSPENDED`), so the technical one stands in.
pub fn parse_sink_line(line: &str) -> Option<Value> {
    let mut cols = line.split('\t');
    let index: u32 = cols.next()?.trim().parse().ok()?;
    let name = cols.next()?.trim();
    Some(json!({ "index": index, "name": name, "description": name }))
}

/// The outputs, by `pactl`'s whole list, or its short one where it is too
/// old to give JSON (before 16).
fn read_sinks() -> Vec<Value> {
    let whole = run("pactl", &["-f", "json", "list", "sinks"])
        .map(|out| parse_sinks_json(&out))
        .unwrap_or_default();
    if !whole.is_empty() {
        return whole;
    }
    run("pactl", &["list", "short", "sinks"])
        .map(|out| out.lines().filter_map(parse_sink_line).collect())
        .unwrap_or_default()
}

fn default_sink_name() -> Option<String> {
    run("pactl", &["get-default-sink"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn status() -> Result<Value, String> {
    // Volume/mute: wpctl's default-sink token is the most reliable.
    let volume_line = run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
    let (volume, muted) = parse_wpctl_volume(&volume_line)
        .ok_or_else(|| format!("unparsable wpctl get-volume output: {volume_line:?}"))?;
    let mut result = json!({ "ok": true, "volume": volume, "muted": muted });
    if let Some(default) = default_sink_name() {
        result["sink"] = json!(default);
    }
    Ok(result)
}

/// `percent` is 0..=100 (wpctl also accepts >100 for boost; we clamp).
pub fn set_volume(percent: u32) -> Result<(), String> {
    let percent = percent.min(100);
    run(
        "wpctl",
        &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{percent}%")],
    )?;
    Ok(())
}

pub fn set_muted(muted: bool) -> Result<(), String> {
    run(
        "wpctl",
        &[
            "set-mute",
            "@DEFAULT_AUDIO_SINK@",
            if muted { "1" } else { "0" },
        ],
    )?;
    Ok(())
}

/// Enumerate sinks with the default flagged.
pub fn sinks() -> Result<Value, String> {
    let default = default_sink_name().unwrap_or_default();
    let mut list = read_sinks();
    for sink in &mut list {
        sink["isDefault"] = json!(sink["name"] == default.as_str());
    }
    if list.is_empty() {
        return Err("no sinks enumerated (pactl missing or silent)".to_string());
    }
    Ok(json!({ "ok": true, "sinks": list, "default": default }))
}

/// Route the default output to `name` (a `pactl` sink name; the index form
/// works too since pactl accepts both).
pub fn select_sink(name: String) -> Result<(), String> {
    run("pactl", &["set-default-sink", &name])?;
    Ok(())
}

/// The streams in `pactl -f json list sink-inputs`, each with its index.
/// One that belongs to no program (a loopback) is left out. `None` for an
/// answer that cannot be read, which is not "no streams".
fn parse_streams(out: &str) -> Option<Vec<(u64, Stream)>> {
    let Ok(Value::Array(all)) = serde_json::from_str(out) else {
        return None;
    };
    let streams = all
        .iter()
        .filter_map(|input| {
            let index = input.get("index")?.as_u64()?;
            let said = |key: &str| {
                input
                    .get("properties")?
                    .get(key)?
                    .as_str()
                    .filter(|said| apps::shown(said).is_some())
            };
            let program = said("application.process.binary");
            let name = said("application.name");
            // Whole, not as shown: two long names may differ at their ends.
            let id = match (program, name) {
                (Some(program), Some(name)) if runs_others(program) => format!("{program}/{name}"),
                _ => program.or(name)?.to_string(),
            };
            let volume = input
                .get("volume")?
                .as_object()?
                .values()
                .filter_map(|channel| {
                    let percent = channel.get("value_percent")?.as_str()?;
                    percent.trim().trim_end_matches('%').parse::<u32>().ok()
                })
                .max()?;
            Some((
                index,
                Stream {
                    name: apps::shown(name_of(name, program).unwrap_or(&id))?,
                    id,
                    volume: volume.min(100),
                    muted: input.get("mute").and_then(Value::as_bool) == Some(true),
                    playing: input.get("corked").and_then(Value::as_bool) != Some(true),
                },
            ))
        })
        .collect();
    Some(streams)
}

/// Whether `program` is what runs other programs: each is one of its own.
fn runs_others(program: &str) -> bool {
    ["wine", "python", "java", "electron", "node"]
        .iter()
        .any(|runner| program.starts_with(runner))
}

/// What a person knows a program by: the name it gives itself, unless that
/// is the name of what it was built with (Electron's programs all say
/// "Chromium", those over ALSA "ALSA plug-in [mpv]").
fn name_of<'a>(name: Option<&'a str>, program: Option<&'a str>) -> Option<&'a str> {
    let borrowed = |name: &str| {
        name.starts_with("ALSA plug-in")
            || name.starts_with("WEBRTC")
            || ["Chromium", "Electron", "SDL Application", "OpenAL Soft"].contains(&name)
    };
    let chromium = program.is_some_and(|p| p.to_lowercase().starts_with("chromium"));
    let own = name.filter(|name| !borrowed(name) || (*name == "Chromium" && chromium));
    own.or(program).or(name)
}

fn streams() -> Result<Vec<(u64, Stream)>, String> {
    let out = run("pactl", &["-f", "json", "list", "sink-inputs"])
        .map_err(|e| format!("Each program's volume needs pactl 16 or newer: {e}"))?;
    parse_streams(&out)
        .ok_or_else(|| "The sound server's list of programs could not be read".into())
}

/// The programs that have a stream open, with the volume of each.
pub fn apps() -> Result<Value, String> {
    Ok(apps::answer(
        streams()?.into_iter().map(|(_, stream)| stream).collect(),
    ))
}

/// Change every stream of the program `app`.
pub fn change_app(app: &str, change: Change) -> Result<(), String> {
    let mut found = false;
    let mut failed = Vec::new();
    for (index, stream) in streams()? {
        if stream.id != app {
            continue;
        }
        let at = index.to_string();
        let done = match change {
            Change::Volume(percent) => run(
                "pactl",
                &["set-sink-input-volume", &at, &format!("{percent}%")],
            ),
            Change::Muted(muted) => run(
                "pactl",
                &["set-sink-input-mute", &at, if muted { "1" } else { "0" }],
            ),
        };
        match done {
            Ok(_) => found = true,
            Err(e) => failed.push((index, e)),
        }
    }
    if !failed.is_empty() {
        // One that ended between the list and the change is no failure; one
        // still there was not changed.
        let there = streams()?;
        if let Some((_, e)) = failed
            .into_iter()
            .find(|(index, _)| there.iter().any(|(i, _)| i == index))
        {
            return Err(e);
        }
    }
    if found {
        Ok(())
    } else {
        Err(apps::GONE.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_goes_by_its_program() {
        let input = |index: u32, properties: Value| {
            json!({
                "index": index, "mute": index == 2, "corked": index == 2,
                "volume": {
                    "front-left": {"value": 29491, "value_percent": "45%", "db": "-20.81 dB"},
                    "front-right": {"value": 32768, "value_percent": "50%", "db": "-18.06 dB"},
                },
                "properties": properties,
            })
        };
        let out = json!([
            input(1, json!({"application.name": "Firefox", "application.process.binary": "firefox"})),
            input(2, json!({"application.name": "Chromium", "application.process.binary": "Discord"})),
            input(3, json!({"application.name": "Chromium", "application.process.binary": "chromium-browser"})),
            input(4, json!({"application.name": "ALSA plug-in [mpv]", "application.process.binary": "mpv"})),
            input(5, json!({"application.name": "Rhythmbox"})),
            input(6, json!({"media.name": "Loopback from USB"})),
            {"index": 7, "properties": {"application.name": "no volume"}},
        ]);
        let streams = parse_streams(&out.to_string()).unwrap();
        let said: Vec<(u64, &str, &str)> = streams
            .iter()
            .map(|(i, s)| (*i, s.id.as_str(), s.name.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (1, "firefox", "Firefox"),
                (2, "Discord", "Discord"),
                (3, "chromium-browser", "Chromium"),
                (4, "mpv", "mpv"),
                (5, "Rhythmbox", "Rhythmbox"),
            ]
        );
        assert_eq!(streams[0].1.volume, 50);
        assert!(!streams[0].1.muted && streams[0].1.playing);
        assert!(streams[1].1.muted && !streams[1].1.playing);
        assert_eq!(parse_streams("Sink Input #5"), None);
        assert_eq!(parse_streams("[]"), Some(Vec::new()), "nothing plays");
        // Chromium's calls are Chromium's too, not their library's.
        assert_eq!(
            name_of(Some("WEBRTC VoiceEngine"), Some("chromium-browser")),
            Some("chromium-browser")
        );
        // Two games in Wine are two, and one game's streams are one.
        let game = |name: &str| json!({"application.name": name, "application.process.binary": "wine64-preloader"});
        let games = [
            input(1, game("a.exe")),
            input(2, game("b.exe")),
            input(3, game("a.exe")),
        ];
        let games = parse_streams(&json!(games).to_string()).unwrap();
        assert_ne!(games[0].1.id, games[1].1.id);
        assert_eq!(games[0].1.id, games[2].1.id);
        assert_eq!(games[1].1.name, "b.exe");
        // Two whose names differ past what is shown are still two.
        let long = |end: &str| json!({"application.process.binary": "x".repeat(70) + end});
        let two =
            parse_streams(&json!([input(1, long("a")), input(2, long("b"))]).to_string()).unwrap();
        assert_ne!(two[0].1.id, two[1].1.id);
        assert_eq!(two[0].1.name, "x".repeat(64));
    }

    /// Live: a program's sound is found, turned down and muted, and one
    /// that plays nothing is said to be gone. Needs a sound server; plays
    /// silence.
    #[test]
    #[ignore = "needs a sound server"]
    fn a_program_that_plays_is_turned_down() {
        let mut player = Command::new("pacat")
            .args(["--playback", "--raw", "/dev/zero"])
            .env("PULSE_PROP", "application.name=PocketdeskTest")
            .spawn()
            .expect("pacat");
        let mine = || {
            let all = apps().unwrap();
            let list = all["apps"].as_array().unwrap().clone();
            list.into_iter().find(|a| a["id"] == "pacat")
        };
        let found = (0..50).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            mine()
        });
        let outcome = std::panic::catch_unwind(|| {
            assert!(found.is_some(), "pacat is not among the programs");
            change_app("pacat", Change::Volume(37)).unwrap();
            change_app("pacat", Change::Muted(true)).unwrap();
            let now = mine().unwrap();
            assert_eq!((&now["volume"], &now["muted"]), (&json!(37), &json!(true)));
            change_app("pacat", Change::Muted(false)).unwrap();
            assert_eq!(mine().unwrap()["muted"], false);
            assert_eq!(
                change_app("no-such-program", Change::Volume(1)),
                Err(apps::GONE.to_string())
            );
        });
        let _ = player.kill();
        let _ = player.wait();
        outcome.unwrap();
    }

    #[test]
    fn parses_wpctl_volume_output() {
        assert_eq!(parse_wpctl_volume("Volume: 0.4516"), Some((45, false)));
        assert_eq!(
            parse_wpctl_volume("Volume: 1.0000 MUTED"),
            Some((100, true))
        );
        assert_eq!(parse_wpctl_volume("Volume: 0.0000"), Some((0, false)));
        assert_eq!(parse_wpctl_volume("garbage"), None);
    }

    #[test]
    fn parses_pactl_sink_rows() {
        let v =
            parse_sink_line("5\talsa_output.pci-0000_00_1f.3.analog-stereo\tmodule-alsa-card.c\t")
                .unwrap();
        assert_eq!(v["index"], 5);
        assert_eq!(v["name"], "alsa_output.pci-0000_00_1f.3.analog-stereo");
        let whole = parse_sink_line("5\tspeaker\tPipeWire\tfloat32le 2ch 48000Hz\tSUSPENDED");
        assert_eq!(whole.unwrap()["description"], "speaker", "not its state");
        assert!(parse_sink_line("not-a-row").is_none());
    }

    #[test]
    fn outputs_go_by_the_name_a_person_knows() {
        let out = r#"[
            {"index": 5, "state": "RUNNING", "name": "alsa_output.usb", "description": "USB Headphones"},
            {"index": 7, "state": "SUSPENDED", "name": "alsa_output.hdmi", "description": "(null)"},
            {"index": 9, "state": "IDLE", "name": "null_sink"},
            {"state": "IDLE"}
        ]"#;
        assert_eq!(
            parse_sinks_json(out),
            [
                json!({"index": 5, "name": "alsa_output.usb", "description": "USB Headphones"}),
                json!({"index": 7, "name": "alsa_output.hdmi", "description": "alsa_output.hdmi"}),
                json!({"index": 9, "name": "null_sink", "description": "null_sink"}),
            ]
        );
        assert!(
            parse_sinks_json("Sink #5").is_empty(),
            "an old pactl's answer"
        );
    }

    #[test]
    fn volume_clamps_above_100() {
        assert_eq!(parse_wpctl_volume("Volume: 1.5000"), Some((100, false)));
    }
}
