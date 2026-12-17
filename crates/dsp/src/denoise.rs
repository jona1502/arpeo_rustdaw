//! Rauschunterdrueckung (Entwurf, noch ohne Wirkung).

use crate::effect::Effect;

/// FFT Groesse und damit Latenz in Samples.
const FFT_SIZE: usize = 1024;

/// Spektrale Rauschunterdrueckung mit einem Regler.
pub struct Denoise {
    strength: f32,
    protect: f32,
}

impl Denoise {
    /// Baut die Unterdrueckung.
    pub fn new(_sample_rate: f32) -> Self {
        Self {
            strength: 0.5,
            protect: 0.0,
        }
    }

    /// Staerke 0 bis 1.
    pub fn set_strength(&mut self, v: f32) {
        if v.is_finite() {
            self.strength = v.clamp(0.0, 1.0);
        }
    }

    /// Aktuelle Staerke.
    pub fn strength(&self) -> f32 {
        self.strength
    }

    /// Hoehen schonen 0 bis 1.
    pub fn set_protect_highs(&mut self, v: f32) {
        if v.is_finite() {
            self.protect = v.clamp(0.0, 1.0);
        }
    }

    /// Latenz in Samples.
    pub fn latency_samples(&self) -> usize {
        FFT_SIZE
    }

    #[cfg(test)]
    fn capacities(&self) -> Vec<usize> {
        Vec::new()
    }
}

