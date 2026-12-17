//! Offline Akkord Erkennung aus Audio: Chromagramm, Schablonen, Viterbi und Tonart.
//!
//! Läuft nie im Audio Thread, es wird allokiert. Gedacht für das Akkord Erkennung Panel, siehe
//! [0035-akkord-erkennung.md](../../../docs/decisions/0035-akkord-erkennung.md). Die Typen
//! sind bewusst lokal gehalten und hängen nicht vom Theorie Modul ab.

/// Akkordart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Quality {
    Major,
    Minor,
    Dominant7,
    Major7,
    Minor7,
    Diminished,
    Augmented,
    Sus2,
    Sus4,
}

/// Ein Akkord aus Grundton (Tonklasse 0 = C bis 11 = H) und Art.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub root: u8,
    pub quality: Quality,
}

/// Ein Abschnitt mit gleichbleibendem Akkord. `chord` ist `None` für "kein Akkord" (Stille,
/// Geräusch, nicht harmonisches Material).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChordSegment {
    pub start_sec: f64,
    pub end_sec: f64,
    pub chord: Option<Chord>,
    /// Zuverlässigkeit in `[0, 1]`, mittlere Ähnlichkeit des Abschnitts zur Schablone.
    pub confidence: f32,
}

/// Tongeschlecht der Tonart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Major,
    Minor,
}

/// Geschätzte Tonart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    /// Tonklasse 0 = C bis 11 = H.
    pub tonic: u8,
    pub mode: Mode,
    /// Korrelation mit dem Profil in `[-1, 1]`.
    pub correlation: f32,
}

/// Ergebnis der Analyse.
#[derive(Debug, Clone, PartialEq)]
pub struct ChordAnalysis {
    /// Lückenlos aufeinanderfolgende Abschnitte von 0 bis zum Ende der Eingabe.
    pub segments: Vec<ChordSegment>,
    /// `None`, wenn kein tonales Material vorliegt.
    pub key: Option<Key>,
}

