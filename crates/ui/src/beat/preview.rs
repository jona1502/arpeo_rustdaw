//! Vorschau im Pattern Block der Anordnung: wo die aktiven Steps liegen und wie sie gezeichnet
//! werden.

/// Wie die Steps eines Blocks erscheinen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkStyle {
    /// Einzelne Punkte, für lockere Muster wie Kick und Snare.
    Dots,
    /// Dichte Striche, sobald mehr als die Hälfte der Steps an ist, etwa bei Hi Hats.
    Ticks,
}

/// Lage der aktiven Steps im Block als Anteil der Blockbreite, jeweils die Mitte des Steps,
/// aufsteigend. Ohne Steps leer.
pub fn step_marks(steps: &[bool]) -> Vec<f32> {
    let len = steps.len() as f32;
    steps
        .iter()
        .enumerate()
        .filter(|(_, on)| **on)
        .map(|(i, _)| (i as f32 + 0.5) / len)
        .collect()
}

/// Zeichenart der Steps. Mehr als die Hälfte an ergibt Striche, sonst Punkte.
pub fn mark_style(steps: &[bool]) -> MarkStyle {
    let on = steps.iter().filter(|on| **on).count();
    if on * 2 > steps.len() {
        MarkStyle::Ticks
    } else {
        MarkStyle::Dots
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(on: &[usize], len: usize) -> Vec<bool> {
        (0..len).map(|i| on.contains(&i)).collect()
    }

    #[test]
    fn marks_sit_in_the_middle_of_active_steps() {
        assert_eq!(
            step_marks(&steps(&[0, 4, 15], 16)),
            vec![0.5 / 16.0, 4.5 / 16.0, 15.5 / 16.0]
        );
        assert!(step_marks(&[]).is_empty());
        assert!(step_marks(&steps(&[], 16)).is_empty());
    }

    #[test]
    fn dense_patterns_become_ticks() {
        assert_eq!(mark_style(&steps(&[0, 4, 8, 12], 16)), MarkStyle::Dots);
        assert_eq!(
            mark_style(&steps(&[0, 2, 4, 6, 8, 10, 12, 14], 16)),
            MarkStyle::Dots
        );
        let all: Vec<usize> = (0..16).collect();
        assert_eq!(mark_style(&steps(&all, 16)), MarkStyle::Ticks);
        assert_eq!(mark_style(&[]), MarkStyle::Dots);
    }
}
