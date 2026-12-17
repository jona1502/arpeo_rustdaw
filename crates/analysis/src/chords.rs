//! Offline Akkord Erkennung aus Audio: Chromagramm, Schablonen, Viterbi und Tonart.
//!
//! Läuft nie im Audio Thread, es wird allokiert. Gedacht für das Akkord Erkennung Panel, siehe
//! [0035-akkord-erkennung.md](../../../docs/decisions/0035-akkord-erkennung.md). Die Typen
//! sind bewusst lokal gehalten und hängen nicht vom Theorie Modul ab.

use realfft::RealFftPlanner;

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

/// Länge des Analysefensters in Sekunden (gerundet auf eine Zweierpotenz an Samples).
const WINDOW_SECONDS: f64 = 0.186;
/// Frequenzbereich der berücksichtigten Spektrumsspitzen in Hz.
const FREQ_MIN: f64 = 65.0;
const FREQ_MAX: f64 = 4200.0;
/// Spitzen unter diesem Anteil der größten Spitze des Fensters zählen nicht.
const PEAK_FLOOR: f32 = 0.05;
/// Stauchung der Beträge im Chromagramm.
const COMPRESS: f32 = 0.7;
/// Halbe Breite der Glättung des Chromagramms in Fenstern.
const SMOOTH_HALF: usize = 2;
/// Effektivwert, unter dem ein Fenster still ist (absolut und relativ zum lautesten Fenster).
const SILENCE_RMS: f32 = 1e-3;
const SILENCE_REL: f32 = 0.01;
/// Ähnlichkeit, die "kein Akkord" in nicht stillen Fenstern erhält.
const NO_CHORD_SIM: f32 = 0.6;
/// Gewicht der Ähnlichkeit gegenüber der Wechselstrafe im Viterbi Verfahren.
const BETA: f32 = 1.0;
/// Strafe für einen Akkordwechsel, in Einheiten der Ähnlichkeit.
const SWITCH_PENALTY: f32 = 1.5;
/// Gewicht des Grundtons in den Schablonen (Terz, Quinte usw. haben 1).
const ROOT_WEIGHT: f32 = 1.2;

/// Schablonen: Art, Intervalle in Halbtönen über dem Grundton, Vorzug gegenüber seltenen Arten.
const TEMPLATES: [(Quality, &[usize], f32); 9] = [
    (Quality::Major, &[0, 4, 7], 1.0),
    (Quality::Minor, &[0, 3, 7], 1.0),
    (Quality::Dominant7, &[0, 4, 7, 10], 0.98),
    (Quality::Major7, &[0, 4, 7, 11], 0.97),
    (Quality::Minor7, &[0, 3, 7, 10], 0.98),
    (Quality::Diminished, &[0, 3, 6], 0.96),
    (Quality::Augmented, &[0, 4, 8], 0.96),
    (Quality::Sus2, &[0, 2, 7], 0.96),
    (Quality::Sus4, &[0, 5, 7], 0.96),
];
const NONE_STATE: usize = TEMPLATES.len() * 12;

/// Krumhansl Kessler Profile für Dur und Moll (Tonika zuerst).
const MAJOR_PROFILE: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR_PROFILE: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Analysiert interleaved Samples. Leer bzw. `key == None` bei Stille, 0 Kanälen, Abtastrate 0
/// oder Eingabe unter einem Fenster (etwa 0,19 s).
///
/// Verfahren: Mono Mischung, STFT (Hann, Fenster 0,19 s, Schritt ein Viertel), Spitzen im
/// Spektrum mit parabolischer Verfeinerung, Stimmung aus den Abweichungen der Spitzen von
/// Halbtönen, Chromagramm mit 12 Klassen (log Frequenz Abbildung, gestauchte Beträge),
/// Glättung, Kosinus Ähnlichkeit zu 9 Arten mal 12 Grundtönen plus "kein Akkord", Viterbi mit
/// fester Wechselstrafe. Die Tonart ist die beste Korrelation der summierten Chromas mit den
/// Krumhansl Profilen.
pub fn analyze_chords(samples: &[f32], channels: usize, sample_rate: u32) -> ChordAnalysis {
    let empty = ChordAnalysis {
        segments: Vec::new(),
        key: None,
    };
    if channels == 0 || sample_rate == 0 {
        return empty;
    }
    let mono: Vec<f32> = samples
        .chunks_exact(channels)
        .map(|f| {
            f.iter()
                .map(|&s| if s.is_finite() { s } else { 0.0 })
                .sum::<f32>()
                / channels as f32
        })
        .collect();
    let window = (WINDOW_SECONDS * f64::from(sample_rate))
        .log2()
        .round()
        .exp2() as usize;
    let window = window.max(256);
    if mono.len() < window {
        return empty;
    }
    let hop = window / 4;
    let frames = frame_peaks(&mono, window, hop, sample_rate);
    let tuning = estimate_tuning(&frames);
    let chroma = smooth(&frames, tuning);
    let sr = f64::from(sample_rate);
    let times = |frame: usize| (frame * hop) as f64 / sr + (window - hop) as f64 / (2.0 * sr);
    let duration = mono.len() as f64 / sr;
    let states = viterbi(&chroma);
    let segments = to_segments(&states, &chroma, &times, duration);
    ChordAnalysis {
        segments,
        key: estimate_key(&chroma),
    }
}

