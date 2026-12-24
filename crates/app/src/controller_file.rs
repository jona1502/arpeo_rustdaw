//! Die MIDI Zuweisungen eines Projekts in `<Name>.controller.json` neben der Projektdatei
//! (ADR 0071).
//!
//! ```json
//! { "version": 1, "controllers": [
//!   { "channel": 1, "cc": 21, "target": "volume", "track": 3 },
//!   { "channel": 1, "cc": "pitch", "target": "effect", "track": 3, "slot": 2,
//!     "effect": "EQ", "param": 0 },
//!   { "channel": 1, "cc": 7, "target": "plugin", "instance": 9, "param": 4 }
//! ] }
//! ```
//!
//! Kanäle zählen ab 1, ohne `track` ist ein Effekt am Master. Die Datei darf jeder von Hand
//! ändern: was nicht passt, wird übersprungen und gemeldet, der Rest gilt.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use rustdaw_model::{INSERT_SLOTS, TrackId};
use rustdaw_plugins::private_fs::write_atomic;
use rustdaw_ui::fx_params::FxKind;
use rustdaw_ui::midi_learn::{ControlTarget, MidiControl, MidiMap, PITCH};
use rustdaw_ui::popup::effect_logic::InsertOwner;
use serde_json::{Value, json};

const VERSION: u64 = 1;
/// So groß darf die Datei höchstens sein, weit mehr als alle Controller aller Kanäle brauchen.
const MAX_BYTES: u64 = 1024 * 1024;

/// Die Datei zur Projektdatei `project`.
pub fn path_for(project: &Path) -> PathBuf {
    project.with_extension("controller.json")
}

/// Schreibt die Zuweisungen, ohne welche entfernt es die Datei. Liegt dort eine, die nicht die
/// eigene ist (`own`), bekommt sie vorher einen freien Namen, den der Text nennt.
///
/// # Errors
///
/// Wenn sich die Datei nicht schreiben, entfernen oder umbenennen lässt.
pub fn save(project: &Path, map: &MidiMap, own: bool) -> io::Result<Option<String>> {
    let path = path_for(project);
    let aside = if own { None } else { set_aside(&path)? };
    if map.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(aside),
        };
    }
    write_atomic(&path, encode(map).as_bytes())?;
    Ok(aside)
}

/// Benennt die fremde Datei `path` um, wenn es sie gibt: `p.controller.alt.json`, dann
/// `p.controller.alt 2.json` und so weiter.
fn set_aside(path: &Path) -> io::Result<Option<String>> {
    let taken = |path: &Path| match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    };
    if !taken(path)? {
        return Ok(None);
    }
    for n in 1..1000 {
        let to = path.with_extension(match n {
            1 => "alt.json".to_owned(),
            n => format!("alt {n}.json"),
        });
        if !taken(&to)? {
            std::fs::rename(path, &to)?;
            let name = to.file_name().unwrap_or_default().to_string_lossy();
            let text = format!("Fremde MIDI Zuweisungen liegen jetzt in {name}");
            return Ok(Some(text));
        }
    }
    Err(io::Error::other("zu viele alte Dateien"))
}

/// Liest die Zuweisungen. Fehlt die Datei, gibt es keine. Der Text sagt, was nicht ging.
pub fn load(project: &Path) -> (MidiMap, Option<String>) {
    let none = |reason: String| {
        let text = format!("MIDI Zuweisungen nicht gelesen: {reason}");
        (MidiMap::default(), Some(text))
    };
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path_for(project))
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes));
    match read {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (MidiMap::default(), None),
        Err(e) => return none(e.to_string()),
        Ok(_) if bytes.len() as u64 > MAX_BYTES => return none("die Datei ist zu groß".into()),
        Ok(_) => {}
    }
    match decode(&bytes) {
        Err(reason) => none(reason),
        Ok((map, 0)) => (map, None),
        Ok((map, skipped)) => {
            let text = format!("{skipped} MIDI Zuweisungen sind unbekannt und fehlen");
            (map, Some(text))
        }
    }
}

fn encode(map: &MidiMap) -> String {
    let controllers: Vec<Value> = map
        .entries()
        .iter()
        .filter_map(|&(control, target)| {
            let mut entry = target_value(target)?;
            entry["channel"] = json!(control.channel() + 1);
            entry["cc"] = match control.number() {
                PITCH => json!("pitch"),
                number => json!(number),
            };
            Some(entry)
        })
        .collect();
    let file = json!({ "version": VERSION, "controllers": controllers });
    format!("{file:#}\n")
}

fn target_value(target: ControlTarget) -> Option<Value> {
    Some(match target {
        ControlTarget::TrackVolume(id) => json!({ "target": "volume", "track": id.0 }),
        ControlTarget::TrackPan(id) => json!({ "target": "pan", "track": id.0 }),
        ControlTarget::MasterVolume => json!({ "target": "master" }),
        ControlTarget::Effect { key, kind, index } => {
            let mut value = json!({
                "target": "effect", "slot": key.1, "effect": kind.name()?, "param": index,
            });
            if let Some(id) = key.0.track() {
                value["track"] = json!(id.0);
            }
            value
        }
        ControlTarget::Plugin { instance, param } => {
            json!({ "target": "plugin", "instance": instance, "param": param })
        }
    })
}

/// Die Zuweisungen und wie viele Einträge sich nicht lesen ließen.
fn decode(bytes: &[u8]) -> Result<(MidiMap, usize), String> {
    let file: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    match file["version"].as_u64() {
        Some(VERSION) => {}
        Some(newer) if newer > VERSION => {
            return Err("die Datei stammt von einer neueren Version".to_owned());
        }
        _ => return Err("die Version fehlt".to_owned()),
    }
    let Some(entries) = file["controllers"].as_array() else {
        return Err("die Liste fehlt".to_owned());
    };
    let mut map = MidiMap::default();
    let mut skipped = 0;
    for entry in entries {
        match control_of(entry).zip(target_of(entry)) {
            Some((control, target)) => map.assign(control, target),
            None => skipped += 1,
        }
    }
    Ok((map, skipped))
}

fn small<T: TryFrom<u64>>(value: &Value) -> Option<T> {
    T::try_from(value.as_u64()?).ok()
}

fn control_of(entry: &Value) -> Option<MidiControl> {
    let number = match entry["cc"].as_str() {
        Some("pitch") => PITCH,
        Some(_) => return None,
        None => small(&entry["cc"]).filter(|&n: &u8| n != PITCH)?,
    };
    MidiControl::new(small::<u8>(&entry["channel"])?.checked_sub(1)?, number)
}

fn target_of(entry: &Value) -> Option<ControlTarget> {
    let track = || small(&entry["track"]).map(TrackId);
    Some(match entry["target"].as_str()? {
        "volume" => ControlTarget::TrackVolume(track()?),
        "pan" => ControlTarget::TrackPan(track()?),
        "master" => ControlTarget::MasterVolume,
        "effect" => {
            let owner = match &entry["track"] {
                Value::Null => InsertOwner::Master,
                _ => InsertOwner::Track(track()?),
            };
            let slot = small(&entry["slot"]).filter(|&slot: &usize| slot < INSERT_SLOTS)?;
            let kind = FxKind::from_name(entry["effect"].as_str()?)?;
            let index = small(&entry["param"])?;
            kind.param(index)?;
            ControlTarget::Effect {
                key: (owner, slot),
                kind,
                index,
            }
        }
        "plugin" => ControlTarget::Plugin {
            instance: entry["instance"].as_u64()?,
            param: small(&entry["param"])?,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
