//! Prüfen und Reparieren eines geladenen oder zu speichernden Stands (ADR 0056).
//!
//! * [`ProjectDocument::sanitize_numbers`] ersetzt vor dem Speichern nicht endliche Zahlen.
//! * [`ProjectDocument::repair`] räumt auf, was eine eindeutige, harmlose Lösung hat
//!   (verwaiste Sends und Ausgänge, Plätze außerhalb des Bereichs).
//! * [`ProjectDocument::check`] meldet Widersprüche, die niemand raten darf (doppelte
//!   Kennungen, Kreise im Routing, unbrauchbare Zahlen).

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::automation::{AutoPoint, AutoTarget, LaneId, PointCurve};
use crate::chord::{PITCH_CLASSES, tidy_chords, tidy_keys};
use crate::clip::ClipContent;
use crate::document::{InsertValues, ProjectDocument};
use crate::id::{
    AssetId, ChordId, ClipId, MarkerId, PadId, SectionId, TakeGroupId, TakeId, TrackId,
};
use crate::instrument::{Instrument, InstrumentKind};
use crate::project::Project;
use crate::time::{DEFAULT_BPM, MAX_BPM, MIN_BPM, Tick};
use crate::track::{INSERT_SLOTS, SEND_SLOTS, Send, TrackKind};
use crate::warp::Warp;

/// Größte Zeitposition oder Länge. Weit jenseits jedes Songs, klein genug, dass Rechnungen
/// mit Ticks nicht überlaufen.
pub const MAX_TICK: Tick = Tick(1 << 48);

/// Größte erlaubte Kennung. Darüber bleibt Platz für neue Kennungen.
pub const MAX_ID: u32 = u32::MAX / 2;

/// Größter Takt, ab dem eine Taktart wechseln darf.
const MAX_BAR: u32 = 1_000_000;

/// Warum ein Stand nicht geladen oder gespeichert werden kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectError {
    /// Zwei Spuren haben dieselbe Kennung.
    DuplicateTrack(TrackId),
    /// Zwei Clips haben dieselbe Kennung.
    DuplicateClip(ClipId),
    /// Zwei Abschnitte haben dieselbe Kennung.
    DuplicateSection(SectionId),
    /// Zwei Automation Lanes haben dieselbe Kennung.
    DuplicateLane(LaneId),
    /// Zwei Dateien haben dieselbe Kennung.
    DuplicateAsset(AssetId),
    /// Zwei Marker haben dieselbe Kennung.
    DuplicateMarker(MarkerId),
    /// Zwei Akkorde haben dieselbe Kennung.
    DuplicateChord(ChordId),
    /// Zwei Scratch Pads haben dieselbe Kennung.
    DuplicatePad(PadId),
    /// Zwei Takes haben dieselbe Kennung.
    DuplicateTake(TakeId),
    /// Zwei Take Gruppen haben dieselbe Kennung.
    DuplicateTakeGroup(TakeGroupId),
    /// Ausgänge und Sends führen von der Spur wieder zu ihr zurück.
    RoutingCycle(TrackId),
    /// Eine Kennung ist größer als [`MAX_ID`].
    IdTooLarge(u32),
    /// Eine Zahl ist unendlich oder NaN.
    NotFinite(&'static str),
    /// Eine Position oder Länge liegt jenseits von [`MAX_TICK`].
    OutOfRange(&'static str),
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateTrack(id) => write!(f, "Spur Kennung {} ist doppelt", id.0),
            Self::DuplicateClip(id) => write!(f, "Clip Kennung {} ist doppelt", id.0),
            Self::DuplicateSection(id) => write!(f, "Abschnitt Kennung {} ist doppelt", id.0),
            Self::DuplicateLane(id) => write!(f, "Lane Kennung {} ist doppelt", id.0),
            Self::DuplicateAsset(id) => write!(f, "Datei Kennung {} ist doppelt", id.0),
            Self::DuplicateMarker(id) => write!(f, "Marker Kennung {} ist doppelt", id.0),
            Self::DuplicateChord(id) => write!(f, "Akkord Kennung {} ist doppelt", id.0),
            Self::DuplicatePad(id) => write!(f, "Pad Kennung {} ist doppelt", id.0),
            Self::DuplicateTake(id) => write!(f, "Take Kennung {} ist doppelt", id.0),
            Self::DuplicateTakeGroup(id) => write!(f, "Take Gruppe {} ist doppelt", id.0),
            Self::RoutingCycle(id) => write!(f, "Kreis im Routing bei Spur {}", id.0),
            Self::IdTooLarge(id) => write!(f, "Kennung {id} ist zu groß"),
            Self::NotFinite(what) => write!(f, "keine endliche Zahl: {what}"),
            Self::OutOfRange(what) => write!(f, "außerhalb des Bereichs: {what}"),
        }
    }
}

