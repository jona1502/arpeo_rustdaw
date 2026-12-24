//! Reglerwerte der Insert Effekte je Platz.
//!
//! Das Modell kennt keine Parameter (`Slot::Plugin` hat nur Name und Bypass, ADR 0017). Die
//! Werte leben deshalb als Zustand der Oberfläche, je Spur und Platz. Sie sind nicht Teil von
//! `Project`, die Projektdatei speichert sie daneben (ADR 0056). Einzelne Regler stehen nicht im
//! Verlauf, nur das Laden eines Presets ist ein Schritt ([`crate::fx_presets::LoadPresetEdit`]).
//! Ein Wert gehört zu einer Effektart: wechselt die Art im Platz, beginnt der Platz bei den
//! Standardwerten. Beim Umsortieren ziehen die Werte mit ihrem Effekt um ([`FxValues::reorder`]),
//! und das Undo eines Entfernens bringt sie zurück ([`crate::history::History::keep_for_undo`]).

use std::collections::HashMap;

use crate::eq_curve::{BandKind, BandSetting};
use crate::fx_params::{Control, EQ_BANDS, FxKind, FxParam};
use crate::history::InsertState;
use crate::mixer::full::insert_move::SlotOrder;
use crate::popup::effect_logic::Key;

/// Die Standardwerte aller Parameter der Art, in Reihenfolge der Engine Indizes.
pub fn defaults(kind: FxKind) -> Vec<f32> {
    (0..kind.param_count())
        .filter_map(|i| kind.param(i))
        .map(|p| p.default_value())
        .collect()
}

/// Die EQ Bänder aus den 20 EQ Werten (Reihenfolge der Engine). Fehlende Werte gelten als
/// Standard.
pub fn eq_settings(values: &[f32]) -> Vec<BandSetting> {
    let value = |i: usize| {
        values
            .get(i)
            .copied()
            .or_else(|| FxKind::Eq.param(i).map(|p| p.default_value()))
            .unwrap_or(0.0)
    };
    (0..EQ_BANDS)
        .map(|band| BandSetting {
            kind: BandKind::of_band(band),
            freq: value(band * 3),
            q: value(band * 3 + 1),
            gain_db: value(band * 3 + 2),
            enabled: value(EQ_BANDS * 3 + band) >= 0.5,
        })
        .collect()
}

/// Bringt `value` in den Bereich des Parameters, Schalter auf 0 oder 1.
pub(crate) fn normalize(param: &FxParam, value: f32) -> f32 {
    match param.control {
        Control::Knob(spec) => spec.clamp(value),
        Control::Toggle { .. } => f32::from(u8::from(value >= 0.5)),
        Control::Choice { values, .. } => values
            .get(param.control.choice_index(value))
            .copied()
            .unwrap_or(value),
    }
}

/// Werte je Platz.
#[derive(Debug, Default)]
pub struct FxValues {
    slots: HashMap<Key, (FxKind, Vec<f32>)>,
    /// Zählt jede Änderung, damit Leser (Inspektor) nur bei Änderung neu kopieren.
    revision: u64,
}

impl FxValues {
    /// Die Werte des Platzes für `kind`. Ohne Eintrag oder bei anderer Art die Standardwerte.
    pub fn values(&self, key: Key, kind: FxKind) -> Vec<f32> {
        match self.slots.get(&key) {
            Some((k, v)) if *k == kind => v.clone(),
            _ => defaults(kind),
        }
    }

    /// Setzt einen Wert. Er wird in den Bereich geklemmt, Schalter auf 0 oder 1 gerundet
    /// (ab 0,5 ein). Liefert `true`, wenn er sich geändert hat, `false` bei unbekanntem Index,
    /// nicht endlichem Wert oder gleichem Wert.
    pub fn set(&mut self, key: Key, kind: FxKind, index: usize, value: f32) -> bool {
        let Some(param) = kind.param(index) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let value = normalize(&param, value);
        let entry = self
            .slots
            .entry(key)
            .and_modify(|e| {
                if e.0 != kind {
                    *e = (kind, defaults(kind));
                }
            })
            .or_insert_with(|| (kind, defaults(kind)));
        let Some(slot) = entry.1.get_mut(index) else {
            return false;
        };
        let changed = *slot != value;
        *slot = value;
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
        changed
    }

