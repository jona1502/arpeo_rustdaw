//! Die eine Regel für Clips eines Comps (ADR 0038): sie werden nicht direkt bearbeitet.
//!
//! Verschieben, Kürzen, Teilen, Löschen, Blende, Gain, Name, Farbe und Dehnen eines
//! abgeleiteten Clips wäre beim nächsten Comp Schritt wieder verloren. Solche Edits werden
//! abgelehnt, mit dem Hinweis auf "Comp auflösen". Kopieren, Duplizieren und Einfügen gehen:
//! die Kopie ist ein normaler Clip.

use crate::timeline::edit::ReplaceClipEdit;
use crate::timeline::group::GroupClipEdit;

/// Der Hinweis, wenn ein Edit abgelehnt wird.
pub const BLOCKED: &str = "Der Clip gehört zu einem Comp. Zum Bearbeiten erst „Comp auflösen“ (Take Zeilen der Spur oder Rechtsklick auf den Clip)";

/// Ob der Edit einen abgeleiteten Clip ändert.
fn changes_comp(edit: &ReplaceClipEdit) -> bool {
    edit.before.as_ref().is_some_and(|before| {
        before.clip.comp_of.is_some()
            && (edit.after.as_ref() != Some(before) || edit.also.is_some())
    })
}

/// Neu angelegte Clips gehören zu keiner Gruppe.
fn unlink_new(edit: &mut ReplaceClipEdit) {
    let old = edit.before.as_ref().map(|b| b.clip.id);
    for placement in [edit.after.as_mut(), edit.also.as_mut()]
        .into_iter()
        .flatten()
    {
        if Some(placement.clip.id) != old {
            placement.clip.comp_of = None;
        }
    }
}

/// Prüft den Edit vor dem Anwenden. `false`: er ändert einen abgeleiteten Clip und gilt nicht.
/// Neu angelegte Clips (Kopien) verlieren die Gruppe.
#[must_use]
pub fn admit(edit: &mut ReplaceClipEdit) -> bool {
    if changes_comp(edit) {
        return false;
    }
    unlink_new(edit);
    true
}

/// Wie [`admit`] für mehrere Clips: betrifft einer ein Comp, gilt keiner.
#[must_use]
pub fn admit_group(edit: &mut GroupClipEdit) -> bool {
    if edit.edits.iter().any(changes_comp) {
        return false;
    }
    edit.edits.iter_mut().for_each(unlink_new);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::edit::{ClipEditKind, ClipPlacement};
    use rustdaw_model::{AssetId, Clip, ClipContent, ClipId, Fades, TakeGroupId, Tick, TrackId};

    fn placement(id: u32, start: u64, comp: Option<u32>) -> ClipPlacement {
        ClipPlacement {
            track: TrackId(0),
            index: 0,
            clip: Clip {
                id: ClipId(id),
                start: Tick(start),
                length: Tick(10),
                offset: Tick::ZERO,
                name: String::new(),
                color: None,
                content: ClipContent::Audio {
                    asset: AssetId(0),
                    gain_db: 0.0,
                    fades: Fades::NONE,
                    warp: None,
                },
                comp_of: comp.map(TakeGroupId),
            },
        }
    }

    fn edit(
        kind: ClipEditKind,
        before: Option<ClipPlacement>,
        after: Option<ClipPlacement>,
        also: Option<ClipPlacement>,
    ) -> ReplaceClipEdit {
        ReplaceClipEdit {
            kind,
            before,
            after,
            also,
        }
    }

    #[test]
    fn move_trim_delete_and_split_of_a_comp_clip_are_refused() {
        let derived = placement(1, 0, Some(5));
        for mut e in [
            edit(
                ClipEditKind::Move,
                Some(derived.clone()),
                Some(placement(1, 9, Some(5))),
                None,
            ),
            edit(ClipEditKind::Delete, Some(derived.clone()), None, None),
            edit(
                ClipEditKind::Resize,
                Some(derived.clone()),
                Some(placement(1, 3, Some(5))),
                None,
            ),
            edit(
                ClipEditKind::Split,
                Some(derived.clone()),
                Some(derived.clone()),
                Some(placement(2, 5, Some(5))),
            ),
        ] {
            assert!(!admit(&mut e), "{:?}", e.kind);
        }
    }

    #[test]
    fn a_copy_of_a_comp_clip_is_a_normal_clip() {
        for kind in [
            ClipEditKind::Copy,
            ClipEditKind::Duplicate,
            ClipEditKind::Paste,
        ] {
            let mut e = edit(kind, None, Some(placement(2, 20, Some(5))), None);
            assert!(admit(&mut e));
            assert_eq!(e.after.expect("Kopie").clip.comp_of, None);
        }
    }

    #[test]
    fn normal_clips_and_unchanged_comp_clips_pass() {
        let mut e = edit(
            ClipEditKind::Move,
            Some(placement(1, 0, None)),
            Some(placement(1, 9, None)),
            None,
        );
        assert!(admit(&mut e));
        let same = placement(1, 0, Some(5));
        let mut e = edit(ClipEditKind::Move, Some(same.clone()), Some(same), None);
        assert!(admit(&mut e));
    }

    #[test]
    fn one_comp_clip_refuses_the_whole_group_edit() {
        let normal = edit(
            ClipEditKind::Delete,
            Some(placement(1, 0, None)),
            None,
            None,
        );
        let derived = edit(
            ClipEditKind::Delete,
            Some(placement(2, 9, Some(5))),
            None,
            None,
        );
        let mut group = GroupClipEdit {
            kind: ClipEditKind::Delete,
            edits: vec![normal.clone(), derived],
        };
        assert!(!admit_group(&mut group));
        let mut group = GroupClipEdit {
            kind: ClipEditKind::Delete,
            edits: vec![normal],
        };
        assert!(admit_group(&mut group));
    }
}
