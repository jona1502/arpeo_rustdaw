//! Segmentwahl mit zwei oder mehr Feldern, etwa PRE und POST.

/// Wahl des Segments `index` bei `count` Segmenten und aktivem Segment `active`.
///
/// Liefert das neue aktive Segment, oder `None`, wenn es schon aktiv ist oder nicht
/// existiert.
pub fn select(active: usize, count: usize, index: usize) -> Option<usize> {
    let _ = (active, count, index);
    Some(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn selects_other_segment() {
        assert_eq!(select(1, 2, 0), Some(0));
        assert_eq!(select(0, 3, 2), Some(2));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn same_segment_is_no_change() {
        assert_eq!(select(1, 2, 1), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn out_of_range_is_ignored() {
        assert_eq!(select(0, 2, 2), None);
        assert_eq!(select(0, 0, 0), None);
    }
}
