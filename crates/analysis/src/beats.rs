//! Beat Tracking mit Phase: Lage der Schläge und des ersten Taktanfangs bei bekanntem Tempo.
//!
//! Offline, allokiert frei, nie im Audio Thread. Siehe
//! [0047-takt-ausrichtung.md](../../../docs/decisions/0047-takt-ausrichtung.md).
//!
//! Verfahren: Spektralfluss als Einsatz Hüllkurve, Schlagfolge nach Ellis (dynamische
//! Programmierung: jeder Schlag wählt den besten Vorgänger im Abstand einer Schlaglänge, Abweichung
//! kostet `tightness * ln(Abstand / Schlaglänge)^2`), Verfeinerung jedes Schlags auf den nächsten
//! Einsatz (Beginn des Anstiegs, Sample genau) und Wahl der Zählzeit 1 unter den Phasen nach
//! der Stärke der Schläge, tiefe Anteile zählen mehr.

use crate::transients::detect_transients;
use crate::{HOP, WINDOW, spectral_flux};

/// Ergebnis des Beat Trackings.
#[derive(Debug, Clone, PartialEq)]
pub struct BeatGrid {
    /// Zeit des ersten Taktanfangs (Zählzeit 1) in Sekunden ab Dateianfang.
    pub first_downbeat: f64,
    /// Zeit des ersten hörbaren Signals in Sekunden ab Dateianfang.
    pub first_audible: f64,
    /// Abstand zweier Schläge in Sekunden (aus dem Tempo).
    pub beat_period: f64,
    /// Zeiten aller Schläge ab dem ersten hörbaren, aufsteigend, in Sekunden.
    pub beats: Vec<f64>,
    /// Wie viele der Schläge auf einen Einsatz fallen, in `0..=1`.
    pub confidence: f32,
    /// Wie klar die Wahl der Zählzeit 1 ist, in `0..=1` (0 bei gleich starken Phasen).
    pub downbeat_confidence: f32,
}

/// Straffheit der Schlagfolge: Kosten der Abweichung vom Schlagabstand.
const TIGHTNESS: f64 = 100.0;
/// Einsatz Hüllkurve unter diesem größten Fluss gilt als Stille.
const SILENCE: f64 = 0.05;
/// Anteil des größten Betrags, ab dem ein Sample als hörbar gilt (-40 dB).
const AUDIBLE: f32 = 0.01;
/// Obergrenze der Abweichung eines Schlags zum nächsten Einsatz in Sekunden.
const SNAP_MAX_SECONDS: f64 = 0.05;
/// Spielraum vor dem ersten hörbaren Signal, in dem ein Schlag noch zählt, in Sekunden.
const LEAD_SECONDS: f64 = 0.04;
/// Grenzfrequenz des Tiefpasses für die Stärke der tiefen Anteile in Hz.
const LOW_HZ: f64 = 150.0;
/// Ein Schlag unter diesem Anteil des stärksten gilt als nicht gespielt.
const PRESENT: f32 = 0.05;
/// Eine andere Phase als die erste muss die erste um diesen Faktor übertreffen.
const PHASE_BIAS: f32 = 1.05;
/// Gewichte von Lautstärke und tiefen Anteilen in der Stärke eines Schlags.
const BROAD_WEIGHT: f32 = 0.4;
const LOW_WEIGHT: f32 = 0.6;

