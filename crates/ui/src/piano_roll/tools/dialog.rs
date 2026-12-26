//! Zustand der Werkzeug Dialoge der Piano Roll ohne gpui: welche Zeilen ein Dialog zeigt, wie
//! ein Klick auf "−" oder "+" sie ändert und welche Änderung "Anwenden" auf die Noten macht.
//! Die Einstellungen bleiben zwischen zwei Aufrufen erhalten.

use rustdaw_model::{Note, TempoMap, Tick, TimeSig};

use super::arp::{ArpOptions, ArpPattern, ArpRate, MAX_GATE, MAX_OCTAVES, MIN_GATE, arpeggiate};
use super::humanize::{HumanizeOptions, humanize};
use super::legato::{legato, set_lengths};
use super::quantize::{QuantizeOptions, QuantizeTarget, quantize_with};
use super::split::{PARTS, split};
use super::strum::{
    MAX_MILLIS, MAX_SLOPE, MAX_TICKS, SongTime, StrumCurve, StrumDirection, StrumOptions,
    StrumUnit, strum,
};
use super::velocity::{fix_velocity, ramp_over, scale_velocity};
use super::{Edited, targets};
use crate::chrome::popup::grid_choices;
use crate::piano_roll::NotesEdit;
use crate::piano_roll::notes::Grid;
use crate::piano_roll::ruler::bar_phase;
use crate::timeline::viewport::Snap;

/// Größter Zeitversatz beim Humanisieren in Ticks (eine halbe Viertel).
const MAX_TIMING: i64 = 480;
/// Größter Velocity Versatz beim Humanisieren.
const MAX_VELOCITY_RANGE: i64 = 63;
/// Größte Längenänderung beim Humanisieren in Prozent.
const MAX_LENGTH_PERCENT: u8 = 100;
/// Größter Startwert des Zufalls im Dialog.
const MAX_SEED: u64 = 99_999;
/// Größter Faktor beim Skalieren in Prozent.
const MAX_SCALE: i64 = 400;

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
    /// Akkorde als Arpeggio.
    Arp,
    /// Akkorde zeitlich auffächern.
    Strum,
    /// Noten in gleiche Teile schneiden.
    Split,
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
    /// Längenänderung beim Humanisieren in Prozent.
    pub length_percent: u8,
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
    /// Muster des Arpeggios.
    pub arp_pattern: ArpPattern,
    /// Rate des Arpeggios.
    pub arp_rate: ArpRate,
    /// Gate des Arpeggios in Prozent.
    pub arp_gate: u8,
    /// Oktaven des Arpeggios.
    pub arp_octaves: u8,
    /// Richtung des Strum.
    pub strum_direction: StrumDirection,
    /// Einheit des Strum Versatzes.
    pub strum_unit: StrumUnit,
    /// Strum Versatz pro Note in Millisekunden.
    pub strum_millis: u32,
    /// Strum Versatz pro Note in Ticks.
    pub strum_ticks: u32,
    /// Velocity Änderung pro Note beim Strum.
    pub strum_slope: i8,
    /// Verlauf der Anschlagzeiten beim Strum.
    pub strum_curve: StrumCurve,
    /// Teile je Note beim Zerteilen, eine von [`PARTS`].
    pub split_parts: u8,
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
            length_percent: 0,
            seed: 1,
            scale_percent: 120,
            fixed_velocity: 100,
            ramp_low: 40,
            ramp_high: 110,
            same_pitch: false,
            legato_action: LegatoAction::Legato,
            only_selected: true,
            arp_pattern: ArpPattern::Up,
            arp_rate: ArpRate::Sixteenth,
            arp_gate: 80,
            arp_octaves: 1,
            strum_direction: StrumDirection::Up,
            strum_unit: StrumUnit::Millis,
            strum_millis: 15,
            strum_ticks: 20,
            strum_slope: 0,
            strum_curve: StrumCurve::Linear,
            split_parts: 2,
        }
    }
}

