//! Abschnitte verschieben, duplizieren und löschen (ADR 0039): alles, was auf der Zeitleiste
//! liegt, wandert mit (Clips, Take Gruppen, Automation, Akkorde, Tonarten, Marker und
//! Abschnitte darin). Die Tempo Karte und die Schleife bleiben.
//!
//! Neue Zeitleisten Daten müssen hier in [`Project::split_at`], `lift`, `remove_time`,
//! `insert_time` und `place` eingetragen werden, und in [`Timeline`].

use crate::automation::{AutoLane, AutoPoint, LaneId, PointCurve};
use crate::check::MAX_TICK;
use crate::chord::{ChordEvent, KeyChange, tidy_keys};
use crate::clip::Clip;
use crate::id::{PadId, SectionId, TrackId};
use crate::marker::{Marker, Markers};
use crate::pad::ScratchPad;
use crate::project::{Project, Section};
use crate::take::TakeGroup;
use crate::time::Tick;

#[cfg(test)]
mod tests;

/// Was am Ziel mit dem Vorhandenen geschieht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveMode {
    /// Der Inhalt am Ziel wird ersetzt, die Stelle davor bleibt leer.
    Overwrite,
    /// Alles ab dem Ziel rückt weiter, beim Verschieben schließt sich die alte Stelle.
    Insert,
}

/// Die Zeitleisten Daten einer Spur.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackTimeline {
    /// Die Spur.
    pub id: TrackId,
    /// Ihre Clips.
    pub clips: Vec<Clip>,
    /// Ihre Take Gruppen.
    pub take_groups: Vec<TakeGroup>,
    /// Ihre Automation.
    pub lanes: Vec<AutoLane>,
}

/// Die Teile eines Projekts, die eine Abschnitts Bearbeitung ändern kann.
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    /// Nur die geänderten Spuren.
    pub tracks: Vec<TrackTimeline>,
    /// Automation des Masters.
    pub master_lanes: Vec<AutoLane>,
    /// Abschnitte.
    pub sections: Vec<Section>,
    /// Akkorde.
    pub chords: Vec<ChordEvent>,
    /// Tonart Wechsel.
    pub keys: Vec<KeyChange>,
    /// Marker.
    pub markers: Markers,
    /// Scratch Pads.
    pub pads: Vec<ScratchPad>,
    /// Gespieltes Pad.
    pub active_pad: Option<PadId>,
}

impl Timeline {
    fn of(project: &Project) -> Self {
        Self {
            tracks: project
                .tracks
                .iter()
                .map(|t| TrackTimeline {
                    id: t.id,
                    clips: t.clips.clone(),
                    take_groups: t.take_groups.clone(),
                    lanes: t.lanes.clone(),
                })
                .collect(),
            master_lanes: project.master_lanes.clone(),
            sections: project.sections.clone(),
            chords: project.chords.clone(),
            keys: project.keys.clone(),
            markers: project.markers.clone(),
            pads: project.pads.clone(),
            active_pad: project.active_pad,
        }
    }

    fn write(&self, project: &mut Project) {
        for part in &self.tracks {
            if let Some(track) = project.tracks.iter_mut().find(|t| t.id == part.id) {
                track.clips.clone_from(&part.clips);
                track.take_groups.clone_from(&part.take_groups);
                track.lanes.clone_from(&part.lanes);
            }
        }
        project.master_lanes.clone_from(&self.master_lanes);
        project.sections.clone_from(&self.sections);
        project.chords.clone_from(&self.chords);
        project.keys.clone_from(&self.keys);
        project.markers.clone_from(&self.markers);
        project.pads.clone_from(&self.pads);
        project.active_pad = self.active_pad;
    }
}

/// Eine ausgeführte Abschnitts Bearbeitung, für Undo und Redo.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionMove {
    /// Stand davor.
    pub before: Timeline,
    /// Stand danach.
    pub after: Timeline,
}

impl SectionMove {
    /// Führt die Bearbeitung (erneut) aus.
    pub fn apply(&self, project: &mut Project) {
        self.after.write(project);
    }

    /// Nimmt sie zurück. Die Kennungs Zähler bleiben, damit keine Kennung zweimal vergeben wird.
    pub fn revert(&self, project: &mut Project) {
        self.before.write(project);
    }
}

