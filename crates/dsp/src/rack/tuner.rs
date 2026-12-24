//! Platzhalter.

/// Messungen fuer die Tests der Tonhoehen Effekte.
#[cfg(test)]
pub(super) mod probe {
    use crate::rack::{Map, RackEffect};
    use crate::testutil::SR;
    use std::f64::consts::TAU;

    /// Formanten eines "a" in Hz.
    const FORMANTS: [(f64, f64); 3] = [(700.0, 110.0), (1_220.0, 130.0), (2_600.0, 200.0)];

    /// Gesungener Vokal: Obertoene unter einer festen Huellkurve. `freq` haengt von der Zeit in s ab.
    pub fn voice(sr: f32, secs: f32, freq: impl Fn(f64) -> f64) -> Vec<f32> {
        let mut phase = 0.0f64;
        let mut levels = (0.0, Vec::new());
        (0..(sr * secs) as usize)
            .map(|i| {
                let f = freq(i as f64 / f64::from(sr));
                phase = (phase + f / f64::from(sr)).fract();
                if f != levels.0 {
                    levels = (f, partials(sr, f));
                }
                // cos(k p) aus den zwei vorigen.
                let base = (TAU * phase).cos();
                let (mut before, mut now) = (1.0, base);
                let mut sum = 0.0;
                for level in &levels.1 {
                    sum += level * now;
                    (before, now) = (now, 2.0 * base * now - before);
                }
                (0.12 * sum) as f32
            })
            .collect()
    }

    /// Pegel der Teiltoene einer Stimme mit Grundton `f`.
    fn partials(sr: f32, f: f64) -> Vec<f64> {
        let top = (f64::from(sr).min(16_000.0) * 0.45 / f) as usize;
        (1..=top.min(60))
            .map(|k| {
                let h = f * k as f64;
                let shape = FORMANTS
                    .iter()
                    .map(|(c, w)| 1.0 / (1.0 + ((h - c) / w).powi(2)));
                (shape.sum::<f64>() + 0.03) / (k as f64).sqrt()
            })
            .collect()
    }