impl std::error::Error for ProjectError {}

/// Was [`ProjectDocument::repair`] geändert hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repair {
    /// Der Ausgang der Spur zeigte auf keine Bus Spur, er geht jetzt auf den Master.
    Output(TrackId),
    /// Der Send zeigte auf eine fehlende Spur, der Platz ist jetzt frei.
    Send {
        /// Spur mit dem Send.
        track: TrackId,
        /// Send Platz.
        slot: u8,
    },
    /// Eine Automation Lane ohne gültiges Ziel wurde entfernt.
    Lane(LaneId),
    /// Tonhöhe oder Anschlag einer Note im Clip wurden auf 127 begrenzt.
    Note(ClipId),
    /// Grundton oder Basston des Akkords lag außerhalb der zwölf Tonklassen.
    Chord(ChordId),
    /// Akkorde wurden sortiert und auf ihre Nachbarn zugeschnitten.
    Chords,
    /// Tonart Wechsel wurden sortiert, doppelte entfernt oder begrenzt.
    Keys,
    /// Der Name eines Akkords aus einer älteren Datei war unlesbar, er fehlt an dieser Stelle.
    ChordName(Tick),
    /// Einträge des Pads ohne Abschnitt entfernt oder ohne Wiederholung auf 1 gesetzt.
    Pad(PadId),
    /// Das gespielte Pad gab es nicht, es läuft das Hauptarrangement.
    ActivePad,
    /// Das Original Tempo des Clips lag außerhalb des erlaubten Bereichs.
    Warp(ClipId),
    /// Das Comp der Gruppe wurde sortiert und auf das Material zugeschnitten.
    Comp(TakeGroupId),
    /// Der Clip verwies auf eine fehlende Take Gruppe und ist jetzt ein normaler Clip.
    CompOf(ClipId),
    /// Der Marker lag auf der Stelle eines anderen und wurde entfernt.
    Marker(MarkerId),
    /// Der eingefrorene Stand der Spur war unbrauchbar, sie läuft wieder live.
    Frozen(TrackId),
    /// Das eingebaute Instrument der Spur kennt diese Fassung nicht, sie spielt die Vorgabe.
    Instrument(TrackId),
    /// Die Schleife war leer oder verkehrt herum und wurde entfernt.
    LoopRange,
    /// Reglerwerte ohne Platz (oder doppelt) wurden verworfen.
    InsertValues {
        /// Spur, `None` für den Master.
        track: Option<TrackId>,
        /// Insert Platz.
        slot: u8,
    },
}

impl fmt::Display for Repair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Output(t) => write!(f, "Ausgang von Spur {} auf den Master gelegt", t.0),
            Self::Send { track, slot } => {
                write!(f, "Send {} von Spur {} ohne Ziel entfernt", slot, track.0)
            }
            Self::Lane(id) => write!(f, "Automation Lane {} ohne Ziel entfernt", id.0),
            Self::Note(id) => write!(f, "Noten in Clip {} begrenzt", id.0),
            Self::Chord(id) => write!(f, "Akkord {} begrenzt", id.0),
            Self::Chords => f.write_str("überlappende Akkorde zugeschnitten"),
            Self::Keys => f.write_str("Tonart Wechsel aufgeräumt"),
            Self::ChordName(at) => write!(f, "unlesbaren Akkord bei Tick {} verworfen", at.0),
            Self::Pad(id) => write!(f, "Scratch Pad {} aufgeräumt", id.0),
            Self::ActivePad => f.write_str("das gewählte Scratch Pad fehlt"),
            Self::Warp(id) => write!(f, "Original Tempo von Clip {} begrenzt", id.0),
            Self::Comp(id) => write!(f, "Comp der Take Gruppe {} zugeschnitten", id.0),
            Self::CompOf(id) => write!(f, "Clip {} gehört zu keiner Take Gruppe mehr", id.0),
            Self::Marker(id) => write!(f, "doppelten Marker {} entfernt", id.0),
            Self::Frozen(t) => write!(f, "Spur {} ist nicht mehr eingefroren", t.0),
            Self::Instrument(t) => write!(
                f,
                "unbekanntes Instrument von Spur {} durch die Vorgabe ersetzt",
                t.0
            ),
            Self::LoopRange => f.write_str("ungültige Schleife entfernt"),
            Self::InsertValues { .. } => f.write_str("Reglerwerte ohne Insert verworfen"),
        }
    }
}