/// Punkte je Lane, die einen Bereich verlassen haben, relativ zu dessen Anfang.
type LanePoints = Vec<(LaneId, Vec<AutoPoint>)>;

struct TrackSlice {
    id: TrackId,
    clips: Vec<Clip>,
    take_groups: Vec<TakeGroup>,
    lanes: LanePoints,
}

/// Der herausgehobene Inhalt eines Bereichs, Stellen relativ zu seinem Anfang.
struct Slice {
    tracks: Vec<TrackSlice>,
    master: LanePoints,
    sections: Vec<Section>,
    chords: Vec<ChordEvent>,
    keys: Vec<KeyChange>,
    markers: Vec<Marker>,
}

/// Lanes, deren Wert sich ändert. Eine gleichbleibende Lane hat überall denselben Wert und wird
/// nicht angefasst.
type Moving = Vec<LaneId>;

fn moving_lanes(project: &Project) -> Moving {
    project
        .tracks
        .iter()
        .flat_map(|t| &t.lanes)
        .chain(&project.master_lanes)
        .filter(|l| l.points.windows(2).any(|w| w[0].value != w[1].value))
        .map(|l| l.id)
        .collect()
}

/// Setzt Punkte unmittelbar vor und auf `at`, damit sich links und rechts davon getrennt
/// verschieben lässt. Gerade und gestufte Verläufe bleiben genau, gebogene ungefähr.
fn split_lane(lane: &mut AutoLane, at: Tick) {
    let wanted = [at.0.checked_sub(1).map(Tick), Some(at)];
    // Erst alle Werte lesen, dann einfügen.
    let points: Vec<AutoPoint> = wanted
        .into_iter()
        .flatten()
        .filter_map(|tick| {
            let after = lane.points.partition_point(|p| p.tick <= tick);
            let previous = after.checked_sub(1).and_then(|i| lane.points.get(i));
            if previous.is_some_and(|p| p.tick == tick) {
                return None;
            }
            Some(AutoPoint {
                tick,
                value: lane.value_at(tick)?,
                curve: previous.map_or(PointCurve::Linear, |p| p.curve),
            })
        })
        .collect();
    for point in points {
        lane.insert_point(point);
    }
}

fn lift_points(lane: &mut AutoLane, start: Tick, end: Tick) -> Vec<AutoPoint> {
    let from = lane.points.partition_point(|p| p.tick < start);
    let to = lane.points.partition_point(|p| p.tick < end);
    lane.points
        .drain(from..to)
        .map(|p| AutoPoint {
            tick: p.tick.saturating_sub(start),
            ..p
        })
        .collect()
}

fn lift_lanes(lanes: &mut [AutoLane], moving: &Moving, start: Tick, end: Tick) -> LanePoints {
    lanes
        .iter_mut()
        .filter(|l| moving.contains(&l.id))
        .map(|l| (l.id, lift_points(l, start, end)))
        .collect()
}

fn place_lanes(lanes: &mut [AutoLane], points: LanePoints, to: Tick) {
    for (id, points) in points {
        if let Some(lane) = lanes.iter_mut().find(|l| l.id == id) {
            for p in points {
                lane.insert_point(AutoPoint {
                    tick: p.tick.saturating_add(to),
                    ..p
                });
            }
        }
    }
}

/// Nimmt alle Elemente mit `position` im Bereich heraus.
fn extract<T>(items: &mut Vec<T>, inside: impl Fn(&T) -> bool) -> Vec<T> {
    let (taken, kept) = std::mem::take(items).into_iter().partition(|i| inside(i));
    *items = kept;
    taken
}

/// Entfernt Tonart Wechsel, die nichts ändern.
fn drop_repeated_keys(keys: &mut Vec<KeyChange>) {
    keys.dedup_by(|later, earlier| later.tonic == earlier.tonic && later.mode == earlier.mode);
}

impl Project {
    /// Der Abschnitt an der Stelle `tick`, bei Überlappungen der zuletzt beginnende.
    #[must_use]
    pub fn section_at(&self, tick: Tick) -> Option<&Section> {
        self.sections
            .iter()
            .filter(|s| s.start <= tick && tick < s.end())
            .max_by_key(|s| s.start)
    }

