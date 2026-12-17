//! Transienten auf der Zeitleiste, ohne gpui: Abbildung der Einsätze einer Datei auf Ticks,
//! Teilen an den Einsätzen, Quantisieren der Teile und Einrasten an Einsätzen.
//!
//! Die Einsätze kommen als Frames der Datei ([`crate::transients`]). Ein Audio Clip spielt sein
//! Material in Originalgeschwindigkeit (kein Dehnen), ein Einsatz bei `s` Sekunden der Datei
//! liegt also bei `Beginn + (s - Offset)` Sekunden auf der Zeitleiste. Der Offset wird wie im
//! Plan Bauer der app gerechnet (Anteil von `nominal_ticks` an der Dauer der Datei).
//!
//! # Regeln
//!
//! * Geteilt wird an jedem Einsatz strikt im Inneren des Clips, alles als ein Undo Schritt.
//! * Quantisieren rückt den Beginn jedes gewählten Audio Clips auf die nächste Rasterlinie,
//!   mit Stärke 0 bis 100 % (0 lässt alles, 100 trifft die Linie). Danach wird das Ende des
//!   Vorgängers auf den neuen Beginn des Nachfolgers gelegt, wenn beide vorher lückenlos
//!   aneinander lagen oder sich überlappen würden. Der Rest behält seine Länge. Kein Dehnen.
//! * Einrasten: ein Zeigerstand näher als [`MAGNET_PX`] Pixel an einem Einsatz springt darauf.

use std::collections::HashMap;

use rustdaw_model::{Clip, ClipContent, ClipId, Project, Tick};

use super::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit, placement_of, snap_at};
use super::group::GroupClipEdit;
use super::split::{ClipMenuItem, split_edit};
use super::viewport::Snap;
use crate::history::Edit;

/// Reichweite des Einrastens an Einsätzen in Pixel.
pub const MAGNET_PX: f32 = 8.0;
/// Schrittweite der Stärke beim Quantisieren in Prozent.
pub const STRENGTH_STEP: u8 = 10;
/// Stärke beim Start in Prozent.
pub const DEFAULT_STRENGTH: u8 = 100;

/// Was die Abbildung über die Datei eines Clips wissen muss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssetClock {
    /// Dauer der Datei in Sekunden.
    pub duration_seconds: f64,
    /// Länge der Datei in Ticks bei der Tempo Karte des Imports, ab Tick 0.
    pub nominal_ticks: Tick,
}

/// Wie weit ein Clip mit `offset` in seine Datei hineinreicht, in Sekunden. Wie im Plan Bauer:
/// mit Angaben zur Datei als Anteil von `nominal_ticks`, sonst über die Tempo Karte ab Tick 0.
pub fn offset_seconds(project: &Project, clock: Option<AssetClock>, offset: Tick) -> f64 {
    if offset == Tick::ZERO {
        return 0.0;
    }
    match clock {
        Some(c)
            if c.nominal_ticks.0 > 0
                && c.duration_seconds.is_finite()
                && c.duration_seconds > 0.0 =>
        {
            offset.0 as f64 / c.nominal_ticks.0 as f64 * c.duration_seconds
        }
        _ => project.tempo_map.tick_to_seconds(offset),
    }
}

/// Positionen der Einsätze `frames` (Frames der Datei bei `sample_rate`) auf der Zeitleiste, als
/// Ticks, aufsteigend. Nur Einsätze, die im Clip hörbar sind (ab Beginn, vor dem Ende).
pub fn clip_transient_ticks(
    project: &Project,
    clip: &Clip,
    clock: Option<AssetClock>,
    sample_rate: u32,
    frames: &[u64],
) -> Vec<Tick> {
    if sample_rate == 0 {
        return Vec::new();
    }
    let map = &project.tempo_map;
    let start_seconds = map.tick_to_seconds(clip.start);
    let origin = start_seconds - offset_seconds(project, clock, clip.offset);
    let rate = f64::from(sample_rate);
    let mut out = Vec::new();
    for &frame in frames {
        let seconds = origin + frame as f64 / rate;
        // Vor dem Clip Beginn liegt Material, das der Clip nicht zeigt.
        if seconds < start_seconds - 1e-9 {
            continue;
        }
        let tick = map.seconds_to_tick(seconds);
        if tick >= clip.end() {
            break;
        }
        out.push(tick.max(clip.start));
    }
    out
}

/// Die Einsätze aller Clips auf der Zeitleiste (Ticks, je Clip aufsteigend) und alle zusammen
/// sortiert für das Einrasten.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransientMap {
    by_clip: HashMap<ClipId, Vec<Tick>>,
    all: Vec<Tick>,
}

