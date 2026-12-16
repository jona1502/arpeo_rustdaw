//! Zustand der Werkzeug Dialoge der Piano Roll ohne gpui: welche Zeilen ein Dialog zeigt, wie
//! ein Klick auf "−" oder "+" sie ändert und welche Änderung "Anwenden" auf die Noten macht.
//! Die Einstellungen bleiben zwischen zwei Aufrufen erhalten.

use rustdaw_model::{Note, Tick, TimeSig};

use super::Edited;
use super::quantize::QuantizeTarget;
use crate::timeline::viewport::Snap;

/// Welcher Dialog offen ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    /// Quantisieren mit Raster, Stärke, Swing und Ziel.
    Quantize,
    /// Humanisieren.
    Humanize,
    /// Velocity in Prozent skalieren.
    VelocityScale,
    /// Velocity fest setzen.
    VelocitySet,
    /// Crescendo über die Auswahl.
    Crescendo,
    /// Decrescendo über die Auswahl.
    Decrescendo,
    /// Legato und Längen auf Raster.
    Legato,
}

/// Was der Legato Dialog tut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegatoAction {
    /// Noten bis zum nächsten Anfang verlängern.
    Legato,
    /// Alle Noten auf einen Rasterschritt setzen.
    GridLength,
}

/// Eine Zeile des Dialogs: Beschriftung und Wert als Text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Beschriftung links.
    pub label: &'static str,
    /// Aktueller Wert als Text.
    pub value: String,
}

/// Alle Einstellungen der Werkzeuge, bleiben über das Schließen hinaus stehen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSettings {
    /// Raster zum Quantisieren (nie `Snap::Off`).
    pub snap: Snap,
    /// Stärke in Prozent, 0 bis 100.
    pub strength: u8,
    /// Swing in Prozent, 0 bis 100.
    pub swing: u8,
    /// Anfänge, Enden oder beides.
    pub target: QuantizeTarget,
    /// Zeitversatz beim Humanisieren in Ticks.
    pub timing: u32,
    /// Velocity Versatz beim Humanisieren.
    pub velocity_range: u8,
    /// Startwert des Zufalls, steigt nach jedem Anwenden.
    pub seed: u64,
    /// Faktor in Prozent beim Skalieren.
    pub scale_percent: u16,
    /// Wert beim festen Setzen.
    pub fixed_velocity: u8,
    /// Leiser Endpunkt der Rampen.
    pub ramp_low: u8,
    /// Lauter Endpunkt der Rampen.
    pub ramp_high: u8,
    /// Legato nur zur nächsten Note derselben Tonhöhe.
    pub same_pitch: bool,
    /// Aktion des Legato Dialogs.
    pub legato_action: LegatoAction,
    /// Nur die Auswahl ändern, wenn es eine gibt.
    pub only_selected: bool,
}

impl Default for ToolSettings {
    fn default() -> Self {
        Self {
            snap: Snap::DEFAULT,
            strength: 100,
            swing: 0,
            target: QuantizeTarget::Starts,
            timing: 10,
            velocity_range: 10,
            seed: 1,
            scale_percent: 120,
            fixed_velocity: 100,
            ramp_low: 40,
            ramp_high: 110,
            same_pitch: false,
            legato_action: LegatoAction::Legato,
            only_selected: true,
        }
    }
}

impl ToolKind {
    /// Titel des Dialogs.
    pub fn title(self) -> &'static str {
        let _ = self;
        todo!("implemented in next commit")
    }
}

impl ToolSettings {
    /// Übernimmt das Raster der Piano Roll als Quantisier Raster, außer es ist aus.
    pub fn adopt_grid(&mut self, snap: Snap) {
        let _ = snap;
        todo!("implemented in next commit")
    }

    /// Die Zeilen des Dialogs. "Nur ausgewählte Noten" steht nur bei `has_selection`.
    pub fn rows(&self, kind: ToolKind, has_selection: bool) -> Vec<Row> {
        let _ = (kind, has_selection);
        todo!("implemented in next commit")
    }

    /// Stellt Zeile `row` einen Schritt weiter (`dir` positiv) oder zurück (negativ),
    /// `coarse` macht größere Schritte. Werte bleiben in ihren Grenzen, Auswahlen laufen im Kreis.
    pub fn adjust(&mut self, kind: ToolKind, row: usize, dir: i32, coarse: bool) {
        let _ = (kind, row, dir, coarse);
        todo!("implemented in next commit")
    }

    /// Wendet den Dialog auf die Noten an und liefert das Ergebnis mit dem Label des
    /// Undo Schritts, `None` wenn sich nichts ändert. Humanisieren zählt danach den Startwert
    /// hoch, damit ein zweites Anwenden andere Zahlen würfelt.
    pub fn apply(
        &mut self,
        kind: ToolKind,
        notes: &[Note],
        selected: &[usize],
        meter: TimeSig,
        clip_len: Tick,
    ) -> Option<(Edited, &'static str)> {
        let _ = (kind, notes, selected, meter, clip_len);
        todo!("implemented in next commit")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::PPQ;

    fn n(start: u64, length: u64, velocity: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch: 60,
            velocity,
        }
    }

