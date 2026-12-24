//! Platzhalter.

/// Messungen, die sich die Tests der Dynamik Effekte teilen.
#[cfg(test)]
pub(super) mod probe {
    use super::{RackEffect, db_gain};
    use crate::testutil::{SR, max_step, power_at, rms, sine, to_db};

    /// Samples zu einer Dauer in Sekunden.
    pub fn secs(s: f32) -> usize {
        (s * SR) as usize
    }

    /// Sinus mit der Spitze `db`.
    pub fn tone(freq: f32, db: f32, len: usize) -> Vec<f32> {
        scaled(&sine(freq, len), db)
    }

    pub fn scaled(x: &[f32], db: f32) -> Vec<f32> {
        x.iter().map(|v| v * db_gain(db)).collect()
    }

    /// Laesst `input` auf beiden Kanaelen laufen und liefert den linken.
    pub fn run(fx: &mut impl RackEffect, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        fx.process(&mut l, &mut r);
        assert_eq!(l, r, "gleiche Kanaele bleiben gleich");
        l
    }

    /// Verstaerkung im letzten Viertel in dB.
    pub fn tail_gain(input: &[f32], out: &[f32]) -> f32 {
        let t = input.len() * 3 / 4;
        to_db(rms(&out[t..]) / rms(&input[t..]))
    }

    /// Verstaerkung nur bei `freq` in der zweiten Haelfte in dB.
    pub fn gain_at(input: &[f32], out: &[f32], freq: f32) -> f32 {
        let t = input.len() / 2;
        to_db((power_at(&out[t..], freq) / power_at(&input[t..], freq)).sqrt())
    }

