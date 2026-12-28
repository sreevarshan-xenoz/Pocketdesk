//! The volume of each program that plays sound, as both backends answer it:
//! a program is one row, however many streams it has open, and a change goes
//! to all of them.

use serde_json::{Value, json};

/// The most programs one answer lists.
const MAX_APPS: usize = 32;
/// The longest name a program is shown by, in characters.
const MAX_NAME: usize = 64;
/// The longest id a request may name, in bytes: a file's name fits, with
/// that of what it runs.
const MAX_ID: usize = 512;

/// Said when a program named by the phone has no stream now.
pub(super) const GONE: &str = "That program is not playing anything any more";

/// One stream of a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stream {
    /// Names its program, on this computer: the same for all its streams.
    pub(super) id: String,
    pub(super) name: String,
    /// 0..=100.
    pub(super) volume: u32,
    pub(super) muted: bool,
    pub(super) playing: bool,
}

/// What to change of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// 0..=100.
    Volume(u32),
    Muted(bool),
}

/// The change an `action` of the phone's asks for, and of which program.
pub fn requested(action: &str, body: &Value) -> Result<(String, Change), String> {
    let app = body
        .get("app")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= MAX_ID)
        .ok_or_else(|| format!("{action} requires {{app}}"))?;
    let change = if action == "setAppVolume" {
        body.get("volume")
            .and_then(Value::as_u64)
            .map(|v| Change::Volume(v.min(100) as u32))
            .ok_or("setAppVolume requires {volume: 0..100}")?
    } else {
        body.get("muted")
            .and_then(Value::as_bool)
            .map(Change::Muted)
            .ok_or("setAppMuted requires {muted: bool}")?
    };
    Ok((app.to_string(), change))
}

/// The answer to a change that was made.
pub fn changed(app: &str, change: Change) -> Value {
    match change {
        Change::Volume(volume) => json!({ "ok": true, "app": app, "volume": volume }),
        Change::Muted(muted) => json!({ "ok": true, "app": app, "muted": muted }),
    }
}

/// `name` as one short line, or `None` when nothing of it is left.
pub(crate) fn shown(name: &str) -> Option<String> {
    let plain: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let short: String = plain.trim().chars().take(MAX_NAME).collect();
    let short = short.trim_end();
    (!short.is_empty()).then(|| short.to_string())
}

/// The programs of `streams`, by name: as loud as the loudest stream of
/// each, muted when all are, playing when one is.
pub(super) fn answer(streams: Vec<Stream>) -> Value {
    let mut apps: Vec<Stream> = Vec::new();
    for stream in streams {
        match apps.iter_mut().find(|app| app.id == stream.id) {
            Some(app) => {
                app.volume = app.volume.max(stream.volume);
                app.muted &= stream.muted;
                app.playing |= stream.playing;
            }
            None if stream.id.is_empty() || stream.id.len() > MAX_ID => {}
            None => apps.push(stream),
        }
    }
    // Those that play first, should there be more than fit.
    apps.sort_by_key(|app| !app.playing);
    apps.truncate(MAX_APPS);
    apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));
    let apps: Vec<Value> = apps
        .into_iter()
        .map(|app| {
            json!({
                "id": app.id,
                "name": app.name,
                "volume": app.volume.min(100),
                "muted": app.muted,
                "playing": app.playing,
            })
        })
        .collect();
    json!({ "ok": true, "apps": apps })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(id: &str, name: &str, volume: u32, muted: bool, playing: bool) -> Stream {
        Stream {
            id: id.into(),
            name: name.into(),
            volume,
            muted,
            playing,
        }
    }

    #[test]
    fn a_program_is_one_row_however_many_streams_it_has() {
        let said = answer(vec![
            stream("vlc", "VLC", 30, true, false),
            stream("firefox", "Firefox", 40, true, false),
            stream("firefox", "Firefox", 70, false, true),
            stream("", "nobody", 1, false, true),
        ]);
        assert_eq!(
            said,
            json!({"ok": true, "apps": [
                {"id": "firefox", "name": "Firefox", "volume": 70, "muted": false, "playing": true},
                {"id": "vlc", "name": "VLC", "volume": 30, "muted": true, "playing": false},
            ]})
        );
        assert_eq!(answer(Vec::new()), json!({"ok": true, "apps": []}));
    }

    #[test]
    fn those_that_play_are_kept_when_there_are_too_many() {
        let mut many: Vec<Stream> = (0..40)
            .map(|i| stream(&format!("a{i}"), "Quiet", 10, false, false))
            .collect();
        many.push(stream("z", "Zed", 10, false, true));
        let said = answer(many);
        let apps = said["apps"].as_array().unwrap();
        assert_eq!(apps.len(), MAX_APPS);
        assert_eq!(apps.last().unwrap()["id"], "z");
    }

    #[test]
    fn a_change_names_its_program_and_what_to_change() {
        assert_eq!(
            requested("setAppVolume", &json!({"app": "vlc", "volume": 250})),
            Ok(("vlc".into(), Change::Volume(100)))
        );
        assert_eq!(
            requested("setAppMuted", &json!({"app": "vlc", "muted": true})),
            Ok(("vlc".into(), Change::Muted(true)))
        );
        for (action, body) in [
            ("setAppVolume", json!({"volume": 5})),
            ("setAppVolume", json!({"app": "vlc"})),
            ("setAppVolume", json!({"app": "vlc", "volume": -5})),
            ("setAppMuted", json!({"app": "vlc", "muted": 1})),
            ("setAppMuted", json!({"app": "", "muted": true})),
            (
                "setAppMuted",
                json!({"app": "x".repeat(600), "muted": true}),
            ),
        ] {
            assert!(requested(action, &body).is_err(), "{action} {body}");
        }
        assert_eq!(
            changed("vlc", Change::Muted(false)),
            json!({"ok": true, "app": "vlc", "muted": false})
        );
    }

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(shown(" Fire\nfox "), Some("Fire fox".into()));
        assert_eq!(shown("\u{7}  "), None);
        assert_eq!(shown(&"é".repeat(90)).unwrap().chars().count(), MAX_NAME);
    }
}
