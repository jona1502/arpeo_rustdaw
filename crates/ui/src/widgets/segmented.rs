//! Segmentwahl mit zwei oder mehr Feldern, etwa PRE und POST.

/// Wahl des Segments `index` bei `count` Segmenten und aktivem Segment `active`.
///
/// Liefert das neue aktive Segment, oder `None`, wenn es schon aktiv ist oder nicht
/// existiert.
pub fn select(active: usize, count: usize, index: usize) -> Option<usize> {
    (index < count && index != active).then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_other_segment() {
        assert_eq!(select(1, 2, 0), Some(0));
        assert_eq!(select(0, 3, 2), Some(2));
    }

    #[test]
    fn same_segment_is_no_change() {
        assert_eq!(select(1, 2, 1), None);
    }

    #[test]
    fn out_of_range_is_ignored() {
        assert_eq!(select(0, 2, 2), None);
        assert_eq!(select(0, 0, 0), None);
    }
}
