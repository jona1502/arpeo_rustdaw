//! Send Fenster: Ziel, PRE/POST, Pegel, Panorama und Mute eines Sends.

use rustdaw_model::TrackId;

/// Ein mögliches Ziel eines Sends, meist ein Bus wie "Room Reverb".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendTarget {
    /// Spur, an die der Send geht.
    pub id: TrackId,
    /// Anzeigename in der Liste.
    pub name: String,
}

/// Titel des Fensters: "Lead Vocal · Send A". Der Buchstabe folgt dem Platz (0 ist A, 9 ist J),
/// darüber hinaus steht "?".
pub fn send_title(track_name: &str, send_index: usize) -> String {
    let _ = (track_name, send_index);
    String::new()
}

/// Index des Ziels in der Liste, `None` für einen freien Platz oder ein unbekanntes Ziel.
pub fn target_index(targets: &[SendTarget], target: Option<TrackId>) -> Option<usize> {
    let _ = (targets, target);
    Some(usize::MAX)
}

/// Spur zum Listenindex, `None` außerhalb der Liste.
pub fn target_at(targets: &[SendTarget], index: usize) -> Option<TrackId> {
    let _ = (targets, index);
    Some(TrackId(u32::MAX))
}

/// Segment der Wahl PRE/POST: 0 für PRE, 1 für POST.
pub fn pre_post_index(pre_fader: bool) -> usize {
    let _ = pre_fader;
    usize::MAX
}

/// Umkehrung von [`pre_post_index`]: nur Segment 0 ist vor dem Regler.
pub fn is_pre_fader(index: usize) -> bool {
    let _ = index;
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets() -> Vec<SendTarget> {
        vec![
            SendTarget {
                id: TrackId(7),
                name: "Room Reverb".into(),
            },
            SendTarget {
                id: TrackId(9),
                name: "Plate".into(),
            },
        ]
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn title_names_track_and_letter() {
        assert_eq!(send_title("Lead Vocal", 0), "Lead Vocal \u{b7} Send A");
        assert_eq!(send_title("Drums", 9), "Drums \u{b7} Send J");
        assert_eq!(send_title("Drums", 10), "Drums \u{b7} Send ?");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn target_maps_both_ways() {
        let t = targets();
        assert_eq!(target_index(&t, Some(TrackId(9))), Some(1));
        assert_eq!(target_at(&t, 0), Some(TrackId(7)));
        assert_eq!(target_at(&t, 1), Some(TrackId(9)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn unknown_or_free_target_has_no_index() {
        let t = targets();
        assert_eq!(target_index(&t, None), None);
        assert_eq!(target_index(&t, Some(TrackId(1))), None);
        assert_eq!(target_at(&t, 2), None);
        assert_eq!(target_at(&[], 0), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn pre_post_segments() {
        assert_eq!(pre_post_index(true), 0);
        assert_eq!(pre_post_index(false), 1);
        assert!(is_pre_fader(0));
        assert!(!is_pre_fader(1));
        assert!(!is_pre_fader(5));
    }
}