/// Verfolgt die Schläge in Mono Samples bei bekanntem Tempo `bpm` und wählt unter den
/// `beats_per_bar` Phasen die mit den stärksten Schlägen (tiefe Anteile zählen mehr) als
/// Taktanfang, bei Gleichstand die erste. `None` bei Stille, zu kurzer Eingabe, Abtastrate 0
/// oder ungültigem Tempo (30 bis 300 BPM).
pub fn track_beats(
    samples: &[f32],
    sample_rate: u32,
    bpm: f64,
    beats_per_bar: u32,
) -> Option<BeatGrid> {
    if sample_rate == 0 || !bpm.is_finite() || !(30.0..=300.0).contains(&bpm) {
        return None;
    }
    let rate = f64::from(sample_rate);
    let period = 60.0 / bpm;
    if samples.len() < (2.0 * period * rate) as usize + 4 * WINDOW {
        return None;
    }
    let peak = samples
        .iter()
        .filter(|s| s.is_finite())
        .fold(0.0f32, |m, s| m.max(s.abs()));
    if peak <= 0.0 {
        return None;
    }
    let first_audible_frame = samples
        .iter()
        .position(|s| s.is_finite() && s.abs() >= AUDIBLE * peak)?;
    let first_audible = first_audible_frame as f64 / rate;

    let flux = spectral_flux(samples)?;
    let max_flux = flux.iter().copied().fold(0.0, f64::max);
    if max_flux <= SILENCE {
        return None;
    }
    let raw = dp_beats(&flux, period * rate / HOP as f64);
    if raw.is_empty() {
        return None;
    }

    // Verfeinern: der Fluss einer Spitze liegt etwa ein halbes Fenster vor dem Einsatz.
    let mut candidates: Vec<f64> = detect_transients(samples, 1, sample_rate, 0.7)
        .iter()
        .map(|t| t.frame as f64 / rate)
        .collect();
    candidates.push(first_audible);
    candidates.sort_unstable_by(f64::total_cmp);
    let tol = SNAP_MAX_SECONDS.min(0.2 * period);
    let snap = |at: f64| -> (f64, bool) {
        candidates
            .iter()
            .copied()
            .filter(|c| (c - at).abs() <= tol)
            .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
            .map_or((at, false), |c| (c, true))
    };
    let bias = (WINDOW / 2) as f64 / rate;
    let mut beats: Vec<(f64, bool)> = raw
        .iter()
        .map(|&i| snap((i * HOP) as f64 / rate + bias))
        .collect();
    // Ein Schlag ganz am Anfang hat keinen Fluss (das erste Fenster hat keinen Vorgänger):
    // vorn Schläge im mittleren Abstand anfügen, solange sie noch im hörbaren Bereich liegen.
    let spacing = median_spacing(&beats).unwrap_or(period);
    while let Some(&(first, _)) = beats.first() {
        let before = first - spacing;
        if before < first_audible - LEAD_SECONDS {
            break;
        }
        beats.insert(0, snap(before.max(0.0)));
    }

    // Stärke je Schlag im Sample Bereich, Schläge ohne Signal vorn und hinten fallen weg.
    let low = low_pass(samples, rate);
    let strengths: Vec<(f32, f32)> = beats
        .iter()
        .map(|&(t, _)| beat_strength(samples, &low, t, rate))
        .collect();
    let max_broad = strengths.iter().map(|s| s.0).fold(0.0, f32::max);
    if max_broad <= 0.0 {
        return None;
    }
    let present = |i: usize| strengths[i].0 >= PRESENT * max_broad;
    let from =
        (0..beats.len()).find(|&i| present(i) && beats[i].0 >= first_audible - LEAD_SECONDS)?;
    let to = (from..beats.len()).rev().find(|&i| present(i))?;
    let kept = &beats[from..=to];
    let kept_strengths = &strengths[from..=to];
    let bpb = beats_per_bar.max(1) as usize;

    // Phase: mittlere Stärke der Schläge je Platz im Takt.
    let max_low = kept_strengths.iter().map(|s| s.1).fold(0.0, f32::max);
    let scores: Vec<f32> = kept_strengths
        .iter()
        .map(|&(broad, low)| {
            let low_n = if max_low > 0.0 { low / max_low } else { 0.0 };
            BROAD_WEIGHT * broad / max_broad + LOW_WEIGHT * low_n
        })
        .collect();
    let means: Vec<Option<f32>> = (0..bpb)
        .map(|p| {
            let group: Vec<f32> = scores.iter().copied().skip(p).step_by(bpb).collect();
            (!group.is_empty()).then(|| group.iter().sum::<f32>() / group.len() as f32)
        })
        .collect();
    // Maximum unter den Phasen, die erste behält bei knappem Abstand den Vorrang.
    let first_mean = means[0].unwrap_or(0.0);
    let (mut phase, mut best) = (0usize, first_mean);
    for (p, m) in means.iter().enumerate() {
        if let Some(m) = *m
            && m > best
        {
            phase = p;
            best = m;
        }
    }
    if best <= first_mean * PHASE_BIAS {
        phase = 0;
        best = first_mean;
    }
    let others: Vec<f32> = means
        .iter()
        .enumerate()
        .filter(|&(p, _)| p != phase)
        .filter_map(|(_, m)| *m)
        .collect();
    let downbeat_confidence = if others.is_empty() || best <= 0.0 {
        1.0
    } else {
        (1.0 - others.iter().sum::<f32>() / others.len() as f32 / best).clamp(0.0, 1.0)
    };
    let confidence = kept.iter().filter(|b| b.1).count() as f32 / kept.len() as f32;
    let first_downbeat = kept.get(phase).or_else(|| kept.first())?.0;
    Some(BeatGrid {
        first_downbeat,
        first_audible,
        beat_period: period,
        beats: kept.iter().map(|b| b.0).collect(),
        confidence,
        downbeat_confidence,
    })
}

