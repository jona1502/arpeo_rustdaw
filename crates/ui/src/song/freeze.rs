//! Spur einfrieren (ADR 0043): Zustand, Inhaltsprüfung und Ersetzen im Song Stand, ohne gpui.
//!
//! Eine eingefrorene Spur spielt statt ihrer Clips und Inserts eine einzige Audio Datei, die die
//! app offline gerendert hat (Clips durch die Inserts, ohne Fader und Pan). Das Modell kennt das
//! nicht und bleibt unberührt: der Zustand lebt hier, je `TrackId`, und [`apply`] ersetzt die
//! Spur erst im Song Stand für die app. Der Plan Bauer und die Engine sehen eine Spur mit einem
//! Clip und ohne Inserts, Fader, Pan, Mute, Solo, Ausgang und Sends bleiben wie sie sind.
//!
//! Jede eingefrorene Datei trägt den Hash des Inhalts, aus dem sie entstand ([`track_hash`]).
//! Ändert sich der Inhalt der Spur (Clips, Inserts, Tempo), passt der Hash nicht mehr: [`apply`]
//! lässt die Spur dann wieder live laufen, die Datei bleibt aber erhalten. Macht ein Undo die
//! Änderung rückgängig, gilt die Spur wieder als eingefroren.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use rustdaw_model::{
    AssetId, AutoLane, AutoMode, AutoTarget, Clip, ClipContent, ClipId, Fades, INSERT_SLOTS,
    Project, Slot, Tick, Track, TrackId, TrackKind,
};

use crate::fx_params::FxKind;
use crate::persist::Moved;
use crate::song::publish::AssetSource;
use crate::tune_melody::{Leads, melody};

pub use rustdaw_model::FrozenTrack;

/// Alle eingefrorenen Spuren der Sitzung.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrozenTracks {
    map: HashMap<TrackId, FrozenTrack>,
    leads: Leads,
}

impl FrozenTracks {
    /// Leer: nichts eingefroren.
    pub fn new() -> Self {
        Self::default()
    }

    /// Nimmt die Einträge aus einem gelesenen Projekt heraus (`Track::frozen`). Im Projekt der
    /// Seite bleibt das Feld leer, sonst nähme jede Kopie einer Spur den Eintrag mit.
    pub fn take_from(project: &mut Project) -> Self {
        let taken = project
            .tracks
            .iter_mut()
            .filter_map(|t| Some((t.id, t.frozen.take()?)));
        Self {
            map: taken.collect(),
            leads: Leads::default(),
        }
    }

    /// Trägt die gültigen Einträge für die Projektdatei in `project` ein. Veraltete bräuchten
    /// ein Undo, um wieder zu gelten, und das gibt es nach dem Öffnen nicht.
    pub fn write_to(&self, project: &mut Project, bpm: f32) {
        let valid = self.frozen_ids(project, bpm);
        for track in &mut project.tracks {
            track.frozen = self
                .map
                .get(&track.id)
                .filter(|_| valid.contains(&track.id))
                .cloned();
        }
    }

    /// Welchen Spuren Tune folgt. Liefert `true`, wenn sich das geändert hat.
    pub fn set_leads(&mut self, leads: Leads) -> bool {
        let changed = self.leads != leads;
        self.leads = leads;
        changed
    }

    /// Der Hash der Spur, wie er jetzt gilt.
    pub fn hash_of(&self, project: &Project, track: TrackId) -> Option<u64> {
        track_hash(project, track, &self.leads)
    }

    /// Merkt die Spur als eingefroren, ein vorhandener Eintrag wird ersetzt.
    pub fn insert(&mut self, track: TrackId, frozen: FrozenTrack) {
        self.map.insert(track, frozen);
    }

    /// Taut die Spur auf. Liefert den Eintrag, wenn es einen gab.
    pub fn remove(&mut self, track: TrackId) -> Option<FrozenTrack> {
        self.map.remove(&track)
    }

    /// Der Eintrag einer Spur, auch wenn er veraltet ist.
    pub fn get(&self, track: TrackId) -> Option<&FrozenTrack> {
        self.map.get(&track)
    }

    /// Ob die Spur eingefroren ist und die Datei noch zu ihrem Inhalt und dem Tempo `bpm` passt. Mit
    /// einem Kabel daran, das erst danach wirkt, passt sie nicht.
    pub fn is_frozen(&self, project: &Project, track: TrackId, bpm: f32) -> bool {
        self.map.get(&track).is_some_and(|f| {
            f.bpm.to_bits() == bpm.to_bits()
                && self.hash_of(project, track) == Some(f.hash)
                && project
                    .track(track)
                    .is_some_and(|t| cable_blocker(project, t).is_none())
        })
    }

