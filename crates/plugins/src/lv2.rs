//! Was Scanner und Host Prozess über LV2 gemeinsam wissen: ein Bündel öffnen, seine Plugins
//! beschreiben und ihre Anschlüsse lesen.
//!
//! LV2 beschreibt Plugins in Textdateien (Turtle), das Lesen führt also keinen Code des Plugins
//! aus. `lilv` ist trotzdem eine C Bibliothek, die Fremdes liest, deshalb läuft auch das nur im
//! Scanner und im Host Prozess, nie in der DAW (ADR 0058).

use std::path::Path;

use livi::lilv::node::Node;
use livi::lilv::plugin::Plugin as RawPlugin;
use livi::{PortType, World};

use crate::info::{PluginFormat, PluginInfo};
use crate::plugin_host::MAX_PORT_CHANNELS;

/// Namensraum des Kerns von LV2.
const CORE: &str = "http://lv2plug.in/ns/lv2core#";
const MIDI_EVENT: &str = "http://lv2plug.in/ns/ext/midi#MidiEvent";

/// Öffnet genau das Bündel unter `path`, ohne die übrigen installierten.
pub fn open_bundle(path: &Path) -> Result<World, String> {
    let path = path
        .to_str()
        .ok_or_else(|| format!("{} ist kein UTF-8", path.display()))?;
    let dir = format!("{}/", path.trim_end_matches('/'));
    let uri = livi::lilv::World::new().new_file_uri(None, &dir);
    let uri = uri.as_uri().ok_or("Pfad ohne URI")?;
    Ok(World::with_load_bundle(uri))
}

/// Ob ein Anschluss des Plugins eine Eigenschaft aus dem Kern von LV2 hat.
pub(crate) fn has_property(world: &World, plugin: &RawPlugin, index: usize, name: &str) -> bool {
    let property = world.raw().new_uri(&format!("{CORE}{name}"));
    plugin
        .port_by_index(index)
        .is_some_and(|p| p.has_property(&property))
}

/// Ob der Anschluss Ereignisse dieser Art versteht.
pub(crate) fn supports(world: &World, plugin: &RawPlugin, index: usize, event: &str) -> bool {
    let event = world.raw().new_uri(event);
    plugin
        .port_by_index(index)
        .is_some_and(|p| p.supports_event(&event))
}

/// Anschlüsse, die Noten annehmen.
pub(crate) fn midi_inputs(world: &World, plugin: &livi::Plugin) -> Vec<usize> {
    plugin
        .ports_with_type(PortType::AtomSequenceInput)
        .map(|p| p.index.0)
        .filter(|&i| supports(world, plugin.raw(), i, MIDI_EVENT))
        .collect()
}

/// Ob `livi` alle Regler richtig bedient. Grenzen in Vielfachen der Abtastrate rechnet es nicht um,
/// das Plugin bekäme falsche Werte, und an verkehrten Grenzen bricht es ab.
pub(crate) fn has_sound_ports(world: &World, plugin: &livi::Plugin) -> bool {
    plugin.ports_with_type(PortType::ControlInput).all(|p| {
        let min = p.min_value.unwrap_or(f32::NEG_INFINITY);
        let max = p.max_value.unwrap_or(f32::INFINITY);
        // Auch NaN fällt hier durch.
        min <= max && !has_property(world, plugin.raw(), p.index.0, "sampleRate")
    })
}

/// Liest die Plugins des Bündels unter `path`. Ein Bündel ohne Plugins (etwa nur mit Presets) ist
/// kein Fehler, eines, dessen Plugins Arpeo alle nicht laden kann, schon. Was keinen Audio Ausgang
/// oder zu viele hat, passt in keinen Platz und fehlt in der Liste.
pub fn scan_bundle(path: &Path) -> Result<Vec<PluginInfo>, String> {
    let world = open_bundle(path)?;
    let known: Vec<livi::Plugin> = world
        .iter_plugins()
        .filter(|p| has_sound_ports(&world, p))
        .collect();
    if known.is_empty() && world.raw().plugins().iter().count() > 0 {
        return Err("braucht Funktionen von LV2, die Arpeo nicht kennt".to_owned());
    }
    let max = MAX_PORT_CHANNELS as usize;
    let fits = |p: &&livi::Plugin| {
        let counts = p.port_counts();
        (1..=max).contains(&counts.audio_outputs) && counts.audio_inputs <= max
    };
    let found = known.iter().filter(fits);
    Ok(found.map(|p| describe(&world, p, path)).collect())
}

