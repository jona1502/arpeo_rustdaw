//! Zustand des Inspektors ohne gpui: offen oder eingeklappt, welcher Spur er folgt, welcher
//! Effekt Reiter offen ist, und die Reglerwerte der Effekte der gewählten Spur.
//!
//! Die Ansicht in [`crate::mixer::full::inspector`] zeichnet nur, was hier entschieden wird.

use rustdaw_model::{Slot, Track, TrackId};

use crate::fx_params::{Control, EQ_BANDS, FxKind};
use crate::fx_values::FxValues;
use crate::popup::effect_logic::Key;

/// Höchstens so viele Regler zeigt ein Effekt Reiter (sie passen nebeneinander in die Spalte).
pub const MAIN_CONTROLS: usize = 5;

/// Navigation im Inspektor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InspectorNav {
    /// Ob der Inspektor aufgeklappt ist. Wird in den Einstellungen gemerkt.
    pub open: bool,
    /// Die Spur, der Reiter und Ziehen gehören.
    track: Option<TrackId>,
    /// Platz des offenen Effekt Reiters.
    tab: Option<usize>,
}

impl Default for InspectorNav {
    fn default() -> Self {
        Self {
            open: true,
            track: None,
            tab: None,
        }
    }
}

/// Die Effekt Reiter einer Spur: die belegten Plätze von A nach J mit dem Namen des Plugins.
pub fn effect_tabs(track: &Track) -> impl Iterator<Item = (usize, &str)> {
    track
        .inserts
        .iter()
        .enumerate()
        .filter_map(|(slot, s)| match s {
            Slot::Plugin { name, .. } => Some((slot, name.as_str())),
            Slot::Empty => None,
        })
}

impl InspectorNav {
    /// Folgt der gewählten Spur. Wechselt die Spur, öffnet der erste Effekt Reiter. Wird der
    /// offene Platz leer, rückt der erste belegte nach. Liefert `true` bei einer Änderung.
    pub fn follow(&mut self, _track: Option<&Track>) -> bool {
        false
    }

    /// Die Spur, der der Inspektor gerade folgt.
    pub fn track(&self) -> Option<TrackId> {
        self.track
    }

    /// Platz des offenen Effekt Reiters.
    pub fn tab(&self) -> Option<usize> {
        self.tab
    }

    /// Öffnet den Reiter des Platzes `slot`, nur bei belegtem Platz der gefolgten Spur.
    pub fn select_tab(&mut self, _track: &Track, _slot: usize) -> bool {
        false
    }

    /// Ein Insert wurde von `from` nach `to` gezogen (die Plätze dazwischen rücken nach,
    /// siehe [`crate::mixer::full::insert_move`]): der offene Reiter wandert mit seinem Effekt.
    pub fn moved(&mut self, _from: usize, _to: usize) {}

    /// Klappt auf oder ein, liefert den neuen Zustand.
    pub fn toggle(&mut self) -> bool {
        self.open
    }
}

/// Die Engine Indizes der Regler, die ein Effekt Reiter zeigt: beim EQ die Gains der fünf
/// Bänder, sonst die ersten Drehregler der Tabelle, höchstens [`MAIN_CONTROLS`].
pub fn main_params(kind: FxKind) -> impl Iterator<Item = usize> {
    let _ = (Control::Toggle { default: false }, EQ_BANDS);
    (0..kind.param_count()).take(0)
}

/// Reglerwerte der eingebauten Effekte einer Spur, wie die Shell sie dem Mixer gibt. Die Werte
/// selbst leben in den Effektfenstern ([`FxValues`]), der Inspektor zeigt eine Kopie.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FxSnapshot {
    /// Die Spur.
    pub track: Option<TrackId>,
    /// Je belegtem Platz mit eingebautem Effekt: Platz, Art und Werte.
    pub slots: Vec<(usize, FxKind, Vec<f32>)>,
}

impl FxSnapshot {
    /// Die Werte des Platzes `slot`, wenn dort ein Effekt der Art `kind` liegt.
    pub fn values(&self, _slot: usize, _kind: FxKind) -> Option<&[f32]> {
        None
    }

    /// Die Kopie für `track` aus den Werten der Effektfenster.
    pub fn of_track(_track: Option<&Track>, _values: &FxValues) -> Self {
        Self::default()
    }

