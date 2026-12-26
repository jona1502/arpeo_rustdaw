//! Reine Notenlogik der Piano Roll, ohne gpui.
//!
//! Alle Funktionen nehmen die Notenliste eines MIDI Clips und liefern eine neue, nach `start`,
//! dann `pitch` sortierte Liste. Der Aufrufer macht daraus ein [`super::NotesEdit`]. Indizes
//! beziehen sich auf die Liste, die der Aufrufer übergibt (sortiert); ungültige Indizes werden
//! übersprungen. Tickzeiten sind relativ zum Clipanfang, das Raster ist das des Songs. Kein `unwrap`, kein ungeprüfter Index, Rechnungen sättigen.

use rustdaw_model::{Note, PPQ, Tick, TimeSig};

use crate::timeline::viewport::{Snap, drag_snap};

/// Anschlagstärke einer neu gesetzten Note.
pub const DEFAULT_VELOCITY: u8 = 100;

/// Länge einer neuen Note, wenn das Raster aus ist und noch keine Länge benutzt wurde (eine Viertel).
pub const FALLBACK_LENGTH: Tick = Tick(PPQ);

/// Raster der Piano Roll: Stufe und Taktart an der Stelle des Clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// Einrast Stufe.
    pub snap: Snap,
    /// Taktart, nach der Takt und Schlag Raster rechnen.
    pub meter: TimeSig,
    /// Lage des Clipanfangs in seinem Takt, 0 bei einem Clip, der auf einer Taktlinie beginnt.
    pub phase: Tick,
}

impl Grid {
    /// Rasterweite in Ticks, `None` bei ausgeschaltetem Raster.
    pub fn step(self) -> Option<u64> {
        self.snap.step_ticks(self.meter)
    }

    /// Rastet `tick` (ab dem Clipanfang) auf die Linien des Songs ein, nie vor den Clip. Bei
    /// ausgeschaltetem Raster unverändert.
    pub fn snap(self, tick: Tick) -> Tick {
        self.snap
            .snap(tick.saturating_add(self.phase), self.meter)
            .saturating_sub(self.phase)
    }

    /// Das Raster beim Ziehen: mit Alt aus (frei, Tick genau), sonst unverändert.
    pub fn for_drag(self, alt: bool) -> Grid {
        Grid {
            snap: drag_snap(self.snap, alt),
            ..self
        }
    }

    /// Kürzeste erlaubte Notenlänge: ein Rasterschritt, ohne Raster ein Tick.
    pub fn min_length(self) -> Tick {
        Tick(self.step().unwrap_or(1))
    }
}

/// Wo eine Note getroffen wurde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotePart {
    /// Im Körper, zum Verschieben.
    Body,
    /// Am rechten Rand, zum Ändern der Länge.
    RightEdge,
}

/// Ergebnis des Treffertests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteHit {
    /// Index in der Notenliste.
    pub index: usize,
    /// Getroffener Teil.
    pub part: NotePart,
}

/// Sortiert nach `start`, dann `pitch`.
pub fn sort_notes(notes: &mut [Note]) {
    notes.sort_by_key(|n| (n.start, n.pitch));
}

/// Kopie der Liste, sortiert.
fn sorted(mut notes: Vec<Note>) -> Vec<Note> {
    sort_notes(&mut notes);
    notes
}

/// Setzt eine Note bei `tick` und `pitch`.
///
/// Der Anfang rastet ein, `pitch` wird auf 0..=127 geklemmt. Länge: `last_length` (zuletzt
/// benutzt), sonst ein Rasterschritt, sonst [`FALLBACK_LENGTH`]. Velocity [`DEFAULT_VELOCITY`].
/// Liegt dort schon eine Note mit gleichem Anfang und gleicher Tonhöhe, bleibt die Liste gleich.
pub fn place_note(
    notes: &[Note],
    tick: Tick,
    pitch: u8,
    grid: Grid,
    last_length: Option<Tick>,
) -> Vec<Note> {
    let start = grid.snap(tick);
    let pitch = pitch.min(MAX_PITCH);
    if notes.iter().any(|n| n.start == start && n.pitch == pitch) {
        return notes.to_vec();
    }
    let length = last_length
        .or_else(|| grid.step().map(Tick))
        .unwrap_or(FALLBACK_LENGTH);
    let mut out = notes.to_vec();
    out.push(Note {
        start,
        length,
        pitch,
        velocity: DEFAULT_VELOCITY,
    });
    sorted(out)
}

