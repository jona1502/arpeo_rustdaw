//! Zustand des Editors unten auf der Beat Seite (Reiter, Maximieren, Seitenleiste, Zoom) und
//! die Platzhalter für alles, was das Modell noch nicht kennt.

use crate::timeline::toolstrip::ZoomDir;

use super::layout;

/// Name der einen Schleife, die die Engine heute spielt. Bis Patterns im Modell stehen (ADR
/// 0016), ist sie das einzige Pattern im Pool.
pub const LOOP_PATTERN: &str = "Pattern 1";

/// Ein Reiter des Editors unten auf der Beat Seite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditorTab {
    /// Step Pads der Channels.
    #[default]
    Steps,
    /// Piano Roll des gewählten MIDI Clips.
    PianoRoll,
    /// Clip Launcher, noch ohne Inhalt.
    Clips,
    /// Instrumente und Effekte der Channels, noch ohne Inhalt.
    Devices,
}

impl EditorTab {
    /// Alle Reiter in der Reihenfolge der Leiste.
    pub const ALL: [EditorTab; 4] = [
        EditorTab::Steps,
        EditorTab::PianoRoll,
        EditorTab::Clips,
        EditorTab::Devices,
    ];

    /// Beschriftung in der Reiterleiste.
    pub fn label(self) -> &'static str {
        match self {
            EditorTab::Steps => "Steps",
            EditorTab::PianoRoll => "Piano Roll",
            EditorTab::Clips => "Clips",
            EditorTab::Devices => "Devices",
        }
    }

    /// Ob der Reiter schon Inhalt hat. Clips und Devices sind Platzhalter.
    pub fn available(self) -> bool {
        matches!(self, EditorTab::Steps | EditorTab::PianoRoll)
    }
}

/// Ein Element des Entwurfs, für das das Modell noch keine Daten hat. Es steht gedämpft und
/// ohne Wirkung in der Oberfläche, der Hinweis nennt den Grund.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder {
    /// "Add to Song" in der Werkzeugleiste.
    AddToSong,
    /// Pattern Wahl in Werkzeugleiste und Editor.
    PatternChoice,
    /// Neues Pattern im Pattern Pool.
    PatternAdd,
    /// Anzahl der Steps pro Pattern.
    StepCount,
    /// Swing des Patterns.
    Swing,
    /// Wahrscheinlichkeit pro Step.
    Probability,
    /// Stumm und Solo eines Channels.
    ChannelMuteSolo,
    /// Aufnahme scharf für eine Zeile der Anordnung.
    RecordArm,
    /// Sample Wahl eines Channels.
    SampleChoice,
    /// Lautstärke eines Channels.
    ChannelVolume,
    /// Panorama eines Channels.
    ChannelPan,
    /// Sample Editor mit Wellenform, Start, Ende und Tonhöhe.
    SampleEditor,
    /// Reiter Clips.
    ClipsTab,
    /// Reiter Devices.
    DevicesTab,
}

impl Placeholder {
    /// Alle Platzhalter.
    pub const ALL: [Placeholder; 14] = [
        Placeholder::AddToSong,
        Placeholder::PatternChoice,
        Placeholder::PatternAdd,
        Placeholder::StepCount,
        Placeholder::Swing,
        Placeholder::Probability,
        Placeholder::ChannelMuteSolo,
        Placeholder::RecordArm,
        Placeholder::SampleChoice,
        Placeholder::ChannelVolume,
        Placeholder::ChannelPan,
        Placeholder::SampleEditor,
        Placeholder::ClipsTab,
        Placeholder::DevicesTab,
    ];

    /// Hinweis beim Überfahren: was fehlt und wo es entschieden wird.
    pub fn tip(self) -> &'static str {
        match self {
            Placeholder::AddToSong => {
                "Add to Song braucht Patterns im Modell und ClipContent::Pattern (ADR 0016)"
            }
            Placeholder::PatternChoice => {
                "Heute gibt es nur die eine Schleife der Engine, Patterns kommen mit ADR 0016"
            }
            Placeholder::PatternAdd => "Neue Patterns brauchen Pattern im Modell (ADR 0016)",
            Placeholder::StepCount => {
                "Die Engine spielt fest 16 Steps, die Länge kommt mit Pattern::length (ADR 0016)"
            }
            Placeholder::Swing => "Swing ist offene Frage 5 in ADR 0016, gerechnet von Spur A",
            Placeholder::Probability => {
                "Wahrscheinlichkeit pro Step kennt weder Modell noch Engine (ADR 0016 Nachtrag)"
            }
            Placeholder::ChannelMuteSolo => {
                "Stumm und Solo pro Channel kommen mit Channel im Modell (ADR 0016)"
            }
            Placeholder::RecordArm => {
                "Aufnahme in eine Pattern Zeile gibt es noch nicht (ADR 0016 Nachtrag)"
            }
            Placeholder::SampleChoice => {
                "Die Sample Wahl braucht ChannelSource::Sample im Modell (ADR 0016)"
            }
            Placeholder::ChannelVolume => {
                "Die Lautstärke pro Channel kommt mit Channel::volume_db (ADR 0016)"
            }
            Placeholder::ChannelPan => "Das Panorama pro Channel kommt mit Channel::pan (ADR 0016)",
            Placeholder::SampleEditor => {
                "Start, Ende und Tonhöhe braucht der Sampler von Spur A und das Modell (ADR 0016 Nachtrag)"
            }
            Placeholder::ClipsTab => "Der Clip Launcher gehört zu M5 (ADR 0016 Nachtrag)",
            Placeholder::DevicesTab => {
                "Instrumente und Effekte pro Channel brauchen Channel::target (ADR 0016)"
            }
        }
    }
}