    /// Setzt einen Wert in der Kopie, damit der Regler nicht auf die Antwort der Shell wartet.
    pub fn set(&mut self, _key: Key, _index: usize, _value: f32) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, TrackKind};

    fn plugin(name: &str) -> Slot {
        Slot::Plugin {
            name: name.into(),
            bypass: false,
        }
    }

    fn track(id: u32, slots: &[(usize, &str)]) -> Track {
        let mut t = Track::new(TrackId(id), "T", Rgb(1, 2, 3), TrackKind::Audio);
        for &(slot, name) in slots {
            t.inserts[slot] = plugin(name);
        }
        t
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn switching_the_track_opens_its_first_effect_tab() {
        let lead = track(0, &[(1, "EQ"), (3, "Comp")]);
        let bass = track(1, &[(4, "Sat")]);
        let mut nav = InspectorNav::default();
        assert!(nav.follow(Some(&lead)));
        assert_eq!((nav.track(), nav.tab()), (Some(TrackId(0)), Some(1)));
        assert!(nav.select_tab(&lead, 3));
        assert_eq!(nav.tab(), Some(3));
        assert!(!nav.select_tab(&lead, 2), "leerer Platz");
        assert!(!nav.follow(Some(&lead)), "gleiche Spur behält den Reiter");
        assert_eq!(nav.tab(), Some(3));
        assert!(nav.follow(Some(&bass)));
        assert_eq!((nav.track(), nav.tab()), (Some(TrackId(1)), Some(4)));
        assert!(!nav.select_tab(&lead, 1), "andere Spur");
        assert!(nav.follow(None));
        assert_eq!((nav.track(), nav.tab()), (None, None));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn emptied_tab_falls_back_to_the_first_effect() {
        let mut lead = track(0, &[(1, "EQ"), (3, "Comp")]);
        let mut nav = InspectorNav::default();
        nav.follow(Some(&lead));
        nav.select_tab(&lead, 3);
        lead.inserts[3] = Slot::Empty;
        assert!(nav.follow(Some(&lead)));
        assert_eq!(nav.tab(), Some(1));
        lead.inserts[1] = Slot::Empty;
        assert!(nav.follow(Some(&lead)));
        assert_eq!(nav.tab(), None);
        lead.inserts[6] = plugin("Delay");
        assert!(nav.follow(Some(&lead)));
        assert_eq!(nav.tab(), Some(6));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_open_tab_follows_its_effect_when_dragged() {
        let lead = track(0, &[(0, "EQ"), (1, "Comp"), (2, "DeEss")]);
        let mut nav = InspectorNav::default();
        nav.follow(Some(&lead));
        nav.moved(0, 2);
        assert_eq!(nav.tab(), Some(2), "EQ wandert nach C");
        nav.select_tab(&lead, 1);
        nav.moved(0, 2);
        assert_eq!(nav.tab(), Some(0), "Comp rückt nach A");
        nav.moved(2, 0);
        assert_eq!(nav.tab(), Some(1), "Comp rückt nach B");
        nav.moved(5, 6);
        assert_eq!(nav.tab(), Some(1), "außerhalb unberührt");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn collapsing_toggles_and_starts_open() {
        let mut nav = InspectorNav::default();
        assert!(nav.open);
        assert!(!nav.toggle());
        assert!(!nav.open);
        assert!(nav.toggle());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn main_controls_are_eq_gains_or_the_first_knobs() {
        assert_eq!(
            main_params(FxKind::Eq).collect::<Vec<_>>(),
            [2, 5, 8, 11, 14]
        );
        let delay: Vec<usize> = main_params(FxKind::Delay).collect();
        assert!(!delay.is_empty() && delay.len() <= MAIN_CONTROLS);
        for kind in [
            FxKind::Delay,
            FxKind::Compressor,
            FxKind::Limiter,
            FxKind::Gate,
        ] {
            for i in main_params(kind) {
                let param = kind.param(i).expect("param");
                assert!(matches!(param.control, Control::Knob(_)), "{kind:?} {i}");
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn snapshot_holds_the_builtin_effects_of_the_track() {
        let lead = track(0, &[(0, "EQ"), (2, "Fremd"), (3, "Delay")]);
        let mut values = FxValues::default();
        values.set((TrackId(0), 0), FxKind::Eq, 8, 6.0);
        values.set((TrackId(1), 0), FxKind::Eq, 8, -6.0);
        let mut snap = FxSnapshot::of_track(Some(&lead), &values);
        assert_eq!(snap.track, Some(TrackId(0)));
        let slots: Vec<usize> = snap.slots.iter().map(|s| s.0).collect();
        assert_eq!(slots, [0, 3], "unbekannte Effekte haben keine Regler");
        assert_eq!(snap.values(0, FxKind::Eq).map(|v| v[8]), Some(6.0));
        assert_eq!(snap.values(0, FxKind::Delay), None, "andere Art");
        snap.set((TrackId(0), 0), 8, 3.0);
        assert_eq!(snap.values(0, FxKind::Eq).map(|v| v[8]), Some(3.0));
        snap.set((TrackId(1), 0), 8, 9.0);
        assert_eq!(
            snap.values(0, FxKind::Eq).map(|v| v[8]),
            Some(3.0),
            "andere Spur"
        );
        assert_eq!(FxSnapshot::of_track(None, &values), FxSnapshot::default());
    }
}