/// Schlagfolge nach Ellis über die Hüllkurve `flux`: Frames der Schläge, aufsteigend.
/// `period` ist die Schlaglänge in Frames.
fn dp_beats(flux: &[f64], period: f64) -> Vec<usize> {
    let n = flux.len();
    if n == 0 || period < 2.0 {
        return Vec::new();
    }
    let mean = flux.iter().sum::<f64>() / n as f64;
    let sd = (flux.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n as f64).sqrt();
    if sd <= 1e-12 {
        return Vec::new();
    }
    let env: Vec<f64> = flux.iter().map(|v| v / sd).collect();
    let reach = (2.0 * period).round() as usize;
    let near = ((0.5 * period).round() as usize).max(1);
    let mut cum = vec![0.0f64; n];
    let mut back: Vec<Option<usize>> = vec![None; n];
    for t in 0..n {
        let mut best: Option<(f64, usize)> = None;
        if t >= near {
            let lo = t.saturating_sub(reach);
            for (k, &c) in cum[lo..=t - near].iter().enumerate() {
                let p = lo + k;
                let d = ((t - p) as f64 / period).ln();
                let value = c - TIGHTNESS * d * d;
                if best.is_none_or(|(b, _)| value > b) {
                    best = Some((value, p));
                }
            }
        }
        match best {
            Some((value, p)) if value > 0.0 => {
                cum[t] = env[t] + value;
                back[t] = Some(p);
            }
            _ => cum[t] = env[t],
        }
    }
    let tail = n.saturating_sub((2.0 * period) as usize);
    let Some(mut at) = (tail..n).max_by(|&a, &b| cum[a].total_cmp(&cum[b])) else {
        return Vec::new();
    };
    let mut out = vec![at];
    while let Some(p) = back[at] {
        out.push(p);
        at = p;
    }
    out.reverse();
    out
}

/// Mittlerer Abstand (Median) aufeinanderfolgender Schläge, `None` bei weniger als zwei.
fn median_spacing(beats: &[(f64, bool)]) -> Option<f64> {
    let mut d: Vec<f64> = beats.windows(2).map(|w| w[1].0 - w[0].0).collect();
    if d.is_empty() {
        return None;
    }
    d.sort_unstable_by(f64::total_cmp);
    Some(d[d.len() / 2])
}

/// Tiefpass (zwei Pole) über `samples`.
fn low_pass(samples: &[f32], rate: f64) -> Vec<f32> {
    let a = (1.0 - (-std::f64::consts::TAU * LOW_HZ / rate).exp()) as f32;
    let (mut y1, mut y2) = (0.0f32, 0.0f32);
    samples
        .iter()
        .map(|&x| {
            let x = if x.is_finite() { x } else { 0.0 };
            y1 += a * (x - y1);
            y2 += a * (y1 - y2);
            y2
        })
        .collect()
}

