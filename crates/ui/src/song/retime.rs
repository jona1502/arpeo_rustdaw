//! Audio beim Tempo Wechsel (ADR 0008, Nachtrag), ohne gpui.
//!
//! Clips stehen in Ticks, ihr Material läuft in Sekunden. Ändert sich die Tempo Karte, rechnet
//! [`Retimer`] Länge, Offset und Blenden jedes Audio Clips so um, dass sie in Sekunden gleich
//! bleiben, der Beginn bleibt auf dem Raster. Takes folgen genauso, ihre Clips leiten sich daraus
//! neu ab. Das Ergebnis ist ein [`Retime`], das jeden Tick vorher und nachher kennt. [`Retimed`]
//! macht daraus mit der Tempo Änderung einen Undo Schritt.

use std::any::Any;
use std::collections::{BTreeSet, HashMap};

use rustdaw_model::{
    AssetId, Clip, ClipContent, ClipId, Project, Take, TakeGroup, TakeId, TempoMap, Tick, Track,
    TrackId,
};

use crate::history::{Commands, Edit};
use crate::history_size::{clip_heap, take_group_heap, tempo_map_heap};
use crate::song::import::AssetTable;

/// Was sich an einem Clip oder Take ändert: beim Clip Länge, Offset, Ein und Ausblendung, beim
/// Take Länge, Offset und Vorlauf.
type Ticks = [Tick; 4];

/// Länge in Ticks von `seconds` ab `start`.
fn ticks_from(map: &TempoMap, start: Tick, seconds: f64) -> Tick {
    map.seconds_to_tick(map.tick_to_seconds(start) + seconds)
        .saturating_sub(start)
}

/// Dauer des Bereichs `from..to` in Sekunden.
fn seconds_between(map: &TempoMap, from: Tick, to: Tick) -> f64 {
    map.tick_to_seconds(to) - map.tick_to_seconds(from)
}

/// Länge einer Datei von `seconds` ab Tick 0, wie [`crate::song::import::length_in_ticks`].
pub fn nominal_ticks(map: &TempoMap, seconds: f64) -> Tick {
    ticks_from(map, Tick::ZERO, seconds).max(Tick(1))
}

/// Ein Clip vor und nach dem Tempo Wechsel.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ClipRetime {
    clip: ClipId,
    before: Ticks,
    after: Ticks,
}

/// Eine Spur mit Takes: Gruppen und deren Clips vor und nach dem Tempo Wechsel.
#[derive(Clone, Debug, PartialEq)]
struct GroupRetime {
    track: TrackId,
    group: TakeGroup,
    clips: Vec<Clip>,
    new_group: TakeGroup,
    new_clips: Vec<Clip>,
}

/// Ein Tempo Wechsel mit allem, was am Audio daran hängt.
#[derive(Clone, Debug, PartialEq)]
pub struct Retime {
    before: TempoMap,
    after: TempoMap,
    clips: Vec<ClipRetime>,
    groups: Vec<GroupRetime>,
}

fn ticks_of(clip: &Clip) -> Option<Ticks> {
    match clip.content {
        ClipContent::Audio { fades, .. } => {
            Some([clip.length, clip.offset, fades.fade_in, fades.fade_out])
        }
        ClipContent::Midi { .. } => None,
    }
}

fn set_ticks(clip: &mut Clip, [length, offset, fade_in, fade_out]: Ticks) {
    if let ClipContent::Audio { fades, .. } = &mut clip.content {
        (clip.length, clip.offset) = (length, offset);
        (fades.fade_in, fades.fade_out) = (fade_in, fade_out);
    }
}

/// Ersetzt auf der Spur die Gruppe und ihre Clips, die Plätze in den Listen bleiben.
fn swap_group(
    project: &mut Project,
    track: TrackId,
    old: &[Clip],
    group: &TakeGroup,
    new: &[Clip],
) {
    let Some(track) = project.track_mut(track) else {
        return;
    };
    let Some(slot) = track.take_groups.iter_mut().find(|g| g.id == group.id) else {
        return;
    };
    slot.clone_from(group);
    let is_old = |c: &Clip| old.iter().any(|o| o.id == c.id);
    let at = track
        .clips
        .iter()
        .position(is_old)
        .unwrap_or(track.clips.len());
    track.clips.retain(|c| !is_old(c));
    let at = at.min(track.clips.len());
    track.clips.splice(at..at, new.iter().cloned());
}