    /// Ob die Spur einen Eintrag hat, dessen Inhalt oder Tempo sich seither geändert hat.
    pub fn is_stale(&self, project: &Project, track: TrackId, bpm: f32) -> bool {
        self.map.contains_key(&track) && !self.is_frozen(project, track, bpm)
    }

    /// Die Spuren, die jetzt eingefroren sind.
    pub fn frozen_ids(&self, project: &Project, bpm: f32) -> HashSet<TrackId> {
        self.map
            .keys()
            .copied()
            .filter(|t| self.is_frozen(project, *t, bpm))
            .collect()
    }

    /// Die Spuren mit veraltetem Eintrag, nach Kennung sortiert.
    pub fn stale_ids(&self, project: &Project, bpm: f32) -> Vec<TrackId> {
        let mut ids: Vec<TrackId> = self
            .map
            .keys()
            .copied()
            .filter(|t| self.is_stale(project, *t, bpm))
            .collect();
        ids.sort();
        ids
    }

    /// Die gerenderten Dateien aller Einträge.
    pub fn paths(&self) -> impl Iterator<Item = PathBuf> {
        self.map.values().map(|f| f.path.clone())
    }

    /// Stellt die Pfade nach dem Verschieben von Dateien um.
    pub fn relocate(&mut self, moved: &[Moved]) {
        for frozen in self.map.values_mut() {
            if let Some(m) = moved.iter().find(|m| m.from == frozen.path) {
                frozen.path.clone_from(&m.to);
            }
        }
    }

    /// Vergisst Einträge von Spuren, die es nicht mehr gibt.
    pub fn retain_existing(&mut self, project: &Project) {
        self.map.retain(|id, _| project.track(*id).is_some());
    }

    /// Ob nichts eingefroren ist.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Hash über das, was die gerenderte Datei bestimmt: Art und Clips der Spur (Lage, Länge,
/// Offset, Inhalt, ohne Name und Farbe), ihre Insert Plätze und die Tempo Karte. Fader, Pan,
/// Mute, Solo, Ausgang und Sends bleiben draußen, sie wirken auch eingefroren live. Folgt Tune
/// einer Melodie (`leads`), zählen auch deren Noten (ADR 0075), sonst bleibt der Hash, wie er war.
/// `None` für eine Spur, die es nicht gibt.
pub fn track_hash(project: &Project, track: TrackId, leads: &Leads) -> Option<u64> {
    let t = project.track(track)?;
    let mut text = format!(
        "{FORMAT}|{:?}|{:?}|{:?}",
        t.kind, t.inserts, project.tempo_map
    );
    for c in &t.clips {
        text.push_str(&format!("|{:?}", (c.start, c.length, c.offset, &c.content)));
    }
    // Regler der Effekte stecken in der Datei, die Automation des Mixers wirkt live.
    let baked =
        |l: &&AutoLane| l.mode != AutoMode::Off && matches!(l.target, AutoTarget::Insert { .. });
    for lane in t.lanes.iter().filter(baked) {
        text.push_str(&format!("|{:?}", (lane.target, &lane.points)));
    }
    for (slot, source) in leads.of(t) {
        let notes = melody(project, source);
        if !notes.is_empty() {
            text.push_str(&format!("|{slot}:{notes:?}"));
        }
    }
    Some(fnv1a(text.as_bytes()))
}

/// Stand der Rechnung, geht in jeden Hash ein. Eine Datei aus einem älteren Stand klingt nicht wie
/// die Spur, sie läuft dann live, bis sie neu eingefroren wird. 2: ohne Automation des Mixers.
const FORMAT: u32 = 2;

/// FNV 1a, 64 Bit: stabil über Läufe, anders als der `DefaultHasher`.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Warum ein Kabel das Einfrieren verhindert: die Datei entsteht aus der Spur allein, danach liefe es
/// ins Leere.
fn cable_blocker(project: &Project, track: &Track) -> Option<&'static str> {
    if let Some((_, cables)) = project.active_cables(track).first() {
        return Some(if cables.sidechain.is_some() {
            "Ein Sidechain der Spur hört auf eine andere"
        } else {
            "Weitere Ausgänge eines Plugins spielen auf anderen Spuren"
        });
    }
    let feeds = |o: &Track| {
        let cables = project.active_cables(o);
        cables
            .iter()
            .any(|(_, c)| c.targets().any(|(_, id)| id == track.id))
    };
    let fed = project.tracks.iter().any(feeds);
    fed.then_some("Der Ausgang eines Plugins spielt auf dieser Spur")
}