    /// Bereich eines Abschnitts, `None` wenn es ihn nicht gibt oder er leer ist.
    fn section_range(&self, id: SectionId) -> Option<(Tick, Tick)> {
        let section = self.sections.iter().find(|s| s.id == id)?;
        (section.length > Tick::ZERO && section.end() <= MAX_TICK)
            .then(|| (section.start, section.end()))
    }

    /// Verschiebt den Abschnitt samt Inhalt nach `to` (Stelle vor der Bearbeitung). `None`,
    /// wenn sich nichts ändern würde oder das Ziel nicht geht (im Modus `Insert` innerhalb des
    /// Abschnitts).
    pub fn move_section(&mut self, id: SectionId, to: Tick, mode: MoveMode) -> Option<SectionMove> {
        let (start, end) = self.section_range(id)?;
        let length = end.saturating_sub(start);
        let noop = match mode {
            MoveMode::Overwrite => to == start,
            MoveMode::Insert => start <= to && to <= end,
        };
        if noop || to.saturating_add(length) > MAX_TICK {
            return None;
        }
        self.arrange(|project, moving| {
            let slice = project.lift(start, end, moving);
            let to = match mode {
                MoveMode::Overwrite => {
                    project.erase(to, to.saturating_add(length), moving);
                    to
                }
                MoveMode::Insert => {
                    project.remove_time(start, end, moving);
                    let to = if to >= end {
                        to.saturating_sub(length)
                    } else {
                        to
                    };
                    project.insert_time(to, length, moving);
                    to
                }
            };
            project.place(slice, to);
        })
    }

    /// Kopiert den Abschnitt samt Inhalt nach `to`, die Kopie bekommt neue Kennungen.
    pub fn duplicate_section(
        &mut self,
        id: SectionId,
        to: Tick,
        mode: MoveMode,
    ) -> Option<SectionMove> {
        let (start, end) = self.section_range(id)?;
        let length = end.saturating_sub(start);
        if (mode == MoveMode::Insert && start < to && to < end)
            || to.saturating_add(length) > MAX_TICK
        {
            return None;
        }
        self.arrange(|project, moving| {
            // Die Vorlage wird auf einer Kopie ausgeschnitten, das Original bleibt ganz.
            let mut slice = project.clone().lift(start, end, moving);
            match mode {
                MoveMode::Overwrite => project.erase(to, to.saturating_add(length), moving),
                MoveMode::Insert => project.insert_time(to, length, moving),
            }
            project.renumber(&mut slice);
            project.place(slice, to);
        })
    }

    /// Löscht den Abschnitt samt Inhalt. Mit `close_gap` rückt alles dahinter auf.
    pub fn delete_section(&mut self, id: SectionId, close_gap: bool) -> Option<SectionMove> {
        let (start, end) = self.section_range(id)?;
        self.arrange(|project, moving| {
            let gone = project.lift(start, end, moving);
            project.forget_sections(&gone.sections);
            if close_gap {
                project.remove_time(start, end, moving);
            }
        })
    }

    fn arrange(&mut self, edit: impl FnOnce(&mut Project, &Moving)) -> Option<SectionMove> {
        let mut before = Timeline::of(self);
        let moving = moving_lanes(self);
        edit(self, &moving);
        if self.keys != before.keys {
            drop_repeated_keys(&mut self.keys);
        }
        let mut after = Timeline::of(self);
        if before == after {
            return None;
        }
        // Nur die geänderten Spuren, in beiden Ständen dieselben.
        let changed: Vec<bool> = before
            .tracks
            .iter()
            .zip(&after.tracks)
            .map(|(a, b)| a != b)
            .collect();
        for part in [&mut before, &mut after] {
            let mut keep = changed.iter();
            part.tracks.retain(|_| keep.next() == Some(&true));
        }
        Some(SectionMove { before, after })
    }

