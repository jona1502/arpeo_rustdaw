//! Effekte per Drag and Drop auf Spuren, Kanalzüge, den Master und Insert Plätze.
//!
//! Hier steht nur die Logik ohne gpui: was gezogen wird, wohin es fällt und welche Insert
//! Ereignisse daraus werden. Die Ereignisse laufen danach durch die vorhandenen Insert Edits
//! und damit durch das Undo.

use gpui::{
    App, Context, Hsla, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rustdaw_model::{Project, Slot, TrackId};

use crate::design::{CHIP_RADIUS, FONT_CHIP};
use crate::mixer::InsertChoice;
use crate::mixer::view::MixerEvent;
use crate::popup::effect_logic::InsertOwner;
#[cfg(test)]
use crate::song::inserts::EFFECTS;
use crate::song::plugin_choice::{choice, fits};
use crate::theme::Theme;
use crate::widgets::floating::Floating;

/// Wem ein gezogener Insert Platz gehört.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxOwner {
    /// Eine Spur.
    Track(TrackId),
    /// Der Master.
    Master,
}

impl From<FxOwner> for InsertOwner {
    fn from(owner: FxOwner) -> Self {
        match owner {
            FxOwner::Track(track) => Self::Track(track),
            FxOwner::Master => Self::Master,
        }
    }
}

/// Woher der gezogene Effekt kommt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxSource {
    /// Ein Effekt oder Plugin aus dem Browser, Index in [`crate::song::plugin_choice`].
    Kind(usize),
    /// Ein belegter Insert Platz.
    Slot {
        /// Wem der Platz gehört.
        owner: FxOwner,
        /// Platz, 0 bis 9.
        slot: usize,
    },
}

/// Nutzlast des Ziehens eines Effekts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FxDrag {
    /// Woher der Effekt kommt.
    pub source: FxSource,
    /// Beschriftung der Vorschau am Zeiger.
    pub label: String,
}

/// Wohin ein Effekt fallen kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxTarget {
    /// Kopf oder Kanalzug einer Spur: der erste freie Platz.
    Track(TrackId),
    /// Ein bestimmter Platz einer Spur.
    Slot(TrackId, usize),
    /// Der Master: der erste freie Platz.
    Master,
    /// Ein bestimmter Platz des Masters.
    MasterSlot(usize),
}

/// Der erste freie Platz, `None` wenn alle belegt sind.
pub fn first_free_slot(slots: &[Slot]) -> Option<usize> {
    slots.iter().position(|s| matches!(s, Slot::Empty))
}

/// Der belegte Platz `slot` von `owner`, `None` bei leerem Platz.
pub fn slot_of(project: &Project, owner: FxOwner, slot: usize) -> Option<&Slot> {
    let slots = match owner {
        FxOwner::Track(t) => &project.track(t)?.inserts,
        FxOwner::Master => &project.master_inserts,
    };
    slots.get(slot).filter(|s| !matches!(s, Slot::Empty))
}

/// Was der Drop einsetzt und wie der Platz danach aussieht. `None` bei leerem Platz.
fn dropped(project: &Project, source: FxSource) -> Option<(InsertChoice, Slot)> {
    if let FxSource::Slot { owner, slot } = source {
        let from = slot_of(project, owner, slot)?;
        // Als Ganzes, samt Bypass. Einen unbekannten Namen kann niemand spielen.
        let known = from.external().is_some() || effect_index(project, source).is_some();
        return known.then(|| (InsertChoice::Copy(owner, slot), from.clone()));
    }
    let index = effect_index(project, source)?;
    Some((InsertChoice::Effect(index), choice(index)?.slot()))
}

/// Der Effekt hinter `source` als Index in [`crate::song::plugin_choice`], `None` bei leerem Platz
/// und bei einem Platz mit Plugin.
pub fn effect_index(project: &Project, source: FxSource) -> Option<usize> {
    match source {
        FxSource::Kind(i) => choice(i).map(|_| i),
        FxSource::Slot { owner, slot } => {
            let Slot::Plugin {
                name,
                external: None,
                ..
            } = slot_of(project, owner, slot)?
            else {
                return None;
            };
            crate::song::inserts::EFFECTS
                .iter()
                .position(|e| e.short == name)
        }
    }
}