impl ToolKind {
    /// Titel des Dialogs.
    pub fn title(self) -> &'static str {
        match self {
            ToolKind::Quantize => "Quantisieren",
            ToolKind::Humanize => "Humanisieren",
            ToolKind::VelocityScale => "Velocity skalieren",
            ToolKind::VelocitySet => "Velocity fest setzen",
            ToolKind::Crescendo => "Crescendo",
            ToolKind::Decrescendo => "Decrescendo",
            ToolKind::Legato => "Legato und Längen",
            ToolKind::Arp => "Arpeggio",
            ToolKind::Strum => "Strum",
            ToolKind::Split => "Noten zerteilen",
        }
    }
}

impl ToolSettings {
    /// Übernimmt das Raster der Piano Roll als Quantisier Raster, außer es ist aus.
    pub fn adopt_grid(&mut self, snap: Snap) {
        if snap != Snap::Off {
            self.snap = snap;
        }
    }

    /// Die Zeilen des Dialogs. "Nur ausgewählte Noten" steht nur bei `has_selection`.
    pub fn rows(&self, kind: ToolKind, has_selection: bool) -> Vec<Row> {
        let row = |label, value: String| Row { label, value };
        let percent = |v: u16| format!("{v} %");
        let only = row(
            "Nur ausgewählte Noten",
            if self.only_selected { "Ja" } else { "Nein" }.to_owned(),
        );
        let mut rows = match kind {
            ToolKind::Quantize => vec![
                row("Raster", self.snap.label()),
                row("Stärke", percent(u16::from(self.strength))),
                row("Swing", percent(u16::from(self.swing))),
                row(
                    "Quantisieren",
                    match self.target {
                        QuantizeTarget::Starts => "Anfänge",
                        QuantizeTarget::Ends => "Enden",
                        QuantizeTarget::Both => "Anfänge und Enden",
                    }
                    .to_owned(),
                ),
            ],
            ToolKind::Humanize => vec![
                row("Zeit ± (Ticks)", self.timing.to_string()),
                row("Velocity ±", self.velocity_range.to_string()),
                row("Länge ± (%)", self.length_percent.to_string()),
                row("Startwert", self.seed.to_string()),
            ],
            ToolKind::VelocityScale => vec![row("Faktor", percent(self.scale_percent))],
            ToolKind::VelocitySet => vec![row("Velocity", self.fixed_velocity.to_string())],
            ToolKind::Crescendo | ToolKind::Decrescendo => vec![
                row("Leise", self.ramp_low.to_string()),
                row("Laut", self.ramp_high.to_string()),
            ],
            ToolKind::Legato => {
                let mut rows = vec![row(
                    "Aktion",
                    match self.legato_action {
                        LegatoAction::Legato => "Legato",
                        LegatoAction::GridLength => "Länge = Raster",
                    }
                    .to_owned(),
                )];
                if self.legato_action == LegatoAction::Legato {
                    let pitch = if self.same_pitch {
                        "Gleiche"
                    } else {
                        "Beliebige"
                    };
                    rows.push(row("Tonhöhe", pitch.to_owned()));
                }
                rows
            }
            ToolKind::Arp => vec![
                row("Muster", self.arp_pattern.label().to_owned()),
                row("Rate", self.arp_rate.label().to_owned()),
                row("Gate", percent(u16::from(self.arp_gate))),
                row("Oktaven", self.arp_octaves.to_string()),
            ],
            ToolKind::Strum => vec![
                row(
                    "Richtung",
                    match self.strum_direction {
                        StrumDirection::Up => "Aufwärts",
                        StrumDirection::Down => "Abwärts",
                    }
                    .to_owned(),
                ),
                row(
                    "Einheit",
                    match self.strum_unit {
                        StrumUnit::Millis => "ms",
                        StrumUnit::Ticks => "Ticks",
                    }
                    .to_owned(),
                ),
                row(
                    "Versatz",
                    match self.strum_unit {
                        StrumUnit::Millis => format!("{} ms", self.strum_millis),
                        StrumUnit::Ticks => format!("{} Ticks", self.strum_ticks),
                    },
                ),
                row("Velocity pro Note", signed(self.strum_slope)),
                row("Verlauf", self.strum_curve.label().to_owned()),
            ],
            ToolKind::Split => vec![row("Teile je Note", self.split_parts.to_string())],
        };
        if has_selection && matches!(kind, ToolKind::Quantize | ToolKind::Humanize) {
            rows.push(only);
        }
        rows
    }