    /// Teilt alles, was über `at` hinausreicht. Die rechten Stücke bekommen neue Kennungen.
    fn split_at(&mut self, at: Tick, moving: &Moving) {
        for i in 0..self.tracks.len() {
            self.split_track(i, at);
        }
        let lanes = self
            .tracks
            .iter_mut()
            .flat_map(|t| &mut t.lanes)
            .chain(&mut self.master_lanes);
        for lane in lanes.filter(|l| moving.contains(&l.id)) {
            split_lane(lane, at);
        }
        let crossing: Vec<usize> = (0..self.chords.len())
            .filter(|&i| self.chords[i].start < at && at < self.chords[i].end())
            .collect();
        for i in crossing {
            let event = self.chords[i];
            let right = ChordEvent {
                id: self.next_chord_id(),
                start: at,
                length: event.end().saturating_sub(at),
                ..event
            };
            self.chords[i].length = at.saturating_sub(event.start);
            self.chords.push(right);
        }
        self.chords.sort_by_key(|c| c.start);
        if let Some(&key) = self.key_at(at)
            && key.at != at
        {
            self.set_key(KeyChange { at, ..key });
        }
    }

    fn split_track(&mut self, index: usize, at: Tick) {
        // Gruppen zuerst, ihre rechten Clips gehören danach zur neuen Gruppe.
        let mut renamed = Vec::new();
        let groups = std::mem::take(&mut self.tracks[index].take_groups);
        let mut split = Vec::with_capacity(groups.len());
        for group in groups {
            if group.start < at && at < group.end() {
                let right = self.next_take_group_id();
                renamed.push((group.id, right));
                let (left, right) = group.split(at, right, || self.next_take_id());
                split.push(left);
                split.push(right);
            } else {
                split.push(group);
            }
        }
        let clips = std::mem::take(&mut self.tracks[index].clips);
        let mut pieces = Vec::with_capacity(clips.len());
        for clip in clips {
            if clip.start < at && at < clip.end() {
                let id = self.next_clip_id();
                if let Some((left, right)) = clip.split_at(at, id) {
                    pieces.push(left);
                    pieces.push(right);
                    continue;
                }
            }
            pieces.push(clip);
        }
        for clip in pieces.iter_mut().filter(|c| c.start >= at) {
            if let Some(&(_, new)) = renamed.iter().find(|&&(old, _)| clip.comp_of == Some(old)) {
                clip.comp_of = Some(new);
            }
        }
        let track = &mut self.tracks[index];
        track.take_groups = split;
        track.clips = pieces;
    }

    /// Hebt den Inhalt von `[start, end)` heraus.
    fn lift(&mut self, start: Tick, end: Tick, moving: &Moving) -> Slice {
        self.split_at(start, moving);
        self.split_at(end, moving);
        let inside = |at: Tick| start <= at && at < end;
        let relative = |at: Tick| at.saturating_sub(start);
        let tracks = self
            .tracks
            .iter_mut()
            .map(|track| {
                let mut clips = extract(&mut track.clips, |c| inside(c.start));
                let mut take_groups = extract(&mut track.take_groups, |g| inside(g.start));
                for clip in &mut clips {
                    clip.start = relative(clip.start);
                }
                for group in &mut take_groups {
                    group.shift(relative);
                }
                TrackSlice {
                    id: track.id,
                    clips,
                    take_groups,
                    lanes: lift_lanes(&mut track.lanes, moving, start, end),
                }
            })
            .collect();
        let master = lift_lanes(&mut self.master_lanes, moving, start, end);
        let mut sections = extract(&mut self.sections, |s| inside(s.start) && s.end() <= end);
        for section in &mut sections {
            section.start = relative(section.start);
        }
        let mut chords = extract(&mut self.chords, |c| inside(c.start));
        for chord in &mut chords {
            chord.start = relative(chord.start);
        }
        let mut keys = extract(&mut self.keys, |k| inside(k.at));
        for key in &mut keys {
            key.at = relative(key.at);
        }
        let mut markers = self.markers.take_range(start, end);
        for marker in &mut markers {
            marker.tick = relative(marker.tick);
        }
        Slice {
            tracks,
            master,
            sections,
            chords,
            keys,
            markers,
        }
    }

    /// Räumt `[start, end)` als Ziel: der Inhalt fällt weg, angeschnittene Abschnitte werden
    /// gekürzt.
    fn erase(&mut self, start: Tick, end: Tick, moving: &Moving) {
        let gone = self.lift(start, end, moving);
        self.forget_sections(&gone.sections);
        for section in &mut self.sections {
            let (from, to) = (section.start, section.end());
            if from < start && start < to && to <= end {
                section.length = start.saturating_sub(from);
            } else if start <= from && from < end && end < to {
                section.start = end;
                section.length = to.saturating_sub(end);
            }
        }
    }