impl ProjectDocument {
    /// Ersetzt nicht endliche Zahlen durch den neutralen Wert. `-inf` dB (stumm) bleibt.
    pub fn sanitize_numbers(&mut self) {
        visit_numbers(self, |value, kind, _| {
            if !kind.allows(*value) {
                *value = 0.0;
            }
        });
        for warp in warps(&mut self.project) {
            if !warp.source_bpm.is_finite() {
                warp.source_bpm = DEFAULT_BPM;
            }
        }
    }

    /// Räumt verwaiste Verweise und Werte außerhalb des Bereichs auf und meldet jede Änderung.
    /// Setzt außerdem die Kennungs Zähler über die höchste benutzte Kennung.
    pub fn repair(&mut self) -> Vec<Repair> {
        let mut repairs = Vec::new();
        repair_routing(&mut self.project, &mut repairs);
        repair_lanes(&mut self.project, &mut repairs);
        repair_notes(&mut self.project, &mut repairs);
        repair_takes(&mut self.project, &mut repairs);
        repair_chords(&mut self.project, &mut repairs);
        repair_warp(&mut self.project, &mut repairs);
        repair_pads(&mut self.project, &mut repairs);
        repairs.extend(self.project.markers.tidy().into_iter().map(Repair::Marker));
        repair_frozen(&mut self.project, &mut repairs);
        repair_instruments(&mut self.project, &mut repairs);
        if self
            .project
            .loop_range
            .is_some_and(|(start, end)| start >= end)
        {
            self.project.loop_range = None;
            repairs.push(Repair::LoopRange);
        }
        self.repair_inserts(&mut repairs);
        restore_counters(&mut self.project);
        repairs
    }

    /// Prüft auf Widersprüche. Nach [`Self::repair`] aufrufen.
    ///
    /// # Errors
    ///
    /// Siehe [`ProjectError`].
    pub fn check(&self) -> Result<(), ProjectError> {
        check_ids(self)?;
        check_positions(&self.project)?;
        check_cycles(&self.project)?;
        // Die Zahlen Prüfung läuft auf einer Kopie, weil sie sich die Felder mit
        // `sanitize_numbers` teilt und beide dieselben Stellen sehen sollen.
        let mut bad = None;
        let mut copy = self.clone();
        visit_numbers(&mut copy, |value, kind, what| {
            if !kind.allows(*value) {
                bad = bad.or(Some(what));
            }
        });
        if warps(&mut copy.project).any(|w| !w.source_bpm.is_finite()) {
            bad = bad.or(Some("Original Tempo"));
        }
        bad.map_or(Ok(()), |what| Err(ProjectError::NotFinite(what)))
    }

    /// Verwirft Reglerwerte ohne Platz, je Platz gilt der letzte Eintrag.
    fn repair_inserts(&mut self, repairs: &mut Vec<Repair>) {
        let tracks: HashSet<TrackId> = self.project.tracks.iter().map(|t| t.id).collect();
        let mut seen = HashSet::new();
        let mut kept: Vec<InsertValues> = Vec::new();
        for values in std::mem::take(&mut self.inserts).into_iter().rev() {
            let valid = usize::from(values.slot) < INSERT_SLOTS
                && values.track.is_none_or(|t| tracks.contains(&t))
                && seen.insert((values.track, values.slot));
            if valid {
                kept.push(values);
            } else {
                repairs.push(Repair::InsertValues {
                    track: values.track,
                    slot: values.slot,
                });
            }
        }
        kept.reverse();
        self.inserts = kept;
    }
}

/// Welche nicht endlichen Werte ein Feld haben darf.
#[derive(Clone, Copy)]
enum Number {
    /// Dezibel: auch `-inf`.
    Db,
    /// Nur endliche Werte.
    Plain,
}