/// Die Insert Ereignisse für einen Drop, in der Reihenfolge ihrer Anwendung. Leer, wenn nichts
/// zu tun ist.
///
/// Ein Effekt aus dem Browser und ein Platz einer anderen Spur werden kopiert, mit `ctrl`
/// wandert der Platz stattdessen in einem Schritt, samt Automation. Ein belegter Zielplatz oder ein
/// Ziel ohne Platz nimmt den ersten freien. Mit `ctrl` innerhalb einer Spur auf einen Platz
/// ordnet der Drop um, auf den Kopf der Spur selbst tut er nichts. Ein Instrument geht nur auf
/// eine MIDI Spur.
pub fn plan_drop(
    project: &Project,
    drag: &FxDrag,
    target: FxTarget,
    ctrl: bool,
) -> Vec<MixerEvent> {
    let Some((choice, new)) = dropped(project, drag.source) else {
        return Vec::new();
    };
    let same_owner = match (drag.source, target) {
        (
            FxSource::Slot {
                owner: FxOwner::Track(a),
                ..
            },
            FxTarget::Track(b) | FxTarget::Slot(b, _),
        ) => a == b,
        (
            FxSource::Slot {
                owner: FxOwner::Master,
                ..
            },
            FxTarget::Master | FxTarget::MasterSlot(_),
        ) => true,
        _ => false,
    };
    if ctrl && same_owner {
        return match (drag.source, target) {
            (
                FxSource::Slot {
                    owner: owner @ FxOwner::Track(_),
                    slot: from,
                },
                FxTarget::Slot(_, to),
            ) if from != to => vec![MixerEvent::MoveInsert { owner, from, to }],
            _ => Vec::new(),
        };
    }
    let (slots, wanted, owner) = match target {
        FxTarget::Track(t) => (project.track(t).map(|t| &t.inserts), None, Some(t)),
        FxTarget::Slot(t, s) => (project.track(t).map(|t| &t.inserts), Some(s), Some(t)),
        FxTarget::Master => (Some(&project.master_inserts), None, None),
        FxTarget::MasterSlot(s) => (Some(&project.master_inserts), Some(s), None),
    };
    let Some(slots) = slots else {
        return Vec::new();
    };
    let suits = match owner {
        Some(t) => project.track(t).is_some_and(|t| fits(t, &new)),
        None => !new.external().is_some_and(|p| p.instrument),
    };
    if !suits {
        return Vec::new();
    }
    let slot = match wanted {
        Some(s) if matches!(slots.get(s), Some(Slot::Empty)) => s,
        _ => match first_free_slot(slots) {
            Some(s) => s,
            None => return Vec::new(),
        },
    };
    if let (
        true,
        FxSource::Slot {
            owner: old,
            slot: at,
        },
    ) = (ctrl, drag.source)
    {
        return vec![MixerEvent::MoveEffect {
            from: (old, at),
            to: (owner.map_or(FxOwner::Master, FxOwner::Track), slot),
        }];
    }
    vec![match owner {
        Some(track) => MixerEvent::Insert {
            track,
            slot,
            choice,
        },
        None => MixerEvent::MasterInsert { slot, choice },
    }]
}

/// Vorschau unter dem Zeiger beim Ziehen eines Effekts.
pub struct FxPreview {
    label: SharedString,
    theme: Theme,
}

impl Render for FxPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .px(px(10.0))
            .py(px(4.0))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.accent))
            .bg(Hsla::from(t.panel))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(self.label.clone())
    }
}

/// Macht das Element zur Quelle eines Effekts.
pub fn drag_source<E: StatefulInteractiveElement>(el: E, drag: FxDrag, theme: Theme) -> E {
    el.drag_image(drag, move |drag| FxPreview {
        label: SharedString::from(drag.label.clone()),
        theme,
    })
}

