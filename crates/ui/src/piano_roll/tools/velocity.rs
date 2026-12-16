//! Velocity Werkzeuge: skalieren, fest setzen, Rampe (Crescendo, Decrescendo, Linie ziehen).

use rustdaw_model::{Note, Tick};

use super::Edited;

/// Ein Punkt einer Velocity Linie: Tick und Velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RampPoint {
    /// Zeit, relativ zum Clipanfang.
    pub tick: f64,
    /// Velocity, darf zwischen den Werten 1 und 127 liegen, außerhalb wird geklemmt.
    pub velocity: f64,
}

/// Multipliziert die Velocity der Noten an `targets` mit `percent` Prozent, gerundet und auf
/// 1 bis 127 geklemmt. 100 ändert nichts.
pub fn scale_velocity(
    notes: &[Note],
    targets: &[usize],
    selected: &[usize],
    percent: u16,
) -> Edited {
    let _ = (notes, targets, selected, percent);
    todo!("implemented in next commit")
}

/// Setzt die Velocity der Noten an `targets` auf `velocity`, geklemmt auf 1 bis 127.
pub fn fix_velocity(notes: &[Note], targets: &[usize], selected: &[usize], velocity: u8) -> Edited {
    let _ = (notes, targets, selected, velocity);
    todo!("implemented in next commit")
}

/// Legt eine Linie von `a` nach `b` über die Noten an `targets`: jede Note bekommt die Velocity
/// der Linie an ihrem Anfang. Liegt ein Anfang vor oder hinter der Linie, gilt der nächste
/// Endpunkt. Haben `a` und `b` denselben Tick, gilt die Velocity von `b`.
pub fn ramp_velocity(
    notes: &[Note],
    targets: &[usize],
    selected: &[usize],
    a: RampPoint,
    b: RampPoint,
) -> Edited {
    let _ = (notes, targets, selected, a, b);
    todo!("implemented in next commit")
}

/// Die Indizes der Noten, deren Anfang zwischen den Ticks `a` und `b` liegt (in beliebiger
/// Reihenfolge der Grenzen, beide eingeschlossen).
pub fn notes_between(notes: &[Note], a: f64, b: f64) -> Vec<usize> {
    let _ = (notes, a, b);
    todo!("implemented in next commit")
}

/// Rampe über die Auswahl von der Velocity `from` am ersten Anfang bis `to` am letzten
/// Anfang (Crescendo wenn `to > from`, sonst Decrescendo). Ohne zwei verschiedene Anfänge
/// bekommen alle Noten `to`. Weniger als eine gültige Note ändert nichts.
pub fn ramp_over(
    notes: &[Note],
    targets: &[usize],
    selected: &[usize],
    from: u8,
    to: u8,
) -> Edited {
    let _ = (notes, targets, selected, from, to);
    todo!("implemented in next commit")
}