/// Was die Beat Seite selbst merkt, ohne Projekt: Reiter, Maximieren, offene Samples, Zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatUi {
    tab: EditorTab,
    maximized: bool,
    samples_open: bool,
    bar_w: f32,
}

impl Default for BeatUi {
    fn default() -> Self {
        Self {
            tab: EditorTab::Steps,
            maximized: false,
            samples_open: false,
            bar_w: layout::BAR_W_DEFAULT,
        }
    }
}

impl BeatUi {
    /// Der sichtbare Reiter.
    pub fn tab(&self) -> EditorTab {
        self.tab
    }

    /// Wechselt den Reiter. Platzhalter Reiter lassen sich nicht wählen. Liefert `true` bei
    /// einer Änderung.
    pub fn select_tab(&mut self, tab: EditorTab) -> bool {
        if !tab.available() || self.tab == tab {
            return false;
        }
        self.tab = tab;
        true
    }

    /// Ob der Editor die ganze Höhe bekommt.
    pub fn maximized(&self) -> bool {
        self.maximized
    }

    /// Maximiert den Editor oder stellt die Anordnung wieder her.
    pub fn toggle_maximized(&mut self) {
        self.maximized = !self.maximized;
    }

    /// Ob der Ordner Samples in der Seitenleiste aufgeklappt ist.
    pub fn samples_open(&self) -> bool {
        self.samples_open
    }

    /// Klappt den Ordner Samples auf oder zu.
    pub fn toggle_samples(&mut self) {
        self.samples_open = !self.samples_open;
    }

    /// Breite eines Takts in der Anordnung.
    pub fn bar_w(&self) -> f32 {
        self.bar_w
    }

    /// Zoomt die Anordnung. Liefert `true`, wenn sich die Breite geändert hat.
    pub fn zoom(&mut self, dir: ZoomDir) -> bool {
        let next = layout::zoom(self.bar_w, dir);
        let changed = next != self.bar_w;
        self.bar_w = next;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_are_in_design_order() {
        let labels: Vec<_> = EditorTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, ["Steps", "Piano Roll", "Clips", "Devices"]);
        assert_eq!(EditorTab::default(), EditorTab::Steps);
    }

    #[test]
    fn only_steps_and_piano_roll_have_content() {
        assert!(EditorTab::Steps.available());
        assert!(EditorTab::PianoRoll.available());
        assert!(!EditorTab::Clips.available());
        assert!(!EditorTab::Devices.available());
    }

    #[test]
    fn every_placeholder_names_its_reason() {
        for p in Placeholder::ALL {
            let tip = p.tip();
            assert!(!tip.is_empty(), "{p:?}");
            assert!(
                tip.contains("ADR") || tip.contains("Spur A"),
                "{p:?}: {tip}"
            );
        }
    }

    #[test]
    fn tab_selection_skips_placeholders() {
        let mut ui = BeatUi::default();
        assert!(ui.select_tab(EditorTab::PianoRoll));
        assert_eq!(ui.tab(), EditorTab::PianoRoll);
        assert!(!ui.select_tab(EditorTab::PianoRoll));
        assert!(!ui.select_tab(EditorTab::Clips));
        assert_eq!(ui.tab(), EditorTab::PianoRoll);
        assert!(ui.select_tab(EditorTab::Steps));
    }

    #[test]
    fn toggles_flip_and_flip_back() {
        let mut ui = BeatUi::default();
        assert!(!ui.maximized());
        ui.toggle_maximized();
        assert!(ui.maximized());
        ui.toggle_maximized();
        assert!(!ui.maximized());
        assert!(!ui.samples_open());
        ui.toggle_samples();
        assert!(ui.samples_open());
    }

    #[test]
    fn zoom_reports_only_real_changes() {
        let mut ui = BeatUi::default();
        assert!(ui.zoom(ZoomDir::In));
        assert!(ui.bar_w() > layout::BAR_W_DEFAULT);
        for _ in 0..40 {
            ui.zoom(ZoomDir::In);
        }
        assert_eq!(ui.bar_w(), layout::BAR_W_MAX);
        assert!(!ui.zoom(ZoomDir::In));
    }
}