impl TransientMap {
    /// Baut die Karte aus den Einsätzen je Clip.
    pub fn from_clips(by_clip: HashMap<ClipId, Vec<Tick>>) -> Self {
        let mut all: Vec<Tick> = by_clip.values().flatten().copied().collect();
        all.sort_unstable();
        all.dedup();
        Self { by_clip, all }
    }

    /// Die Einsätze von `clip`, leer wenn es keine gibt.
    pub fn clip(&self, clip: ClipId) -> &[Tick] {
        self.by_clip.get(&clip).map_or(&[], Vec::as_slice)
    }

    /// Ob es gar keine Einsätze gibt.
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Die Einsätze als Magnete mit Reichweite `radius` in Ticks.
    pub fn magnets(&self, radius: u64) -> Magnets<'_> {
        Magnets {
            ticks: &self.all,
            radius,
        }
    }
}

/// Einsätze als Haltepunkte beim Ziehen und Setzen des Abspielkopfs.
#[derive(Clone, Copy, Debug)]
pub struct Magnets<'a> {
    ticks: &'a [Tick],
    radius: u64,
}

impl Magnets<'_> {
    /// Keine Magnete: nichts rastet ein.
    pub const NONE: Magnets<'static> = Magnets {
        ticks: &[],
        radius: 0,
    };

    /// Der Einsatz, der `tick` am nächsten liegt, wenn er höchstens `radius` Ticks entfernt ist.
    /// Bei gleichem Abstand gewinnt der frühere.
    pub fn nearest(&self, tick: Tick) -> Option<Tick> {
        let i = self.ticks.partition_point(|t| *t < tick);
        let below = i.checked_sub(1).and_then(|j| self.ticks.get(j)).copied();
        let above = self.ticks.get(i).copied();
        let best = match (below, above) {
            (Some(b), Some(a)) if a.0 - tick.0 < tick.0 - b.0 => Some(a),
            (Some(b), _) => Some(b),
            (None, a) => a,
        };
        best.filter(|t| t.0.abs_diff(tick.0) <= self.radius)
    }
}

/// Reichweite des Einrastens in Ticks bei `px_per_tick` Pixeln pro Tick (mindestens 1).
pub fn magnet_radius(px_per_tick: f64) -> u64 {
    if !px_per_tick.is_finite() || px_per_tick <= 0.0 {
        return 1;
    }
    // `as` sättigt bei u64::MAX.
    ((f64::from(MAGNET_PX) / px_per_tick).round() as u64).max(1)
}

/// Die Teilungspunkte in `clip`: Einsätze strikt im Inneren, aufsteigend, ohne Doppelte.
pub fn split_ticks(clip: &Clip, ticks: &[Tick]) -> Vec<Tick> {
    let mut out: Vec<Tick> = ticks
        .iter()
        .copied()
        .filter(|t| clip.start < *t && *t < clip.end())
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Edit zum Teilen von `clip` an allen `ticks` (siehe [`split_ticks`]) in einem Schritt. Der
/// linke Teil behält die Kennung, jeder weitere Teil bekommt eine aus `new_id`. `None`, wenn es
/// den Clip nicht gibt oder kein Punkt im Inneren liegt.
pub fn split_at_transients_edit(
    project: &Project,
    clip: ClipId,
    ticks: &[Tick],
    mut new_id: impl FnMut() -> ClipId,
) -> Option<GroupClipEdit> {
    let found = project
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == clip)?;
    let points = split_ticks(found, ticks);
    if points.is_empty() {
        return None;
    }
    // Jeder Schnitt trennt den Rest rechts ab, der danach der Clip des nächsten Schnitts ist.
    let mut scratch = project.clone();
    let mut edits = Vec::with_capacity(points.len());
    let mut rest = clip;
    for at in points {
        let id = new_id();
        let edit = split_edit(&scratch, rest, at, id)?;
        edit.apply_project(&mut scratch);
        edits.push(edit);
        rest = id;
    }
    Some(GroupClipEdit {
        kind: ClipEditKind::Split,
        edits,
    })
}

/// Edit zum Teilen aller Audio Clips aus `clips` an ihren Einsätzen aus `map`, ein Schritt.
/// Die Clips werden der Reihe nach auf dem Stand nach den vorigen geteilt, so stimmt auch das
/// Zurücknehmen für Clips auf derselben Spur. `None`, wenn nichts zu teilen ist.
pub fn split_selected_edit(
    project: &Project,
    clips: &[ClipId],
    map: &TransientMap,
    mut new_id: impl FnMut() -> ClipId,
) -> Option<GroupClipEdit> {
    let mut scratch = project.clone();
    let mut edits = Vec::new();
    for track in &project.tracks {
        for clip in track.clips.iter().filter(|c| clips.contains(&c.id)) {
            if !matches!(clip.content, ClipContent::Audio { .. }) {
                continue;
            }
            if let Some(group) =
                split_at_transients_edit(&scratch, clip.id, map.clip(clip.id), &mut new_id)
            {
                group.apply_project(&mut scratch);
                edits.extend(group.edits);
            }
        }
    }
    (!edits.is_empty()).then_some(GroupClipEdit {
        kind: ClipEditKind::Split,
        edits,
    })
}