impl Retime {
    /// Die Karte nach dem Wechsel.
    pub fn after(&self) -> &TempoMap {
        &self.after
    }

    fn set_clips(&self, project: &mut Project, pick: impl Fn(&ClipRetime) -> Ticks) {
        if self.clips.is_empty() {
            return;
        }
        let ticks: HashMap<ClipId, Ticks> = self.clips.iter().map(|c| (c.clip, pick(c))).collect();
        for clip in project.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            if let Some(ticks) = ticks.get(&clip.id) {
                set_ticks(clip, *ticks);
            }
        }
    }

    /// Setzt Karte und Audio auf den Stand nach dem Wechsel.
    pub fn apply(&self, project: &mut Project) {
        project.tempo_map.clone_from(&self.after);
        self.set_clips(project, |c| c.after);
        for g in &self.groups {
            swap_group(project, g.track, &g.clips, &g.new_group, &g.new_clips);
        }
    }

    /// Setzt Karte und Audio auf den Stand davor.
    pub fn revert(&self, project: &mut Project) {
        project.tempo_map.clone_from(&self.before);
        self.set_clips(project, |c| c.before);
        for g in &self.groups {
            swap_group(project, g.track, &g.new_clips, &g.group, &g.clips);
        }
    }

    /// Nimmt den Wechsel auf, der direkt auf diesen folgt.
    fn merge(&mut self, next: &Self) {
        self.after.clone_from(&next.after);
        for n in &next.clips {
            match self.clips.iter_mut().find(|c| c.clip == n.clip) {
                Some(c) => c.after = n.after,
                None => self.clips.push(*n),
            }
        }
        for n in &next.groups {
            let same = |g: &&mut GroupRetime| g.track == n.track && g.group.id == n.group.id;
            match self.groups.iter_mut().find(same) {
                Some(g) => {
                    g.new_group.clone_from(&n.new_group);
                    g.new_clips.clone_from(&n.new_clips);
                }
                None => self.groups.push(n.clone()),
            }
        }
    }

    fn heap(&self) -> usize {
        let groups = self.groups.iter().map(|g| {
            let clips = g.clips.iter().chain(&g.new_clips);
            size_of::<GroupRetime>()
                + take_group_heap(&g.group)
                + take_group_heap(&g.new_group)
                + clips
                    .map(|c| size_of::<Clip>() + clip_heap(c))
                    .sum::<usize>()
        });
        tempo_map_heap(&self.before)
            + tempo_map_heap(&self.after)
            + std::mem::size_of_val(self.clips.as_slice())
            + groups.sum::<usize>()
    }
}

/// Genaue Dauern zu den Ticks, die der letzte Tempo Wechsel gesetzt hat.
#[derive(Clone, Copy, Debug)]
struct Exact {
    start: Tick,
    ticks: Ticks,
    seconds: [f64; 4],
}

/// Platzhalter für Clips, die noch eine Kennung bekommen.
const UNNAMED: ClipId = ClipId(u32::MAX);

/// Rechnet Audio bei einem Tempo Wechsel um.
///
/// Er merkt sich die genauen Sekunden hinter den gerundeten Ticks. Solange niemand den Clip
/// ändert, rechnet der nächste Wechsel damit weiter: viele kleine Schritte runden so nie öfter
/// als einer.
#[derive(Clone, Debug, Default)]
pub struct Retimer {
    /// Die Karte, zu der die gemerkten Ticks gehören.
    map: Option<TempoMap>,
    clips: HashMap<ClipId, Exact>,
    takes: HashMap<TakeId, Exact>,
}

/// Offset in Sekunden der Datei, wie der Plan Bauer: Anteil an ihrer Länge in Ticks.
struct File {
    seconds: f64,
    nominal: Tick,
    new_nominal: Tick,
}

impl File {
    fn of(assets: &AssetTable, asset: AssetId, map: &TempoMap) -> Option<Self> {
        let info = assets.get(asset)?;
        let seconds = info.duration_seconds;
        (seconds.is_finite() && seconds > 0.0 && info.nominal_ticks > Tick::ZERO).then(|| Self {
            seconds,
            nominal: info.nominal_ticks,
            new_nominal: nominal_ticks(map, seconds),
        })
    }

    fn offset_seconds(file: Option<&Self>, map: &TempoMap, offset: Tick) -> f64 {
        match file {
            Some(f) => offset.0 as f64 / f.nominal.0 as f64 * f.seconds,
            None => map.tick_to_seconds(offset),
        }
    }