    pub fn run(fx: &mut impl RackEffect, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (l, r) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
            fx.process(l, r);
        }
        (l, r)
    }

    /// Pegel eines Tons mit Hann Fenster, 1 ist ein Sinus mit Amplitude 1.
    pub fn level_at(x: &[f32], sr: f32, freq: f64) -> f64 {
        let n = x.len() as f64;
        let turn = |f: f64| f.sin_cos();
        let ((step_s, step_c), (hann_s, hann_c)) =
            (turn(TAU * freq / f64::from(sr)), turn(TAU / n));
        let ((mut s, mut c), (mut hs, mut hc)) = ((0.0, 1.0), (0.0, 1.0));
        let (mut re, mut im) = (0.0, 0.0);
        for &v in x {
            let v = f64::from(v) * (0.5 - 0.5 * hc);
            re += v * c;
            im += v * s;
            (s, c) = (s * step_c + c * step_s, c * step_c - s * step_s);
            (hs, hc) = (hs * hann_c + hc * hann_s, hc * hann_c - hs * hann_s);
        }
        4.0 * re.hypot(im) / n
    }

    /// Fehler in Cent: Lage der Spitze um `freq`, erst grob, dann in Schritten von 1 Cent gesucht.
    pub fn cents_off(x: &[f32], sr: f32, freq: f64) -> f64 {
        let at = |c: i32| level_at(x, sr, freq * (f64::from(c) / 1_200.0).exp2());
        let peak = |mut steps: Vec<i32>| {
            steps.sort_by_cached_key(|&c| (at(c) * 1e9) as i64);
            steps.last().copied().unwrap_or(0)
        };
        let rough = peak((-7..=7).map(|c| c * 9).collect());
        let best = peak((rough - 9..=rough + 9).collect());
        let (a, b, c) = (at(best - 1), at(best), at(best + 1));
        f64::from(best) + 0.5 * (a - c) / (a - 2.0 * b + c)
    }

    pub fn note_hz(semis: f64) -> f64 {
        440.0 * ((semis - 69.0) / 12.0).exp2()
    }

    /// Schwerpunkt der Huellkurve um den ersten Formanten aus den Pegeln der Teiltoene.
    pub fn first_formant(x: &[f32], sr: f32, f0: f64, range: (f64, f64)) -> f64 {
        let (mut sum, mut weight) = (0.0, 0.0);
        for k in 1..60 {
            let f = f0 * f64::from(k);
            if f > range.0 && f < range.1 {
                let p = (level_at(x, sr, f) * f64::from(k).sqrt()).powi(2);
                sum += p * f;
                weight += p;
            }
        }
        sum / weight
    }

    pub fn db(x: f64) -> f64 {
        20.0 * x.max(1e-12).log10()
    }

    pub fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| f64::from(v * v)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// Anteil, der nicht auf Vielfachen von `f0` liegt, in dB.
    pub fn off_grid_db(x: &[f32], sr: f32, f0: f64) -> f64 {
        let power = |f: f64| level_at(x, sr, f).powi(2);
        let on: f64 = (1..12).map(|k| power(f0 * f64::from(k))).sum();
        let off: f64 = (1..12).map(|k| power(f0 * (f64::from(k) + 0.5))).sum();
        10.0 * (off / on).log10()
    }

    /// Bewegt jeden stetigen Regler im Lauf vom Anfang ans Ende und prueft, dass nichts knackt.
    pub fn check_knobs(build: impl Fn() -> Box<dyn RackEffect>) {
        let x: Vec<f32> = (0..24_000)
            .map(|i| (0.3 * (TAU * 220.0 * f64::from(i) / f64::from(SR)).sin()) as f32)
            .collect();
        for (i, p) in build().params().iter().enumerate() {
            if matches!(p.map, Map::Choice(_)) {
                continue;
            }
            let mut fx = build();
            fx.set_param(i, p.min);
            let (mut l, mut r) = (x.clone(), x.clone());
            for (n, (l, r)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
                if n == 200 {
                    fx.set_param(i, p.max);
                }
                fx.process(l, r);
            }
            // Zweite Ableitung: ein Sinus mit 220 Hz hat 0.00025.
            let worst = l[9_600..]
                .windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                .fold(0.0, f32::max);
            assert!(worst < 0.02, "{}: {worst}", p.name);
        }
    }

    /// Pegel einer Stimme nach dem Effekt gegen vorher in dB.
    pub fn factory_gain_db(mut fx: Box<dyn RackEffect>) -> f64 {
        let x = voice(SR, 0.8, |t| 180.0 + 20.0 * t);
        let (mut l, mut r) = (x.clone(), x.clone());
        fx.process(&mut l, &mut r);
        db(rms(&l[14_400..]) / rms(&x[14_400..]))
    }

    /// Zeigt mittlere und groesste Zeit eines Blocks von 64 Samples. Je Block zaehlt der kleinste
    /// Wert aus mehreren gleichen Laeufen, das nimmt Stoerungen durch das System heraus.
    ///
    /// `cargo test --release -p rustdaw-dsp --lib -- --ignored --nocapture block_load`
    pub fn block_load(build: impl Fn(f32) -> Box<dyn RackEffect>) {
        for sr in [48_000.0, 192_000.0] {
            let x = voice(sr, 1.0, |t| 90.0 + 300.0 * t);
            let budget = 64.0 / f64::from(sr) * 1e6;
            let mut best = vec![f64::MAX; x.len() / 64];
            for _ in 0..15 {
                let mut fx = build(sr);
                let (mut l, mut r) = (x.clone(), x.clone());
                for ((l, r), best) in l.chunks_mut(64).zip(r.chunks_mut(64)).zip(&mut best) {
                    let start = std::time::Instant::now();
                    fx.process(l, r);
                    *best = best.min(start.elapsed().as_secs_f64() * 1e6);
                }
            }
            let mean = best.iter().sum::<f64>() / best.len() as f64;
            let max = best.iter().copied().fold(0.0, f64::max);
            println!(
                "{sr} Hz: Mittel {mean:.1} us, groesster Block {max:.1} us von {budget:.0} us"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::probe::*;
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise};
    use std::f64::consts::TAU;

    #[test]
    fn passes_the_shared_checks() {
        checks::check(|sr| Box::new(Tuner::new(sr)));
    }

    #[test]
    fn scales_only_offer_their_notes_and_hold_the_current_one() {
        let mut t = Tuner::new(48_000.0);
        t.set_param(0, 9.0); // A
        t.set_param(1, 2.0); // Moll
        // A Moll hat dieselben Noten wie C Dur.
        for pitch in 40..80 {
            let n = t.pick_note(pitch as f32 + 0.01).rem_euclid(12);
            assert!([0, 2, 4, 5, 7, 9, 11].contains(&n), "{pitch} {n}");
        }
        t.set_param(1, 0.0);
        (t.note, t.age) = (Some(60), 1.0);
        assert_eq!((t.pick_note(60.55), t.pick_note(60.65)), (60, 61));
    }

    #[test]
    fn unvoiced_sound_passes_bit_exact_after_the_latency() {
        let mut t = Tuner::new(48_000.0);
        t.set_param(2, 0.0);
        let x: Vec<f32> = noise(24_000, 5).iter().map(|v| v * 0.3).collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        t.process(&mut l, &mut r);
        let d = t.latency_samples();
        assert!(d as f32 <= 0.025 * 48_000.0);
        assert_eq!(l[d..], x[..x.len() - d]);
        assert_eq!(r[d..], x[..x.len() - d]);
    }

    /// Groesster Fehler in Cent, wenn jede Note der drei Stimmlagen um `wrong` daneben liegt.
    fn worst_cents(sr: f32, wrong: f64) -> f64 {
        let ranges = [[41, 48, 55], [48, 57, 69], [60, 69, 79]];
        let mut worst = 0.0f64;
        for (range, notes) in ranges.iter().enumerate() {
            for &note in notes {
                let mut fx = Tuner::new(sr);
                for (i, v) in [(2, 0.0), (3, 0.0), (5, range as f32)] {
                    fx.set_param(i, v);
                }
                let x = voice(sr, 0.5, |_| note_hz(f64::from(note) + wrong / 100.0));
                let (l, _) = run(&mut fx, &x);
                let off = cents_off(&l[l.len() / 2..], sr, note_hz(f64::from(note)));
                worst = worst.max(off.abs());
            }
        }
        println!("{sr} Hz, {wrong:+} Cent gesungen: hoechstens {worst:.2} Cent Fehler");
        worst
    }

    #[test]
    fn hard_tuning_lifts_a_flat_voice_to_the_note() {
        assert!(worst_cents(SR, -40.0) < 1.0);
    }

    #[test]
    fn hard_tuning_lowers_a_sharp_voice_to_the_note() {
        assert!(worst_cents(SR, 45.0) < 1.0);
    }

    #[test]
    fn hard_tuning_works_at_another_rate() {
        assert!(worst_cents(44_100.0, -20.0) < 1.0);
    }

    #[test]
    fn tuning_holds_with_a_breathy_voice() {
        let mut seed = 1u32;
        for note in [45.0, 57.0, 69.0] {
            let mut x = voice(SR, 1.0, |_| note_hz(note + 0.3));
            let loud = rms(&x) as f32;
            for v in &mut x {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v += (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * loud * 0.087;
            }
            let mut fx = Tuner::new(SR);
            for (i, v) in [(2, 0.0), (3, 0.0)] {
                fx.set_param(i, v);
            }
            let (l, _) = run(&mut fx, &x);
            let off = cents_off(&l[24_000..], SR, note_hz(note));
            let dirt = off_grid_db(&l[24_000..], SR, note_hz(note));
            println!("Hauchig {note}: {off:.2} Cent, Reste {dirt:.1} dB");
            assert!(off.abs() < 5.0 && dirt < -25.0, "{note}: {off} {dirt}");
        }
    }

    #[test]
    fn tuning_follows_the_scale_and_fine_tune() {
        let mut fx = Tuner::new(SR);
        // C Dur, Cis gesungen mit Zug nach oben: es muss D werden, 20 Cent hoeher.
        for (i, v) in [(1, 1.0), (2, 0.0), (3, 0.0), (4, 20.0)] {
            fx.set_param(i, v);
        }
        let x = voice(SR, 1.0, |_| note_hz(61.4));
        let (l, _) = run(&mut fx, &x);
        let off = cents_off(&l[24_000..], SR, note_hz(62.2));
        assert!(off.abs() < 3.0, "{off}");
    }

    #[test]
    fn tuning_keeps_the_formants_and_the_level() {
        let mut fx = Tuner::new(SR);
        for (i, v) in [(1, 3.0), (2, 0.0), (3, 0.0)] {
            fx.set_param(i, v);
        }
        // Pentatonik in C kennt kein F, das zu hohe F geht 1.3 Halbtoene hinauf zu G.
        let sung = 53.7;
        let x = voice(SR, 1.2, |_| note_hz(sung));
        let (l, _) = run(&mut fx, &x);
        let (tail, dry) = (&l[28_800..], &x[28_800..]);
        let target = note_hz(55.0);
        assert!(cents_off(tail, SR, target).abs() < 3.0);
        // Vergleich mit derselben Stimme, die gleich richtig gesungen haette.
        let ideal = voice(SR, 1.2, |_| target);
        let worst = (1..=14)
            .map(|k| target * f64::from(k))
            .map(|f| db(level_at(tail, SR, f) / level_at(&ideal[28_800..], SR, f)).abs())
            .fold(0.0, f64::max);
        println!(
            "Tuner Teiltoene gegen die Stimme auf der Zielnote: hoechstens {worst:.1} dB daneben"
        );
        assert!(worst < 3.0, "{worst}");
        let gain = db(rms(tail) / rms(dry));
        assert!(gain.abs() < 2.0, "{gain} dB");
        let dirt = off_grid_db(tail, SR, target);
        println!("Tuner Reste zwischen den Teiltoenen: {dirt:.1} dB");
        assert!(dirt < -40.0, "{dirt}");
    }

    /// Groesste Abweichung der Tonhoehe von ihrem Mittel in Cent, in Fenstern von 40 ms.
    fn vibrato_depth(x: &[f32], f0: f64) -> f64 {
        let pitches: Vec<f64> = x
            .windows(1_920)
            .step_by(960)
            .map(|w| {
                // Grobe Fenster: Schwerpunkt der Spitze ueber 200 Cent.
                let at = |c: i32| level_at(w, SR, f0 * (f64::from(c) / 1_200.0).exp2());
                let best = (-20..=20)
                    .map(|c| c * 10)
                    .max_by(|&a, &b| at(a).total_cmp(&at(b)));
                f64::from(best.unwrap_or(0))
            })
            .collect();
        let mean = pitches.iter().sum::<f64>() / pitches.len() as f64;
        pitches.iter().map(|p| (p - mean).abs()).fold(0.0, f64::max)
    }

    #[test]
    fn natural_lets_vibrato_through_and_hard_removes_it() {
        let sung = |t: f64| note_hz(69.15 + 0.35 * (TAU * 5.5 * t).sin());
        let x = voice(SR, 2.0, sung);
        let depth = |natural: f32| {
            let mut fx = Tuner::new(SR);
            for (i, v) in [(2, 0.0), (3, natural)] {
                fx.set_param(i, v);
            }
            let (l, _) = run(&mut fx, &x);
            vibrato_depth(&l[48_000..], 440.0)
        };
        let (hard, natural) = (depth(0.0), depth(1.0));
        println!("Vibrato hart {hard:.0} Cent, natuerlich {natural:.0} Cent");
        assert!(hard <= 12.0, "{hard}");
        assert!((25.0..=50.0).contains(&natural), "{natural}");
    }

    #[test]
    fn slow_tempo_glides_to_the_note() {
        let mut fx = Tuner::new(SR);
        for (i, v) in [(2, 300.0), (3, 0.0)] {
            fx.set_param(i, v);
        }
        let x = voice(SR, 3.0, |_| note_hz(69.4));
        let (l, _) = run(&mut fx, &x);
        let early = cents_off(&l[4_800..14_400], SR, 440.0);
        let late = cents_off(&l[110_000..], SR, 440.0);
        assert!(early > 15.0 && late.abs() < 3.0, "{early} {late}");
    }

    /// Uebergaenge zwischen Rauschen, Ton und Stille duerfen nicht knacken.
    #[test]
    fn tuner_switches_between_voice_and_noise_without_jumps() {
        let mut fx = Tuner::new(SR);
        fx.set_param(2, 0.0);
        let tone = voice(SR, 0.2, |_| note_hz(57.4));
        let mut x = Vec::new();
        for _ in 0..8 {
            // Weiche Raender, damit nur der Effekt knacken kann.
            x.extend(tone.iter().enumerate().map(|(i, v)| {
                let edge = i.min(tone.len() - 1 - i) as f32 / 480.0;
                v * edge.min(1.0)
            }));
            x.extend([0.0; 2_400]);
        }
        let (l, _) = run(&mut fx, &x);
        let step = |x: &[f32]| {
            x.windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                .fold(0.0, f32::max)
        };
        assert!(step(&l) < 1.4 * step(&x), "{} {}", step(&l), step(&x));
    }

    #[test]
    fn factory_settings_keep_the_level() {
        let gain = factory_gain_db(Box::new(Tuner::new(SR)));
        assert!(gain.abs() < 3.0, "{gain}");
    }

    #[test]
    fn without_mix_the_input_comes_back_bit_exact_after_the_latency() {
        let mut fx = Tuner::new(SR);
        fx.set_param(6, 0.0);
        let x = noise(12_000, 3);
        let d = fx.latency_samples();
        assert_eq!(run(&mut fx, &x).0[d..], x[..x.len() - d]);
    }

    #[test]
    fn moving_a_knob_does_not_click() {
        check_knobs(|| Box::new(Tuner::new(SR)));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| {
            let mut fx = Tuner::new(sr);
            fx.set_param(5, 0.0);
            Box::new(fx)
        });
    }
}
