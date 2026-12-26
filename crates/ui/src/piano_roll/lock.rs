//! Skalen Sperre der Piano Roll: neue, verschobene und transponierte Noten rasten auf die Skala
//! der Hervorhebung ein, Noten außerhalb lassen sich markieren und anpassen. Reine Logik ohne
//! gpui, die Rechnung steckt in `rustdaw_analysis::theory` (ADR 0034).

use rustdaw_analysis::theory::{PitchClass, Scale as TheoryScale, ScaleKind, SnapMode};
use rustdaw_model::Note;

use super::geometry::MAX_PITCH;
use super::notes::{Grid, move_with, valid};
use super::scale::{Scale, ScaleSetting};

/// Die Skala der Hervorhebung als Skala der Theorie.
pub fn theory_scale(setting: ScaleSetting) -> TheoryScale {
    let kind = match setting.scale {
        Scale::Chromatic => ScaleKind::Chromatic,
        Scale::Major => ScaleKind::Major,
        Scale::Minor => ScaleKind::NaturalMinor,
        Scale::Dorian => ScaleKind::Dorian,
        Scale::Mixolydian => ScaleKind::Mixolydian,
        Scale::PentatonicMajor => ScaleKind::MajorPentatonic,
        Scale::PentatonicMinor => ScaleKind::MinorPentatonic,
        Scale::Blues => ScaleKind::Blues,
    };
    TheoryScale::new(PitchClass::new(setting.root), kind)
}

/// Die Sperre, die wirkt: `Some` nur, wenn sie an ist und die Skala etwas ausschließt.
pub fn active(on: bool, setting: ScaleSetting) -> Option<ScaleSetting> {
    (on && setting.highlights()).then_some(setting)
}

/// Rastet die Tonhöhe auf die Skala ein, ohne Sperre bleibt sie.
pub fn snap_pitch(lock: Option<ScaleSetting>, pitch: u8, mode: SnapMode) -> u8 {
    lock.map_or(pitch, |s| theory_scale(s).snap(pitch, mode))
}

/// Rastet die Noten an `selected` auf die Skala ein, die übrigen bleiben. Der Rest der Note
/// bleibt, die Liste wird neu sortiert (Indizes der Auswahl danach über die Werte suchen).
pub fn snap_notes(
    notes: &[Note],
    selected: &[usize],
    setting: ScaleSetting,
    mode: SnapMode,
) -> Vec<Note> {
    let lock = active(true, setting);
    let idx = valid(notes, selected);
    let mut out: Vec<Note> = notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            if idx.binary_search(&i).is_ok() {
                Note {
                    pitch: snap_pitch(lock, n.pitch, mode),
                    ..*n
                }
            } else {
                *n
            }
        })
        .collect();
    super::notes::sort_notes(&mut out);
    out
}

/// Indizes der Noten außerhalb der Skala, leer bei chromatischer Skala.
pub fn out_of_scale(notes: &[Note], setting: ScaleSetting) -> Vec<usize> {
    if !setting.highlights() {
        return Vec::new();
    }
    notes
        .iter()
        .enumerate()
        .filter(|(_, n)| !setting.in_scale(n.pitch))
        .map(|(i, _)| i)
        .collect()
}

/// In welche Richtung eine um `delta_pitch` verschobene Note auf die Skala rastet.
fn snap_mode(delta_pitch: i32) -> SnapMode {
    match delta_pitch {
        d if d > 0 => SnapMode::Up,
        d if d < 0 => SnapMode::Down,
        _ => SnapMode::Nearest,
    }
}

/// Wie [`super::notes::move_notes`], die verschobenen Noten rasten auf die Skala. Beim Ziehen
/// gilt die nächste Skalennote.
pub fn move_notes_locked(
    notes: &[Note],
    selected: &[usize],
    delta_tick: i64,
    delta_pitch: i32,
    grid: Grid,
    lock: Option<ScaleSetting>,
) -> Vec<Note> {
    let mode = snap_mode(delta_pitch);
    move_with(notes, selected, delta_tick, delta_pitch, grid, |p| {
        snap_pitch(lock, p, mode)
    })
}