    fn offset_ticks(file: Option<&Self>, map: &TempoMap, seconds: f64) -> Tick {
        match file {
            // `as` sättigt.
            Some(f) => Tick((seconds / f.seconds * f.new_nominal.0 as f64).round() as u64),
            None => map.seconds_to_tick(seconds),
        }
    }
}

impl Retimer {
    /// Der Wechsel von der Karte des Projekts auf `after`, noch nicht angewendet. `None`, wenn
    /// sich nichts ändert.
    pub fn plan(
        &mut self,
        project: &mut Project,
        assets: &AssetTable,
        after: TempoMap,
    ) -> Option<Retime> {
        let before = &project.tempo_map;
        if *before == after {
            return None;
        }
        if self.map.as_ref() != Some(before) {
            self.clips.clear();
            self.takes.clear();
        }
        let mut retime = Retime {
            before: before.clone(),
            after,
            clips: Vec::new(),
            groups: Vec::new(),
        };
        // Nur eine andere Taktart ändert keine Zeit.
        if retime.before.tempo_points() != retime.after.tempo_points() {
            let mut exact = HashMap::new();
            for track in &project.tracks {
                self.plan_clips(track, assets, &mut retime, &mut exact);
            }
            self.clips = exact;
            let mut exact = HashMap::new();
            for track in &project.tracks {
                for group in &track.take_groups {
                    let planned = self.plan_group(track, group, assets, &retime, &mut exact);
                    retime.groups.push(planned);
                }
            }
            self.takes = exact;
            // Stücke, die es vorher nicht gab (das Material reicht jetzt weiter).
            for clip in retime.groups.iter_mut().flat_map(|g| &mut g.new_clips) {
                if clip.id == UNNAMED {
                    clip.id = project.next_clip_id();
                }
            }
        }
        self.map = Some(retime.after.clone());
        Some(retime)
    }

    fn plan_clips(
        &self,
        track: &Track,
        assets: &AssetTable,
        retime: &mut Retime,
        exact: &mut HashMap<ClipId, Exact>,
    ) {
        let in_group = |c: &Clip| {
            c.comp_of
                .is_some_and(|id| track.take_groups.iter().any(|g| g.id == id))
        };
        let mut starts: Vec<Tick> = track.clips.iter().map(|c| c.start).collect();
        starts.sort_unstable();
        for clip in track.clips.iter().filter(|c| !in_group(c)) {
            let ClipContent::Audio { asset, .. } = clip.content else {
                continue;
            };
            let Some(old) = ticks_of(clip) else {
                continue;
            };
            let (map, new_map) = (&retime.before, &retime.after);
            let file = File::of(assets, asset, new_map);
            let known = self.clips.get(&clip.id);
            let known = known.filter(|e| e.start == clip.start && e.ticks == old);
            let [length, offset, fade_in, fade_out] = known.map_or_else(
                || {
                    let end = clip.end();
                    [
                        seconds_between(map, clip.start, end),
                        File::offset_seconds(file.as_ref(), map, old[1]),
                        seconds_between(map, clip.start, clip.start.saturating_add(old[2])),
                        seconds_between(map, end.saturating_sub(old[3]), end),
                    ]
                },
                |e| e.seconds,
            );
            let mut new_length = ticks_from(new_map, clip.start, length).max(Tick(1));
            // Stücke, die sich bisher nicht überlappten, tun es auch danach nicht.
            let next = starts.partition_point(|s| *s <= clip.start);
            if let Some(next) = starts.get(next).filter(|next| clip.end() <= **next) {
                new_length = new_length.min(next.saturating_sub(clip.start));
            }
            let end = clip.start.saturating_add(new_length);
            let end_seconds = new_map.tick_to_seconds(end);
            let out_start = new_map.seconds_to_tick(end_seconds - fade_out);
            let new = [
                new_length,
                File::offset_ticks(file.as_ref(), new_map, offset),
                ticks_from(new_map, clip.start, fade_in).min(new_length),
                end.saturating_sub(out_start).min(new_length),
            ];
            let mut moved = clip.clone();
            set_ticks(&mut moved, new);
            let new = ticks_of(&moved.clamp_fades()).unwrap_or(new);
            exact.insert(
                clip.id,
                Exact {
                    start: clip.start,
                    ticks: new,
                    seconds: [length, offset, fade_in, fade_out],
                },
            );
            if new != old {
                retime.clips.push(ClipRetime {
                    clip: clip.id,
                    before: old,
                    after: new,
                });
            }
        }
    }