    const LEN: Tick = Tick(PPQ * 8);

    fn labels(rows: &[Row]) -> Vec<&'static str> {
        rows.iter().map(|r| r.label).collect()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn titles_are_german_and_distinct() {
        let kinds = [
            ToolKind::Quantize,
            ToolKind::Humanize,
            ToolKind::VelocityScale,
            ToolKind::VelocitySet,
            ToolKind::Crescendo,
            ToolKind::Decrescendo,
            ToolKind::Legato,
        ];
        assert_eq!(ToolKind::Quantize.title(), "Quantisieren");
        for (i, a) in kinds.iter().enumerate() {
            assert!(!a.title().is_empty());
            assert!(kinds.iter().skip(i + 1).all(|b| a.title() != b.title()));
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_quantize_rows_follow_the_settings_and_the_selection() {
        let s = ToolSettings::default();
        let with = s.rows(ToolKind::Quantize, true);
        assert_eq!(
            labels(&with),
            vec![
                "Raster",
                "Stärke",
                "Swing",
                "Quantisieren",
                "Nur ausgewählte Noten"
            ]
        );
        assert_eq!(with[0].value, "1/16");
        assert_eq!(with[1].value, "100 %");
        assert_eq!(with[2].value, "0 %");
        assert_eq!(with[3].value, "Anfänge");
        let without = s.rows(ToolKind::Quantize, false);
        assert_eq!(without.len(), 4);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_other_dialogs_have_their_rows() {
        let s = ToolSettings::default();
        assert_eq!(
            labels(&s.rows(ToolKind::Humanize, true)),
            vec!["Zeit ± (Ticks)", "Velocity ±", "Nur ausgewählte Noten"]
        );
        assert_eq!(
            labels(&s.rows(ToolKind::VelocityScale, true)),
            vec!["Faktor"]
        );
        assert_eq!(
            labels(&s.rows(ToolKind::VelocitySet, true)),
            vec!["Velocity"]
        );
        assert_eq!(
            labels(&s.rows(ToolKind::Crescendo, true)),
            vec!["Leise", "Laut"]
        );
        assert_eq!(
            labels(&s.rows(ToolKind::Legato, true)),
            vec!["Aktion", "Tonhöhe"]
        );
        let mut grid_len = s.clone();
        grid_len.legato_action = LegatoAction::GridLength;
        assert_eq!(
            labels(&grid_len.rows(ToolKind::Legato, true)),
            vec!["Aktion"]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn adjust_steps_and_stays_within_the_limits() {
        let mut s = ToolSettings::default();
        s.adjust(ToolKind::Quantize, 1, 1, false);
        assert_eq!(s.strength, 100);
        s.adjust(ToolKind::Quantize, 1, -1, false);
        assert_eq!(s.strength, 95);
        s.adjust(ToolKind::Quantize, 1, -1, true);
        assert_eq!(s.strength, 70);
        for _ in 0..40 {
            s.adjust(ToolKind::Quantize, 2, 1, true);
        }
        assert_eq!(s.swing, 100);
        for _ in 0..40 {
            s.adjust(ToolKind::Quantize, 2, -1, true);
        }
        assert_eq!(s.swing, 0);
        s.adjust(ToolKind::VelocitySet, 0, 1, true);
        assert_eq!(s.fixed_velocity, 110);
        for _ in 0..40 {
            s.adjust(ToolKind::VelocitySet, 0, 1, true);
        }
        assert_eq!(s.fixed_velocity, 127);
        for _ in 0..40 {
            s.adjust(ToolKind::VelocitySet, 0, -1, true);
        }
        assert_eq!(s.fixed_velocity, 1);
        // Eine Zeile außerhalb ändert nichts.
        let before = s.clone();
        s.adjust(ToolKind::Quantize, 9, 1, false);
        assert_eq!(s, before);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn choices_cycle_and_toggles_flip() {
        let mut s = ToolSettings::default();
        s.adjust(ToolKind::Quantize, 3, 1, false);
        assert_eq!(s.target, QuantizeTarget::Ends);
        s.adjust(ToolKind::Quantize, 3, 1, false);
        assert_eq!(s.target, QuantizeTarget::Both);
        s.adjust(ToolKind::Quantize, 3, 1, false);
        assert_eq!(s.target, QuantizeTarget::Starts);
        s.adjust(ToolKind::Quantize, 3, -1, false);
        assert_eq!(s.target, QuantizeTarget::Both);
        s.adjust(ToolKind::Quantize, 4, 1, false);
        assert!(!s.only_selected);
        s.adjust(ToolKind::Quantize, 0, 1, false);
        assert_eq!(s.snap, Snap::Div(32));
        // Vom Ende der Liste geht es von vorn weiter, "Aus" kommt nie vor.
        for _ in 0..30 {
            s.adjust(ToolKind::Quantize, 0, 1, false);
            assert_ne!(s.snap, Snap::Off);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn adopting_the_grid_ignores_off() {
        let mut s = ToolSettings::default();
        s.adopt_grid(Snap::Div(8));
        assert_eq!(s.snap, Snap::Div(8));
        s.adopt_grid(Snap::Off);
        assert_eq!(s.snap, Snap::Div(8));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn applying_quantize_uses_the_settings_and_the_selection() {
        let mut s = ToolSettings::default();
        let notes = vec![n(250, 100, 80), n(500, 100, 80)];
        let (out, label) = s
            .apply(ToolKind::Quantize, &notes, &[0], TimeSig::COMMON, LEN)
            .must();
        assert_eq!(label, "Quantisieren");
        assert_eq!(out.notes, vec![n(240, 100, 80), n(500, 100, 80)]);
        s.only_selected = false;
        let (out, _) = s
            .apply(ToolKind::Quantize, &notes, &[0], TimeSig::COMMON, LEN)
            .must();
        assert_eq!(out.notes, vec![n(240, 100, 80), n(480, 100, 80)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nothing_to_change_gives_none() {
        let mut s = ToolSettings::default();
        let notes = vec![n(240, 100, 80)];
        assert!(
            s.apply(ToolKind::Quantize, &notes, &[], TimeSig::COMMON, LEN)
                .is_none()
        );
        assert!(
            s.apply(ToolKind::Quantize, &[], &[], TimeSig::COMMON, LEN)
                .is_none()
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn humanize_counts_the_seed_up_so_a_second_run_differs() {
        let mut s = ToolSettings {
            timing: 40,
            ..ToolSettings::default()
        };
        let notes: Vec<Note> = (0..8).map(|i| n(1000 + i * 100, 50, 80)).collect();
        let a = s.apply(ToolKind::Humanize, &notes, &[], TimeSig::COMMON, LEN);
        assert_eq!(s.seed, 2);
        let b = s.apply(ToolKind::Humanize, &notes, &[], TimeSig::COMMON, LEN);
        assert_ne!(a, b);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn velocity_dialogs_apply_their_tool_with_their_label() {
        let mut s = ToolSettings::default();
        let notes = vec![n(0, 100, 50), n(480, 100, 50), n(960, 100, 50)];
        let (out, label) = s
            .apply(ToolKind::VelocityScale, &notes, &[], TimeSig::COMMON, LEN)
            .must();
        assert_eq!(label, "Velocity skalieren");
        assert!(out.notes.iter().all(|x| x.velocity == 60));
        let (out, label) = s
            .apply(ToolKind::VelocitySet, &notes, &[1], TimeSig::COMMON, LEN)
            .must();
        assert_eq!(label, "Velocity setzen");
        assert_eq!(out.notes[1].velocity, 100);
        let (out, label) = s
            .apply(ToolKind::Crescendo, &notes, &[], TimeSig::COMMON, LEN)
            .must();
        assert_eq!(label, "Crescendo");
        let v: Vec<u8> = out.notes.iter().map(|x| x.velocity).collect();
        assert_eq!(v, vec![40, 75, 110]);
        let (out, label) = s
            .apply(ToolKind::Decrescendo, &notes, &[], TimeSig::COMMON, LEN)
            .must();
        assert_eq!(label, "Decrescendo");
        let v: Vec<u8> = out.notes.iter().map(|x| x.velocity).collect();
        assert_eq!(v, vec![110, 75, 40]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_legato_dialog_runs_legato_or_grid_lengths() {
        let mut s = ToolSettings::default();
        let notes = vec![n(0, 100, 80), n(480, 100, 80)];
        let (out, label) = s
            .apply(ToolKind::Legato, &notes, &[], TimeSig::COMMON, LEN)
            .must();
        assert_eq!(label, "Legato");
        assert_eq!(out.notes[0].length, Tick(480));
        s.legato_action = LegatoAction::GridLength;
        let (out, label) = s
            .apply(ToolKind::Legato, &notes, &[], TimeSig::COMMON, LEN)
            .must();
        assert_eq!(label, "Längen setzen");
        assert_eq!(out.notes[1].length, Tick(PPQ / 4));
    }

    /// Hilfe: aus `None` wird ein Testfehler mit Text statt eines `unwrap`.
    trait OrFail {
        fn must(self) -> (Edited, &'static str);
    }

    impl OrFail for Option<(Edited, &'static str)> {
        fn must(self) -> (Edited, &'static str) {
            match self {
                Some(v) => v,
                None => panic!("Werkzeug lieferte keine Änderung"),
            }
        }
    }
}