    /// Der erste Ausschlag eines Impulses kommt ohne Verzoegerung.
    pub fn assert_no_latency(fx: &mut impl RackEffect) {
        assert_eq!(fx.latency_samples(), 0);
        let mut input = vec![0.0; 2_000];
        input[1_000] = 0.5;
        let out = run(fx, &input);
        assert!(out[..1_000].iter().all(|v| *v == 0.0));
        let loudest = (0..out.len()).max_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs()));
        assert_eq!(loudest, Some(1_000));
    }

    /// Jeder Regler von der Vorgabe auf beide Grenzen gedreht: kein Sprung im Signal, der
    /// deutlich groesser ist als die Schritte des Tons vorher und nachher.
    pub fn assert_no_clicks<F: RackEffect>(build: impl Fn() -> F) {
        let input = tone(330.0, -14.0, secs(0.3));
        let at = secs(0.15) + 37;
        for (i, p) in build().params().iter().enumerate() {
            for value in [p.min, p.max] {
                let mut fx = build();
                let (mut a, mut b) = (input[..at].to_vec(), input[at..].to_vec());
                fx.process(&mut a, &mut input[..at].to_vec());
                fx.set_param(i, value);
                fx.process(&mut b, &mut input[at..].to_vec());
                let calm = max_step(&a[at / 2..]).max(max_step(&b[b.len() / 2..]));
                let turn = [&a[at - 1..], &b[..]].concat();
                let step = max_step(&turn);
                assert!(
                    step < calm * 1.3 + 1e-3,
                    "{} auf {value}: {step} {calm}",
                    p.name
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::probe::{assert_no_clicks, run, secs, tail_gain, tone};
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, power_at, rms, to_db};

    fn neutral() -> Multiband {
        let mut m = Multiband::new(SR);
        m.set_param(RATIO, 1.0);
        for band in 0..BANDS {
            m.set_param(GAIN + band, 0.0);
        }
        m
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Multiband::new(sr)));
    }

    #[test]
    fn knobs_do_not_click() {
        assert_no_clicks(|| Multiband::new(SR));
    }

    #[test]
    fn neutral_bands_sum_to_a_flat_response() {
        for freqs in [
            [120.0, 1_000.0, 5_000.0],
            [40.0, 300.0, 2_000.0],
            [500.0, 750.0, 16_000.0],
        ] {
            let mut m = neutral();
            for (i, f) in freqs.into_iter().enumerate() {
                m.set_param(i, f);
            }
            // Impulsantwort: ihr Betrag ist auf der ganzen Achse 1, auch an den Weichen.
            let mut input = vec![0.0; secs(0.5)];
            input[0] = 0.5;
            let out = run(&mut m, &input);
            for f in [
                30.0, 40.0, 80.0, 120.0, 300.0, 500.0, 1_000.0, 2_500.0, 5_000.0, 16_000.0,
            ] {
                let db = to_db((power_at(&out, f) / power_at(&input, f)).sqrt());
                assert!(db.abs() < 0.05, "{f} Hz {freqs:?}: {db}");
            }
        }
    }

    #[test]
    fn nothing_arrives_early_and_the_highs_pass_at_once() {
        let mut input = vec![0.0; 2_000];
        input[1_000] = 0.5;
        let out = run(&mut neutral(), &input);
        assert!(out[..1_000].iter().all(|v| *v == 0.0));
        assert!(out[1_000].abs() > 0.05, "{}", out[1_000]);
        assert_eq!(neutral().latency_samples(), 0);
    }

    #[test]
    fn only_the_loud_band_is_reduced() {
        let mut m = neutral();
        m.set_param(RATIO, 4.0);
        // Der tiefe Ton liegt weit unter der Weiche und kommt nur in Band 1 an.
        m.set_param(0, 250.0);
        for band in 0..BANDS {
            m.set_param(THRESHOLD + band, -20.0);
        }
        let n = secs(1.0);
        let input: Vec<f32> = tone(60.0, -4.0, n)
            .iter()
            .zip(tone(2_500.0, -30.0, n))
            .map(|(a, b)| a + b)
            .collect();
        let out = run(&mut m, &input);
        let low = probe::gain_at(&input, &out, 60.0);
        let mid = probe::gain_at(&input, &out, 2_500.0);
        // 16 dB ueber der Schwelle bei 4:1 sind 12 dB Absenkung.
        assert!((low + 12.0).abs() < 1.5, "{low}");
        assert!(mid.abs() < 0.3, "{mid}");
    }

    #[test]
    fn band_gain_and_mix_work() {
        let mut m = neutral();
        m.set_param(GAIN + 1, 6.0);
        assert!((gain_db_at(&mut m, 350.0) - 6.0).abs() < 0.2);
        let mut m = neutral();
        m.set_param(GAIN + 1, 6.0);
        m.set_param(MIX, 0.0);
        assert!(gain_db_at(&mut m, 350.0).abs() < 0.05);
    }

    #[test]
    fn a_higher_speed_reacts_faster() {
        let early = |speed| {
            let mut m = neutral();
            m.set_param(RATIO, 8.0);
            m.set_param(SPEED, speed);
            let input = tone(400.0, -4.0, secs(0.02));
            tail_gain(&input, &run(&mut m, &input))
        };
        assert!(early(4.0) < early(0.25) - 3.0);
    }

    #[test]
    fn default_keeps_the_level() {
        let input = tone(400.0, -14.0, secs(0.8));
        let db = tail_gain(&input, &run(&mut Multiband::new(SR), &input));
        assert!(db.abs() < 3.0, "{db}");
        // Breites Material, dessen Hoehen wie in Musik abfallen: Rauschen durch mehrere Tiefpaesse
        // 1. Ordnung, auf einen Effektivwert von -16 dB gebracht.
        let mut state = [0.0f32; 4];
        let pink: Vec<f32> = crate::testutil::noise(secs(0.8), 3)
            .into_iter()
            .map(|x| {
                let ks = [0.01, 0.05, 0.25, 1.0];
                state.iter_mut().zip(ks).fold(0.0, |sum, (z, k)| {
                    *z += k * (x - *z);
                    sum + *z
                })
            })
            .collect();
        let input = probe::scaled(&pink, -16.0 - to_db(rms(&pink)));
        let db = tail_gain(&input, &run(&mut Multiband::new(SR), &input));
        assert!(db.abs() < 3.0, "{db}");
    }
}
