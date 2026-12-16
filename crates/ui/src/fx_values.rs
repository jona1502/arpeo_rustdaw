//! Reglerwerte der Insert Effekte je Platz.
//!
//! Das Modell kennt keine Parameter (`Slot::Plugin` hat nur Name und Bypass, ADR 0017). Die
//! Werte leben deshalb als Zustand der Oberfläche, je Spur und Platz, für die Sitzung. Sie sind
//! nicht Teil des Projekts, nicht im Verlauf (kein Undo) und werden nicht gespeichert. Ein
//! Wert gehört zu einer Effektart: wechselt die Art im Platz, beginnt der Platz bei den
//! Standardwerten.

use std::collections::HashMap;

use crate::eq_curve::BandSetting;
use crate::fx_params::FxKind;
use crate::popup::effect_logic::Key;

/// Die Standardwerte aller Parameter der Art, in Reihenfolge der Engine Indizes.
pub fn defaults(_kind: FxKind) -> Vec<f32> {
    todo!()
}

/// Die EQ Bänder aus den 20 EQ Werten (Reihenfolge der Engine). Fehlende Werte gelten als
/// Standard.
pub fn eq_settings(_values: &[f32]) -> Vec<BandSetting> {
    todo!()
}

/// Werte je Platz.
#[derive(Debug, Default)]
pub struct FxValues {
    slots: HashMap<Key, (FxKind, Vec<f32>)>,
}

impl FxValues {
    /// Die Werte des Platzes für `kind`. Ohne Eintrag oder bei anderer Art die Standardwerte.
    pub fn values(&self, _key: Key, _kind: FxKind) -> Vec<f32> {
        todo!()
    }

    /// Setzt einen Wert. Er wird in den Bereich geklemmt, Schalter auf 0 oder 1 gerundet
    /// (ab 0,5 ein). Liefert `true`, wenn er sich geändert hat, `false` bei unbekanntem Index,
    /// nicht endlichem Wert oder gleichem Wert.
    pub fn set(&mut self, _key: Key, _kind: FxKind, _index: usize, _value: f32) -> bool {
        todo!()
    }

    /// Setzt alle Werte des Platzes auf den Standard. Liefert `true`, wenn etwas abwich.
    pub fn reset(&mut self, _key: Key, _kind: FxKind) -> bool {
        todo!()
    }

    /// Vergisst alle Plätze, für die `kind_of` keine oder eine andere Art liefert, etwa weil
    /// der Platz leer wurde oder ein anderer Effekt darin liegt.
    pub fn prune(&mut self, _kind_of: impl Fn(Key) -> Option<FxKind>) {
        todo!()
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

    const A: Key = (TrackId(0), 1);
    const B: Key = (TrackId(1), 0);

    #[test]
    #[ignore = "implemented in next commit"]
    fn defaults_follow_the_table() {
        let d = defaults(FxKind::Delay);
        assert_eq!(d, [250.0, 0.35, 0.3, 0.0, 8000.0]);
        assert_eq!(defaults(FxKind::Eq).len(), 20);
        assert_eq!(defaults(FxKind::Eq)[0], 100.0);
        assert_eq!(defaults(FxKind::Eq)[15], 1.0);
        assert_eq!(defaults(FxKind::Limiter), [0.0, 100.0]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn toggles_round_to_zero_or_one() {
        let mut v = FxValues::default();
        assert!(v.set(A, FxKind::Delay, 3, 0.7));
        assert_eq!(v.values(A, FxKind::Delay)[3], 1.0);
        assert!(v.set(A, FxKind::Delay, 3, 0.2));
        assert_eq!(v.values(A, FxKind::Delay)[3], 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn another_kind_in_the_slot_starts_from_defaults() {
        let mut v = FxValues::default();
        v.set(A, FxKind::Delay, 0, 500.0);
        assert_eq!(v.values(A, FxKind::Limiter), defaults(FxKind::Limiter));
        assert!(v.set(A, FxKind::Limiter, 0, -6.0));
        assert_eq!(v.values(A, FxKind::Delay), defaults(FxKind::Delay));
        assert_eq!(v.len(), 1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
}
