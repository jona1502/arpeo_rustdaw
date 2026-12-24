//! Akkord Erkennung für die Oberfläche: dekodiert den Bereich einer Datei zu Mono, fragt
//! `analysis` und benennt die Akkorde in der Schreibweise der erkannten Tonart.
//!
//! Der Aufruf läuft im Hintergrund Task der Oberfläche, nie im Audio Thread.

use std::path::Path;

use rustdaw_analysis::theory::{self, ChordQuality, PitchClass};
use rustdaw_analysis::{
    Chord, ChordAnalysis, Key, Mode, Quality, analyze_chords, chord_label, key_label,
};
use rustdaw_model::{ChordSym, KeyMode};
use rustdaw_ui::chords::{ChordAnalyzer, ChordReport, ChordSpan};
use rustdaw_ui::song::chord_names::from_theory;

use crate::tempo_decode::decode_mono;

/// Längstes Material in Sekunden, das ab Dateianfang dekodiert wird. Schützt den Speicher bei
/// sehr langen Dateien (Mono, 44,1 kHz: rund 160 MB).
pub const MAX_DECODE_SECONDS: f64 = 900.0;

/// Der erkannte Akkord als Zahlen der Akkord Spur (ADR 0042).
fn sym_of(chord: Chord) -> ChordSym {
    let quality = match chord.quality {
        Quality::Major => ChordQuality::Major,
        Quality::Minor => ChordQuality::Minor,
        Quality::Dominant7 => ChordQuality::Dominant7,
        Quality::Major7 => ChordQuality::Major7,
        Quality::Minor7 => ChordQuality::Minor7,
        Quality::Diminished => ChordQuality::Diminished,
        Quality::Augmented => ChordQuality::Augmented,
        Quality::Sus2 => ChordQuality::Sus2,
        Quality::Sus4 => ChordQuality::Sus4,
    };
    from_theory(theory::Chord::new(PitchClass::new(chord.root), quality))
}

/// Die erkannte Tonart als Grundton und Geschlecht.
fn key_of(key: Key) -> (u8, KeyMode) {
    let mode = match key.mode {
        Mode::Major => KeyMode::Major,
        Mode::Minor => KeyMode::Minor,
    };
    (key.tonic % 12, mode)
}

/// Ein Ergebnis der Analyse als Bericht für die Oberfläche: Namen in der Schreibweise der
/// Tonart, Zeiten unverändert.
pub fn report_from(analysis: &ChordAnalysis) -> ChordReport {
    let key = analysis.key;
    ChordReport {
        key: key.map(key_label),
        key_sym: key.map(key_of),
        spans: analysis
            .segments
            .iter()
            .map(|s| ChordSpan {
                start_sec: s.start_sec,
                end_sec: s.end_sec,
                label: s.chord.map(|c| chord_label(c, key)),
                sym: s.chord.map(sym_of),
                confidence: s.confidence,
            })
            .collect(),
    }
}

/// Schneidet `len_sec` Sekunden ab `start_sec` aus Mono Samples. Ein Bereich hinter dem Ende ist
/// leer.
pub fn slice_range(samples: &[f32], rate: u32, start_sec: f64, len_sec: f64) -> &[f32] {
    let at = |sec: f64| ((sec.max(0.0) * f64::from(rate)).round() as usize).min(samples.len());
    let start = at(start_sec);
    let end = at(start_sec + len_sec.max(0.0)).max(start);
    &samples[start..end]
}

/// Die Akkord Erkennung der Oberfläche.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnalysisChords;

impl ChordAnalyzer for AnalysisChords {
    fn analyze(&self, path: &Path, start_sec: f64, len_sec: f64) -> Result<ChordReport, String> {
        let wanted = (start_sec + len_sec).min(MAX_DECODE_SECONDS);
        let (samples, rate) = decode_mono(path, wanted)?;
        let part = slice_range(&samples, rate, start_sec, len_sec);
        if part.is_empty() {
            return Err("kein Audio im Bereich".to_string());
        }
        Ok(report_from(&analyze_chords(part, 1, rate)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_analysis::ChordSegment;

    fn segment(start: f64, end: f64, chord: Option<Chord>) -> ChordSegment {
        ChordSegment {
            start_sec: start,
            end_sec: end,
            chord,
            confidence: 0.7,
        }
    }

    #[test]
    fn names_follow_the_spelling_of_the_key() {
        let analysis = ChordAnalysis {
            segments: vec![
                segment(
                    0.0,
                    1.0,
                    Some(Chord {
                        root: 10,
                        quality: Quality::Major,
                    }),
                ),
                segment(1.0, 2.0, None),
            ],
            key: Some(Key {
                tonic: 5,
                mode: Mode::Major,
                correlation: 0.9,
            }),
        };
        let report = report_from(&analysis);
        assert_eq!(report.key.as_deref(), Some("F Major"));
        assert_eq!(report.spans[0].label.as_deref(), Some("Bb"));
        assert_eq!(report.spans[1].label, None);
        assert_eq!(
            (report.spans[1].start_sec, report.spans[1].end_sec),
            (1.0, 2.0)
        );
        assert!((report.spans[0].confidence - 0.7).abs() < f32::EPSILON);
    }

    #[test]
    fn chords_and_key_come_as_numbers_for_the_chord_track() {
        let analysis = ChordAnalysis {
            segments: vec![segment(
                0.0,
                1.0,
                Some(Chord {
                    root: 9,
                    quality: Quality::Minor7,
                }),
            )],
            key: Some(Key {
                tonic: 9,
                mode: Mode::Minor,
                correlation: 0.9,
            }),
        };
        let report = report_from(&analysis);
        let sym = report.spans[0].sym.expect("Akkord");
        assert_eq!((sym.root, sym.bass), (9, None));
        assert_eq!(rustdaw_ui::song::chord_names::chord_name(sym, false), "Am7");
        assert_eq!(report.key_sym, Some((9, KeyMode::Minor)));
    }

    #[test]
    fn slicing_takes_the_requested_range() {
        let samples: Vec<f32> = (0..100).map(|i| i as f32).collect();
        assert_eq!(slice_range(&samples, 10, 2.0, 3.0).first(), Some(&20.0));
        assert_eq!(slice_range(&samples, 10, 2.0, 3.0).len(), 30);
    }

    #[test]
    fn slicing_past_the_end_is_empty_or_short() {
        let samples = vec![0.0f32; 100];
        assert!(slice_range(&samples, 10, 20.0, 1.0).is_empty());
        assert_eq!(slice_range(&samples, 10, 9.0, 5.0).len(), 10);
    }
}