    /// Entfernt die Pad Einträge gelöschter Abschnitte.
    fn forget_sections(&mut self, gone: &[Section]) {
        for pad in &mut self.pads {
            pad.items
                .retain(|item| !gone.iter().any(|s| s.id == item.section));
        }
    }

    /// Schließt den geleerten Bereich `[start, end)`.
    fn remove_time(&mut self, start: Tick, end: Tick, moving: &Moving) {
        let length = end.saturating_sub(start);
        let map = |at: Tick| {
            if at >= end {
                at.saturating_sub(length)
            } else {
                at.min(start)
            }
        };
        self.map_time(end, map, moving);
        for section in &mut self.sections {
            let new_start = map(section.start);
            section.length = map(section.end()).saturating_sub(new_start);
            section.start = new_start;
        }
    }

    /// Schafft bei `at` eine leere Stelle der Länge `length`.
    fn insert_time(&mut self, at: Tick, length: Tick, moving: &Moving) {
        self.split_at(at, moving);
        self.map_time(at, |t| t.saturating_add(length), moving);
        for section in &mut self.sections {
            if section.start >= at {
                section.start = section.start.saturating_add(length);
            } else if section.end() > at {
                section.length = section.length.saturating_add(length);
            }
        }
    }

    /// Wendet `map` auf alle Stellen ab `from` an, außer auf die Abschnitte.
    fn map_time(&mut self, from: Tick, map: impl Fn(Tick) -> Tick, moving: &Moving) {
        let shift = |at: &mut Tick| {
            if *at >= from {
                *at = map(*at);
            }
        };
        for track in &mut self.tracks {
            track.clips.iter_mut().for_each(|c| shift(&mut c.start));
            for group in &mut track.take_groups {
                if group.start >= from {
                    group.shift(&map);
                }
            }
        }
        let lanes = self
            .tracks
            .iter_mut()
            .flat_map(|t| &mut t.lanes)
            .chain(&mut self.master_lanes);
        for lane in lanes.filter(|l| moving.contains(&l.id)) {
            lane.points.iter_mut().for_each(|p| shift(&mut p.tick));
        }
        self.chords.iter_mut().for_each(|c| shift(&mut c.start));
        self.keys.iter_mut().for_each(|k| shift(&mut k.at));
        self.markers.map_from(from, &map);
    }

    /// Gibt einer kopierten Vorlage neue Kennungen.
    fn renumber(&mut self, slice: &mut Slice) {
        for track in &mut slice.tracks {
            for clip in &mut track.clips {
                clip.id = self.next_clip_id();
            }
            self.renumber_groups(&mut track.take_groups, &mut track.clips);
        }
        for section in &mut slice.sections {
            section.id = self.next_section_id();
        }
        for chord in &mut slice.chords {
            chord.id = self.next_chord_id();
        }
        for marker in &mut slice.markers {
            marker.id = self.markers.fresh_id();
        }
    }

    /// Setzt eine herausgehobene Vorlage bei `to` ein.
    fn place(&mut self, slice: Slice, to: Tick) {
        for part in slice.tracks {
            let Some(track) = self.tracks.iter_mut().find(|t| t.id == part.id) else {
                continue;
            };
            track.clips.extend(part.clips.into_iter().map(|mut c| {
                c.start = c.start.saturating_add(to);
                c
            }));
            track
                .take_groups
                .extend(part.take_groups.into_iter().map(|mut g| {
                    g.shift(|at| at.saturating_add(to));
                    g
                }));
            place_lanes(&mut track.lanes, part.lanes, to);
        }
        place_lanes(&mut self.master_lanes, slice.master, to);
        self.sections
            .extend(slice.sections.into_iter().map(|mut s| {
                s.start = s.start.saturating_add(to);
                s
            }));
        self.chords.extend(slice.chords.into_iter().map(|mut c| {
            c.start = c.start.saturating_add(to);
            c
        }));
        self.chords.sort_by_key(|c| c.start);
        self.keys.extend(slice.keys.into_iter().map(|mut k| {
            k.at = k.at.saturating_add(to);
            k
        }));
        tidy_keys(&mut self.keys);
        for mut marker in slice.markers {
            marker.tick = marker.tick.saturating_add(to);
            self.markers.place(marker);
        }
    }
}
