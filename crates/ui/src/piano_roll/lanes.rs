//! Reiter über der Spur unter dem Notenraster, wie im Entwurf beatidee1.1: Velocity, Pan, Fine
//! Pitch und Probability.
//!
//! Nur Velocity lässt sich bearbeiten. `Note` kennt weder Pan noch Feinstimmung noch
//! Wahrscheinlichkeit, die übrigen Reiter stehen deshalb gedämpft da und erklären im Hinweis,
//! dass sie eine Änderung am Modell brauchen (ADR 0016, Nachtrag Beat Seite, Punkt 6).

/// Hinweis an den Reitern, die ein neues Feld an `Note` brauchen.
pub const NEEDS_MODEL: &str = "braucht Modelländerung";

/// Ein Reiter der Spur.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaneTab {
    /// Anschlagstärke, bearbeitbar.
    #[default]
    Velocity,
    /// Panorama pro Note.
    Pan,
    /// Feinstimmung pro Note.
    FinePitch,
    /// Wahrscheinlichkeit pro Note.
    Probability,
}

impl LaneTab {
    /// Alle Reiter in der Reihenfolge des Entwurfs, Velocity zuerst.
    pub const ALL: [LaneTab; 4] = [
        LaneTab::Velocity,
        LaneTab::Pan,
        LaneTab::FinePitch,
        LaneTab::Probability,
    ];

    /// Beschriftung wie im Entwurf.
    pub fn label(self) -> &'static str {
        match self {
            LaneTab::Velocity => "Velocity",
            LaneTab::Pan => "Pan",
            LaneTab::FinePitch => "Fine Pitch",
            LaneTab::Probability => "Probability",
        }
    }

    /// Ob sich der Reiter wählen lässt.
    pub fn enabled(self) -> bool {
        self == LaneTab::Velocity
    }

    /// Hinweis beim Überfahren, `None` bei wählbaren Reitern.
    pub fn tooltip(self) -> Option<&'static str> {
        (!self.enabled()).then_some(NEEDS_MODEL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn velocity_comes_first_and_is_the_default() {
        assert_eq!(LaneTab::ALL[0], LaneTab::Velocity);
        assert_eq!(LaneTab::default(), LaneTab::Velocity);
        let labels: Vec<&str> = LaneTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, vec!["Velocity", "Pan", "Fine Pitch", "Probability"]);
    }

    #[test]
    fn only_velocity_is_enabled_the_others_explain_why() {
        assert!(LaneTab::Velocity.enabled());
        assert_eq!(LaneTab::Velocity.tooltip(), None);
        for tab in &LaneTab::ALL[1..] {
            assert!(!tab.enabled(), "{tab:?}");
            assert_eq!(tab.tooltip(), Some(NEEDS_MODEL), "{tab:?}");
        }
        assert_eq!(NEEDS_MODEL, "braucht Modelländerung");
    }
}
