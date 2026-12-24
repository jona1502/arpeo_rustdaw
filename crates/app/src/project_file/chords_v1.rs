//! Version 1 zu 2: Akkorde waren ein Name ab einer Stelle (`{at, name}`), jetzt sind sie Zahlen
//! mit Dauer (ADR 0042). Ein Akkord gilt bis zum nächsten, der letzte einen 4/4 Takt lang.
//! Ein unlesbarer Name wird verworfen und gemeldet.

use rustdaw_analysis::theory::ChordQuality;
use rustdaw_model::{ChordSym, PPQ, Repair, Tick};
use serde_json::{Value, json};

/// Dauer des letzten Akkords.
const LAST_LENGTH: u64 = 4 * PPQ;

/// Liest die Tonklasse am Anfang von `name` und gibt den Rest mit. `H` ist die deutsche
/// Schreibweise von `B`.
fn pitch(name: &str) -> Option<(u8, &str)> {
    let mut chars = name.chars();
    let natural: u8 = match chars.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' | 'H' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    for (sign, step) in [("#", 1), ("♯", 1), ("b", 11), ("♭", 11)] {
        if let Some(rest) = rest.strip_prefix(sign) {
            return Some(((natural + step) % 12, rest));
        }
    }
    Some((natural, rest))
}

/// Die Akkordart zu einem Kürzel.
fn kind(symbol: &str) -> Option<u8> {
    let symbol = match symbol {
        "maj" => "",
        "min" => "m",
        other => other,
    };
    let index = ChordQuality::ALL
        .iter()
        .position(|q| q.symbol() == symbol)?;
    u8::try_from(index).ok()
}

/// Liest einen Namen wie `Am7`, `Bbmaj7` oder `C/E`.
pub(super) fn parse_chord(name: &str) -> Option<ChordSym> {
    let (root, rest) = pitch(name.trim())?;
    if let Some(kind) = kind(rest) {
        return Some(ChordSym {
            root,
            kind,
            bass: None,
        });
    }
    // Erst jetzt am Schrägstrich trennen, `6/9` ist eine Akkordart.
    let (symbol, bass) = rest.rsplit_once('/')?;
    let (bass, "") = pitch(bass)? else {
        return None;
    };
    Some(ChordSym {
        root,
        kind: kind(symbol)?,
        bass: Some(bass),
    })
}

/// Ersetzt `project.chords`. Ein Stand ohne diese Liste bleibt unverändert.
pub(super) fn migrate(value: &mut Value) -> Result<Vec<Repair>, String> {
    let Some(chords) = value.pointer_mut("/project/chords") else {
        return Ok(Vec::new());
    };
    let marks = chords.as_array().ok_or("Akkorde sind keine Liste")?;
    let mut marks: Vec<(u64, &str)> = marks
        .iter()
        .map(|mark| {
            (
                mark.get("at").and_then(Value::as_u64).unwrap_or(0),
                mark.get("name").and_then(Value::as_str).unwrap_or(""),
            )
        })
        .collect();
    marks.sort_by_key(|&(at, _)| at);
    let mut events = Vec::with_capacity(marks.len());
    let mut repairs = Vec::new();
    for (i, &(at, name)) in marks.iter().enumerate() {
        let length = marks.get(i + 1).map_or(LAST_LENGTH, |&(next, _)| next - at);
        match parse_chord(name) {
            // Von zweien an derselben Stelle gilt der spätere, der frühere hat keine Dauer.
            Some(chord) if length > 0 => events.push(json!({
                "id": i,
                "start": at,
                "length": length,
                "chord": chord,
            })),
            Some(_) => {}
            None => repairs.push(Repair::ChordName(Tick(at))),
        }
    }
    *chords = Value::Array(events);
    Ok(repairs)
}