/// Spektrumsspitzen eines Fensters.
struct Frame {
    rms: f32,
    /// (Tonhöhe in MIDI Halbtönen, Betrag)
    peaks: Vec<(f32, f32)>,
}

fn frame_peaks(mono: &[f32], window: usize, hop: usize, sample_rate: u32) -> Vec<Frame> {
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(window);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let hann: Vec<f32> = (0..window)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / window as f32).cos())
        .collect();
    let bin_hz = f64::from(sample_rate) / window as f64;
    let lo = ((FREQ_MIN / bin_hz).floor() as usize).max(1);
    let hi = ((FREQ_MAX / bin_hz).ceil() as usize).min(window / 2 - 1);
    let count = (mono.len() - window) / hop + 1;
    let mut out = Vec::with_capacity(count);
    let mut mags = vec![0.0f32; window / 2 + 1];
    for n in 0..count {
        let chunk = &mono[n * hop..n * hop + window];
        let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / window as f32).sqrt();
        for ((x, &s), w) in input.iter_mut().zip(chunk).zip(&hann) {
            *x = s * w;
        }
        if fft
            .process_with_scratch(&mut input, &mut spectrum, &mut scratch)
            .is_err()
        {
            out.push(Frame {
                rms: 0.0,
                peaks: Vec::new(),
            });
            continue;
        }
        for (m, c) in mags.iter_mut().zip(&spectrum) {
            *m = c.norm();
        }
        let top = mags[lo..=hi].iter().copied().fold(0.0, f32::max);
        let mut peaks = Vec::new();
        if top > 0.0 {
            for k in lo..=hi {
                let (a, b, c) = (mags[k - 1], mags[k], mags[k + 1]);
                if b <= a || b < c || b < PEAK_FLOOR * top {
                    continue;
                }
                let denom = a - 2.0 * b + c;
                let delta = if denom.abs() > f32::EPSILON {
                    (0.5 * (a - c) / denom).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
                let hz = (k as f64 + f64::from(delta)) * bin_hz;
                peaks.push(((69.0 + 12.0 * (hz / 440.0).log2()) as f32, b / top));
            }
        }
        out.push(Frame { rms, peaks });
    }
    out
}

/// Stimmung in Halbtönen, `[-0.5, 0.5)`: gewichtetes Kreismittel der Abweichungen der Spitzen
/// vom nächsten Halbton.
fn estimate_tuning(frames: &[Frame]) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for &(pitch, mag) in frames.iter().flat_map(|f| &f.peaks) {
        let angle = std::f64::consts::TAU * f64::from(pitch);
        re += f64::from(mag) * angle.cos();
        im += f64::from(mag) * angle.sin();
    }
    if re == 0.0 && im == 0.0 {
        return 0.0;
    }
    (im.atan2(re) / std::f64::consts::TAU) as f32
}

/// Chromagramm je Fenster, geglättet und auf Länge 1 normiert. Stille Fenster sind `None`.
fn smooth(frames: &[Frame], tuning: f32) -> Vec<Option<[f32; 12]>> {
    let max_rms = frames.iter().map(|f| f.rms).fold(0.0, f32::max);
    let silent = |f: &Frame| f.rms < SILENCE_RMS || f.rms < SILENCE_REL * max_rms;
    let raw: Vec<Option<[f32; 12]>> = frames
        .iter()
        .map(|f| {
            if silent(f) {
                return None;
            }
            let mut c = [0.0f32; 12];
            for &(pitch, mag) in &f.peaks {
                let pc = ((pitch - tuning).round() as i32).rem_euclid(12) as usize;
                c[pc] += mag.powf(COMPRESS);
            }
            normalize(&mut c).then_some(c)
        })
        .collect();
    (0..raw.len())
        .map(|i| {
            raw[i]?;
            let mut sum = [0.0f32; 12];
            for c in raw[i.saturating_sub(SMOOTH_HALF)..(i + SMOOTH_HALF + 1).min(raw.len())]
                .iter()
                .flatten()
            {
                for (s, v) in sum.iter_mut().zip(c) {
                    *s += v;
                }
            }
            normalize(&mut sum).then_some(sum)
        })
        .collect()
}

/// Normiert auf Länge 1, `false` bei Nullvektor.
fn normalize(c: &mut [f32; 12]) -> bool {
    let norm = c.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm <= 1e-9 {
        return false;
    }
    c.iter_mut().for_each(|v| *v /= norm);
    true
}

/// Schablonen aller Zustände, auf Länge 1 normiert, Index `quality * 12 + root`.
fn templates() -> Vec<[f32; 12]> {
    let mut out = Vec::with_capacity(NONE_STATE);
    for &(_, intervals, _) in &TEMPLATES {
        for root in 0..12 {
            let mut t = [0.0f32; 12];
            for &i in intervals {
                t[(root + i) % 12] = if i == 0 { ROOT_WEIGHT } else { 1.0 };
            }
            normalize(&mut t);
            out.push(t);
        }
    }
    out
}

