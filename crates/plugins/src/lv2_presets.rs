//! Presets von LV2 Plugins (ADR 0061).
//!
//! Ein Preset ist ein Zustand, der irgendwo in einem Bündel steht und das Plugin nennt, für das er
//! gilt. Oft liegt er im Bündel des Plugins, genauso oft in einem eigenen daneben. Gesucht wird in
//! einer eigenen Welt von `lilv`: steht dort dasselbe Plugin noch einmal, bleibt das laufende
//! unberührt.

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use livi::Features;
use livi::lilv::World;
use livi::lilv::instance::Instance;
use livi::lilv::node::Node;
use livi::lilv::state::SetPortValue;
use lv2_sys::{LV2_Feature, LV2_State_Flags};

use crate::control::MAX_PRESETS;

/// Mehr liest die Suche nicht aus einem fremden `manifest.ttl`.
const MAX_MANIFEST: u64 = 16 << 20;
const LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";

/// Die Presets eines Plugins.
pub(crate) struct Presets {
    world: World,
    /// Name und Kennung, nach Namen sortiert.
    list: Vec<(String, Node)>,
}

impl Presets {
    /// Sucht im Bündel des Plugins, in seinen Nachbarn und in allen Bündeln unter `dirs`.
    pub(crate) fn find(plugin: &str, bundle: &Path, dirs: &[PathBuf]) -> Self {
        let world = World::new();
        load(&world, bundle);
        for other in preset_bundles(plugin, bundle, dirs) {
            load(&world, &other);
        }
        let uri = |text: &str| world.new_uri(text);
        let applies = uri("http://lv2plug.in/ns/lv2core#appliesTo");
        let kind = uri("http://www.w3.org/1999/02/22-rdf-syntax-ns#type");
        let preset = uri("http://lv2plug.in/ns/ext/presets#Preset");
        let bank = uri("http://lv2plug.in/ns/ext/presets#bank");
        let label = uri(LABEL);
        let text = |node: &Node| {
            let name = world.get(Some(node), Some(&label), None)?;
            Some(name.as_str()?.trim().to_owned())
        };
        let mut list: Vec<(String, Node)> = world
            .find_nodes(None, &applies, Some(&uri(plugin)))
            .iter()
            .filter(|node| world.ask(Some(node), Some(&kind), Some(&preset)))
            .take(MAX_PRESETS)
            .filter_map(|node| {
                // Der Name steht mal im Verzeichnis des Bündels, mal nur in der Datei des Presets.
                let name = text(&node).or_else(|| {
                    world.load_resource(&node)?;
                    text(&node)
                })?;
                let bank = world.get(Some(&node), Some(&bank), None);
                let name = match bank.and_then(|b| text(&b)) {
                    Some(bank) => format!("{bank}: {name}"),
                    None => name,
                };
                Some((name, node))
            })
            .collect();
        list.sort_by_cached_key(|(name, _)| name.to_lowercase());
        let mut seen = BTreeSet::new();
        list.retain(|(_, node)| seen.insert(node.as_uri().map(str::to_owned)));
        Self { world, list }
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.list.iter().map(|(name, _)| name.clone()).collect()
    }

    /// Gibt der Instanz den Zustand des Presets und liefert die Werte seiner Regler als Name des
    /// Anschlusses und Wert.
    pub(crate) fn apply(
        &self,
        index: usize,
        features: &Features,
        instance: &Instance,
    ) -> Result<Vec<(String, f32)>, String> {
        let (_, node) = self.list.get(index).ok_or("Preset gibt es nicht")?;
        let _ = self.world.load_resource(node);
        let none = LV2_Feature {
            URI: std::ptr::null(),
            data: std::ptr::null_mut(),
        };
        // SAFETY: `lilv` und `lv2-sys` beschreiben dieselbe Struktur aus `lv2.h`. Den Eintrag für
        // den Arbeiter überspringt `take`, `livi` nennt davor die beiden Abbildungen der Namen.
        let none = unsafe { &*std::ptr::from_ref(&none).cast() };
        let mut maps = features.iter_features(none).take(2);
        let map = maps.next().ok_or("Abbildung der Namen fehlt")?.data;
        // SAFETY: Die Daten zu `urid#map` sind nach LV2 eine `LV2_URID_Map`, sie lebt so lange wie
        // `features`. Alles läuft im Haupt Thread, `lilv` ruft sie nur auf.
        let state = unsafe { self.world.new_state(&mut *map.cast(), node) };
        let state = state.ok_or("Preset nicht lesbar")?;
        let flags = LV2_State_Flags(0);
        let mut values = Values::new(features);
        let maps = features.iter_features(none).take(2);
        state.restore(instance, Some(&mut values), flags, maps);
        Ok(values.list)
    }
}

fn load(world: &World, bundle: &Path) {
    if let Some(path) = bundle.to_str() {
        let dir = format!("{}/", path.trim_end_matches('/'));
        world.load_bundle(&world.new_file_uri(None, &dir));
    }
}

/// Die Bündel unter `dirs`, die Presets für das Plugin enthalten könnten.
fn preset_bundles(plugin: &str, own: &Path, dirs: &[PathBuf]) -> Vec<PathBuf> {
    // Vor dem letzten Teil der Kennung steht oft nur ein Kürzel.
    let tail = plugin.rsplit(['/', '#', ':']).next().unwrap_or(plugin);
    let mentions = |bundle: &PathBuf| {
        let mut text = Vec::new();
        let read = File::open(bundle.join("manifest.ttl"))
            .and_then(|f| f.take(MAX_MANIFEST).read_to_end(&mut text));
        let has = |what: &str| memmem(&text, what.as_bytes());
        read.is_ok() && has("Preset") && has(tail)
    };
    let mut out: Vec<PathBuf> = dirs
        .iter()
        .map(PathBuf::as_path)
        .chain(own.parent())
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "lv2") && p != own)
        .filter(mentions)
        .collect();
    out.sort();
    out.dedup();
    out
}

fn memmem(text: &[u8], what: &[u8]) -> bool {
    what.is_empty() || text.windows(what.len()).any(|w| w == what)
}

/// Sammelt die Werte der Regler aus einem Zustand.
struct Values {
    /// Kennungen von Float, Double, Int, Long und Bool.
    kinds: [u32; 5],
    list: Vec<(String, f32)>,
}

impl Values {
    fn new(features: &Features) -> Self {
        let atoms = [
            c"http://lv2plug.in/ns/ext/atom#Float",
            c"http://lv2plug.in/ns/ext/atom#Double",
            c"http://lv2plug.in/ns/ext/atom#Int",
            c"http://lv2plug.in/ns/ext/atom#Long",
            c"http://lv2plug.in/ns/ext/atom#Bool",
        ];
        Self {
            kinds: atoms.map(|uri| features.urid(uri)),
            list: Vec::new(),
        }
    }
}

impl SetPortValue for Values {
    fn set_port_value(&mut self, symbol: &str, value: *const c_void, size: u32, kind: u32) {
        let kind = self.kinds.iter().position(|k| *k == kind);
        // SAFETY: `lilv` übergibt einen Wert der genannten Art und Größe.
        let value = unsafe {
            match (kind, size) {
                (Some(0), 4) => value.cast::<f32>().read_unaligned(),
                (Some(1), 8) => value.cast::<f64>().read_unaligned() as f32,
                (Some(2 | 4), 4) => value.cast::<i32>().read_unaligned() as f32,
                (Some(3), 8) => value.cast::<i64>().read_unaligned() as f32,
                _ => return,
            }
        };
        if value.is_finite() {
            self.list.push((symbol.to_owned(), value));
        }
    }
}
