//! Lage der Step Pads im Editor: feste Kantenlänge, Abstand und eine zusätzliche Lücke an jedem
//! Schlag, damit sich die Steps in Vierergruppen lesen lassen.

/// Breite eines Step Pads.
pub const PAD_W: f32 = 32.0;
/// Höhe eines Step Pads.
pub const PAD_H: f32 = 24.0;
/// Abstand zwischen zwei Pads.
pub const PAD_GAP: f32 = 8.0;
/// Zusätzliche Lücke vor dem ersten Pad jeder Gruppe außer der ersten.
pub const GROUP_GAP: f32 = 10.0;
/// Steps pro Schlag bei Sechzehnteln, die Größe einer Gruppe.
pub const STEPS_PER_BEAT: usize = 4;

/// Nummer der Gruppe, zu der `step` gehört. Eine Gruppengröße 0 bildet keine Gruppen.
pub fn group_of(_step: usize, _group: usize) -> usize {
    0
}

/// Ob `step` eine neue Gruppe beginnt. Der erste Step beginnt nie eine neue Gruppe, er steht
/// ohnehin am Anfang.
pub fn starts_group(_step: usize, _group: usize) -> bool {
    false
}

/// Linke Kante des Pads `step`.
pub fn pad_x(_step: usize, _group: usize) -> f32 {
    0.0
}

/// Breite aller `count` Pads samt Lücken, 0 ohne Pads.
pub fn pads_width(_count: usize, _group: usize) -> f32 {
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn steps_fall_into_groups_of_a_beat() {
        assert_eq!(group_of(0, 4), 0);
        assert_eq!(group_of(3, 4), 0);
        assert_eq!(group_of(4, 4), 1);
        assert_eq!(group_of(15, 4), 3);
        assert_eq!(group_of(9, 0), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_the_first_step_of_a_later_group_starts_one() {
        let starts: Vec<usize> = (0..16).filter(|&s| starts_group(s, 4)).collect();
        assert_eq!(starts, vec![4, 8, 12]);
        assert!((0..16).all(|s| !starts_group(s, 0)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn pads_leave_a_gap_at_each_beat() {
        assert_eq!(pad_x(0, 4), 0.0);
        assert_eq!(pad_x(3, 4), 3.0 * (PAD_W + PAD_GAP));
        assert_eq!(pad_x(4, 4), 4.0 * (PAD_W + PAD_GAP) + GROUP_GAP);
        assert_eq!(pad_x(13, 4), 13.0 * (PAD_W + PAD_GAP) + 3.0 * GROUP_GAP);
        assert_eq!(pad_x(5, 0), 5.0 * (PAD_W + PAD_GAP));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn width_ends_at_the_last_pad() {
        assert_eq!(pads_width(0, 4), 0.0);
        assert_eq!(pads_width(1, 4), PAD_W);
        assert_eq!(pads_width(16, 4), pad_x(15, 4) + PAD_W);
    }
}