/// Grund, warum eine Spur sich nicht einfrieren lässt, `None` wenn es geht. `has_file` sagt, ob
/// zu einer Datei Kennung ein Pfad bekannt ist.
pub fn freeze_blocker(
    project: &Project,
    track: TrackId,
    has_file: impl Fn(AssetId) -> bool,
) -> Option<String> {
    let Some(t) = project.track(track) else {
        return Some("Spur nicht gefunden".to_owned());
    };
    if t.kind == TrackKind::Bus {
        return Some("Bus Spuren lassen sich nicht einfrieren".to_owned());
    }
    if t.clips.is_empty() {
        return Some("Spur ohne Clips".to_owned());
    }
    if project
        .tracks
        .iter()
        .any(|o| o.id != track && o.output == Some(track))
    {
        return Some("Andere Spuren geben in diese Spur aus".to_owned());
    }
    if let Some(why) = cable_blocker(project, t) {
        return Some(why.to_owned());
    }
    for c in &t.clips {
        if let ClipContent::Audio { asset, .. } = &c.content
            && !has_file(*asset)
        {
            return Some(format!("Clip „{}“ hat keine Datei", c.name));
        }
    }
    for slot in &t.inserts {
        if let Slot::Plugin {
            name,
            external: None,
            ..
        } = slot
            && FxKind::from_name(name).is_none()
        {
            return Some(format!(
                "Plugin „{name}“ wird offline nicht gerendert, daher nicht einfrierbar"
            ));
        }
    }
    None
}