/// Setzt einen Akkord: je eine Note bei `root_pitch + interval` für jedes Intervall.
///
/// Anfang, Länge und Velocity wie bei [`place_note`]. Töne über 127 fallen weg, Töne, die schon
/// mit gleichem Anfang und gleicher Tonhöhe liegen, werden nicht verdoppelt. Ohne Intervalle
/// bleibt die Liste gleich.
pub fn place_chord(
    notes: &[Note],
    tick: Tick,
    root_pitch: u8,
    intervals: &[u8],
    grid: Grid,
    last_length: Option<Tick>,
) -> Vec<Note> {
    intervals
        .iter()
        .filter_map(|i| root_pitch.checked_add(*i).filter(|p| *p <= MAX_PITCH))
        .fold(notes.to_vec(), |acc, pitch| {
            place_note(&acc, tick, pitch, grid, last_length)
        })
}

/// Die Noten an den (sortierten, gültigen) Indizes `idx`, zum Ändern.
fn picked<'a>(notes: &'a mut [Note], idx: &'a [usize]) -> impl Iterator<Item = &'a mut Note> {
    notes
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| idx.binary_search(i).is_ok())
        .map(|(_, n)| n)
}

/// Höchste MIDI Tonhöhe.
const MAX_PITCH: u8 = 127;
/// Kleinste Velocity einer Note, 0 wäre Note Off.
const MIN_VELOCITY: u8 = 1;
/// Größte Velocity einer Note.
const MAX_VELOCITY: u8 = 127;

