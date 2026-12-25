//! Tonhoehe eines einzelnen Klangs, etwa als Vorschlag fuer den Grundton im Sampler. Rechnet auf
//! einmal ueber die ganze Datei, nicht im Audio Thread.
//!
//! Die Erkennung der Stimmen reicht bis 62 Hz hinunter, eine 808 liegt oft tiefer. Findet sich dort
//! wenig, liest ein zweiter Durchgang dieselben Werte, als liefen sie doppelt so schnell.

use super::track::Tracker;

/// So viel vom Anfang der Datei zaehlt.
const SECONDS: f32 = 6.0;
/// Der Anschlag zaehlt nicht mit, dort faellt die Tonhoehe oft noch.
const SKIP: f32 = 0.06;
/// Mindestens so lange muss ein Ton stehen.
const LEAST: f32 = 0.08;
/// Breite, in der die Auswertungen als derselbe Ton gelten, in Halbtoenen.
const NEAR: f32 = 0.5;

/// Tonhoehe von `x` in Halbtoenen (MIDI, 69 ist A mit 440 Hz). `None` ohne klaren Ton, etwa bei
/// Rauschen und Trommeln.
#[must_use]
pub fn steady_pitch(x: &[f32], sample_rate: f32) -> Option<f32> {
    if !(8_000.0..=384_000.0).contains(&sample_rate) {
        return None;
    }
    let len = (SECONDS * sample_rate) as usize;
    let x = x.get(..len).unwrap_or(x);
    let peak = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    if !(1e-4..f32::INFINITY).contains(&peak) {
        return None;
    }
    // Leise Dateien so laut wie eine Stimme, der Tracker misst gegen einen festen Pegel.
    let gain = 0.5 / peak;
    let (normal, held) = pass(x, gain, sample_rate).unzip();
    let low = pass(x, gain, 2.0 * sample_rate);
    match low {
        // Der schnelle Durchgang gewinnt nur, wenn er deutlich laenger einen Ton haelt.
        Some((pitch, longer)) if longer > 1.5 * held.unwrap_or(0.0) => Some(pitch - 12.0),
        _ => normal,
    }
}

/// Haeufigste Tonhoehe und wie viele Sekunden der Datei sie steht.
fn pass(x: &[f32], gain: f32, rate: f32) -> Option<(f32, f32)> {
    let mut tracker = Tracker::new(rate, rate);
    let mut pitches = Vec::new();
    for (i, v) in x.iter().enumerate() {
        let v = if v.is_finite() { *v * gain } else { 0.0 };
        if tracker.push(v)
            && i as f32 > SKIP * rate
            && let Some(period) = tracker.period()
        {
            pitches.push(69.0 + 12.0 * (rate / period / 440.0).log2());
        }
    }
    pitches.sort_by(f32::total_cmp);
    // Das dichteste Fenster in der sortierten Liste.
    let mut best = (0, 0);
    let mut to = 0;
    for from in 0..pitches.len() {
        while pitches.get(to).is_some_and(|p| p - pitches[from] <= NEAR) {
            to += 1;
        }
        if to - from > best.1 {
            best = (from, to - from);
        }
    }
    let (from, count) = best;
    let seconds = count as f32 * tracker.hop_secs();
    let middle = pitches.get(from + count / 2)?;
    (seconds >= LEAST).then_some((*middle, seconds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::noise;

    const SR: f32 = 48_000.0;

    /// Klang mit `hz(t)`, Obertoenen nach `tones` und exponentiellem Ausklang.
    fn sound(secs: f32, decay: f32, tones: &[f32], hz: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut phase = 0.0f64;
        (0..(secs * SR) as usize)
            .map(|i| {
                let t = i as f32 / SR;
                phase += f64::from(hz(t) / SR);
                let wave: f32 = tones
                    .iter()
                    .enumerate()
                    .map(|(k, a)| {
                        a * ((phase * (k + 1) as f64 * std::f64::consts::TAU).sin() as f32)
                    })
                    .sum();
                wave * (-t * decay).exp()
            })
            .collect()
    }

    fn note(midi: f32) -> f32 {
        440.0 * ((midi - 69.0) / 12.0).exp2()
    }

    #[test]
    fn a_falling_808_shows_the_note_it_rests_on() {
        for midi in [24.0, 28.0, 29.0, 33.0, 36.0, 40.0] {
            for tones in [&[0.8f32][..], &[0.6, 0.25, 0.1]] {
                let x = sound(1.6, 2.0, tones, |t| {
                    note(midi) * (1.0 + 3.0 * (-t * 45.0).exp())
                });
                let got = steady_pitch(&x, SR).expect("ein Ton");
                assert!((got - midi).abs() < 0.3, "{midi}: {got}");
            }
        }
    }

    #[test]
    fn keys_and_voices_keep_their_octave() {
        for midi in [41.0, 48.0, 57.0, 60.0, 69.0, 76.0] {
            for rate in [44_100.0, 48_000.0] {
                let tones = [0.4, 0.3, 0.2, 0.1, 0.05];
                let x = sound(1.0, 1.5, &tones, |_| note(midi) * SR / rate);
                let got = steady_pitch(&x, rate).expect("ein Ton");
                assert!((got - midi).abs() < 0.2, "{midi} bei {rate}: {got}");
            }
        }
    }

    #[test]
    fn noise_silence_and_scraps_have_no_pitch() {
        assert_eq!(steady_pitch(&noise(48_000, 3), SR), None);
        assert_eq!(steady_pitch(&[0.0; 48_000], SR), None);
        assert_eq!(steady_pitch(&[], SR), None);
        assert_eq!(steady_pitch(&[f32::NAN; 9_000], SR), None);
        assert_eq!(steady_pitch(&sound(0.05, 1.0, &[0.5], |_| 440.0), SR), None);
    }
}