impl Number {
    fn allows(self, value: f32) -> bool {
        value.is_finite() || (matches!(self, Self::Db) && value == f32::NEG_INFINITY)
    }
}

/// Besucht jede Kommazahl des Dokuments außer den Tempi (die hält die [`crate::TempoMap`]
/// selbst im Bereich).
fn visit_numbers(doc: &mut ProjectDocument, mut f: impl FnMut(&mut f32, Number, &'static str)) {
    f(&mut doc.master_volume_db, Number::Db, "Master Lautstärke");
    for values in &mut doc.inserts {
        for v in &mut values.values {
            f(v, Number::Plain, "Reglerwert");
        }
    }
    let p = &mut doc.project;
    for track in &mut p.tracks {
        f(&mut track.volume_db, Number::Db, "Spurpegel");
        f(&mut track.pan, Number::Plain, "Panorama");
        for send in &mut track.sends {
            f(&mut send.level_db, Number::Db, "Sendepegel");
            f(&mut send.pan, Number::Plain, "Send Panorama");
        }
        if let Some(frozen) = &mut track.frozen {
            f(
                &mut frozen.bpm,
                Number::Plain,
                "Tempo der eingefrorenen Spur",
            );
        }
        for value in track.instrument.iter_mut().flat_map(|i| &mut i.values) {
            f(value, Number::Plain, "Reglerwert");
        }
        for take in track.take_groups.iter_mut().flat_map(|g| &mut g.takes) {
            f(&mut take.gain_db, Number::Db, "Take Verstärkung");
        }
        for clip in &mut track.clips {
            if let ClipContent::Audio { gain_db, .. } = &mut clip.content {
                f(gain_db, Number::Db, "Clip Verstärkung");
            }
        }
    }
    let lanes = p.tracks.iter_mut().flat_map(|t| &mut t.lanes);
    for point in lanes.chain(&mut p.master_lanes).flat_map(|l| &mut l.points) {
        f(&mut point.value, Number::Plain, "Automation Wert");
        if let PointCurve::Bend(bend) = &mut point.curve {
            f(bend, Number::Plain, "Automation Krümmung");
        }
    }
}

/// Ausgänge nur auf vorhandene Busse, Sends nur auf vorhandene Spuren.
fn repair_routing(project: &mut Project, repairs: &mut Vec<Repair>) {
    let kinds: HashMap<TrackId, TrackKind> =
        project.tracks.iter().map(|t| (t.id, t.kind)).collect();
    for track in &mut project.tracks {
        if track
            .output
            .is_some_and(|o| kinds.get(&o) != Some(&TrackKind::Bus))
        {
            track.output = None;
            repairs.push(Repair::Output(track.id));
        }
        for (slot, send) in (0u8..).zip(&mut track.sends) {
            if send.target.is_some_and(|t| !kinds.contains_key(&t)) {
                *send = Send::default();
                repairs.push(Repair::Send {
                    track: track.id,
                    slot,
                });
            }
        }
    }
}

/// Entfernt Lanes ohne gültiges Ziel und stellt die Sortierung der Punkte her.
fn repair_lanes(project: &mut Project, repairs: &mut Vec<Repair>) {
    let tracks: HashSet<TrackId> = project.tracks.iter().map(|t| t.id).collect();
    let insert = |slot: u8| usize::from(slot) < INSERT_SLOTS;
    let valid = |target: AutoTarget| match target {
        AutoTarget::TrackVolume(t) | AutoTarget::TrackPan(t) | AutoTarget::TrackMute(t) => {
            tracks.contains(&t)
        }
        AutoTarget::Send { track, slot } => {
            tracks.contains(&track) && usize::from(slot) < SEND_SLOTS
        }
        AutoTarget::Insert { track, slot, .. } => tracks.contains(&track) && insert(slot),
        AutoTarget::MasterVolume => true,
        AutoTarget::MasterInsert { slot, .. } => insert(slot),
    };
    let lists = project
        .tracks
        .iter_mut()
        .map(|t| &mut t.lanes)
        .chain([&mut project.master_lanes]);
    for lanes in lists {
        lanes.retain(|lane| {
            let ok = valid(lane.target);
            if !ok {
                repairs.push(Repair::Lane(lane.id));
            }
            ok
        });
        for lane in lanes {
            tidy_points(&mut lane.points);
        }
    }
}

/// Sortiert nach Tick, je Tick gilt der letzte Punkt, Werte in 0 bis 1. NaN und unendliche
/// Werte bleiben stehen, damit [`ProjectDocument::check`] sie meldet.
fn tidy_points(points: &mut Vec<AutoPoint>) {
    points.sort_by_key(|p| p.tick);
    points.reverse();
    points.dedup_by_key(|p| p.tick);
    points.reverse();
    for point in points {
        if point.value.is_finite() {
            point.value = point.value.clamp(0.0, 1.0);
        }
    }
}

fn repair_notes(project: &mut Project, repairs: &mut Vec<Repair>) {
    for clip in project.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        let ClipContent::Midi { notes } = &mut clip.content else {
            continue;
        };
        let mut changed = false;
        for note in notes {
            changed |= note.pitch > 127 || note.velocity > 127;
            note.pitch = note.pitch.min(127);
            note.velocity = note.velocity.min(127);
        }
        if changed {
            repairs.push(Repair::Note(clip.id));
        }
    }
}