    /// Stellt Zeile `row` einen Schritt weiter (`dir` positiv) oder zurück (negativ),
    /// `coarse` macht größere Schritte. Werte bleiben in ihren Grenzen, Auswahlen laufen im Kreis.
    pub fn adjust(&mut self, kind: ToolKind, row: usize, dir: i32, coarse: bool) {
        let up = dir > 0;
        let by = |fine: i64, big: i64| if coarse { big } else { fine };
        let sign = if up { 1 } else { -1 };
        let nudge = |v: i64, fine: i64, big: i64, lo: i64, hi: i64| {
            (v + sign * by(fine, big)).clamp(lo, hi)
        };
        let small = |v: u8, fine, big, lo, hi| {
            u8::try_from(nudge(i64::from(v), fine, big, lo, hi)).unwrap_or(v)
        };
        match (kind, row) {
            (ToolKind::Quantize, 0) => {
                let choices = grid_choices();
                let at = choices.iter().position(|s| *s == self.snap).unwrap_or(0);
                let next = (at as i64 + sign).rem_euclid(choices.len().max(1) as i64);
                if let Some(snap) = usize::try_from(next).ok().and_then(|i| choices.get(i)) {
                    self.snap = *snap;
                }
            }
            (ToolKind::Quantize, 1) => self.strength = small(self.strength, 5, 25, 0, 100),
            (ToolKind::Quantize, 2) => self.swing = small(self.swing, 5, 25, 0, 100),
            (ToolKind::Quantize, 3) => {
                const ALL: [QuantizeTarget; 3] = [
                    QuantizeTarget::Starts,
                    QuantizeTarget::Ends,
                    QuantizeTarget::Both,
                ];
                let at = ALL.iter().position(|t| *t == self.target).unwrap_or(0) as i64;
                let next = usize::try_from((at + sign).rem_euclid(3)).unwrap_or(0);
                self.target = ALL.get(next).copied().unwrap_or(self.target);
            }
            (ToolKind::Quantize, 4) | (ToolKind::Humanize, 4) => {
                self.only_selected = !self.only_selected;
            }
            (ToolKind::Humanize, 0) => {
                let v = nudge(i64::from(self.timing), 1, 10, 0, MAX_TIMING);
                self.timing = u32::try_from(v).unwrap_or(self.timing);
            }
            (ToolKind::Humanize, 1) => {
                self.velocity_range = small(self.velocity_range, 1, 5, 0, MAX_VELOCITY_RANGE);
            }
            (ToolKind::Humanize, 2) => {
                self.length_percent =
                    small(self.length_percent, 1, 5, 0, i64::from(MAX_LENGTH_PERCENT));
            }
            (ToolKind::Humanize, 3) => {
                let v = nudge(
                    i64::try_from(self.seed).unwrap_or(0),
                    1,
                    10,
                    0,
                    i64::try_from(MAX_SEED).unwrap_or(0),
                );
                self.seed = u64::try_from(v).unwrap_or(self.seed);
            }
            (ToolKind::VelocityScale, 0) => {
                let v = nudge(i64::from(self.scale_percent), 5, 25, 1, MAX_SCALE);
                self.scale_percent = u16::try_from(v).unwrap_or(self.scale_percent);
            }
            (ToolKind::VelocitySet, 0) => {
                self.fixed_velocity = small(self.fixed_velocity, 1, 10, 1, 127);
            }
            (ToolKind::Crescendo | ToolKind::Decrescendo, 0) => {
                self.ramp_low = small(self.ramp_low, 1, 10, 1, 127);
            }
            (ToolKind::Crescendo | ToolKind::Decrescendo, 1) => {
                self.ramp_high = small(self.ramp_high, 1, 10, 1, 127);
            }
            (ToolKind::Legato, 0) => {
                self.legato_action = match self.legato_action {
                    LegatoAction::Legato => LegatoAction::GridLength,
                    LegatoAction::GridLength => LegatoAction::Legato,
                };
            }
            (ToolKind::Legato, 1) => self.same_pitch = !self.same_pitch,
            (ToolKind::Arp, 0) => {
                self.arp_pattern = cycle(&ArpPattern::ALL, self.arp_pattern, sign)
            }
            (ToolKind::Arp, 1) => self.arp_rate = cycle(&ArpRate::ALL, self.arp_rate, sign),
            (ToolKind::Arp, 2) => {
                let (lo, hi) = (i64::from(MIN_GATE), i64::from(MAX_GATE));
                self.arp_gate = small(self.arp_gate, 5, 25, lo, hi);
            }
            (ToolKind::Arp, 3) => {
                self.arp_octaves = small(self.arp_octaves, 1, 1, 1, i64::from(MAX_OCTAVES));
            }
            (ToolKind::Strum, 0) => {
                self.strum_direction = match self.strum_direction {
                    StrumDirection::Up => StrumDirection::Down,
                    StrumDirection::Down => StrumDirection::Up,
                };
            }
            (ToolKind::Strum, 1) => {
                self.strum_unit = match self.strum_unit {
                    StrumUnit::Millis => StrumUnit::Ticks,
                    StrumUnit::Ticks => StrumUnit::Millis,
                };
            }
            (ToolKind::Strum, 2) => match self.strum_unit {
                StrumUnit::Millis => {
                    let v = nudge(
                        i64::from(self.strum_millis),
                        1,
                        10,
                        0,
                        i64::from(MAX_MILLIS),
                    );
                    self.strum_millis = u32::try_from(v).unwrap_or(self.strum_millis);
                }
                StrumUnit::Ticks => {
                    let v = nudge(i64::from(self.strum_ticks), 1, 10, 0, i64::from(MAX_TICKS));
                    self.strum_ticks = u32::try_from(v).unwrap_or(self.strum_ticks);
                }
            },
            (ToolKind::Strum, 3) => {
                let max = i64::from(MAX_SLOPE);
                let v = nudge(i64::from(self.strum_slope), 1, 5, -max, max);
                self.strum_slope = i8::try_from(v).unwrap_or(self.strum_slope);
            }
            (ToolKind::Strum, 4) => {
                self.strum_curve = cycle(&StrumCurve::ALL, self.strum_curve, sign);
            }
            (ToolKind::Split, 0) => self.split_parts = cycle(&PARTS, self.split_parts, sign),
            _ => {}
        }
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
        let tempo = TempoMap::default();
        let time = SongTime {
            clip_start: Tick::ZERO,
            tempo: &tempo,
        };
        self.apply_timed(kind, notes, selected, meter, clip_len, time)
    }

