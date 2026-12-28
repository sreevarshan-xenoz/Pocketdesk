//! Windows backend for [`super`]: Core Audio endpoints, answering with the
//! same JSON the Linux backend produces (`sink`/`name` carry the endpoint ID,
//! `description` the name Windows shows).

use serde_json::{Value, json};

use super::apps::{self, Change, Stream};
use crate::platform::app_volume_windows as mixer;
use crate::platform::audio_windows as endpoints;

fn reason(e: anyhow::Error) -> String {
    format!("{e:#}")
}

pub fn status() -> Result<Value, String> {
    let (volume, muted, default) = endpoints::default_volume().map_err(reason)?;
    Ok(json!({ "ok": true, "volume": volume, "muted": muted, "sink": default }))
}

/// `percent` is 0..=100.
pub fn set_volume(percent: u32) -> Result<(), String> {
    endpoints::set_default_volume(percent).map_err(reason)
}

pub fn set_muted(muted: bool) -> Result<(), String> {
    endpoints::set_default_muted(muted).map_err(reason)
}

/// Enumerate outputs with the default flagged.
pub fn sinks() -> Result<Value, String> {
    let outputs = endpoints::outputs().map_err(reason)?;
    if outputs.is_empty() {
        return Err("no active audio output devices".to_string());
    }
    let default = outputs
        .iter()
        .find(|e| e.is_default)
        .map(|e| e.id.clone())
        .unwrap_or_default();
    let list: Vec<Value> = outputs
        .iter()
        .enumerate()
        .map(|(index, e)| {
            json!({
                "index": index,
                "name": e.id,
                "description": e.name,
                "isDefault": e.is_default,
            })
        })
        .collect();
    Ok(json!({ "ok": true, "sinks": list, "default": default }))
}

/// Route the default output to the endpoint whose ID is `name`.
pub fn select_sink(name: String) -> Result<(), String> {
    endpoints::set_default(&name).map_err(reason)
}

/// The programs in Windows' volume mixer, with the volume of each.
pub fn apps() -> Result<Value, String> {
    let sessions = mixer::sessions().map_err(reason)?;
    Ok(apps::answer(
        sessions
            .into_iter()
            .filter_map(|session| {
                let (volume, muted) = session.level().ok()?;
                Some(Stream {
                    playing: session.playing,
                    id: session.id,
                    name: session.name,
                    volume,
                    muted,
                })
            })
            .collect(),
    ))
}

/// Change every session of the program `app`.
pub fn change_app(app: &str, change: Change) -> Result<(), String> {
    let mut found = false;
    let mut failed = None;
    for session in mixer::sessions().map_err(reason)? {
        if session.id != app {
            continue;
        }
        let done = match change {
            Change::Volume(percent) => session.set_volume(percent),
            Change::Muted(muted) => session.set_muted(muted),
        };
        match done {
            Ok(()) => found = true,
            // One that ended between the list and the change is no failure;
            // one that can still be read was not changed.
            Err(e) if session.level().is_ok() => failed = Some(e.message()),
            Err(_) => {}
        }
    }
    match failed {
        Some(e) => Err(e),
        None if found => Ok(()),
        None => Err(apps::GONE.to_string()),
    }
}