/// Macht das Element zum Ziel für Effekte: es hebt sich beim Darüberziehen ab, `on_drop` bekommt
/// die Nutzlast und ob Strg beim Loslassen gedrückt war.
pub fn drop_zone<E: InteractiveElement>(
    el: E,
    theme: &Theme,
    on_drop: impl Fn(&FxDrag, bool, &mut Window, &mut App) + 'static,
) -> E {
    let hot = Hsla::from(theme.accent).opacity(0.3);
    el.drag_over::<FxDrag>(move |s, _, _, _| s.bg(hot))
        .on_drop(move |drag: &FxDrag, window, cx| {
            let ctrl = window.modifiers().control;
            on_drop(drag, ctrl, window, cx);
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::wiring::MixerEdit;
    use crate::plugin_settings::EntryKind;
    use crate::song::plugin_choice::{self, tests::entry};
    use rustdaw_model::{Rgb, Track, TrackKind};

    fn plugin(name: &str) -> Slot {
        Slot::Plugin {
            name: name.to_string(),
            bypass: false,
            external: None,
        }
    }

    fn project() -> Project {
        Project::new("T")
    }

    fn two_tracks() -> (Project, TrackId, TrackId) {
        let mut p = project();
        let mut ids = Vec::new();
        for name in ["Drums", "Bass"] {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, name, Rgb(1, 2, 3), TrackKind::Audio));
            ids.push(id);
        }
        (p, ids[0], ids[1])
    }

    fn kind(i: usize) -> FxDrag {
        FxDrag {
            source: FxSource::Kind(i),
            label: EFFECTS[i].short.to_string(),
        }
    }

    fn from_slot(owner: FxOwner, slot: usize) -> FxDrag {
        FxDrag {
            source: FxSource::Slot { owner, slot },
            label: String::new(),
        }
    }

    fn put(p: &mut Project, t: TrackId, slot: usize, name: &str) {
        p.track_mut(t).unwrap().inserts[slot] = plugin(name);
    }

    /// Ein Plugin aus dem Browser, dessen Index und ein belegter Platz damit.
    fn external(kind: EntryKind) -> (usize, Slot) {
        plugin_choice::set_plugins(&[entry("Fremd", kind)]);
        let slot = choice(EFFECTS.len()).unwrap().slot();
        (EFFECTS.len(), slot)
    }

    #[test]
    fn a_dragged_plugin_is_copied_into_an_instance_of_its_own() {
        let (mut p, a, b) = two_tracks();
        let (_, mut slot) = external(EntryKind::AudioEffect);
        if let Slot::Plugin { bypass, .. } = &mut slot {
            *bypass = true;
        }
        p.track_mut(a).unwrap().inserts[2] = slot.clone();
        let drag = from_slot(FxOwner::Track(a), 2);
        let plan = plan_drop(&p, &drag, FxTarget::Track(b), true);
        assert_eq!(plan.len(), 1);
        for event in &plan {
            let edit = MixerEdit::from_event(&p, event).expect("Edit");
            edit.apply_project(&mut p);
        }
        assert_eq!(p.track(a).unwrap().inserts[2], Slot::Empty);
        let copy = &p.track(b).unwrap().inserts[0];
        let (old, new) = (slot.external().unwrap(), copy.external().unwrap());
        assert_eq!((&old.id, &old.path), (&new.id, &new.path));
        assert_ne!(old.instance, new.instance);
        assert!(matches!(copy, Slot::Plugin { bypass: true, .. }));
        assert_eq!(plugin_choice::take_copies(), [(old.instance, new.clone())]);
    }

    #[test]
    fn an_instrument_only_drops_on_a_midi_track() {
        let (mut p, a, b) = two_tracks();
        p.track_mut(b).unwrap().kind = TrackKind::Midi;
        let (index, _) = external(EntryKind::Instrument);
        let drag = FxDrag {
            source: FxSource::Kind(index),
            label: String::new(),
        };
        assert!(plan_drop(&p, &drag, FxTarget::Track(a), false).is_empty());
        assert!(plan_drop(&p, &drag, FxTarget::Master, false).is_empty());
        let plan = plan_drop(&p, &drag, FxTarget::Track(b), false);
        assert_eq!(plan.len(), 1);
        let edit = MixerEdit::from_event(&p, &plan[0]).expect("Edit");
        edit.apply_project(&mut p);
        let slot = &p.track(b).unwrap().inserts[0];
        assert!(slot.external().unwrap().instrument);
    }

    #[test]
    fn first_free_slot_skips_occupied() {
        let mut slots: [Slot; 3] = std::array::from_fn(|_| Slot::Empty);
        assert_eq!(first_free_slot(&slots), Some(0));
        slots[0] = plugin("EQ");
        slots[1] = plugin("Comp");
        assert_eq!(first_free_slot(&slots), Some(2));
        slots[2] = plugin("Sat");
        assert_eq!(first_free_slot(&slots), None);
    }

    #[test]
    fn effect_index_resolves_kinds_and_slots() {
        let (mut p, a, _) = two_tracks();
        assert_eq!(effect_index(&p, FxSource::Kind(1)), Some(1));
        assert_eq!(effect_index(&p, FxSource::Kind(EFFECTS.len())), None);
        put(&mut p, a, 2, "Reverb");
        let src = FxSource::Slot {
            owner: FxOwner::Track(a),
            slot: 2,
        };
        assert_eq!(effect_index(&p, src), Some(4));
        put(&mut p, a, 3, "Fremd");
        let foreign = FxSource::Slot {
            owner: FxOwner::Track(a),
            slot: 3,
        };
        assert_eq!(effect_index(&p, foreign), None);
        let empty = FxSource::Slot {
            owner: FxOwner::Track(a),
            slot: 9,
        };
        assert_eq!(effect_index(&p, empty), None);
    }

    #[test]
    fn browser_effect_goes_into_first_free_slot_of_track() {
        let (mut p, a, _) = two_tracks();
        put(&mut p, a, 0, "EQ");
        let got = plan_drop(&p, &kind(1), FxTarget::Track(a), false);
        assert_eq!(
            got,
            [MixerEvent::Insert {
                track: a,
                slot: 1,
                choice: InsertChoice::Effect(1)
            }]
        );
    }

    #[test]
    fn full_track_takes_nothing() {
        let (mut p, a, _) = two_tracks();
        for s in 0..10 {
            put(&mut p, a, s, "EQ");
        }
        assert!(plan_drop(&p, &kind(0), FxTarget::Track(a), false).is_empty());
    }

    #[test]
    fn free_target_slot_is_used_occupied_falls_back_to_first_free() {
        let (mut p, a, _) = two_tracks();
        put(&mut p, a, 0, "EQ");
        let free = plan_drop(&p, &kind(2), FxTarget::Slot(a, 5), false);
        assert_eq!(
            free,
            [MixerEvent::Insert {
                track: a,
                slot: 5,
                choice: InsertChoice::Effect(2)
            }]
        );
        let taken = plan_drop(&p, &kind(2), FxTarget::Slot(a, 0), false);
        assert_eq!(
            taken,
            [MixerEvent::Insert {
                track: a,
                slot: 1,
                choice: InsertChoice::Effect(2)
            }]
        );
    }

    #[test]
    fn master_targets_use_master_events() {
        let mut p = project();
        p.master_inserts[0] = plugin("EQ");
        let got = plan_drop(&p, &kind(7), FxTarget::Master, false);
        assert_eq!(
            got,
            [MixerEvent::MasterInsert {
                slot: 1,
                choice: InsertChoice::Effect(7)
            }]
        );
        let slot = plan_drop(&p, &kind(7), FxTarget::MasterSlot(4), false);
        assert_eq!(
            slot,
            [MixerEvent::MasterInsert {
                slot: 4,
                choice: InsertChoice::Effect(7)
            }]
        );
    }

    #[test]
    fn slot_dragged_to_another_track_is_copied() {
        let (mut p, a, b) = two_tracks();
        put(&mut p, a, 0, "Comp");
        let got = plan_drop(
            &p,
            &from_slot(FxOwner::Track(a), 0),
            FxTarget::Track(b),
            false,
        );
        assert_eq!(
            got,
            [MixerEvent::Insert {
                track: b,
                slot: 0,
                choice: InsertChoice::Copy(FxOwner::Track(a), 0)
            }]
        );
    }

    #[test]
    fn slot_dragged_with_ctrl_is_moved() {
        let (mut p, a, b) = two_tracks();
        put(&mut p, a, 0, "Comp");
        let got = plan_drop(
            &p,
            &from_slot(FxOwner::Track(a), 0),
            FxTarget::Track(b),
            true,
        );
        assert_eq!(
            got,
            [MixerEvent::MoveEffect {
                from: (FxOwner::Track(a), 0),
                to: (FxOwner::Track(b), 0)
            }]
        );
    }

    #[test]
    fn moving_to_master_removes_from_track() {
        let (mut p, a, _) = two_tracks();
        put(&mut p, a, 3, "Limiter");
        let got = plan_drop(&p, &from_slot(FxOwner::Track(a), 3), FxTarget::Master, true);
        assert_eq!(
            got,
            [MixerEvent::MoveEffect {
                from: (FxOwner::Track(a), 3),
                to: (FxOwner::Master, 0)
            }]
        );
    }

    #[test]
    fn ctrl_inside_one_track_reorders_or_does_nothing() {
        let (mut p, a, _) = two_tracks();
        put(&mut p, a, 0, "Comp");
        let src = from_slot(FxOwner::Track(a), 0);
        assert_eq!(
            plan_drop(&p, &src, FxTarget::Slot(a, 4), true),
            [MixerEvent::MoveInsert {
                owner: FxOwner::Track(a),
                from: 0,
                to: 4
            }]
        );
        assert!(plan_drop(&p, &src, FxTarget::Track(a), true).is_empty());
        assert!(plan_drop(&p, &src, FxTarget::Slot(a, 0), true).is_empty());
    }

    #[test]
    fn ctrl_inside_the_master_reorders_like_on_a_track() {
        let (mut p, _, _) = two_tracks();
        p.master_inserts[0] = Slot::built_in("Comp");
        let src = from_slot(FxOwner::Master, 0);
        assert_eq!(
            plan_drop(&p, &src, FxTarget::MasterSlot(4), true),
            [MixerEvent::MoveInsert {
                owner: FxOwner::Master,
                from: 0,
                to: 4
            }]
        );
        assert!(plan_drop(&p, &src, FxTarget::Master, true).is_empty());
        assert!(plan_drop(&p, &src, FxTarget::MasterSlot(0), true).is_empty());
        // Ohne Strg bleibt es eine Kopie.
        assert!(matches!(
            plan_drop(&p, &src, FxTarget::MasterSlot(4), false)[..],
            [MixerEvent::MasterInsert { slot: 4, .. }]
        ));
    }

    #[test]
    fn copy_inside_one_track_fills_a_free_slot() {
        let (mut p, a, _) = two_tracks();
        put(&mut p, a, 0, "Comp");
        let got = plan_drop(
            &p,
            &from_slot(FxOwner::Track(a), 0),
            FxTarget::Track(a),
            false,
        );
        assert_eq!(
            got,
            [MixerEvent::Insert {
                track: a,
                slot: 1,
                choice: InsertChoice::Copy(FxOwner::Track(a), 0)
            }]
        );
    }

    #[test]
    fn unknown_track_or_foreign_plugin_gives_nothing() {
        let (mut p, a, _) = two_tracks();
        put(&mut p, a, 0, "Fremd");
        assert!(
            plan_drop(
                &p,
                &from_slot(FxOwner::Track(a), 0),
                FxTarget::Master,
                false
            )
            .is_empty()
        );
        assert!(plan_drop(&p, &kind(0), FxTarget::Track(TrackId(9999)), false).is_empty());
    }
}