/// Die gültigen, nicht doppelten Indizes aus `selected` als Notenliste Positionen.
pub(crate) fn valid(notes: &[Note], selected: &[usize]) -> Vec<usize> {
    let mut v: Vec<usize> = selected
        .iter()
        .copied()
        .filter(|i| *i < notes.len())
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Verschiebt die gewählten Noten um `delta_tick` und `delta_pitch`.
///
/// Das Raster wirkt auf die früheste gewählte Note (ohne `delta_tick` gar nicht), alle anderen behalten ihren Abstand zu ihr.
/// Keine Note rutscht vor 0 oder aus 0..=127, die ganze Gruppe stoppt stattdessen am Rand.
pub fn move_notes(
    notes: &[Note],
    selected: &[usize],
    delta_tick: i64,
    delta_pitch: i32,
    grid: Grid,
) -> Vec<Note> {
    move_with(notes, selected, delta_tick, delta_pitch, grid, |p| p)
}

/// Wie [`move_notes`], danach läuft jede verschobene Tonhöhe durch `fix` (zum Beispiel die
/// Skalen Sperre). Das Ergebnis bleibt in 0..=127, `fix` sieht nur gültige Tonhöhen.
pub fn move_with(
    notes: &[Note],
    selected: &[usize],
    delta_tick: i64,
    delta_pitch: i32,
    grid: Grid,
    fix: impl Fn(u8) -> u8,
) -> Vec<Note> {
    let idx = valid(notes, selected);
    let chosen: Vec<Note> = idx.iter().filter_map(|i| notes.get(*i).copied()).collect();
    let Some(first) = chosen.iter().map(|n| n.start.0).min() else {
        return notes.to_vec();
    };
    let want = Tick(first.saturating_add_signed(delta_tick));
    // Reines Transponieren lässt die Zeit in Ruhe, auch neben dem Raster.
    let dt = if delta_tick == 0 {
        0
    } else {
        i128::from(grid.snap(want).0) - i128::from(first)
    };
    let low = chosen.iter().map(|n| i32::from(n.pitch)).min().unwrap_or(0);
    let high = chosen.iter().map(|n| i32::from(n.pitch)).max().unwrap_or(0);
    let dp = delta_pitch.clamp(-low, i32::from(MAX_PITCH) - high);
    let mut out = notes.to_vec();
    for note in picked(&mut out, &idx) {
        let start = (i128::from(note.start.0) + dt).clamp(0, i128::from(u64::MAX));
        note.start = Tick(u64::try_from(start).unwrap_or(0));
        let pitch = (i32::from(note.pitch) + dp).clamp(0, i32::from(MAX_PITCH));
        note.pitch = fix(u8::try_from(pitch).unwrap_or(note.pitch)).min(MAX_PITCH);
    }
    sorted(out)
}

/// Zieht den rechten Rand der Note `index` auf `new_end` (gerastet).
///
/// Die Länge ist mindestens [`Grid::min_length`], der Anfang bleibt.
pub fn resize_note(notes: &[Note], index: usize, new_end: Tick, grid: Grid) -> Vec<Note> {
    let mut out = notes.to_vec();
    if let Some(note) = out.get_mut(index) {
        let end = grid.snap(new_end);
        let length = end.saturating_sub(note.start);
        note.length = length.max(grid.min_length());
    }
    out
}

/// Zieht den rechten Rand der Note `anchor` auf `new_end` (gerastet) und ändert die Länge aller
/// gewählten Noten um dieselbe Differenz.
///
/// Jede Länge bleibt mindestens [`Grid::min_length`], die Anfänge bleiben. Ist `anchor` nicht
/// gewählt, wirkt es nur auf ihn.
pub fn resize_selection(
    notes: &[Note],
    selected: &[usize],
    anchor: usize,
    new_end: Tick,
    grid: Grid,
) -> Vec<Note> {
    let Some(old) = notes.get(anchor).map(|n| i128::from(n.length.0)) else {
        return notes.to_vec();
    };
    let single = resize_note(notes, anchor, new_end, grid);
    let new = single.get(anchor).map_or(old, |n| i128::from(n.length.0));
    let delta = new - old;
    let idx = valid(notes, selected);
    if idx.binary_search(&anchor).is_err() {
        return single;
    }
    let min = i128::from(grid.min_length().0);
    let mut out = notes.to_vec();
    for note in picked(&mut out, &idx) {
        let floor = min.min(i128::from(note.length.0));
        let length = (i128::from(note.length.0) + delta).clamp(floor, i128::from(u64::MAX));
        note.length = Tick(u64::try_from(length).unwrap_or(note.length.0));
    }
    out
}

/// Löscht die gewählten Noten.
pub fn delete_notes(notes: &[Note], selected: &[usize]) -> Vec<Note> {
    let idx = valid(notes, selected);
    let keep = |i: &usize| idx.binary_search(i).is_err();
    let out = notes
        .iter()
        .enumerate()
        .filter(|(i, _)| keep(i))
        .map(|(_, n)| *n)
        .collect();
    sorted(out)
}

/// Setzt die Velocity der gewählten Noten, geklemmt auf 1 bis 127. 0 bedeutet in MIDI Note
/// Off und wäre eine stumme Note, deshalb ist 1 das Minimum.
pub fn set_velocity(notes: &[Note], selected: &[usize], velocity: u8) -> Vec<Note> {
    let mut out = notes.to_vec();
    for note in picked(&mut out, &valid(notes, selected)) {
        note.velocity = velocity.clamp(MIN_VELOCITY, MAX_VELOCITY);
    }
    out
}

/// Quantisiert die Anfänge der gewählten Noten, die Länge bleibt.
///
/// `strength` in Prozent (über 100 zählt als 100): 100 setzt den Anfang aufs Raster, 50 zieht
/// ihn halb dorthin, 0 ändert nichts. Bei ausgeschaltetem Raster bleibt alles gleich.
pub fn quantize(notes: &[Note], selected: &[usize], grid: Grid, strength: u8) -> Vec<Note> {
    let strength = i128::from(strength.min(100));
    let mut out = notes.to_vec();
    for note in picked(&mut out, &valid(notes, selected)) {
        let diff = i128::from(grid.snap(note.start).0) - i128::from(note.start.0);
        let start = i128::from(note.start.0) + diff * strength / 100;
        note.start = Tick(u64::try_from(start).unwrap_or(note.start.0));
    }
    sorted(out)
}

/// Welche Note liegt bei `tick` und `pitch`?
///
/// Der rechte Rand ist die letzte `edge_zone` Ticks der Note, höchstens die halbe Länge, damit
/// kurze Noten einen Körper behalten. Bei Überlappung gewinnt die später in der Liste.
pub fn hit_test(notes: &[Note], tick: Tick, pitch: u8, edge_zone: u64) -> Option<NoteHit> {
    let (index, note) = notes.iter().enumerate().rev().find(|(_, n)| {
        n.pitch == pitch && n.start <= tick && tick < n.start.saturating_add(n.length)
    })?;
    let zone = edge_zone.min(note.length.0 / 2);
    let edge_from = note
        .start
        .saturating_add(note.length)
        .0
        .saturating_sub(zone);
    let part = if zone > 0 && tick.0 >= edge_from {
        NotePart::RightEdge
    } else {
        NotePart::Body
    };
    Some(NoteHit { index, part })
}

/// Schneidet die Noten auf einen Clip der Länge `len`: Noten ab `len` fallen weg, längere
/// werden gekürzt. Nötig nur auf Wunsch, die Piano Roll lässt Noten über das Ende hinaus zu.
pub fn clamp_to_clip(notes: &[Note], len: Tick) -> Vec<Note> {
    notes
        .iter()
        .filter(|n| n.start < len)
        .map(|n| Note {
            length: n.length.min(len.saturating_sub(n.start)),
            ..*n
        })
        .collect()
}

/// Name der Tonhöhe mit Oktave nach der C4 Konvention: 60 ist "C4" (wissenschaftlich, 0 ist
/// "C-1"), schwarze Tasten mit Kreuz, zum Beispiel "C#4".
pub fn pitch_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let name = NAMES.get(usize::from(pitch % 12)).copied().unwrap_or("?");
    format!("{name}{}", i16::from(pitch / 12) - 1)
}