/// Kleinster und größter Anfang der Noten an `targets`, `None` ohne gültige Note.
pub fn span_of(notes: &[Note], targets: &[usize]) -> Option<(Tick, Tick)> {
    let _ = (notes, targets);
    todo!("implemented in next commit")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(start: u64, velocity: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(100),
            pitch: 60,
            velocity,
        }
    }

    fn vel(e: &Edited) -> Vec<u8> {
        e.notes.iter().map(|x| x.velocity).collect()
    }

    fn pt(tick: f64, velocity: f64) -> RampPoint {
        RampPoint { tick, velocity }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn scaling_multiplies_rounds_and_clamps() {
        let notes = vec![n(0, 100), n(100, 50), n(200, 1), n(300, 80)];
        let out = scale_velocity(&notes, &[0, 1, 2], &[1], 150);
        assert_eq!(vel(&out), vec![127, 75, 2, 80]);
        assert_eq!(out.selected, vec![1]);
        let out = scale_velocity(&notes, &[0, 1, 2, 3], &[], 1);
        assert_eq!(vel(&out), vec![1, 1, 1, 1]);
        let out = scale_velocity(&notes, &[0, 1, 2, 3], &[], 100);
        assert_eq!(out.notes, notes);
        let out = scale_velocity(&notes, &[0], &[], u16::MAX);
        assert_eq!(out.notes[0].velocity, 127);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn fixing_sets_the_value_and_never_zero() {
        let notes = vec![n(0, 100), n(100, 50)];
        let out = fix_velocity(&notes, &[1], &[], 90);
        assert_eq!(vel(&out), vec![100, 90]);
        assert_eq!(vel(&fix_velocity(&notes, &[0, 1], &[], 0)), vec![1, 1]);
        assert_eq!(
            vel(&fix_velocity(&notes, &[0, 1], &[], 200)),
            vec![127, 127]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_ramp_interpolates_by_start_tick() {
        let notes = vec![n(0, 10), n(500, 10), n(1000, 10), n(1500, 10)];
        let out = ramp_velocity(&notes, &[0, 1, 2], &[], pt(0.0, 20.0), pt(1000.0, 120.0));
        assert_eq!(vel(&out), vec![20, 70, 120, 10]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_ramp_can_run_downwards_and_backwards() {
        let notes = vec![n(0, 10), n(500, 10), n(1000, 10)];
        let down = ramp_velocity(&notes, &[0, 1, 2], &[], pt(0.0, 100.0), pt(1000.0, 20.0));
        assert_eq!(vel(&down), vec![100, 60, 20]);
        // Von rechts nach links gezogen ist dieselbe Linie.
        let back = ramp_velocity(&notes, &[0, 1, 2], &[], pt(1000.0, 20.0), pt(0.0, 100.0));
        assert_eq!(vel(&back), vec![100, 60, 20]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_ramp_clamps_and_holds_outside_the_line() {
        let notes = vec![n(0, 10), n(500, 10), n(2000, 10)];
        let out = ramp_velocity(&notes, &[0, 1, 2], &[], pt(500.0, 0.0), pt(1000.0, 300.0));
        assert_eq!(vel(&out), vec![1, 1, 127]);
        // Gleicher Tick: die Endvelocity gilt.
        let out = ramp_velocity(&notes, &[1], &[], pt(500.0, 30.0), pt(500.0, 90.0));
        assert_eq!(out.notes[1].velocity, 90);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn notes_between_includes_both_borders_in_any_order() {
        let notes = vec![n(0, 10), n(500, 10), n(1000, 10), n(1500, 10)];
        assert_eq!(notes_between(&notes, 500.0, 1000.0), vec![1, 2]);
        assert_eq!(notes_between(&notes, 1000.0, 500.0), vec![1, 2]);
        assert_eq!(notes_between(&notes, 600.0, 900.0), Vec::<usize>::new());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn crescendo_and_decrescendo_run_over_the_selection() {
        let notes = vec![n(0, 80), n(480, 80), n(960, 80), n(5000, 80)];
        let up = ramp_over(&notes, &[0, 1, 2], &[0, 1, 2], 40, 120);
        assert_eq!(vel(&up), vec![40, 80, 120, 80]);
        let down = ramp_over(&notes, &[0, 1, 2], &[], 120, 40);
        assert_eq!(vel(&down), vec![120, 80, 40, 80]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_ramp_over_one_start_sets_the_end_value() {
        let second = Note {
            pitch: 62,
            ..n(0, 80)
        };
        let notes = vec![n(0, 80), second];
        let out = ramp_over(&notes, &[0, 1], &[], 30, 100);
        assert!(out.notes.iter().all(|x| x.velocity == 100));
        assert_eq!(ramp_over(&notes, &[], &[], 30, 100).notes, notes);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_span_is_the_first_and_last_start() {
        let notes = vec![n(100, 80), n(900, 80), n(400, 80)];
        assert_eq!(span_of(&notes, &[0, 1, 2]), Some((Tick(100), Tick(900))));
        assert_eq!(span_of(&notes, &[2]), Some((Tick(400), Tick(400))));
        assert_eq!(span_of(&notes, &[9]), None);
    }
}