    /// Wie [`ToolSettings::apply`], mit der Lage des Clips im Song und der Tempo Karte, nach
    /// der Strum Millisekunden in Ticks umrechnet.
    pub fn apply_timed(
        &mut self,
        kind: ToolKind,
        notes: &[Note],
        selected: &[usize],
        meter: TimeSig,
        clip_len: Tick,
        time: SongTime<'_>,
    ) -> Option<(Edited, &'static str)> {
        let grid = Grid {
            snap: self.snap,
            meter,
            phase: bar_phase(time.tempo, time.clip_start),
        };
        let some = targets(notes, selected, self.only_selected);
        let on_selection = targets(notes, selected, true);
        let (edited, label) = match kind {
            ToolKind::Quantize => {
                let opts = QuantizeOptions {
                    grid,
                    strength: self.strength,
                    swing: self.swing,
                    target: self.target,
                };
                (
                    quantize_with(notes, &some, selected, opts),
                    NotesEdit::QUANTIZE,
                )
            }
            ToolKind::Humanize => {
                let opts = HumanizeOptions {
                    timing: self.timing,
                    velocity: self.velocity_range,
                    length_percent: self.length_percent,
                    seed: self.seed,
                };
                self.seed = self.seed.wrapping_add(1);
                (
                    humanize(notes, &some, selected, opts, clip_len),
                    NotesEdit::HUMANIZE,
                )
            }
            ToolKind::VelocityScale => (
                scale_velocity(notes, &on_selection, selected, self.scale_percent),
                NotesEdit::VELOCITY_SCALE,
            ),
            ToolKind::VelocitySet => (
                fix_velocity(notes, &on_selection, selected, self.fixed_velocity),
                NotesEdit::VELOCITY_SET,
            ),
            ToolKind::Crescendo => (
                ramp_over(
                    notes,
                    &on_selection,
                    selected,
                    self.ramp_low,
                    self.ramp_high,
                ),
                NotesEdit::CRESCENDO,
            ),
            ToolKind::Decrescendo => (
                ramp_over(
                    notes,
                    &on_selection,
                    selected,
                    self.ramp_high,
                    self.ramp_low,
                ),
                NotesEdit::DECRESCENDO,
            ),
            ToolKind::Legato => match self.legato_action {
                LegatoAction::Legato => (
                    legato(notes, &on_selection, selected, self.same_pitch),
                    NotesEdit::LEGATO,
                ),
                LegatoAction::GridLength => (
                    set_lengths(notes, &on_selection, selected, grid),
                    NotesEdit::LENGTHS,
                ),
            },
            ToolKind::Arp => {
                let opts = ArpOptions {
                    pattern: self.arp_pattern,
                    rate: self.arp_rate,
                    gate: self.arp_gate,
                    octaves: self.arp_octaves,
                    seed: self.seed,
                };
                if self.arp_pattern == ArpPattern::Random {
                    self.seed = self.seed.wrapping_add(1);
                }
                (
                    arpeggiate(notes, &on_selection, selected, opts),
                    NotesEdit::ARP,
                )
            }
            ToolKind::Strum => {
                let opts = StrumOptions {
                    direction: self.strum_direction,
                    unit: self.strum_unit,
                    amount: match self.strum_unit {
                        StrumUnit::Millis => self.strum_millis,
                        StrumUnit::Ticks => self.strum_ticks,
                    },
                    velocity_slope: self.strum_slope,
                    curve: self.strum_curve,
                };
                (
                    strum(notes, &on_selection, selected, opts, time, clip_len),
                    NotesEdit::STRUM,
                )
            }
            ToolKind::Split => (
                split(notes, &on_selection, self.split_parts),
                NotesEdit::SPLIT,
            ),
        };
        (edited.notes != notes).then_some((edited, label))
    }
}