/// Entfernt Pad Einträge ohne Abschnitt und die Wahl eines fehlenden Pads.
fn repair_pads(project: &mut Project, repairs: &mut Vec<Repair>) {
    let sections: HashSet<SectionId> = project.sections.iter().map(|s| s.id).collect();
    for pad in &mut project.pads {
        let before = pad.items.clone();
        pad.items.retain(|i| sections.contains(&i.section));
        for item in &mut pad.items {
            item.repeat = item.repeat.max(1);
        }
        if pad.items != before {
            repairs.push(Repair::Pad(pad.id));
        }
    }
    if project
        .active_pad
        .is_some_and(|id| project.pad(id).is_none())
    {
        project.active_pad = None;
        repairs.push(Repair::ActivePad);
    }
}

/// Die Tempo Bezüge aller Audio Clips.
fn warps(project: &mut Project) -> impl Iterator<Item = &mut Warp> {
    project
        .tracks
        .iter_mut()
        .flat_map(|t| &mut t.clips)
        .filter_map(|c| match &mut c.content {
            ClipContent::Audio { warp, .. } => warp.as_mut(),
            ClipContent::Midi { .. } => None,
        })
}

/// Begrenzt das Original Tempo. Nicht endliche Werte bleiben, sie sind ein Fehler.
fn repair_warp(project: &mut Project, repairs: &mut Vec<Repair>) {
    for clip in project.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        if let ClipContent::Audio {
            warp: Some(warp), ..
        } = &mut clip.content
            && warp.source_bpm.is_finite()
            && !(MIN_BPM..=MAX_BPM).contains(&warp.source_bpm)
        {
            warp.source_bpm = warp.source_bpm.clamp(MIN_BPM, MAX_BPM);
            repairs.push(Repair::Warp(clip.id));
        }
    }
}

/// Verwirft einen eingefrorenen Stand, der auf kein spielbares Audio zeigt.
fn repair_frozen(project: &mut Project, repairs: &mut Vec<Repair>) {
    for track in &mut project.tracks {
        let unusable = track
            .frozen
            .as_ref()
            .is_some_and(|f| f.sample_rate == 0 || f.frames == 0 || f.path.as_os_str().is_empty());
        if unusable {
            track.frozen = None;
            repairs.push(Repair::Frozen(track.id));
        }
    }
}

/// Entfernt Instrumente, deren Art diese Fassung nicht kennt.
fn repair_instruments(project: &mut Project, repairs: &mut Vec<Repair>) {
    for track in &mut project.tracks {
        let unknown = |i: &mut Instrument| i.kind == InstrumentKind::Unknown;
        if track.instrument.take_if(unknown).is_some() {
            repairs.push(Repair::Instrument(track.id));
        }
    }
}

/// Schneidet jedes Comp auf das Spielbare zu und löst Clips von fehlenden Take Gruppen.
fn repair_takes(project: &mut Project, repairs: &mut Vec<Repair>) {
    for track in &mut project.tracks {
        for group in &mut track.take_groups {
            let playable = group.playable_comp();
            if playable != group.comp {
                group.comp = playable;
                repairs.push(Repair::Comp(group.id));
            }
        }
        let groups: HashSet<TakeGroupId> = track.take_groups.iter().map(|g| g.id).collect();
        for clip in &mut track.clips {
            if clip.comp_of.is_some_and(|g| !groups.contains(&g)) {
                clip.comp_of = None;
                repairs.push(Repair::CompOf(clip.id));
            }
        }
    }
}

