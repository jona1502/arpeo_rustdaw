//! Kennungen für Spuren und Parameter.

use serde::{Deserialize, Serialize};

/// Kennung einer Spur.
///
/// Der Wert ist stabil über die Lebenszeit eines Projekts. Im Projekt vergibt
/// `Project::next_track_id` die Kennungen, ob Lücken wiederverwendet werden, ist nicht
/// festgelegt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TrackId(pub u32);

/// Kennung eines Parameters.
///
/// Der Wert ist stabil über die Lebenszeit eines Projekts. Die Vergabe ist noch nicht
/// festgelegt und kommt in einer späteren Änderung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ParamId(pub u32);

/// Kennung eines Clips.
///
/// Der Wert ist stabil über die Lebenszeit eines Projekts und im ganzen Projekt eindeutig, nicht
/// nur pro Spur. `Project::next_clip_id` vergibt sie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ClipId(pub u32);

/// Kennung einer Audio Datei im Projekt (ein Eintrag im späteren Datei Pool).
///
/// Der Wert ist stabil über die Lebenszeit eines Projekts. Wie Dateien registriert und
/// geladen werden, ist nicht Teil des Datenmodells der Song Seite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AssetId(pub u32);

/// Kennung eines Abschnitts (Strophe, Refrain, Bridge) im Song.
///
/// Der Wert ist stabil über die Lebenszeit eines Projekts. `Project::next_section_id`
/// vergibt sie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SectionId(pub u32);

/// Kennung eines Markers, im Projekt eindeutig ([`crate::Markers::add`] vergibt sie).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MarkerId(pub u32);

/// Kennung eines Takes, im Projekt eindeutig (`Project::next_take_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TakeId(pub u32);

/// Kennung einer Take Gruppe, im Projekt eindeutig (`Project::next_take_group_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TakeGroupId(pub u32);

/// Kennung eines Akkords, im Projekt eindeutig (`Project::next_chord_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChordId(pub u32);

/// Kennung eines Scratch Pads, im Projekt eindeutig (`Project::next_pad_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PadId(pub u32);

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

    #[test]
    fn song_ids_compare_hash_and_order_by_value() {
        assert_eq!(ClipId(1), ClipId(1));
        assert_ne!(AssetId(1), AssetId(2));
        assert!(SectionId(1) < SectionId(2));
        let set: HashSet<_> = [ClipId(4), ClipId(4), ClipId(5)].into_iter().collect();
        assert_eq!(set.len(), 2);
    }
}