    /// Ersetzt alle Werte, etwa beim Öffnen eines Projekts. Die Revision steigt weiter.
    pub fn replace(&mut self, other: Self) {
        self.slots = other.slots;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Setzt alle Werte des Platzes auf den Standard. Liefert `true`, wenn etwas abwich.
    pub fn reset(&mut self, key: Key, kind: FxKind) -> bool {
        let changed = self.values(key, kind) != defaults(kind);
        if self.slots.remove(&key).is_some() {
            self.revision = self.revision.wrapping_add(1);
        }
        changed
    }

    /// Vergisst alle Plätze, für die `kind_of` keine oder eine andere Art liefert, etwa weil
    /// der Platz leer wurde oder ein anderer Effekt darin liegt. Liefert die vergessenen Werte,
    /// damit ein Undo sie zurückbringen kann.
    pub fn prune(&mut self, kind_of: impl Fn(Key) -> Option<FxKind>) -> Vec<InsertState> {
        let gone = |key: &Key, slot: &mut (FxKind, Vec<f32>)| kind_of(*key) != Some(slot.0);
        let lost: Vec<InsertState> = self
            .slots
            .extract_if(gone)
            .map(|(key, (kind, values))| InsertState { key, kind, values })
            .collect();
        if !lost.is_empty() {
            self.revision = self.revision.wrapping_add(1);
        }
        lost
    }

    /// Zieht die Werte mit ihren Effekten um.
    pub fn reorder(&mut self, order: &SlotOrder) {
        let slots = std::mem::take(&mut self.slots);
        self.slots = slots
            .into_iter()
            .map(|(key, values)| (order.moved(key), values))
            .collect();
        self.revision = self.revision.wrapping_add(1);
    }

    /// Stand der Werte: ändert sich mit jedem geänderten Wert, Zurücksetzen und Vergessen.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Anzahl der Plätze mit eigenen Werten.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Ob kein Platz eigene Werte hat.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eq_curve::BandKind;
    use crate::fx_params::EQ_BANDS;
    use rustdaw_model::TrackId;

    const A: Key = (
        crate::popup::effect_logic::InsertOwner::Track(TrackId(0)),
        1,
    );
    const B: Key = (
        crate::popup::effect_logic::InsertOwner::Track(TrackId(1)),
        0,
    );

    #[test]
    fn defaults_follow_the_table() {
        let d = defaults(FxKind::Delay);
        assert_eq!(d, [250.0, 0.35, 0.3, 0.0, 8000.0]);
        assert_eq!(defaults(FxKind::Eq).len(), 20);
        assert_eq!(defaults(FxKind::Eq)[0], 100.0);
        assert_eq!(defaults(FxKind::Eq)[15], 1.0);
        assert_eq!(defaults(FxKind::Limiter), [0.0, 100.0]);
    }

    #[test]
    fn set_stores_clamped_values_per_slot() {
        let mut v = FxValues::default();
        assert_eq!(v.values(A, FxKind::Reverb), defaults(FxKind::Reverb));
        assert!(v.set(A, FxKind::Reverb, 0, 0.8));
        assert_eq!(v.values(A, FxKind::Reverb)[0], 0.8);
        assert_eq!(v.values(B, FxKind::Reverb)[0], 0.5, "anderer Platz bleibt");
        assert!(v.set(A, FxKind::Reverb, 4, 9999.0));
        assert_eq!(v.values(A, FxKind::Reverb)[4], 200.0);
        assert!(!v.set(A, FxKind::Reverb, 4, 200.0), "gleicher Wert");
        assert!(!v.set(A, FxKind::Reverb, 0, f32::NAN));
        assert!(!v.set(A, FxKind::Reverb, 0, f32::INFINITY));
        assert!(
            !v.set(A, FxKind::Reverb, 9, 0.5),
            "Index jenseits der Tabelle"
        );
    }

    #[test]
    fn toggles_round_to_zero_or_one() {
        let mut v = FxValues::default();
        assert!(v.set(A, FxKind::Delay, 3, 0.7));
        assert_eq!(v.values(A, FxKind::Delay)[3], 1.0);
        assert!(v.set(A, FxKind::Delay, 3, 0.2));
        assert_eq!(v.values(A, FxKind::Delay)[3], 0.0);
    }

    #[test]
    fn another_kind_in_the_slot_starts_from_defaults() {
        let mut v = FxValues::default();
        v.set(A, FxKind::Delay, 0, 500.0);
        assert_eq!(v.values(A, FxKind::Limiter), defaults(FxKind::Limiter));
        assert!(v.set(A, FxKind::Limiter, 0, -6.0));
        assert_eq!(v.values(A, FxKind::Delay), defaults(FxKind::Delay));
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn reset_restores_defaults_and_reports_change() {
        let mut v = FxValues::default();
        assert!(!v.reset(A, FxKind::Eq), "nichts zu tun");
        v.set(A, FxKind::Eq, 2, 12.0);
        v.set(A, FxKind::Eq, 15, 0.0);
        assert!(v.reset(A, FxKind::Eq));
        assert_eq!(v.values(A, FxKind::Eq), defaults(FxKind::Eq));
        assert!(!v.reset(A, FxKind::Eq));
    }

    #[test]
    fn prune_drops_empty_and_changed_slots() {
        let mut v = FxValues::default();
        v.set(A, FxKind::Eq, 2, 3.0);
        v.set(B, FxKind::Delay, 0, 100.0);
        v.prune(|k| (k == A).then_some(FxKind::Eq));
        assert_eq!(v.len(), 1);
        assert_eq!(v.values(A, FxKind::Eq)[2], 3.0);
        v.prune(|_| Some(FxKind::Reverb));
        assert!(v.is_empty());
    }

    #[test]
    fn eq_settings_read_five_bands_with_kinds_and_switches() {
        let mut values = defaults(FxKind::Eq);
        values[3 * 2 + 2] = 4.5;
        values[15 + 1] = 0.0;
        let bands = eq_settings(&values);
        assert_eq!(bands.len(), EQ_BANDS);
        assert_eq!(bands[0].kind, BandKind::LowShelf);
        assert_eq!(bands[4].kind, BandKind::HighShelf);
        assert_eq!((bands[2].freq, bands[2].gain_db), (1500.0, 4.5));
        assert!(!bands[1].enabled);
        assert!(bands[0].enabled);
        assert_eq!(eq_settings(&[]).len(), EQ_BANDS);
    }

    #[test]
    fn choice_values_snap_to_the_nearest_option() {
        let mut v = FxValues::default();
        assert_eq!(v.values(A, FxKind::Phaser)[6], 4.0);
        assert!(v.set(A, FxKind::Phaser, 6, 7.4));
        assert_eq!(v.values(A, FxKind::Phaser)[6], 8.0);
        assert!(v.set(A, FxKind::Saturation, 0, 2.0));
        assert_eq!(v.values(A, FxKind::Saturation)[0], 2.0);
        assert_eq!(defaults(FxKind::Compressor).len(), 12);
        assert_eq!(defaults(FxKind::Compressor)[0], -18.0);
        assert_eq!(defaults(FxKind::Chorus)[6], 3.0);
    }
}