/// Beste Zustandsfolge: je Fenster Akkord oder "kein Akkord" (`NONE_STATE`).
fn viterbi(chroma: &[Option<[f32; 12]>]) -> Vec<usize> {
    let tpl = templates();
    let emissions: Vec<[f32; NONE_STATE + 1]> = chroma.iter().map(|c| emission(c, &tpl)).collect();
    let n = NONE_STATE + 1;
    let mut delta = vec![0.0f32; n];
    let mut back: Vec<Vec<u8>> = Vec::with_capacity(emissions.len());
    for (t, e) in emissions.iter().enumerate() {
        let (best, best_val) = delta
            .iter()
            .enumerate()
            .fold((0, f32::MIN), |a, (i, &v)| if v > a.1 { (i, v) } else { a });
        let mut next = vec![0.0f32; n];
        let mut from = vec![0u8; n];
        for s in 0..n {
            let (prev, base) = if t == 0 || delta[s] >= best_val - SWITCH_PENALTY {
                (s, delta[s])
            } else {
                (best, best_val - SWITCH_PENALTY)
            };
            next[s] = base + BETA * e[s];
            from[s] = prev as u8;
        }
        delta = next;
        back.push(from);
    }
    let mut state = delta
        .iter()
        .enumerate()
        .fold((0, f32::MIN), |a, (i, &v)| if v > a.1 { (i, v) } else { a })
        .0;
    let mut path = vec![0; emissions.len()];
    for t in (0..emissions.len()).rev() {
        path[t] = state;
        state = usize::from(back[t][state]);
    }
    path
}

/// Ähnlichkeit jedes Zustands zu einem Fenster.
fn emission(chroma: &Option<[f32; 12]>, tpl: &[[f32; 12]]) -> [f32; NONE_STATE + 1] {
    let mut e = [0.0f32; NONE_STATE + 1];
    match chroma {
        None => e[NONE_STATE] = 1.0,
        Some(c) => {
            for (s, t) in tpl.iter().enumerate() {
                let dot: f32 = c.iter().zip(t).map(|(a, b)| a * b).sum();
                e[s] = dot * TEMPLATES[s / 12].2;
            }
            e[NONE_STATE] = NO_CHORD_SIM;
        }
    }
    e
}

/// Fasst gleiche Zustände zu Abschnitten zusammen. Die Grenze zwischen zwei Fenstern liegt
/// in der Mitte zwischen ihren Mittelpunkten.
fn to_segments(
    states: &[usize],
    chroma: &[Option<[f32; 12]>],
    center: &dyn Fn(usize) -> f64,
    duration: f64,
) -> Vec<ChordSegment> {
    let tpl = templates();
    let mut out = Vec::new();
    let mut from = 0;
    while from < states.len() {
        let state = states[from];
        let mut to = from;
        while to < states.len() && states[to] == state {
            to += 1;
        }
        let start = if from == 0 {
            0.0
        } else {
            (center(from - 1) + center(from)) / 2.0
        };
        let end = if to == states.len() {
            duration
        } else {
            (center(to - 1) + center(to)) / 2.0
        };
        let confidence = (from..to)
            .map(|t| emission(&chroma[t], &tpl)[state])
            .sum::<f32>()
            / (to - from) as f32;
        let chord = (state != NONE_STATE).then(|| Chord {
            root: (state % 12) as u8,
            quality: TEMPLATES[state / 12].0,
        });
        out.push(ChordSegment {
            start_sec: start,
            end_sec: end,
            chord,
            confidence: confidence.clamp(0.0, 1.0),
        });
        from = to;
    }
    out
}

/// Beste Tonart nach Pearson Korrelation der summierten Chromas mit den Krumhansl Profilen.
fn estimate_key(chroma: &[Option<[f32; 12]>]) -> Option<Key> {
    let mut sum = [0.0f32; 12];
    for c in chroma.iter().flatten() {
        for (s, v) in sum.iter_mut().zip(c) {
            *s += v;
        }
    }
    if sum.iter().all(|&v| v <= 0.0) {
        return None;
    }
    let mut best: Option<Key> = None;
    for (mode, profile) in [(Mode::Major, &MAJOR_PROFILE), (Mode::Minor, &MINOR_PROFILE)] {
        for tonic in 0..12 {
            let rotated: Vec<f32> = (0..12).map(|i| sum[(tonic + i) % 12]).collect();
            let r = pearson(&rotated, profile);
            if best.is_none_or(|b| r > b.correlation) {
                best = Some(Key {
                    tonic: tonic as u8,
                    mode,
                    correlation: r,
                });
            }
        }
    }
    best
}

fn pearson(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len() as f32;
    let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().sum::<f32>() / n);
    let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        cov += (x - ma) * (y - mb);
        va += (x - ma) * (x - ma);
        vb += (y - mb) * (y - mb);
    }
    if va <= 0.0 || vb <= 0.0 {
        return 0.0;
    }
    cov / (va * vb).sqrt()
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