/// Ob die Taste auf der Klaviatur schwarz ist (Cis, Dis, Fis, Gis, Ais).
pub fn is_black_key(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 80,
        }
    }

    fn grid(snap: Snap) -> Grid {
        Grid {
            snap,
            meter: TimeSig::COMMON,
            phase: Tick::ZERO,
        }
    }

    #[test]
    fn transposing_never_moves_a_note_in_time() {
        let g = Grid {
            phase: Tick(100),
            ..grid(Snap::Div(16))
        };
        let notes = [n(0, 100, 60), n(333, 100, 64)];
        let out = move_notes(&notes, &[0, 1], 0, 1, g);
        assert_eq!(out, vec![n(0, 100, 61), n(333, 100, 65)]);
        assert_eq!(move_notes(&notes, &[1], 1, 0, g)[1].start, Tick(380));
    }

    #[test]
    fn a_clip_inside_a_bar_snaps_to_the_lines_of_the_song() {
        // Der Clip beginnt 100 Ticks nach einer Taktlinie: Sechzehntel liegen bei 140, 380, ...
        let g = Grid {
            phase: Tick(100),
            ..grid(Snap::Div(16))
        };
        assert_eq!(g.snap(Tick(150)), Tick(140));
        assert_eq!(g.snap(Tick(300)), Tick(380));
        assert_eq!(g.snap(Tick(10)), Tick::ZERO, "nie vor den Clip");
        assert_eq!(g.for_drag(true).snap(Tick(151)), Tick(151));
    }

    const SIXTEENTH: u64 = PPQ / 4;

    #[test]
    fn grid_step_and_min_length() {
        assert_eq!(grid(Snap::Div(16)).step(), Some(SIXTEENTH));
        assert_eq!(grid(Snap::Div(16)).min_length(), Tick(SIXTEENTH));
        assert_eq!(grid(Snap::Off).step(), None);
        assert_eq!(grid(Snap::Off).min_length(), Tick(1));
        assert_eq!(grid(Snap::Div(4)).snap(Tick(500)), Tick(PPQ));
        assert_eq!(grid(Snap::Off).snap(Tick(500)), Tick(500));
    }

    #[test]
    fn place_snaps_and_uses_grid_length_and_default_velocity() {
        let out = place_note(&[], Tick(250), 60, grid(Snap::Div(16)), None);
        assert_eq!(
            out,
            vec![Note {
                start: Tick(240),
                length: Tick(SIXTEENTH),
                pitch: 60,
                velocity: DEFAULT_VELOCITY,
            }]
        );
    }

    #[test]
    fn place_prefers_last_length_then_fallback_and_clamps_pitch() {
        let g = grid(Snap::Off);
        assert_eq!(place_note(&[], Tick(5), 200, g, None)[0].pitch, 127);
        assert_eq!(
            place_note(&[], Tick(5), 1, g, None)[0].length,
            FALLBACK_LENGTH
        );
        let out = place_note(&[], Tick(5), 1, g, Some(Tick(77)));
        assert_eq!(out[0].length, Tick(77));
    }

    #[test]
    fn place_keeps_the_list_sorted_and_ignores_duplicates() {
        let g = grid(Snap::Div(4));
        let notes = vec![n(0, 10, 60), n(PPQ * 2, 10, 60)];
        let out = place_note(&notes, Tick(PPQ), 64, g, None);
        let starts: Vec<u64> = out.iter().map(|x| x.start.0).collect();
        assert_eq!(starts, vec![0, PPQ, PPQ * 2]);
        assert_eq!(place_note(&notes, Tick(0), 60, g, None), notes);
    }

    #[test]
    fn move_snaps_the_earliest_note_and_keeps_distances() {
        let notes = vec![n(0, 100, 60), n(PPQ / 2, 100, 64)];
        let out = move_notes(&notes, &[0, 1], 1000, 2, grid(Snap::Div(4)));
        assert_eq!(out[0].start, Tick(PPQ));
        assert_eq!(out[1].start, Tick(PPQ + PPQ / 2));
        assert_eq!((out[0].pitch, out[1].pitch), (62, 66));
    }

    #[test]
    fn move_never_goes_before_zero_or_out_of_pitch_range() {
        let notes = vec![n(100, 50, 1), n(300, 50, 126)];
        let out = move_notes(&notes, &[0, 1], -5000, 10, grid(Snap::Off));
        assert_eq!(out[0].start, Tick(0));
        assert_eq!(out[1].start, Tick(200));
        assert_eq!((out[0].pitch, out[1].pitch), (2, 127));
        let out = move_notes(&notes, &[0, 1], 0, -10, grid(Snap::Off));
        assert_eq!((out[0].pitch, out[1].pitch), (0, 125));
    }

    #[test]
    fn move_resorts_and_skips_invalid_indices() {
        let notes = vec![n(0, 100, 60), n(100, 100, 60)];
        let out = move_notes(&notes, &[0, 9], 300, 0, grid(Snap::Off));
        assert_eq!(out, vec![n(100, 100, 60), n(300, 100, 60)]);
        assert_eq!(move_notes(&notes, &[], 300, 0, grid(Snap::Off)), notes);
    }

    #[test]
    fn group_resize_changes_every_selected_length_by_the_same_amount() {
        let notes = vec![n(0, 480, 60), n(0, 960, 64), n(960, 480, 67)];
        let g = grid(Snap::Div(8));
        // Anker 0 endet bei 480 und wird auf 960 gezogen: alle gewählten +480.
        let out = resize_selection(&notes, &[0, 1], 0, Tick(960), g);
        assert_eq!(out[0].length, Tick(960));
        assert_eq!(out[1].length, Tick(1440));
        assert_eq!(out[2], notes[2]);
        assert!(out.iter().zip(&notes).all(|(a, b)| a.start == b.start));
    }

    #[test]
    fn group_resize_keeps_each_note_at_least_one_grid_step() {
        let notes = vec![n(0, 480, 60), n(0, 960, 64)];
        let g = grid(Snap::Div(8));
        // Anker auf Anfang gezogen: Differenz -480 (der Anker bleibt bei der Mindestlänge).
        let out = resize_selection(&notes, &[0, 1], 0, Tick(0), g);
        assert_eq!(out[0].length, Tick(480));
        assert_eq!(out[1].length, Tick(960));
        // Kürzen um 480 lässt die lange Note bei 480.
        let out = resize_selection(&notes, &[0, 1], 1, Tick(480), g);
        assert_eq!(out[0].length, Tick(480));
        assert_eq!(out[1].length, Tick(480));
    }

    #[test]
    fn group_resize_without_the_anchor_in_the_selection_touches_only_the_anchor() {
        let notes = vec![n(0, 480, 60), n(0, 480, 64)];
        let out = resize_selection(&notes, &[1], 0, Tick(960), grid(Snap::Div(8)));
        assert_eq!(out[0].length, Tick(960));
        assert_eq!(out[1].length, Tick(480));
    }

    #[test]
    fn group_resize_with_one_note_equals_resize_note() {
        let notes = vec![n(0, 480, 60), n(960, 480, 64)];
        let g = grid(Snap::Div(16));
        for end in [0u64, 100, 700, 5000] {
            assert_eq!(
                resize_selection(&notes, &[1], 1, Tick(end), g),
                resize_note(&notes, 1, Tick(end), g)
            );
        }
    }

    #[test]
    fn resize_snaps_the_end_and_keeps_a_minimum() {
        let notes = vec![n(0, PPQ, 60)];
        let g = grid(Snap::Div(16));
        assert_eq!(
            resize_note(&notes, 0, Tick(PPQ * 2 + 10), g)[0].length,
            Tick(PPQ * 2)
        );
        assert_eq!(
            resize_note(&notes, 0, Tick(0), g)[0].length,
            Tick(SIXTEENTH)
        );
        let off = grid(Snap::Off);
        assert_eq!(resize_note(&notes, 0, Tick(0), off)[0].length, Tick(1));
        assert_eq!(resize_note(&notes, 5, Tick(9), off), notes);
    }

    #[test]
    fn delete_removes_only_the_selected_notes() {
        let notes = vec![n(0, 1, 60), n(1, 1, 61), n(2, 1, 62)];
        assert_eq!(delete_notes(&notes, &[0, 2, 7]), vec![n(1, 1, 61)]);
    }

    #[test]
    fn velocity_is_clamped_to_1_through_127() {
        let notes = vec![n(0, 1, 60), n(1, 1, 61)];
        let out = set_velocity(&notes, &[1], 255);
        assert_eq!((out[0].velocity, out[1].velocity), (80, 127));
        assert_eq!(set_velocity(&notes, &[0], 0)[0].velocity, 1);
    }

    #[test]
    fn quantize_by_strength_keeps_the_length() {
        let notes = vec![n(100, 33, 60)];
        let g = grid(Snap::Div(4));
        assert_eq!(quantize(&notes, &[0], g, 100)[0].start, Tick(0));
        assert_eq!(quantize(&notes, &[0], g, 50)[0].start, Tick(50));
        assert_eq!(quantize(&notes, &[0], g, 0), notes);
        assert_eq!(quantize(&notes, &[0], g, 100)[0].length, Tick(33));
        assert_eq!(quantize(&notes, &[0], grid(Snap::Off), 100), notes);
        let late = vec![n(PPQ - 100, 5, 60)];
        assert_eq!(quantize(&late, &[0], g, 100)[0].start, Tick(PPQ));
    }

    #[test]
    fn hit_test_finds_body_and_right_edge() {
        let notes = vec![n(100, 400, 60)];
        let body = hit_test(&notes, Tick(200), 60, 50).expect("body");
        assert_eq!((body.index, body.part), (0, NotePart::Body));
        let edge = hit_test(&notes, Tick(480), 60, 50).expect("edge");
        assert_eq!(edge.part, NotePart::RightEdge);
        assert!(hit_test(&notes, Tick(500), 60, 50).is_none());
        assert!(hit_test(&notes, Tick(99), 60, 50).is_none());
        assert!(hit_test(&notes, Tick(200), 61, 50).is_none());
    }

    #[test]
    fn hit_test_keeps_a_body_on_short_notes_and_prefers_later_notes() {
        let short = vec![n(0, 10, 60)];
        let hit = hit_test(&short, Tick(0), 60, 1000).expect("hit");
        assert_eq!(hit.part, NotePart::Body);
        let stacked = vec![n(0, 100, 60), n(50, 100, 60)];
        assert_eq!(
            hit_test(&stacked, Tick(60), 60, 0).map(|h| h.index),
            Some(1)
        );
    }

    #[test]
    fn clamp_to_clip_drops_and_shortens() {
        let notes = vec![n(0, 100, 60), n(90, 100, 61), n(120, 10, 62)];
        assert_eq!(
            clamp_to_clip(&notes, Tick(100)),
            vec![n(0, 100, 60), n(90, 10, 61)]
        );
    }

    #[test]
    fn pitch_names_follow_the_c4_convention() {
        assert_eq!(pitch_name(60), "C4");
        assert_eq!(pitch_name(61), "C#4");
        assert_eq!(pitch_name(69), "A4");
        assert_eq!(pitch_name(0), "C-1");
        assert_eq!(pitch_name(127), "G9");
    }

    #[test]
    fn black_keys_are_the_five_sharps_of_each_octave() {
        let black: Vec<u8> = (60..72).filter(|p| is_black_key(*p)).collect();
        assert_eq!(black, vec![61, 63, 66, 68, 70]);
        assert!(!is_black_key(0));
        assert!(is_black_key(127 - 1));
    }

    #[test]
    fn chord_sets_every_tone_at_the_snapped_start() {
        let out = place_chord(&[], Tick(250), 60, &[0, 4, 7], grid(Snap::Div(16)), None);
        let pitches: Vec<u8> = out.iter().map(|n| n.pitch).collect();
        assert_eq!(pitches, vec![60, 64, 67]);
        assert!(
            out.iter()
                .all(|n| n.start == Tick(240) && n.length == Tick(SIXTEENTH))
        );
        assert!(out.iter().all(|n| n.velocity == DEFAULT_VELOCITY));
    }

    #[test]
    fn chord_uses_the_last_length() {
        let out = place_chord(
            &[],
            Tick(0),
            60,
            &[0, 7],
            grid(Snap::Div(4)),
            Some(Tick(77)),
        );
        assert!(out.iter().all(|n| n.length == Tick(77)));
    }

    #[test]
    fn chord_drops_tones_above_127() {
        let out = place_chord(&[], Tick(0), 125, &[0, 4, 7], grid(Snap::Div(4)), None);
        let pitches: Vec<u8> = out.iter().map(|n| n.pitch).collect();
        assert_eq!(pitches, vec![125]);
        let out = place_chord(&[], Tick(0), 127, &[0, 12], grid(Snap::Div(4)), None);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn chord_does_not_double_existing_notes_and_keeps_order() {
        let existing = vec![n(0, 50, 64), n(480, 50, 40)];
        let out = place_chord(&existing, Tick(0), 60, &[0, 4, 7], grid(Snap::Div(4)), None);
        assert_eq!(
            out.iter()
                .filter(|n| n.start == Tick(0) && n.pitch == 64)
                .count(),
            1
        );
        assert!(out.contains(&n(0, 50, 64)));
        assert_eq!(out.len(), 4);
        assert!(
            out.windows(2)
                .all(|w| (w[0].start, w[0].pitch) <= (w[1].start, w[1].pitch))
        );
    }

    #[test]
    fn chord_without_intervals_changes_nothing() {
        let existing = vec![n(0, 50, 64)];
        let out = place_chord(&existing, Tick(0), 60, &[], grid(Snap::Div(4)), None);
        assert_eq!(out, existing);
    }

    #[test]
    fn alt_grid_is_off_and_keeps_the_meter() {
        let g = grid(Snap::Div(4));
        let free = g.for_drag(true);
        assert_eq!(free.snap, Snap::Off);
        assert_eq!(free.meter, g.meter);
        assert_eq!(free.step(), None);
        assert_eq!(free.min_length(), Tick(1));
        assert_eq!(g.for_drag(false), g);
    }

    #[test]
    fn alt_move_keeps_the_distance_between_notes_off_the_grid() {
        let notes = [n(100, 50, 60), n(700, 50, 62)];
        let out = move_notes(&notes, &[0, 1], 123, 0, grid(Snap::Div(4)).for_drag(true));
        assert_eq!(out[0].start, Tick(223));
        assert_eq!(out[1].start, Tick(823));
    }
}