/// Der Nachbar von `current` in `all`, `sign` positiv vor, sonst zurück, im Kreis.
fn cycle<T: Copy + PartialEq>(all: &[T], current: T, sign: i64) -> T {
    let len = i64::try_from(all.len()).unwrap_or(1).max(1);
    let at = all.iter().position(|x| *x == current).unwrap_or(0);
    let next = (i64::try_from(at).unwrap_or(0) + sign).rem_euclid(len);
    usize::try_from(next)
        .ok()
        .and_then(|i| all.get(i))
        .copied()
        .unwrap_or(current)
}

/// Zahl mit Vorzeichen, Minus als echtes Minuszeichen: "+5", "0", "−5".
fn signed(v: i8) -> String {
    match v {
        0 => "0".to_owned(),
        v if v > 0 => format!("+{v}"),
        v => format!("−{}", v.unsigned_abs()),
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
    fn the_other_dialogs_have_their_rows() {
        let s = ToolSettings::default();
        assert_eq!(
            labels(&s.rows(ToolKind::Humanize, true)),
            vec![
                "Zeit ± (Ticks)",
                "Velocity ±",
                "Länge ± (%)",
                "Startwert",
                "Nur ausgewählte Noten"
            ]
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
    fn adopting_the_grid_ignores_off() {
        let mut s = ToolSettings::default();
        s.adopt_grid(Snap::Div(8));
        assert_eq!(s.snap, Snap::Div(8));
        s.adopt_grid(Snap::Off);
        assert_eq!(s.snap, Snap::Div(8));
    }

    #[test]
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

    fn chord(start: u64) -> Vec<Note> {
        [60, 64, 67]
            .iter()
            .map(|p| Note {
                start: Tick(start),
                length: Tick(PPQ),
                pitch: *p,
                velocity: 100,
            })
            .collect()
    }

    #[test]
    fn arp_and_strum_have_titles_and_rows() {
        let s = ToolSettings::default();
        assert_eq!(ToolKind::Arp.title(), "Arpeggio");
        assert_eq!(ToolKind::Strum.title(), "Strum");
        let arp = s.rows(ToolKind::Arp, true);
        assert_eq!(labels(&arp), vec!["Muster", "Rate", "Gate", "Oktaven"]);
        let values: Vec<&str> = arp.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(values, vec!["Aufwärts", "1/16", "80 %", "1"]);
        let strum = s.rows(ToolKind::Strum, true);
        assert_eq!(
            labels(&strum),
            vec![
                "Richtung",
                "Einheit",
                "Versatz",
                "Velocity pro Note",
                "Verlauf"
            ]
        );
        let values: Vec<&str> = strum.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(values, vec!["Aufwärts", "ms", "15 ms", "0", "Gleichmäßig"]);
        let mut ticks = s.clone();
        ticks.strum_unit = StrumUnit::Ticks;
        ticks.strum_slope = -5;
        let values: Vec<String> = ticks
            .rows(ToolKind::Strum, false)
            .into_iter()
            .map(|r| r.value)
            .collect();
        assert_eq!(values[1], "Ticks");
        assert_eq!(values[2], "20 Ticks");
        assert_eq!(values[3], "−5");
    }

    #[test]
    fn arp_settings_cycle_and_clamp() {
        let mut s = ToolSettings::default();
        s.adjust(ToolKind::Arp, 0, 1, false);
        assert_eq!(s.arp_pattern, ArpPattern::Down);
        s.adjust(ToolKind::Arp, 0, -1, false);
        s.adjust(ToolKind::Arp, 0, -1, false);
        assert_eq!(s.arp_pattern, ArpPattern::Random);
        s.adjust(ToolKind::Arp, 1, 1, false);
        assert_eq!(s.arp_rate, ArpRate::ThirtySecond);
        for _ in 0..30 {
            s.adjust(ToolKind::Arp, 2, 1, true);
        }
        assert_eq!(s.arp_gate, 100);
        for _ in 0..30 {
            s.adjust(ToolKind::Arp, 2, -1, true);
        }
        assert_eq!(s.arp_gate, super::super::arp::MIN_GATE);
        for _ in 0..5 {
            s.adjust(ToolKind::Arp, 3, 1, false);
        }
        assert_eq!(s.arp_octaves, 3);
        for _ in 0..5 {
            s.adjust(ToolKind::Arp, 3, -1, false);
        }
        assert_eq!(s.arp_octaves, 1);
    }

    #[test]
    fn strum_settings_toggle_and_clamp_per_unit() {
        let mut s = ToolSettings::default();
        s.adjust(ToolKind::Strum, 0, 1, false);
        assert_eq!(s.strum_direction, StrumDirection::Down);
        s.adjust(ToolKind::Strum, 2, 1, false);
        assert_eq!(s.strum_millis, 16);
        s.adjust(ToolKind::Strum, 1, 1, false);
        assert_eq!(s.strum_unit, StrumUnit::Ticks);
        s.adjust(ToolKind::Strum, 2, 1, true);
        assert_eq!(s.strum_ticks, 30);
        assert_eq!(s.strum_millis, 16);
        for _ in 0..100 {
            s.adjust(ToolKind::Strum, 2, 1, true);
        }
        assert_eq!(s.strum_ticks, super::super::strum::MAX_TICKS);
        for _ in 0..100 {
            s.adjust(ToolKind::Strum, 3, -1, true);
        }
        assert_eq!(s.strum_slope, -super::super::strum::MAX_SLOPE);
        for _ in 0..100 {
            s.adjust(ToolKind::Strum, 3, 1, true);
        }
        assert_eq!(s.strum_slope, super::super::strum::MAX_SLOPE);
    }

    #[test]
    fn applying_arp_is_one_undoable_notes_edit() {
        use crate::history::Edit;
        use crate::piano_roll::NotesEdit;
        use rustdaw_model::{Clip, ClipContent, ClipId, Project, Rgb, Track, TrackId, TrackKind};

        let mut s = ToolSettings::default();
        let notes = chord(0);
        let (out, label) = s
            .apply(ToolKind::Arp, &notes, &[], TimeSig::COMMON, LEN)
            .must();
        assert_eq!(label, "Arpeggio");
        assert_eq!(out.notes.len(), 4);
        // Als ein Edit angewendet und zurückgenommen steht die alte Liste wieder da.
        let mut project = Project::new("T");
        let mut track = Track::new(TrackId(1), "Keys", Rgb(1, 2, 3), TrackKind::Midi);
        track.clips.push(Clip {
            comp_of: None,
            id: ClipId(1),
            start: Tick::ZERO,
            length: LEN,
            offset: Tick::ZERO,
            name: "C".into(),
            color: None,
            content: ClipContent::Midi {
                notes: notes.clone(),
            },
        });
        project.tracks.push(track);
        let edit = NotesEdit {
            track: TrackId(1),
            clip: ClipId(1),
            before: notes.clone(),
            after: out.notes.clone(),
            lengths: None,
            label,
        };
        let stored = |p: &Project| match &p.tracks[0].clips[0].content {
            ClipContent::Midi { notes } => notes.clone(),
            ClipContent::Audio { .. } => Vec::new(),
        };
        edit.apply_project(&mut project);
        assert_eq!(stored(&project), out.notes);
        edit.revert_project(&mut project);
        assert_eq!(stored(&project), notes);
    }

    #[test]
    fn random_arp_counts_the_seed_up_and_others_keep_it() {
        let mut s = ToolSettings::default();
        let notes = chord(0);
        s.apply(ToolKind::Arp, &notes, &[], TimeSig::COMMON, LEN);
        assert_eq!(s.seed, 1);
        s.arp_pattern = ArpPattern::Random;
        let a = s.apply(ToolKind::Arp, &notes, &[], TimeSig::COMMON, LEN);
        assert_eq!(s.seed, 2);
        let b = s.apply(ToolKind::Arp, &notes, &[], TimeSig::COMMON, LEN);
        assert!(a.is_some() && b.is_some());
    }

    #[test]
    fn applying_strum_converts_millis_with_the_tempo_map() {
        let mut s = ToolSettings {
            strum_millis: 25,
            ..ToolSettings::default()
        };
        let notes = chord(0);
        let mut map = TempoMap::new(60.0, TimeSig::COMMON);
        map.set_tempo(Tick(PPQ * 4), 120.0);
        let time = SongTime {
            clip_start: Tick(PPQ * 4),
            tempo: &map,
        };
        let (out, label) = s
            .apply_timed(ToolKind::Strum, &notes, &[], TimeSig::COMMON, LEN, time)
            .must();
        assert_eq!(label, "Strum");
        let starts: Vec<u64> = out.notes.iter().map(|x| x.start.0).collect();
        assert_eq!(starts, vec![0, 48, 96]);
        // Ohne Akkord gibt es nichts zu tun.
        let lone = vec![n(0, 100, 80)];
        assert!(
            s.apply_timed(ToolKind::Strum, &lone, &[], TimeSig::COMMON, LEN, time)
                .is_none()
        );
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

    #[test]
    fn humanize_shows_and_edits_the_length_range_and_the_seed() {
        let mut s = ToolSettings::default();
        let rows = s.rows(ToolKind::Humanize, false);
        assert_eq!(rows[2].value, "0");
        assert_eq!(rows[3].value, "1");
        s.adjust(ToolKind::Humanize, 2, 1, true);
        assert_eq!(s.length_percent, 5);
        for _ in 0..100 {
            s.adjust(ToolKind::Humanize, 2, 1, true);
        }
        assert_eq!(s.length_percent, 100);
        s.adjust(ToolKind::Humanize, 3, 1, true);
        assert_eq!(s.seed, 11);
        for _ in 0..5 {
            s.adjust(ToolKind::Humanize, 3, -1, true);
        }
        assert_eq!(s.seed, 0);
        // Die letzte Zeile bleibt der Schalter für die Auswahl.
        let before = s.only_selected;
        s.adjust(ToolKind::Humanize, 4, 1, false);
        assert_ne!(s.only_selected, before);
    }

    #[test]
    fn the_dialog_seed_decides_the_result_and_counts_up_after_applying() {
        let notes: Vec<Note> = (0..8).map(|i| n(1000 + i * 100, 400, 80)).collect();
        let mut a = ToolSettings {
            timing: 30,
            length_percent: 30,
            seed: 7,
            ..ToolSettings::default()
        };
        let mut b = a.clone();
        let first = a.apply(ToolKind::Humanize, &notes, &[], TimeSig::COMMON, LEN);
        let again = b.apply(ToolKind::Humanize, &notes, &[], TimeSig::COMMON, LEN);
        assert_eq!(first, again);
        assert_eq!(a.seed, 8);
        let lengths: Vec<u64> = first
            .map(|(e, _)| e.notes.iter().map(|x| x.length.0).collect())
            .unwrap_or_default();
        assert!(lengths.iter().any(|l| *l != 400));
    }

    #[test]
    fn strum_curve_cycles_and_reaches_the_options() {
        let mut s = ToolSettings::default();
        s.adjust(ToolKind::Strum, 4, 1, false);
        assert_eq!(s.strum_curve, StrumCurve::EaseIn);
        s.adjust(ToolKind::Strum, 4, 1, false);
        s.adjust(ToolKind::Strum, 4, 1, false);
        assert_eq!(s.strum_curve, StrumCurve::Linear);
        s.adjust(ToolKind::Strum, 4, -1, false);
        assert_eq!(s.strum_curve, StrumCurve::EaseOut);
        s.strum_unit = StrumUnit::Ticks;
        s.strum_ticks = 30;
        let map = TempoMap::new(120.0, TimeSig::COMMON);
        let time = SongTime {
            clip_start: Tick::ZERO,
            tempo: &map,
        };
        let chord: Vec<Note> = [60, 64, 67, 71]
            .iter()
            .map(|p| Note {
                pitch: *p,
                ..n(0, 960, 100)
            })
            .collect();
        let out = s
            .apply_timed(ToolKind::Strum, &chord, &[], TimeSig::COMMON, LEN, time)
            .map(|(e, _)| e.notes);
        let starts: Vec<u64> = out.unwrap_or_default().iter().map(|x| x.start.0).collect();
        assert_eq!(starts, vec![0, 50, 80, 90]);
    }
}
