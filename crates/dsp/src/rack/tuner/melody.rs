//! Wahl der Zielnote aus dem Verlauf der Tonhoehe.
//!
//! Eine andere Note muss um einen Abstand naeher liegen und eine Weile gelten, ehe sie die
//! laufende abloest. Die Weile haengt vom Ausschlag ab, den die Note bisher hatte: was nicht weiter
//! geht als das Vibrato, muss laenger bleiben. So springt ein weites Vibrato nicht zur Nachbarnote,
//! ein neuer Ton wird trotzdem schnell genommen.

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: f32 = 0.002;
    const ALL: u16 = 0b1111_1111_1111;
    const PATIENCE: Patience = Patience {
        step: 0.03,
        sway: 0.1,
        most: 0.14,
    };

    /// Folgt einem Verlauf und liefert Zeit und Note jedes Wechsels.
    fn changes(secs: f32, notes: u16, pitch: impl Fn(f32) -> f32) -> Vec<(f32, i32)> {
        let mut melody = Melody::default();
        let mut out = Vec::new();
        for i in 0..(secs / HOP) as usize {
            let t = i as f32 * HOP;
            if melody.follow(pitch(t), notes, PATIENCE, HOP) {
                out.push((t, melody.note().unwrap_or(0)));
            }
        }
        out
    }

    #[test]
    fn vibrato_beyond_the_next_note_stays_on_its_own() {
        for depth in [0.3, 0.6, 0.8] {
            // Wie beim Singen setzt es erst nach dem Einsatz ein.
            let sway = |t: f32| (std::f32::consts::TAU * 5.5 * t).sin();
            let sung = |t: f32| 60.1 + depth * ((t - 0.15) / 0.2).clamp(0.0, 1.0) * sway(t);
            assert_eq!(changes(2.0, ALL, sung).len(), 1, "{depth}");
        }
    }

    #[test]
    fn a_new_tone_is_taken_quickly() {
        let all = changes(1.0, ALL, |t| if t < 0.5 { 60.0 } else { 62.0 });
        assert_eq!(all.len(), 2);
        assert!(all[1].1 == 62 && all[1].0 < 0.535, "{all:?}");
    }

    #[test]
    fn a_glide_does_not_stop_at_every_note() {
        let all = changes(1.0, ALL, |t| {
            60.0 + 7.0 * ((t - 0.4) / 0.06).clamp(0.0, 1.0)
        });
        assert!(
            all.len() <= 3 && all.last().is_some_and(|c| c.1 == 67),
            "{all:?}"
        );
    }

    #[test]
    fn a_tone_barely_nearer_to_another_note_wins_in_the_end() {
        let all = changes(1.0, ALL, |t| if t < 0.1 { 60.2 } else { 60.56 });
        assert!(
            all.last().is_some_and(|c| c.1 == 61 && c.0 < 0.3),
            "{all:?}"
        );
    }

    #[test]
    fn only_allowed_notes_are_chosen() {
        let all = changes(0.2, 1 << 0 | 1 << 7, |_| 63.4);
        assert_eq!(all, [(0.0, 60)]);
        assert!(changes(0.2, 0, |_| 63.4).is_empty());
    }
}