/// Begrenzt Tonklassen und bringt Akkorde und Tonart Wechsel in ihre Ordnung. Unbekannte
/// Akkordarten bleiben.
fn repair_chords(project: &mut Project, repairs: &mut Vec<Repair>) {
    for event in &mut project.chords {
        let Some(chord) = &mut event.chord else {
            continue;
        };
        let before = *chord;
        chord.root %= PITCH_CLASSES;
        chord.bass = chord.bass.map(|b| b % PITCH_CLASSES);
        if *chord != before {
            repairs.push(Repair::Chord(event.id));
        }
    }
    if tidy_chords(&mut project.chords) {
        repairs.push(Repair::Chords);
    }
    let mut limited = false;
    for key in &mut project.keys {
        limited |= key.tonic >= PITCH_CLASSES;
        key.tonic %= PITCH_CLASSES;
    }
    if tidy_keys(&mut project.keys) || limited {
        repairs.push(Repair::Keys);
    }
}

/// Setzt jeden Zähler mindestens hinter die höchste benutzte Kennung.
fn restore_counters(p: &mut Project) {
    let above =
        |counter: u32, used: Option<u32>| counter.max(used.map_or(0, |id| id.saturating_add(1)));
    let clips = p.tracks.iter().flat_map(|t| &t.clips).map(|c| c.id.0);
    p.next_clip = above(p.next_clip, clips.max());
    let lanes = p.tracks.iter().flat_map(|t| &t.lanes);
    p.next_lane = above(
        p.next_lane,
        lanes.chain(&p.master_lanes).map(|l| l.id.0).max(),
    );
    p.next_track = above(p.next_track, p.tracks.iter().map(|t| t.id.0).max());
    p.next_section = above(p.next_section, p.sections.iter().map(|s| s.id.0).max());
    p.next_pad = above(p.next_pad, p.pads.iter().map(|p| p.id.0).max());
    p.next_chord = above(p.next_chord, p.chords.iter().map(|c| c.id.0).max());
    let groups = p.tracks.iter().flat_map(|t| &t.take_groups);
    let takes = groups.clone().flat_map(|g| &g.takes);
    p.next_take = above(p.next_take, takes.map(|t| t.id.0).max());
    p.next_take_group = above(p.next_take_group, groups.map(|g| g.id.0).max());
}

/// Jede Kennung einer Art höchstens einmal und nicht größer als [`MAX_ID`].
fn unique<T: Copy + std::hash::Hash + Eq>(
    ids: impl Iterator<Item = T>,
    raw: impl Fn(T) -> u32,
    error: impl Fn(T) -> ProjectError,
) -> Result<(), ProjectError> {
    let mut seen = HashSet::new();
    for id in ids {
        if raw(id) > MAX_ID {
            return Err(ProjectError::IdTooLarge(raw(id)));
        }
        if !seen.insert(id) {
            return Err(error(id));
        }
    }
    Ok(())
}

fn check_ids(doc: &ProjectDocument) -> Result<(), ProjectError> {
    let p = &doc.project;
    let clips = || p.tracks.iter().flat_map(|t| &t.clips);
    let lanes = p
        .tracks
        .iter()
        .flat_map(|t| &t.lanes)
        .chain(&p.master_lanes);
    unique(
        p.tracks.iter().map(|t| t.id),
        |i| i.0,
        ProjectError::DuplicateTrack,
    )?;
    unique(clips().map(|c| c.id), |i| i.0, ProjectError::DuplicateClip)?;
    unique(
        p.sections.iter().map(|s| s.id),
        |i| i.0,
        ProjectError::DuplicateSection,
    )?;
    unique(lanes.map(|l| l.id), |i| i.0, ProjectError::DuplicateLane)?;
    unique(
        doc.assets.iter().map(|a| a.id),
        |i| i.0,
        ProjectError::DuplicateAsset,
    )?;
    unique(
        p.markers.all().iter().map(|m| m.id),
        |i| i.0,
        ProjectError::DuplicateMarker,
    )?;
    unique(
        p.chords.iter().map(|c| c.id),
        |i| i.0,
        ProjectError::DuplicateChord,
    )?;
    unique(
        p.pads.iter().map(|p| p.id),
        |i| i.0,
        ProjectError::DuplicatePad,
    )?;
    let groups = || p.tracks.iter().flat_map(|t| &t.take_groups);
    let takes = || groups().flat_map(|g| &g.takes);
    unique(
        groups().map(|g| g.id),
        |i| i.0,
        ProjectError::DuplicateTakeGroup,
    )?;
    unique(takes().map(|t| t.id), |i| i.0, ProjectError::DuplicateTake)?;
    let clip_assets = clips().filter_map(|c| match c.content {
        ClipContent::Audio { asset, .. } => Some(asset),
        ClipContent::Midi { .. } => None,
    });
    for asset in clip_assets.chain(takes().map(|t| t.asset)) {
        if asset.0 > MAX_ID {
            return Err(ProjectError::IdTooLarge(asset.0));
        }
    }
    Ok(())
}