/// Tonhöhe, die eine Note `pitch` der Gruppe `group` bei [`move_notes_locked`] bekommt.
pub fn moved_pitch(group: &[Note], pitch: u8, delta_pitch: i32, lock: Option<ScaleSetting>) -> u8 {
    let low = group.iter().map(|n| n.pitch).min().unwrap_or(pitch);
    let high = group.iter().map(|n| n.pitch).max().unwrap_or(pitch);
    let delta = delta_pitch.clamp(-i32::from(low), i32::from(MAX_PITCH.saturating_sub(high)));
    let moved = (i32::from(pitch) + delta).clamp(0, i32::from(MAX_PITCH));
    snap_pitch(
        lock,
        u8::try_from(moved).unwrap_or(pitch),
        snap_mode(delta_pitch),
    )
    .min(MAX_PITCH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::Snap;
    use rustdaw_model::{Tick, TimeSig};

    #[test]
    fn the_heard_pitch_is_the_one_the_note_gets() {
        let group = [n(0, 60), n(0, 120)];
        for lock in [None, Some(c_major())] {
            for delta in [-70, -3, 0, 1, 2, 30] {
                let moved = move_notes_locked(&group, &[0, 1], 0, delta, grid(), lock);
                let mut heard: Vec<u8> = group
                    .iter()
                    .map(|note| moved_pitch(&group, note.pitch, delta, lock))
                    .collect();
                heard.sort_unstable();
                let real: Vec<u8> = moved.iter().map(|note| note.pitch).collect();
                assert_eq!(heard, real, "{delta} {lock:?}");
            }
        }
    }

    fn n(start: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(100),
            pitch,
            velocity: 90,
        }
    }

    fn c_major() -> ScaleSetting {
        ScaleSetting {
            root: 0,
            scale: Scale::Major,
        }
    }

    fn grid() -> Grid {
        Grid {
            snap: Snap::Off,
            meter: TimeSig::COMMON,
            phase: Tick::ZERO,
        }
    }

    #[test]
    fn the_local_scales_match_the_theory_intervals() {
        for scale in Scale::ALL {
            for root in 0..12 {
                let setting = ScaleSetting { root, scale };
                let t = theory_scale(setting);
                for pitch in 0..=127u8 {
                    assert_eq!(
                        t.contains(pitch),
                        setting.in_scale(pitch),
                        "{scale:?} root {root} pitch {pitch}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_lock_acts_only_when_on_and_the_scale_is_not_chromatic() {
        assert_eq!(active(true, c_major()), Some(c_major()));
        assert_eq!(active(false, c_major()), None);
        assert_eq!(active(true, ScaleSetting::default()), None);
    }

    #[test]
    fn snapping_a_pitch_uses_the_mode_and_ignores_a_missing_lock() {
        let lock = Some(c_major());
        assert_eq!(snap_pitch(lock, 64, SnapMode::Nearest), 64);
        // Cis liegt zwischen C und D: gleich weit, es gewinnt unten.
        assert_eq!(snap_pitch(lock, 61, SnapMode::Nearest), 60);
        assert_eq!(snap_pitch(lock, 61, SnapMode::Up), 62);
        assert_eq!(snap_pitch(lock, 61, SnapMode::Down), 60);
        assert_eq!(snap_pitch(None, 61, SnapMode::Nearest), 61);
    }

    #[test]
    fn snapping_notes_changes_only_the_chosen_and_sorts() {
        let notes = vec![n(0, 61), n(0, 63), n(100, 66)];
        // Nur Note 0 und 2 gewählt: Cis 61 -> 60, Fis 66 -> 65, Dis 63 bleibt.
        let out = snap_notes(&notes, &[0, 2], c_major(), SnapMode::Nearest);
        assert_eq!(out, vec![n(0, 60), n(0, 63), n(100, 65)]);
        // Ungültige Indizes tun nichts.
        assert_eq!(
            snap_notes(&notes, &[9], c_major(), SnapMode::Nearest),
            notes
        );
        // Chromatisch ändert nichts.
        assert_eq!(
            snap_notes(
                &notes,
                &[0, 1, 2],
                ScaleSetting::default(),
                SnapMode::Nearest
            ),
            notes
        );
    }

    #[test]
    fn snapped_notes_stay_sorted_when_two_notes_swap_places() {
        let notes = vec![n(0, 61), n(0, 62)];
        let out = snap_notes(&notes, &[0, 1], c_major(), SnapMode::Up);
        assert_eq!(out, vec![n(0, 62), n(0, 62)]);
    }

    #[test]
    fn out_of_scale_lists_the_notes_to_mark() {
        let notes = vec![n(0, 60), n(0, 61), n(0, 66), n(0, 67)];
        assert_eq!(out_of_scale(&notes, c_major()), vec![1, 2]);
        assert!(out_of_scale(&notes, ScaleSetting::default()).is_empty());
    }

    #[test]
    fn moving_with_the_lock_snaps_every_moved_note_and_leaves_the_rest() {
        let notes = vec![n(0, 60), n(0, 64), n(0, 67), n(200, 61)];
        // Das Dreiklang C E G einen Halbton hoch: 61 -> 62, 65, 68 -> 69, die Note bei 200 bleibt.
        let out = move_notes_locked(&notes, &[0, 1, 2], 0, 1, grid(), Some(c_major()));
        assert_eq!(out, vec![n(0, 62), n(0, 65), n(0, 69), n(200, 61)]);
        // Ohne Sperre wie bisher.
        let free = move_notes_locked(&notes, &[0, 1, 2], 0, 1, grid(), None);
        assert_eq!(free, vec![n(0, 61), n(0, 65), n(0, 68), n(200, 61)]);
    }

    #[test]
    fn moving_down_with_the_lock_snaps_down_and_zero_keeps_the_pitch() {
        let notes = vec![n(0, 62)];
        let out = move_notes_locked(&notes, &[0], 0, -1, grid(), Some(c_major()));
        assert_eq!(out, vec![n(0, 60)]);
        let still = move_notes_locked(&notes, &[0], 500, 0, grid(), Some(c_major()));
        assert_eq!(still, vec![n(500, 62)]);
    }

    #[test]
    fn locked_moves_stay_inside_the_midi_range() {
        let notes = vec![n(0, 127)];
        let out = move_notes_locked(&notes, &[0], 0, 40, grid(), Some(c_major()));
        assert_eq!(out.first().map(|x| x.pitch), Some(127));
        let low = vec![n(0, 0)];
        let out = move_notes_locked(&low, &[0], 0, -40, grid(), Some(c_major()));
        assert_eq!(out.first().map(|x| x.pitch), Some(0));
    }
}