/// Stärke eines Schlags bei `t` Sekunden: größter Betrag kurz danach und Anstieg der Energie im
/// Tiefpass Signal.
fn beat_strength(samples: &[f32], low: &[f32], t: f64, rate: f64) -> (f32, f32) {
    let at = (t.max(0.0) * rate) as usize;
    let span = |from: f64, to: f64| -> (usize, usize) {
        let a = ((at as f64 + from * rate).max(0.0)) as usize;
        let b = ((at as f64 + to * rate).max(0.0)) as usize;
        (a.min(samples.len()), b.min(samples.len()))
    };
    let (a, b) = span(-0.005, 0.04);
    let broad = samples[a..b]
        .iter()
        .filter(|s| s.is_finite())
        .fold(0.0f32, |m, s| m.max(s.abs()));
    let rms = |from: f64, to: f64| -> f32 {
        let (a, b) = span(from, to);
        if b <= a {
            return 0.0;
        }
        (low[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32).sqrt()
    };
    (broad, (rms(0.0, 0.06) - rms(-0.06, -0.005)).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// Addiert einen kurzen Klick (abklingender Sinus) mit `gain` bei Sekunde `at`.
    fn click(out: &mut [f32], at: f64, hz: f32, decay: f32, gain: f32) {
        let start = (at * f64::from(RATE)) as usize;
        for i in 0..4000 {
            if let Some(s) = out.get_mut(start + i) {
                let t = i as f32 / RATE as f32;
                *s += (std::f32::consts::TAU * hz * t).sin() * (-t * decay).exp() * gain;
            }
        }
    }

    /// Klickfolge: `count` Schläge ab `first` im Abstand von `60 / bpm`, `gain(k)` je Schlag.
    fn train(bpm: f64, first: f64, count: usize, gain: impl Fn(usize) -> f32) -> Vec<f32> {
        let period = 60.0 / bpm;
        let len = ((first + count as f64 * period + 1.0) * f64::from(RATE)) as usize;
        let mut out = vec![0.0; len];
        for k in 0..count {
            click(&mut out, first + k as f64 * period, 3000.0, 900.0, gain(k));
        }
        out
    }

    #[test]
    fn the_first_downbeat_follows_the_lead_in_at_every_tempo() {
        for bpm in [80.0, 100.0, 120.0, 150.0, 180.0] {
            for first in [0.0, 0.137, 0.41, 0.9] {
                let x = train(bpm, first, 24, |_| 1.0);
                let grid = track_beats(&x, RATE, bpm, 4).expect("grid");
                assert!(
                    (grid.first_downbeat - first).abs() < 0.005,
                    "{bpm} bpm, lead-in {first}: {grid:?}"
                );
                assert!(grid.confidence > 0.8, "{grid:?}");
                assert!((grid.beat_period - 60.0 / bpm).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn an_accented_beat_one_decides_the_phase() {
        for (bpm, pickup) in [(100.0, 1usize), (120.0, 2), (140.0, 3)] {
            let first = 0.33;
            let x = train(bpm, first, 28, |k| {
                if k >= pickup && (k - pickup) % 4 == 0 {
                    1.0
                } else {
                    0.35
                }
            });
            let grid = track_beats(&x, RATE, bpm, 4).expect("grid");
            let want = first + pickup as f64 * 60.0 / bpm;
            assert!(
                (grid.first_downbeat - want).abs() < 0.005,
                "{bpm} bpm, pickup {pickup}: {grid:?} want {want}"
            );
            assert!(grid.downbeat_confidence > 0.3, "{grid:?}");
        }
    }

    #[test]
    fn a_low_kick_on_one_beats_high_hats_for_the_downbeat() {
        let bpm = 128.0;
        let first = 0.21;
        let period = 60.0 / bpm;
        let mut x = vec![0.0f32; (12.0 * f64::from(RATE)) as usize];
        for k in 0..20 {
            let t = first + k as f64 * period;
            if k % 4 == 1 {
                click(&mut x, t, 55.0, 18.0, 1.0);
            } else {
                click(&mut x, t, 7000.0, 600.0, 0.5);
            }
        }
        let grid = track_beats(&x, RATE, bpm, 4).expect("grid");
        let want = first + period;
        assert!((grid.first_downbeat - want).abs() < 0.008, "{grid:?}");
    }

    #[test]
    fn equal_beats_default_to_the_first_beat() {
        let x = train(120.0, 0.5, 20, |_| 1.0);
        let grid = track_beats(&x, RATE, 120.0, 4).expect("grid");
        assert!((grid.first_downbeat - 0.5).abs() < 0.005, "{grid:?}");
    }

    #[test]
    fn a_slightly_wrong_tempo_still_finds_the_beats() {
        let x = train(120.0, 0.25, 24, |_| 1.0);
        let grid = track_beats(&x, RATE, 120.4, 4).expect("grid");
        assert!((grid.first_downbeat - 0.25).abs() < 0.008, "{grid:?}");
    }

    #[test]
    fn the_first_audible_time_is_reported() {
        let x = train(120.0, 0.6, 16, |_| 1.0);
        let grid = track_beats(&x, RATE, 120.0, 4).expect("grid");
        assert!((grid.first_audible - 0.6).abs() < 0.005, "{grid:?}");
    }

    #[test]
    fn beats_are_listed_from_the_first_audible_one() {
        let x = train(120.0, 0.6, 16, |_| 1.0);
        let grid = track_beats(&x, RATE, 120.0, 4).expect("grid");
        assert!(grid.beats.len() >= 14, "{}", grid.beats.len());
        for pair in grid.beats.windows(2) {
            assert!((pair[1] - pair[0] - 0.5).abs() < 0.02, "{pair:?}");
        }
    }

    #[test]
    fn silence_short_input_and_bad_arguments_give_none() {
        assert_eq!(track_beats(&vec![0.0; 441_000], RATE, 120.0, 4), None);
        assert_eq!(track_beats(&[], RATE, 120.0, 4), None);
        assert_eq!(track_beats(&[0.5; 1000], RATE, 120.0, 4), None);
        let x = train(120.0, 0.0, 16, |_| 1.0);
        assert_eq!(track_beats(&x, 0, 120.0, 4), None);
        for bpm in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            assert_eq!(track_beats(&x, RATE, bpm, 4), None, "{bpm}");
        }
        assert!(track_beats(&x, RATE, 120.0, 0).is_some(), "0 counts as 1");
    }
}