fn within(ticks: &[Tick], what: &'static str) -> Result<(), ProjectError> {
    if ticks.iter().all(|t| *t <= MAX_TICK) {
        Ok(())
    } else {
        Err(ProjectError::OutOfRange(what))
    }
}

fn check_positions(p: &Project) -> Result<(), ProjectError> {
    for clip in p.tracks.iter().flat_map(|t| &t.clips) {
        within(&[clip.start, clip.length, clip.offset], "Clip")?;
        match &clip.content {
            ClipContent::Audio { fades, .. } => {
                within(&[fades.fade_in, fades.fade_out], "Blende")?;
            }
            ClipContent::Midi { notes } => {
                for note in notes {
                    within(&[note.start, note.length], "Note")?;
                }
            }
        }
    }
    for marker in p.markers.all() {
        within(&[marker.tick], "Marker")?;
    }
    for group in p.tracks.iter().flat_map(|t| &t.take_groups) {
        within(&[group.start, group.length], "Take Gruppe")?;
        for take in &group.takes {
            within(&[take.offset, take.lead, take.length], "Take")?;
        }
        for s in &group.comp {
            within(&[s.start, s.length, s.fade_in, s.fade_out], "Comp")?;
        }
    }
    for s in &p.sections {
        within(&[s.start, s.length], "Abschnitt")?;
    }
    for c in &p.chords {
        within(&[c.start, c.length], "Akkord")?;
    }
    for k in &p.keys {
        within(&[k.at], "Tonart")?;
    }
    if let Some((start, end)) = p.loop_range {
        within(&[start, end], "Schleife")?;
    }
    let lanes = p
        .tracks
        .iter()
        .flat_map(|t| &t.lanes)
        .chain(&p.master_lanes);
    for point in lanes.flat_map(|l| &l.points) {
        within(&[point.tick], "Automation Punkt")?;
    }
    for point in p.tempo_map.tempo_points() {
        within(&[point.tick], "Tempo Punkt")?;
    }
    if p.tempo_map.time_sigs().iter().any(|c| c.bar > MAX_BAR) {
        return Err(ProjectError::OutOfRange("Taktart"));
    }
    Ok(())
}

/// Sucht einen Kreis über Ausgänge und Sends, ohne Rekursion.
fn check_cycles(p: &Project) -> Result<(), ProjectError> {
    let edges: HashMap<TrackId, Vec<TrackId>> = p
        .tracks
        .iter()
        .map(|t| {
            let sends = t.sends.iter().filter_map(|s| s.target);
            (t.id, t.output.into_iter().chain(sends).collect())
        })
        .collect();
    // Fertig geprüfte Spuren und die Spuren auf dem aktuellen Weg.
    let mut done = HashSet::new();
    let mut open = HashSet::new();
    for start in p.tracks.iter().map(|t| t.id) {
        let mut stack = vec![(start, false)];
        while let Some((id, leaving)) = stack.pop() {
            if leaving {
                open.remove(&id);
                done.insert(id);
                continue;
            }
            if done.contains(&id) {
                continue;
            }
            if !open.insert(id) {
                return Err(ProjectError::RoutingCycle(id));
            }
            stack.push((id, true));
            for &next in edges.get(&id).into_iter().flatten() {
                if open.contains(&next) {
                    return Err(ProjectError::RoutingCycle(next));
                }
                stack.push((next, false));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