    /// Die Gruppe behält ihren Bereich und ihr Comp auf dem Raster, die Takes rücken darunter auf
    /// ihre Sekunden. Ihre Clips behalten die Kennungen, soweit es sie weiter gibt.
    fn plan_group(
        &self,
        track: &Track,
        group: &TakeGroup,
        assets: &AssetTable,
        retime: &Retime,
        exact: &mut HashMap<TakeId, Exact>,
    ) -> GroupRetime {
        let (map, new_map) = (&retime.before, &retime.after);
        let start = group.start;
        let mut new_group = group.clone();
        for take in &mut new_group.takes {
            let file = File::of(assets, take.asset, new_map);
            let old = take_ticks(take);
            let known = self.takes.get(&take.id);
            let known = known.filter(|e| e.start == start && e.ticks == old);
            let seconds = known.map_or_else(
                || {
                    [
                        seconds_between(map, start, start.saturating_add(take.length)),
                        File::offset_seconds(file.as_ref(), map, take.offset),
                        seconds_between(map, start, start.saturating_add(take.lead)),
                        0.0,
                    ]
                },
                |e| e.seconds,
            );
            take.length = ticks_from(new_map, start, seconds[0]);
            take.offset = File::offset_ticks(file.as_ref(), new_map, seconds[1]);
            take.lead = ticks_from(new_map, start, seconds[2]);
            let ticks = take_ticks(take);
            exact.insert(
                take.id,
                Exact {
                    start,
                    ticks,
                    seconds,
                },
            );
        }
        let clips: Vec<Clip> = track
            .clips
            .iter()
            .filter(|c| c.comp_of == Some(group.id))
            .cloned()
            .collect();
        let mut ids = clips.iter().map(|c| c.id);
        let new_clips = new_group.materialize(|| ids.next().unwrap_or(UNNAMED));
        GroupRetime {
            track: track.id,
            group: group.clone(),
            clips,
            new_group,
            new_clips,
        }
    }
}

fn take_ticks(take: &Take) -> Ticks {
    [take.length, take.offset, take.lead, Tick::ZERO]
}

/// Eine Tempo Änderung `edit` samt dem Audio, das ihr folgt, als ein Schritt der Historie.
#[derive(Clone, Debug, PartialEq)]
pub struct Retimed<E> {
    /// Karte und Audio, `None`: die Karte stimmte schon.
    pub audio: Option<Retime>,
    /// Die Änderung, rechnet mit dem Stand nach dem Wechsel.
    pub edit: E,
}

impl<E: Edit + 'static> Edit for Retimed<E> {
    fn approx_bytes(&self) -> usize {
        size_of::<Option<Retime>>()
            + self.audio.as_ref().map_or(0, Retime::heap)
            + self.edit.approx_bytes()
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        self.edit.assets(out);
        let groups = self.audio.iter().flat_map(|a| &a.groups);
        out.extend(groups.flat_map(|g| &g.group.takes).map(|t| t.asset));
    }

    fn apply(&self, out: &mut Commands) {
        self.edit.apply(out);
    }

    fn revert(&self, out: &mut Commands) {
        self.edit.revert(out);
    }

    fn apply_project(&self, project: &mut Project) {
        if let Some(audio) = &self.audio {
            audio.apply(project);
        }
        self.edit.apply_project(project);
    }

    fn revert_project(&self, project: &mut Project) {
        self.edit.revert_project(project);
        if let Some(audio) = &self.audio {
            audio.revert(project);
        }
    }

    fn label(&self) -> String {
        self.edit.label()
    }

    fn merge(&mut self, next: &dyn Edit) -> bool {
        let next = next.as_any().and_then(|any| any.downcast_ref::<Self>());
        let Some(next) = next.filter(|next| self.edit.merge(&next.edit)) else {
            return false;
        };
        match (&mut self.audio, &next.audio) {
            (Some(audio), Some(next)) => audio.merge(next),
            (audio @ None, next) => audio.clone_from(next),
            (Some(_), None) => {}
        }
        true
    }

    fn as_any(&self) -> Option<&dyn Any> {
        self.edit.as_any().map(|_| self as &dyn Any)
    }
}
