//! Die Insert Plätze des Modells für die Engine (ADR 0019, Nachtrag "Inserts der Plan Spuren").
//!
//! Das Modell trägt je Platz nur Name und Bypass (`Slot::Plugin`). Die Oberfläche kennt zu jedem
//! eingebauten Effekt eine Art ([`FxKind::from_name`]), die Engine ihre `InsertKind`.
//! [`model_inserts`] liest daraus Art und Bypass je Spur, wie [`crate::insert_sync`] sie braucht.
//! Ein Plugin des Systems wird zu `InsertKind::External` mit der Kennung seiner Instanz, der
//! Abgleich holt sie aus dem [`crate::plugin_rack`]. Ein unbekannter Name bleibt ein leerer Platz.

use rustdaw_dsp::rack::RackKind;
use rustdaw_engine::{INSERT_SLOTS, InsertKind};
use rustdaw_model::{Project, Slot};
use rustdaw_ui::fx_params::FxKind;

use crate::insert_sync::{SlotState, TrackInserts};

/// Die Art der Engine zur Art der Oberfläche, die Parameter folgen derselben Tabelle.
///
/// Die Studio Effekte findet der Name, jede Art der Oberfläche hat dort eine (Test unten).
pub fn insert_kind(kind: FxKind) -> InsertKind {
    match kind {
        FxKind::Eq => InsertKind::Eq,
        FxKind::Delay => InsertKind::Delay,
        FxKind::Reverb => InsertKind::Reverb,
        FxKind::Limiter => InsertKind::Limiter,
        FxKind::Compressor => InsertKind::Compressor,
        FxKind::Chorus => InsertKind::Chorus,
        FxKind::Flanger => InsertKind::Flanger,
        FxKind::Phaser => InsertKind::Phaser,
        FxKind::Saturation => InsertKind::Saturation,
        FxKind::Bitcrusher => InsertKind::Bitcrusher,
        FxKind::Gate => InsertKind::Gate,
        FxKind::DeEsser => InsertKind::DeEsser,
        FxKind::Denoise => InsertKind::Denoise,
        FxKind::Rack(i) => rustdaw_ui::rack_fx::name(i)
            .and_then(RackKind::from_name)
            .map_or(InsertKind::Eq, InsertKind::Rack),
        // Kein Insert, sein Klang geht mit dem Song (ADR 0077). Danach fragt niemand.
        FxKind::Synth | FxKind::Sampler => InsertKind::Eq,
    }
}

/// Art und Bypass eines Platzes, `None` für leer oder einen Namen ohne eingebauten Effekt.
pub(crate) fn slot_state(slot: &Slot) -> SlotState {
    match slot {
        Slot::Empty => None,
        Slot::Plugin {
            bypass,
            external: Some(plugin),
            ..
        } => Some((InsertKind::External(plugin.instance), *bypass)),
        Slot::Plugin { name, bypass, .. } => {
            FxKind::from_name(name).map(|k| (insert_kind(k), *bypass))
        }
    }
}

/// Art und Bypass der Insert Plätze jeder Spur, in der Reihenfolge des Projekts.
pub fn model_inserts(project: &Project) -> Vec<TrackInserts> {
    project
        .tracks
        .iter()
        .map(|t| {
            let mut slots = [None; INSERT_SLOTS];
            for (state, slot) in slots.iter_mut().zip(&t.inserts) {
                *state = slot_state(slot);
            }
            TrackInserts { track: t.id, slots }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, Track, TrackId, TrackKind};
    use rustdaw_ui::song::inserts::EFFECTS;

    #[test]
    fn every_effect_of_the_ui_has_a_kind_with_the_same_parameters() {
        for effect in EFFECTS {
            let kind = FxKind::from_name(effect.short).expect(effect.short);
            assert_eq!(
                usize::from(insert_kind(kind).param_count()),
                kind.param_count(),
                "{}",
                effect.short
            );
        }
    }

    #[test]
    fn model_slots_become_kinds_with_their_bypass() {
        let mut p = Project::new("t");
        let mut a = Track::new(TrackId(7), "a", Rgb(1, 2, 3), TrackKind::Audio);
        a.inserts[0] = Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
        };
        a.inserts[9] = Slot::Plugin {
            name: "Comp".into(),
            bypass: true,
            external: None,
        };
        a.inserts[4] = Slot::Plugin {
            name: "Fremdes Plugin".into(),
            bypass: false,
            external: None,
        };
        p.tracks.push(a);
        p.tracks
            .push(Track::new(TrackId(2), "b", Rgb(1, 2, 3), TrackKind::Midi));
        let got = model_inserts(&p);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].track, TrackId(7));
        let mut want = [None; INSERT_SLOTS];
        want[0] = Some((InsertKind::Eq, false));
        want[9] = Some((InsertKind::Compressor, true));
        assert_eq!(got[0].slots, want);
        assert_eq!(got[1].track, TrackId(2));
        assert!(got[1].slots.iter().all(Option::is_none));
    }
}