/// Ersetzt jede Spur aus `valid` (siehe [`FrozenTracks::frozen_ids`], vom Projekt der Seite
/// gerechnet, nicht vom Song Stand mit dem Tempo der Transportleiste) durch einen Clip der
/// gerenderten Datei und leere Insert Plätze und trägt die Datei in `assets` ein. Alles andere
/// der Spur bleibt: Fader, Pan, Mute, Solo, Ausgang, Sends. Gibt die ersetzten Spuren zurück.
pub fn apply(
    project: &mut Project,
    assets: &mut Vec<AssetSource>,
    frozen: &FrozenTracks,
    valid: &HashSet<TrackId>,
) -> Vec<TrackId> {
    let ids: Vec<TrackId> = project
        .tracks
        .iter()
        .map(|t| t.id)
        .filter(|id| valid.contains(id) && frozen.get(*id).is_some())
        .collect();
    if ids.is_empty() {
        return ids;
    }
    let mut next_asset = assets
        .iter()
        .map(|a| a.id.0)
        .chain(
            project
                .tracks
                .iter()
                .flat_map(|t| &t.clips)
                .filter_map(|c| match c.content {
                    ClipContent::Audio { asset, .. } => Some(asset.0),
                    ClipContent::Midi { .. } => None,
                }),
        )
        .max()
        .map_or(0, |m| m.saturating_add(1));
    let mut next_clip = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .map(|c| c.id.0)
        .max()
        .map_or(0, |m| m.saturating_add(1));
    for id in &ids {
        let Some(file) = frozen.get(*id) else {
            continue;
        };
        let asset = AssetId(next_asset);
        next_asset = next_asset.saturating_add(1);
        let seconds = file.duration_seconds();
        // Einen Tick mehr, damit die Rundung nie das letzte Stück der Datei abschneidet. Der
        // Plan Bauer kürzt den Bereich ohnehin auf das Ende der Datei.
        let length = Tick(
            crate::song::import::length_in_ticks(project, Tick::ZERO, seconds)
                .0
                .saturating_add(1),
        );
        assets.push(AssetSource {
            id: asset,
            path: file.path.clone(),
            duration_seconds: seconds,
            nominal_ticks: length,
        });
        let clip = Clip {
            comp_of: None,
            id: ClipId(next_clip),
            start: Tick::ZERO,
            length,
            offset: Tick::ZERO,
            name: "Eingefroren".to_owned(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset,
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        };
        next_clip = next_clip.saturating_add(1);
        if let Some(t) = project.tracks.iter_mut().find(|t| t.id == *id) {
            // Einer MIDI Spur bleiben ihre Noten, andere können ihnen folgen (ADR 0075). Der Plan
            // Bauer spielt sie neben der Datei nicht.
            t.clips
                .retain(|c| matches!(c.content, ClipContent::Midi { .. }));
            t.clips.push(clip);
            t.inserts = std::array::from_fn(|_| Slot::Empty);
            debug_assert_eq!(t.inserts.len(), INSERT_SLOTS);
        }
    }
    assets.sort_by_key(|a| a.id);
    ids
}

/// Fortschritt eines Einfrierens von 0 bis 1, vom Hintergrund Task geschrieben und von der
/// Oberfläche gelesen.
#[derive(Clone, Debug, Default)]
pub struct FreezeProgress(Arc<AtomicU32>);

impl FreezeProgress {
    /// Neu bei 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// Setzt den Stand, geklemmt auf 0 bis 1.
    pub fn set(&self, fraction: f32) {
        let f = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.0.store(f.to_bits(), Ordering::Relaxed);
    }

    /// Der Stand von 0 bis 1.
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// Die Reglerwerte eines Insert Platzes beim Einfrieren (sie leben nicht im Modell).
#[derive(Clone, Debug, PartialEq)]
pub struct SlotValues {
    /// Platz 0 bis 9.
    pub slot: usize,
    /// Effektart.
    pub kind: FxKind,
    /// Alle Werte in der Reihenfolge der Engine Indizes.
    pub values: Vec<f32>,
}

/// Auftrag an die app: eine Spur offline rendern.
#[derive(Clone, Debug)]
pub struct FreezeRequest {
    /// Der Song Stand mit dem Tempo der Transportleiste, wie er auch den Plan speist.
    pub project: Arc<Project>,
    /// Die Dateien der Audio Clips.
    pub assets: Vec<AssetSource>,
    /// Die Spur.
    pub track: TrackId,
    /// Reglerwerte der belegten Insert Plätze der Spur.
    pub params: Vec<SlotValues>,
    /// Dateiname ohne Ordner, eindeutig je Inhalt.
    pub file_name: String,
}

/// Die geschriebene Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct FrozenFile {
    /// Pfad der WAV Datei.
    pub path: PathBuf,
    /// Länge in Frames.
    pub frames: u64,
    /// Abtastrate.
    pub sample_rate: u32,
}

/// Rendert Spuren. Die app setzt das Trait um, `ui` rechnet und schreibt nie selbst. Der Aufruf
/// darf lange blockieren, die Oberfläche ruft ihn nur aus einem Hintergrund Task.
pub trait TrackFreezer: Send + Sync {
    /// Rendert die Spur des Auftrags in eine Datei und meldet den Fortschritt.
    fn freeze(
        &self,
        request: &FreezeRequest,
        progress: &FreezeProgress,
    ) -> Result<FrozenFile, String>;
}

/// Einfrieren, das nichts tut. Vorgabe, bis die app ein echtes einspeist.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoFreezer;

impl TrackFreezer for NoFreezer {
    fn freeze(&self, _: &FreezeRequest, _: &FreezeProgress) -> Result<FrozenFile, String> {
        Err("Einfrieren ist nicht angeschlossen".to_owned())
    }
}

/// Dateiname der gerenderten Datei: `spur-<Kennung>-<Hash>.wav`.
pub fn frozen_file_name(track: TrackId, hash: u64) -> String {
    format!("spur-{}-{hash:016x}.wav", track.0)
}

/// Text der Statuszeile während des Rendern, in Prozent.
pub fn progress_text(name: &str, fraction: f32) -> String {
    format!(
        "Spur {name} wird eingefroren… {} %",
        (fraction.clamp(0.0, 1.0) * 100.0).round() as u32
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, Track};

    fn audio_clip(id: u32, start: u64, len: u64, asset: u32) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(len),
            offset: Tick::ZERO,
            name: format!("c{id}"),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(asset),
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        }
    }

    fn project() -> Project {
        let mut p = Project::new("t");
        let mut a = Track::new(TrackId(1), "a", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![audio_clip(1, 0, 1920, 5), audio_clip(2, 1920, 960, 5)];
        a.volume_db = -6.0;
        a.pan = 0.25;
        a.mute = true;
        a.inserts[0] = Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
        };
        a.output = Some(TrackId(3));
        let mut b = Track::new(TrackId(2), "b", Rgb(1, 2, 3), TrackKind::Audio);
        b.clips = vec![audio_clip(3, 0, 960, 6)];
        let bus = Track::new(TrackId(3), "bus", Rgb(1, 2, 3), TrackKind::Bus);
        p.tracks = vec![a, b, bus];
        p
    }

    fn frozen_for(p: &Project, id: u32) -> FrozenTracks {
        let mut f = FrozenTracks::new();
        f.insert(
            TrackId(id),
            FrozenTrack {
                path: PathBuf::from("/x/frozen.wav"),
                hash: track_hash(p, TrackId(id), &Leads::default()).unwrap(),
                bpm: 120.0,
                frames: 96_000,
                sample_rate: 48_000,
            },
        );
        f
    }

    /// Automation der Effekte steckt in der Datei, die des Mixers wirkt live.
    #[test]
    fn the_hash_follows_the_automation_of_the_inserts_only() {
        use rustdaw_model::{AutoLane, AutoMode, AutoTarget, LaneId, ParamId};
        let p = project();
        let id = TrackId(1);
        let hash = |p: &Project| track_hash(p, id, &Leads::default());
        let mut mixer = p.clone();
        let volume = AutoLane::new(LaneId(1), AutoTarget::TrackVolume(id));
        mixer.tracks[0].lanes.push(volume);
        assert_eq!(hash(&mixer), hash(&p));
        let target = AutoTarget::Insert {
            track: id,
            slot: 0,
            param: ParamId(0),
        };
        let mut insert = p.clone();
        insert.tracks[0]
            .lanes
            .push(AutoLane::new(LaneId(1), target));
        assert_ne!(hash(&insert), hash(&p));
        insert.tracks[0].lanes[0].mode = AutoMode::Off;
        assert_eq!(hash(&insert), hash(&p), "ausgeschaltet wirkt sie nicht");
    }

    #[test]
    fn the_hash_follows_clips_inserts_and_tempo_but_not_the_mixer() {
        let p = project();
        let base = track_hash(&p, TrackId(1), &Leads::default()).unwrap();
        let mut q = p.clone();
        q.tracks[0].volume_db = 0.0;
        q.tracks[0].pan = -1.0;
        q.tracks[0].mute = false;
        q.tracks[0].solo = true;
        q.tracks[0].name = "neu".into();
        q.tracks[0].clips[0].name = "anders".into();
        assert_eq!(
            track_hash(&q, TrackId(1), &Leads::default()),
            Some(base),
            "Mixer und Namen"
        );
        let mut moved = p.clone();
        moved.tracks[0].clips[0].start = Tick(10);
        assert_ne!(
            track_hash(&moved, TrackId(1), &Leads::default()),
            Some(base),
            "Lage"
        );
        let mut insert = p.clone();
        insert.tracks[0].inserts[1] = Slot::Plugin {
            name: "Delay".into(),
            bypass: false,
            external: None,
        };
        assert_ne!(
            track_hash(&insert, TrackId(1), &Leads::default()),
            Some(base),
            "Insert"
        );
        let mut bypass = p.clone();
        bypass.tracks[0].inserts[0] = Slot::Plugin {
            name: "EQ".into(),
            bypass: true,
            external: None,
        };
        assert_ne!(
            track_hash(&bypass, TrackId(1), &Leads::default()),
            Some(base),
            "Bypass"
        );
        let mut tempo = p.clone();
        tempo.tempo_map.set_tempo(Tick::ZERO, 90.0);
        assert_ne!(
            track_hash(&tempo, TrackId(1), &Leads::default()),
            Some(base),
            "Tempo"
        );
        assert_eq!(
            track_hash(&p, TrackId(1), &Leads::default()),
            Some(base),
            "stabil"
        );
        assert_eq!(track_hash(&p, TrackId(99), &Leads::default()), None);
        // Eine andere Spur ändert den Hash nicht.
        let mut other = p.clone();
        other.tracks[1].clips[0].start = Tick(7);
        assert_eq!(
            track_hash(&other, TrackId(1), &Leads::default()),
            Some(base)
        );
    }

    #[test]
    fn an_edit_makes_the_entry_stale_and_an_undo_revives_it() {
        let p = project();
        let frozen = frozen_for(&p, 1);
        assert!(frozen.is_frozen(&p, TrackId(1), 120.0));
        assert!(!frozen.is_stale(&p, TrackId(1), 120.0));
        let mut edited = p.clone();
        edited.tracks[0].clips[1].length = Tick(1);
        assert!(!frozen.is_frozen(&edited, TrackId(1), 120.0));
        assert!(frozen.is_stale(&edited, TrackId(1), 120.0));
        assert_eq!(frozen.stale_ids(&edited, 120.0), vec![TrackId(1)]);
        assert!(frozen.frozen_ids(&edited, 120.0).is_empty());
        assert!(
            frozen.is_frozen(&p, TrackId(1), 120.0),
            "zurück auf den Stand"
        );
        // Ein anderes Tempo der Transportleiste macht die Datei ebenfalls ungültig.
        assert!(frozen.is_stale(&p, TrackId(1), 121.0));
        assert!(
            !frozen.is_frozen(&p, TrackId(2), 120.0),
            "andere Spur ohne Eintrag"
        );
    }

    #[test]
    fn apply_swaps_clips_and_inserts_and_keeps_the_rest() {
        let p = project();
        let frozen = frozen_for(&p, 1);
        let mut q = p.clone();
        let mut assets = vec![AssetSource {
            id: AssetId(5),
            path: PathBuf::from("/x/a.wav"),
            duration_seconds: 1.0,
            nominal_ticks: Tick(960),
        }];
        let done = apply(&mut q, &mut assets, &frozen, &frozen.frozen_ids(&p, 120.0));
        assert_eq!(done, vec![TrackId(1)]);
        let t = &q.tracks[0];
        assert_eq!(t.clips.len(), 1);
        assert_eq!(t.clips[0].start, Tick::ZERO);
        assert!(t.inserts.iter().all(|s| *s == Slot::Empty));
        // Mixer, Ausgang und Sends bleiben.
        let o = &p.tracks[0];
        assert_eq!(
            (t.volume_db, t.pan, t.mute, t.solo),
            (o.volume_db, o.pan, o.mute, o.solo)
        );
        assert_eq!((t.output, t.sends), (o.output, o.sends));
        // Die Datei steht als neue Kennung in den Quellen, die alte bleibt.
        let ClipContent::Audio { asset, .. } = t.clips[0].content else {
            panic!("Audio erwartet");
        };
        assert!(asset.0 > 6, "neue Kennung hinter allen alten");
        assert_eq!(assets.len(), 2);
        let file = assets.iter().find(|a| a.id == asset).unwrap();
        assert_eq!(file.path, PathBuf::from("/x/frozen.wav"));
        assert!((file.duration_seconds - 2.0).abs() < 1e-9);
        // Der Clip deckt die ganze Datei: 2 s bei 120 bpm sind vier Schläge, dazu ein Tick.
        assert_eq!(t.clips[0].length, Tick(4 * rustdaw_model::PPQ + 1));
        // Andere Spuren bleiben unberührt.
        assert_eq!(q.tracks[1], p.tracks[1]);
        assert_eq!(q.tracks[2], p.tracks[2]);
    }

    /// Die Noten einer eingefrorenen MIDI Spur bleiben für Effekte, die ihnen folgen.
    #[test]
    fn apply_keeps_the_notes_of_a_midi_track() {
        let mut p = project();
        let track = &mut p.tracks[0];
        track.kind = TrackKind::Midi;
        track.clips.truncate(1);
        track.clips[0].content = ClipContent::Midi { notes: Vec::new() };
        let notes = track.clips[0].clone();
        let frozen = frozen_for(&p, 1);
        let mut q = p.clone();
        let valid = frozen.frozen_ids(&p, 120.0);
        apply(&mut q, &mut Vec::new(), &frozen, &valid);
        let clips = &q.tracks[0].clips;
        assert_eq!((clips.len(), &clips[0]), (2, &notes));
        assert!(matches!(clips[1].content, ClipContent::Audio { .. }));
        assert_ne!(clips[1].id, notes.id);
    }

    #[test]
    fn apply_leaves_a_stale_track_live() {
        let p = project();
        let frozen = frozen_for(&p, 1);
        let mut edited = p.clone();
        edited.tracks[0].clips[0].start = Tick(5);
        let mut q = edited.clone();
        let mut assets = Vec::new();
        let valid = frozen.frozen_ids(&edited, 120.0);
        assert!(apply(&mut q, &mut assets, &frozen, &valid).is_empty());
        assert_eq!(q, edited);
        assert!(assets.is_empty());
    }

    #[test]
    fn unfreezing_gives_back_the_live_project() {
        let p = project();
        let mut frozen = frozen_for(&p, 1);
        let mut q = p.clone();
        apply(
            &mut q,
            &mut Vec::new(),
            &frozen,
            &frozen.frozen_ids(&p, 120.0),
        );
        assert_ne!(q, p);
        assert!(frozen.remove(TrackId(1)).is_some());
        let mut again = p.clone();
        let valid = frozen.frozen_ids(&p, 120.0);
        assert!(apply(&mut again, &mut Vec::new(), &frozen, &valid).is_empty());
        assert_eq!(again, p, "ohne Eintrag bleibt das Projekt wie es ist");
    }

    #[test]
    fn blockers_name_the_reason() {
        let p = project();
        let has = |_: AssetId| true;
        assert_eq!(freeze_blocker(&p, TrackId(2), has), None);
        assert!(freeze_blocker(&p, TrackId(3), has).unwrap().contains("Bus"));
        assert!(freeze_blocker(&p, TrackId(9), has).is_some());
        let none = |_: AssetId| false;
        assert!(
            freeze_blocker(&p, TrackId(2), none)
                .unwrap()
                .contains("Datei")
        );
        let mut empty = p.clone();
        empty.tracks[1].clips.clear();
        assert!(
            freeze_blocker(&empty, TrackId(2), has)
                .unwrap()
                .contains("Clips")
        );
        let mut plugin = p.clone();
        plugin.tracks[1].inserts[2] = Slot::Plugin {
            name: "Surge XT".into(),
            bypass: false,
            external: None,
        };
        assert!(
            freeze_blocker(&plugin, TrackId(2), has)
                .unwrap()
                .contains("Surge XT")
        );
        let mut routed = p.clone();
        routed.tracks[0].output = Some(TrackId(2));
        assert!(
            freeze_blocker(&routed, TrackId(2), has)
                .unwrap()
                .contains("geben in diese Spur aus")
        );
    }

    #[test]
    fn a_track_with_a_cable_cannot_be_frozen() {
        let has = |_: AssetId| true;
        let plug = |p: &mut Project, track: usize, cables: rustdaw_model::PluginCables| {
            p.tracks[track].inserts[2] = Slot::Plugin {
                name: "P".into(),
                bypass: false,
                external: Some(rustdaw_model::PluginRef {
                    id: "a.b".into(),
                    path: "/x.clap".into(),
                    instance: 1,
                    instrument: false,
                    cables: Box::new(cables),
                }),
            };
        };
        let (own, other) = (TrackId(2), project().tracks[0].id);
        let mut cables = rustdaw_model::PluginCables::default();
        let mut p = project();
        plug(&mut p, 1, cables.clone());
        assert_eq!(freeze_blocker(&p, own, has), None);
        cables.sidechain = Some(other);
        plug(&mut p, 1, cables.clone());
        assert!(freeze_blocker(&p, own, has).unwrap().contains("Sidechain"));
        cables.sidechain = None;
        cables.set_output(2, Some(other));
        plug(&mut p, 1, cables.clone());
        assert!(freeze_blocker(&p, own, has).unwrap().contains("Ausgänge"));
        // Ein Kabel ins Leere stört nicht.
        cables.set_output(2, Some(TrackId(99)));
        plug(&mut p, 1, cables.clone());
        assert_eq!(freeze_blocker(&p, own, has), None);
        // Auf sich selbst auch nicht.
        cables.set_output(2, Some(own));
        cables.sidechain = Some(own);
        plug(&mut p, 1, cables.clone());
        assert_eq!(freeze_blocker(&p, own, has), None);
        // Bekommt ein eingefrorenes Kabel ins Leere sein Ziel zurück, spielt die Spur live.
        cables = rustdaw_model::PluginCables::default();
        cables.sidechain = Some(TrackId(99));
        plug(&mut p, 1, cables.clone());
        let frozen = frozen_for(&p, own.0);
        assert!(frozen.is_frozen(&p, own, 120.0));
        let mut back = p.tracks[0].clone();
        back.id = TrackId(99);
        p.tracks.push(back);
        assert!(!frozen.is_frozen(&p, own, 120.0));
        cables.sidechain = None;
        // Und umgekehrt: der Ausgang einer anderen Spur spielt hier.
        let mut p = project();
        cables.set_output(2, Some(own));
        plug(&mut p, 0, cables);
        assert!(freeze_blocker(&p, own, has).unwrap().contains("Ausgang"));
    }

    #[test]
    fn progress_is_clamped_and_shared() {
        let a = FreezeProgress::new();
        let b = a.clone();
        assert_eq!(a.get(), 0.0);
        b.set(0.5);
        assert_eq!(a.get(), 0.5);
        a.set(7.0);
        assert_eq!(b.get(), 1.0);
        a.set(f32::NAN);
        assert_eq!(b.get(), 0.0);
        assert_eq!(
            progress_text("Bass", 0.424),
            "Spur Bass wird eingefroren… 42 %"
        );
        assert_eq!(
            frozen_file_name(TrackId(4), 0xab),
            "spur-4-00000000000000ab.wav"
        );
    }

    /// Tune auf Spur 1 folgt der Spur 7.
    fn led() -> (Project, Leads) {
        let mut p = project();
        for id in [7, 8] {
            let mut track = Track::new(TrackId(id), "Melodie", Rgb(1, 2, 3), TrackKind::Midi);
            track.clips.push(Clip {
                comp_of: None,
                id: ClipId(100 + id),
                start: Tick(960),
                length: Tick(960),
                offset: Tick::ZERO,
                name: "Noten".into(),
                color: None,
                content: ClipContent::Midi {
                    notes: vec![rustdaw_model::Note {
                        start: Tick::ZERO,
                        length: Tick(480),
                        pitch: 60,
                        velocity: 100,
                    }],
                },
            });
            p.tracks.push(track);
        }
        let t = p.tracks.iter_mut().find(|t| t.id == TrackId(1)).unwrap();
        t.inserts[3] = Slot::Plugin {
            name: "Tune".into(),
            bypass: false,
            external: None,
        };
        (p, follows(7))
    }

    fn follows(source: u32) -> Leads {
        [((TrackId(1), 3), TrackId(source))].into_iter().collect()
    }

    fn of(p: &mut Project, id: u32) -> &mut Track {
        p.tracks.iter_mut().find(|t| t.id == TrackId(id)).unwrap()
    }

    #[test]
    fn a_frozen_voice_notices_when_its_melody_changes() {
        let (p, leads) = led();
        let hash = |p: &Project, leads: &Leads| track_hash(p, TrackId(1), leads).unwrap();
        let base = hash(&p, &leads);
        let edited = |edit: &dyn Fn(&mut Project)| {
            let mut q = p.clone();
            edit(&mut q);
            hash(&q, &leads)
        };
        let pitch = |q: &mut Project, id: u32| {
            if let ClipContent::Midi { notes } = &mut of(q, id).clips[0].content {
                notes[0].pitch = 62;
            }
        };
        assert_ne!(edited(&|q| pitch(q, 7)), base, "Note");
        assert_ne!(edited(&|q| of(q, 7).clips[0].start = Tick(0)), base, "Clip");
        let gone = edited(&|q| q.tracks.retain(|t| t.id != TrackId(7)));
        assert_ne!(gone, base, "Spur gelöscht");
        // Dieselben Noten auf einer anderen Spur klingen gleich.
        assert_eq!(hash(&p, &follows(8)), base);
        let mut other = p.clone();
        pitch(&mut other, 8);
        assert_eq!(hash(&other, &leads), base, "andere Spur");
        assert_ne!(hash(&other, &follows(8)), base, "Quelle gewechselt");
        assert_eq!(edited(&|q| of(q, 7).mute = true), base, "stumm zählt");
        assert_eq!(edited(&|q| of(q, 7).name = "x".into()), base, "Name");
        let bypassed = |q: &mut Project| {
            if let Slot::Plugin { bypass, .. } = &mut of(q, 1).inserts[3] {
                *bypass = true;
            }
        };
        let mut off = p.clone();
        bypassed(&mut off);
        let plain = hash(&off, &Leads::default());
        assert_eq!(hash(&off, &leads), plain, "Tune aus");
        assert_ne!(hash(&p, &Leads::default()), base);
    }

    #[test]
    fn a_track_without_a_melody_has_the_plain_hash() {
        let (p, leads) = led();
        let t = p.track(TrackId(2)).unwrap();
        let mut text = format!("{FORMAT}|{:?}|{:?}|{:?}", t.kind, t.inserts, p.tempo_map);
        for c in &t.clips {
            text.push_str(&format!("|{:?}", (c.start, c.length, c.offset, &c.content)));
        }
        let plain = Some(fnv1a(text.as_bytes()));
        assert_eq!(track_hash(&p, TrackId(2), &leads), plain);
    }
}