/// Zusätzliche Einträge des Clip Menüs eines Audio Clips für die Transienten: Anzeige umschalten
/// immer, Teilen nur wenn `splittable`, Quantisieren nur wenn `quantizable`.
pub fn menu_extras(on: bool, splittable: bool, quantizable: bool) -> Vec<ClipMenuItem> {
    let mut items = vec![ClipMenuItem::ToggleTransients];
    if on && splittable {
        items.push(ClipMenuItem::SplitAtTransients);
    }
    if on && quantizable {
        items.push(ClipMenuItem::Quantize);
    }
    items
}

/// Ein Teil mit Beginn und Länge, Eingabe und Ergebnis von [`quantize_slices`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slice {
    /// Der Clip.
    pub clip: ClipId,
    /// Beginn.
    pub start: Tick,
    /// Länge.
    pub length: Tick,
}

/// Quantisiert Teile einer Spur. `slices` müssen nach Beginn aufsteigen, `grid` liefert die
/// nächste Rasterlinie, `strength` (0 bis 1) wie weit der Beginn dorthin wandert. Das Ergebnis
/// hat dieselbe Reihenfolge, Beginne steigen strikt und Längen sind mindestens 1.
pub fn quantize_slices(slices: &[Slice], grid: impl Fn(Tick) -> Tick, strength: f64) -> Vec<Slice> {
    let strength = if strength.is_nan() {
        0.0
    } else {
        strength.clamp(0.0, 1.0)
    };
    let mut starts: Vec<u64> = Vec::with_capacity(slices.len());
    for s in slices {
        let target = grid(s.start).0 as f64;
        let moved = (s.start.0 as f64 + (target - s.start.0 as f64) * strength)
            .round()
            .max(0.0) as u64;
        // Beginne steigen strikt, damit kein Teil leer wird.
        let floor = starts.last().map_or(0, |p| p.saturating_add(1));
        starts.push(moved.max(floor));
    }
    slices
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let start = starts[i];
            let own_end = start.saturating_add(s.length.0);
            let end = match (slices.get(i + 1), starts.get(i + 1)) {
                // Lückenlos oder überlappend aneinander: der Vorgänger reicht bis zum Nachfolger.
                (Some(next), Some(&next_start))
                    if s.start.0.saturating_add(s.length.0) >= next.start.0 =>
                {
                    next_start
                }
                // Sonst nur kürzen, wenn er in den Nachfolger hineinragt.
                (Some(_), Some(&next_start)) => own_end.min(next_start),
                _ => own_end,
            };
            Slice {
                clip: s.clip,
                start: Tick(start),
                length: Tick(end.saturating_sub(start).max(1)),
            }
        })
        .collect()
}

/// Edit zum Quantisieren der Audio Clips `clips` auf das Raster `snap` mit `strength_pct`
/// Prozent, ein Schritt. Clips verschiedener Spuren werden je Spur für sich gerechnet.
/// `None`, wenn das Raster aus ist, nichts Audio ist oder sich nichts ändert.
pub fn quantize_edit(
    project: &Project,
    clips: &[ClipId],
    snap: Snap,
    strength_pct: u8,
) -> Option<GroupClipEdit> {
    if snap == Snap::Off || strength_pct == 0 {
        return None;
    }
    let strength = f64::from(strength_pct.min(100)) / 100.0;
    let mut edits = Vec::new();
    for track in &project.tracks {
        let mut chosen: Vec<&Clip> = track
            .clips
            .iter()
            .filter(|c| clips.contains(&c.id) && matches!(c.content, ClipContent::Audio { .. }))
            .collect();
        chosen.sort_by_key(|c| c.start);
        let input: Vec<Slice> = chosen
            .iter()
            .map(|c| Slice {
                clip: c.id,
                start: c.start,
                length: c.length,
            })
            .collect();
        let output = quantize_slices(&input, |t| snap_at(project, snap, t), strength);
        for (old, new) in input.iter().zip(&output) {
            if old == new {
                continue;
            }
            let before = placement_of(project, old.clip)?;
            let after = ClipPlacement {
                clip: Clip {
                    start: new.start,
                    length: new.length,
                    ..before.clip.clone()
                }
                .clamp_fades(),
                ..before.clone()
            };
            edits.push(ReplaceClipEdit {
                kind: ClipEditKind::Quantize,
                before: Some(before),
                after: Some(after),
                also: None,
            });
        }
    }
    (!edits.is_empty()).then_some(GroupClipEdit {
        kind: ClipEditKind::Quantize,
        edits,
    })
}

#[cfg(test)]
mod tests;