/// Analysiert interleaved Samples. Leer bzw. `key == None` bei Stille, 0 Kanälen, Abtastrate 0
/// oder Eingabe unter einem Fenster (etwa 0,19 s).
pub fn analyze_chords(_samples: &[f32], _channels: usize, _sample_rate: u32) -> ChordAnalysis {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 44_100;

    fn freq(midi: f64, cents: f64) -> f64 {
        440.0 * 2f64.powf((midi - 69.0 + cents / 100.0) / 12.0)
    }

    /// Summe von Sinus Tönen mit vier Obertönen (Amplitude 1/h), `secs` lang.
    fn tone_mix(notes: &[u8], secs: f64, cents: f64) -> Vec<f32> {
        let n = (secs * f64::from(SR)) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(SR);
                let mut s = 0.0;
                for &m in notes {
                    for h in 1..=4 {
                        s += (2.0
                            * std::f64::consts::PI
                            * freq(f64::from(m), cents)
                            * f64::from(h)
                            * t)
                            .sin()
                            / f64::from(h);
                    }
                }
                (s / (notes.len() as f64 * 2.0)) as f32
            })
            .collect()
    }

    fn song(parts: &[(&[u8], f64)]) -> Vec<f32> {
        parts
            .iter()
            .flat_map(|(n, s)| tone_mix(n, *s, 0.0))
            .collect()
    }

    const C: &[u8] = &[48, 60, 64, 67];
    const F: &[u8] = &[53, 65, 69, 72];
    const G: &[u8] = &[55, 67, 71, 74];
    const AM: &[u8] = &[45, 57, 60, 64];
    const G7: &[u8] = &[43, 55, 59, 62, 65];
    const FSM: &[u8] = &[42, 54, 57, 61];

    fn chord(root: u8, quality: Quality) -> Option<Chord> {
        Some(Chord { root, quality })
    }

    fn single(notes: &[u8], cents: f64) -> Option<Chord> {
        let out = analyze_chords(&tone_mix(notes, 3.0, cents), 1, SR);
        let longest = out
            .segments
            .iter()
            .max_by(|a, b| (a.end_sec - a.start_sec).total_cmp(&(b.end_sec - b.start_sec)))
            .expect("segments");
        longest.chord
    }

    #[test]
    fn detects_single_chords() {
        assert_eq!(single(C, 0.0), chord(0, Quality::Major));
        assert_eq!(single(AM, 0.0), chord(9, Quality::Minor));
        assert_eq!(single(G7, 0.0), chord(7, Quality::Dominant7));
        assert_eq!(single(FSM, 0.0), chord(6, Quality::Minor));
    }

    #[test]
    fn tolerates_detuning() {
        assert_eq!(single(C, 35.0), chord(0, Quality::Major));
        assert_eq!(single(AM, -40.0), chord(9, Quality::Minor));
    }

    #[test]
    fn finds_changes_at_known_times() {
        let out = analyze_chords(&song(&[(C, 2.0), (AM, 2.0), (G7, 2.0)]), 1, SR);
        let chords: Vec<_> = out.segments.iter().map(|s| s.chord).collect();
        assert_eq!(
            chords,
            vec![
                chord(0, Quality::Major),
                chord(9, Quality::Minor),
                chord(7, Quality::Dominant7)
            ]
        );
        assert!(out.segments[0].start_sec.abs() < 1e-9);
        assert!((out.segments[0].end_sec - 2.0).abs() < 0.25);
        assert!((out.segments[1].end_sec - 4.0).abs() < 0.25);
        assert!((out.segments[2].end_sec - 6.0).abs() < 0.05);
        for w in out.segments.windows(2) {
            assert_eq!(w[0].end_sec, w[1].start_sec);
        }
        assert!(
            out.segments
                .iter()
                .all(|s| (0.0..=1.0).contains(&s.confidence))
        );
    }

    #[test]
    fn silence_is_no_chord() {
        let out = analyze_chords(&vec![0.0; SR as usize * 2], 1, SR);
        assert!(out.segments.iter().all(|s| s.chord.is_none()));
        assert_eq!(out.key, None);
        let gap = song(&[(C, 1.5)])
            .into_iter()
            .chain(vec![0.0; SR as usize * 2])
            .chain(tone_mix(G, 1.5, 0.0))
            .collect::<Vec<_>>();
        let chords: Vec<_> = analyze_chords(&gap, 1, SR)
            .segments
            .iter()
            .map(|s| s.chord)
            .collect();
        assert_eq!(
            chords,
            vec![chord(0, Quality::Major), None, chord(7, Quality::Major)]
        );
    }

    #[test]
    fn degenerate_input_is_empty() {
        for out in [
            analyze_chords(&[], 1, SR),
            analyze_chords(&[0.5; 100], 1, SR),
            analyze_chords(&tone_mix(C, 2.0, 0.0), 0, SR),
            analyze_chords(&tone_mix(C, 2.0, 0.0), 1, 0),
        ] {
            assert!(out.segments.is_empty());
            assert_eq!(out.key, None);
        }
        let nan = vec![f32::NAN; SR as usize];
        assert!(analyze_chords(&nan, 1, SR).key.is_none());
    }

    #[test]
    fn stereo_is_mixed_down() {
        let mono = tone_mix(C, 2.0, 0.0);
        let stereo: Vec<f32> = mono.iter().flat_map(|&s| [s, s]).collect();
        let out = analyze_chords(&stereo, 2, SR);
        assert_eq!(out.segments[0].chord, chord(0, Quality::Major));
    }

    #[test]
    fn key_of_one_four_five_one() {
        let out = analyze_chords(&song(&[(C, 2.0), (F, 2.0), (G, 2.0), (C, 2.0)]), 1, SR);
        let key = out.key.expect("key");
        assert_eq!((key.tonic, key.mode), (0, Mode::Major));
        assert!(key.correlation > 0.5);
    }

    #[test]
    fn key_of_minor_progression() {
        let dm: &[u8] = &[50, 62, 65, 69];
        let e: &[u8] = &[52, 64, 68, 71];
        let out = analyze_chords(&song(&[(AM, 2.0), (dm, 2.0), (e, 2.0), (AM, 2.0)]), 1, SR);
        let key = out.key.expect("key");
        assert_eq!((key.tonic, key.mode), (9, Mode::Minor));
    }
}
