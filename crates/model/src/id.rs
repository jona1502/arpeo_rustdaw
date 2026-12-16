//! Kennungen für Spuren und Parameter.

/// Kennung einer Spur.
///
/// Der Wert ist stabil über die Lebenszeit eines Projekts. Die Vergabe (wer zählt, ob Lücken
/// wiederverwendet werden) ist noch nicht festgelegt und kommt in einer späteren Änderung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrackId(pub u32);

/// Kennung eines Parameters.
///
/// Der Wert ist stabil über die Lebenszeit eines Projekts. Die Vergabe ist noch nicht
/// festgelegt und kommt in einer späteren Änderung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParamId(pub u32);

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_compare_and_order_by_value() {
        assert_eq!(TrackId(3), TrackId(3));
        assert_ne!(TrackId(3), TrackId(4));
        assert!(ParamId(1) < ParamId(2));
        assert_eq!(ParamId(7).max(ParamId(2)), ParamId(7));
    }

    #[test]
    fn ids_are_hashable_and_copy() {
        let mut set = HashSet::new();
        let id = TrackId(5);
        set.insert(id);
        set.insert(id); // id wurde kopiert, nicht verschoben
        assert_eq!(set.len(), 1);
        assert!(set.contains(&TrackId(5)));
    }
}