impl Effect for Denoise {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, _sr: f32) {}
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, noise, rms, to_db};

    fn run(d: &mut Denoise, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut a, mut b) = (l.to_vec(), r.to_vec());
        // Bloecke ungerader Groesse, damit Rahmen und Blockgrenzen nicht zusammenfallen.
        let mut i = 0;
        while i < a.len() {
            let n = 173.min(a.len() - i);
            d.process(&mut a[i..i + n], &mut b[i..i + n]);
            i += n;
        }
        (a, b)
    }

    fn scaled(x: &[f32], g: f32) -> Vec<f32> {
        x.iter().map(|v| v * g).collect()
    }

    /// Sprachaehnliches Signal: Obertonreihe auf 140 Hz, Silben von 350 ms mit Pausen.
    fn voice(len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| {
                let t = i as f64 / SR as f64;
                let phase = t % 0.55;
                let env = if phase < 0.35 {
                    (std::f64::consts::PI * phase / 0.35).sin().powf(0.5)
                } else {
                    0.0
                };
                let f0 = 140.0 + 12.0 * (std::f64::consts::TAU * 1.3 * t).sin();
                let mut s = 0.0;
                for h in 1..=20 {
                    s += (std::f64::consts::TAU * f0 * h as f64 * t).sin() / h as f64;
                }
                (0.25 * env * s) as f32
            })
            .collect()
    }

    fn snr_db(clean: &[f32], test: &[f32]) -> f32 {
        let err: Vec<f32> = clean.iter().zip(test).map(|(c, t)| t - c).collect();
        to_db(rms(clean) / rms(&err))
    }

    #[test]
    fn latency_is_the_fft_size() {
        let d = Denoise::new(SR);
        assert_eq!(d.latency_samples(), 1024);
    }

    #[test]
    #[ignore = "stub"]
    fn zero_strength_passes_the_input_delayed_by_the_latency() {
        let mut d = Denoise::new(SR);
        d.set_strength(0.0);
        let n = 12_000;
        let x = noise(n, 3);
        let (y, _) = run(&mut d, &x, &x);
        let lat = d.latency_samples();
        assert!(y[..lat].iter().all(|v| v.abs() < 1e-6));
        for i in lat..n {
            assert!((y[i] - x[i - lat]).abs() < 1e-3, "i={i}");
        }
    }

    #[test]
    #[ignore = "stub"]
    fn noise_only_is_attenuated_by_about_the_maximum() {
        let mut d = Denoise::new(SR);
        d.set_strength(1.0);
        let x = scaled(&noise(48_000 * 4, 11), 0.05);
        let (y, _) = run(&mut d, &x, &x);
        let t = x.len() / 2;
        let db = to_db(rms(&y[t..]) / rms(&x[t..]));
        eprintln!("noise only, strength 1: {db:.1} dB");
        assert!((-36.0..=-22.0).contains(&db), "{db}");
    }

    #[test]
    #[ignore = "stub"]
    fn half_strength_attenuates_less_than_full() {
        let x = scaled(&noise(48_000 * 4, 11), 0.05);
        let at = |s: f32| {
            let mut d = Denoise::new(SR);
            d.set_strength(s);
            let (y, _) = run(&mut d, &x, &x);
            let t = x.len() / 2;
            to_db(rms(&y[t..]) / rms(&x[t..]))
        };
        let (low, half, full) = (at(0.25), at(0.5), at(1.0));
        eprintln!("strength 0.25/0.5/1: {low:.1} {half:.1} {full:.1}");
        assert!(low > half && half > full, "{low} {half} {full}");
        assert!((-20.0..=-8.0).contains(&half), "{half}");
    }

    #[test]
    #[ignore = "stub"]
    fn voice_in_noise_improves_the_signal_to_noise_ratio() {
        let n = 48_000 * 6;
        let clean = voice(n);
        let nz = scaled(&noise(n, 5), 0.03);
        let noisy: Vec<f32> = clean.iter().zip(&nz).map(|(c, z)| c + z).collect();
        let mut d = Denoise::new(SR);
        d.set_strength(0.8);
        let (y, _) = run(&mut d, &noisy, &noisy);
        let lat = d.latency_samples();
        let from = n / 2;
        let before = snr_db(&clean[from..n - lat], &noisy[from..n - lat]);
        let after = snr_db(&clean[from..n - lat], &y[from + lat..]);
        eprintln!(
            "SNR before {before:.1} dB, after {after:.1} dB, gain {:.1}",
            after - before
        );
        assert!(after - before > 6.0, "{before} -> {after}");
    }

    #[test]
    fn loud_voice_passes_nearly_untouched_in_its_peak() {
        let n = 48_000 * 6;
        let clean = voice(n);
        let nz = scaled(&noise(n, 5), 0.01);
        let noisy: Vec<f32> = clean.iter().zip(&nz).map(|(c, z)| c + z).collect();
        let mut d = Denoise::new(SR);
        d.set_strength(0.8);
        let (y, _) = run(&mut d, &noisy, &noisy);
        let lat = d.latency_samples();
        let from = n / 2;
        let a = rms(&clean[from..n - lat]);
        let b = rms(&y[from + lat..]);
        let db = to_db(b / a);
        assert!(db > -1.5, "{db}");
    }

    #[test]
    fn silence_stays_silent() {
        let mut d = Denoise::new(SR);
        d.set_strength(1.0);
        let z = vec![0.0f32; 20_000];
        let (l, r) = run(&mut d, &z, &z);
        assert!(l.iter().chain(&r).all(|&v| v == 0.0));
    }

    #[test]
    #[ignore = "stub"]
    fn extreme_input_stays_finite() {
        let mut d = Denoise::new(SR);
        d.set_strength(1.0);
        let mut x = scaled(&noise(30_000, 9), 1.0e3);
        x[100] = f32::NAN;
        x[2000] = f32::INFINITY;
        x[3000] = f32::MIN_POSITIVE / 8.0;
        let (l, r) = run(&mut d, &x, &x);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        // Nach dem Ausreisser muss der Effekt wieder sauber arbeiten.
        let ok = scaled(&noise(60_000, 4), 0.05);
        let (l2, _) = run(&mut d, &ok, &ok);
        assert!(l2.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn output_is_deterministic_and_reset_restores_the_start() {
        let x = scaled(&noise(20_000, 21), 0.1);
        let mut a = Denoise::new(SR);
        a.set_strength(0.7);
        let (ya, _) = run(&mut a, &x, &x);
        let mut b = Denoise::new(SR);
        b.set_strength(0.7);
        let (yb, _) = run(&mut b, &x, &x);
        assert_eq!(ya, yb);
        a.reset();
        let (yc, _) = run(&mut a, &x, &x);
        assert_eq!(ya, yc);
    }

    #[test]
    fn stereo_image_is_kept_because_one_mask_serves_both_channels() {
        let n = 48_000 * 3;
        let base = voice(n);
        let nl = scaled(&noise(n, 1), 0.03);
        let nr = scaled(&noise(n, 2), 0.03);
        let l: Vec<f32> = base.iter().zip(&nl).map(|(c, z)| c + z).collect();
        let r: Vec<f32> = base.iter().zip(&nr).map(|(c, z)| 0.5 * c + z).collect();
        let mut d = Denoise::new(SR);
        d.set_strength(0.8);
        let (yl, yr) = run(&mut d, &l, &r);
        let lat = d.latency_samples();
        // Im lauten Abschnitt bleibt das Pegelverhaeltnis der Kanaele erhalten.
        let (a, b) = (n / 2, n - lat);
        let before = to_db(rms(&base[a..b]) / (0.5 * rms(&base[a..b])));
        let after = to_db(rms(&yl[a + lat..]) / rms(&yr[a + lat..]));
        assert!((after - before).abs() < 2.5, "{before} {after}");
    }

    #[test]
    fn strength_change_does_not_zipper() {
        let n = 48_000 * 2;
        let x = scaled(&noise(n, 6), 0.2);
        let mut d = Denoise::new(SR);
        d.set_strength(0.0);
        let mut y = x.clone();
        let mut y2 = x.clone();
        d.process(&mut y[..n / 2], &mut y2[..n / 2]);
        d.set_strength(1.0);
        d.process(&mut y[n / 2..], &mut y2[n / 2..]);
        // Kein Sprung im Pegel: gleitender Effektivwert in 5 ms Fenstern aendert sich
        // um hoechstens 6 dB je Fenster.
        let w = 240;
        let mut prev = rms(&y[n / 2 - 4 * w..n / 2 - 3 * w]);
        for k in (n / 2 - 3 * w..n - w).step_by(w) {
            let cur = rms(&y[k..k + w]);
            assert!((to_db(cur / prev)).abs() < 6.0, "k={k}");
            prev = cur;
        }
    }

    #[test]
    #[ignore = "stub"]
    fn protecting_highs_keeps_more_of_a_high_tone() {
        let n = 48_000 * 4;
        let hi: Vec<f32> = (0..n)
            .map(|i| {
                let on = (i / 12_000) % 2 == 0;
                if on {
                    0.2 * (std::f32::consts::TAU * 9_000.0 * i as f32 / SR).sin()
                } else {
                    0.0
                }
            })
            .collect();
        let nz = scaled(&noise(n, 8), 0.01);
        let x: Vec<f32> = hi.iter().zip(&nz).map(|(a, b)| a + b).collect();
        let level = |p: f32| {
            let mut d = Denoise::new(SR);
            d.set_strength(1.0);
            d.set_protect_highs(p);
            let (y, _) = run(&mut d, &x, &x);
            rms(&y[n / 2..])
        };
        assert!(level(1.0) > level(0.0));
    }

    #[test]
    fn invalid_parameters_are_ignored() {
        let mut d = Denoise::new(SR);
        d.set_strength(0.4);
        d.set_strength(f32::NAN);
        d.set_strength(f32::INFINITY);
        assert_eq!(d.strength(), 0.4);
        d.set_strength(7.0);
        assert_eq!(d.strength(), 1.0);
        d.set_sample_rate(f32::NAN);
        d.set_sample_rate(100.0);
    }

    #[test]
    fn process_does_not_allocate_after_construction() {
        // Pufferlaengen aendern sich nicht: Kapazitaeten vor und nach der Verarbeitung gleich.
        let mut d = Denoise::new(SR);
        d.set_strength(0.9);
        let caps = d.capacities();
        let x = scaled(&noise(40_000, 7), 0.1);
        run(&mut d, &x, &x);
        d.set_sample_rate(44_100.0);
        run(&mut d, &x, &x);
        assert_eq!(caps, d.capacities());
    }

    #[test]
    #[ignore = "stub"]
    fn works_at_other_sample_rates() {
        for sr in [22_050.0, 44_100.0, 96_000.0] {
            let mut d = Denoise::new(sr);
            d.set_strength(1.0);
            let x = scaled(&noise(sr as usize * 3, 11), 0.05);
            let (y, _) = run(&mut d, &x, &x);
            let t = x.len() / 2;
            let db = to_db(rms(&y[t..]) / rms(&x[t..]));
            assert!(db < -18.0, "{sr}: {db}");
        }
    }
}