fn describe(world: &World, plugin: &livi::Plugin, path: &Path) -> PluginInfo {
    let raw = plugin.raw();
    let text = |n: Option<Node>| n.and_then(|n| n.as_str().map(str::to_owned));
    let number = |name: &str| {
        let values = raw.value(&world.raw().new_uri(&format!("{CORE}{name}")));
        values.iter().find_map(|n| n.as_int())
    };
    let version = match (number("minorVersion"), number("microVersion")) {
        (None, None) => String::new(),
        (minor, micro) => format!("{}.{}", minor.unwrap_or(0), micro.unwrap_or(0)),
    };
    // Nicht `raw.class()`: die Klassen kennt lilv nur aus dem Bündel des Standards, das hier nicht
    // geladen ist.
    let types = raw.value(
        &world
            .raw()
            .new_uri("http://www.w3.org/1999/02/22-rdf-syntax-ns#type"),
    );
    let is = |class: &str| {
        let mut uris = types.iter();
        uris.any(|t| t.as_uri().and_then(|t| t.strip_prefix(CORE)) == Some(class))
    };
    let class = ["InstrumentPlugin", "AnalyserPlugin"]
        .into_iter()
        .find(|c| is(c));
    let counts = plugin.port_counts();
    let shape = Shape {
        inputs: counts.audio_inputs,
        notes: !midi_inputs(world, plugin).is_empty(),
    };
    PluginInfo {
        format: PluginFormat::Lv2,
        path: path.to_path_buf(),
        id: plugin.uri(),
        name: plugin.name(),
        vendor: text(raw.author_name()).unwrap_or_default(),
        version,
        features: features(class.unwrap_or_default(), shape),
        audio_ports: None,
    }
}

/// Wie viele Audio Eingänge ein Plugin hat und ob es Noten nimmt.
#[derive(Clone, Copy, Debug)]
struct Shape {
    inputs: usize,
    notes: bool,
}

/// Übersetzt die Klasse eines LV2 Plugins in die Kategorien, die Arpeo von CLAP kennt.
fn features(class: &str, shape: Shape) -> Vec<String> {
    let kind = match class {
        "InstrumentPlugin" => "instrument",
        _ if shape.inputs == 0 && shape.notes => "instrument",
        "AnalyserPlugin" => "analyzer",
        _ if shape.inputs == 0 => return Vec::new(),
        _ => "audio-effect",
    };
    vec![kind.to_owned()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discover::tests::temp_dir;

    #[test]
    fn kinds_follow_class_and_ports() {
        let kind = |class, inputs, notes| {
            let shape = Shape { inputs, notes };
            features(class, shape).join(",")
        };
        assert_eq!(kind("ReverbPlugin", 2, false), "audio-effect");
        assert_eq!(kind("InstrumentPlugin", 2, true), "instrument");
        assert_eq!(kind("Plugin", 0, true), "instrument");
        assert_eq!(kind("OscillatorPlugin", 0, false), "");
        assert_eq!(kind("AnalyserPlugin", 2, false), "analyzer");
    }

    #[test]
    fn a_bundle_without_plugins_is_empty_and_a_strange_one_an_error() {
        let dir = temp_dir("lv2 mit leer").join("x.lv2");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.ttl"), "").unwrap();
        assert_eq!(scan_bundle(&dir), Ok(vec![]));
        let ttl = "@prefix lv2: <http://lv2plug.in/ns/lv2core#> .\n\
                   @prefix doap: <http://usefulinc.com/ns/doap#> .\n\
                   <urn:x> a lv2:Plugin ; lv2:binary <x.so> ; doap:name \"X\" ;\n\
                   lv2:requiredFeature <urn:unbekannt> .\n";
        std::fs::write(dir.join("manifest.ttl"), ttl).unwrap();
        assert!(scan_bundle(&dir).is_err());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
