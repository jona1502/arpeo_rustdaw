//! Platzhalter.

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};

    /// `x` mit `level` mal genommen.
    pub(crate) fn scaled(x: &[f32], level: f32) -> Vec<f32> {
        x.iter().map(|v| v * level).collect()
    }

    /// Schickt `input` auf beide Kanaele und liefert den linken.
    pub(crate) fn render(fx: &mut impl Effect, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        fx.process(&mut l, &mut r);
        l
    }

    /// Pegel des Tons `freq` in dB gegen den Grundton. Misst ueber die letzten 4800 Samples,
    /// Vielfache von 10 Hz liegen damit genau im Raster.
    pub(crate) fn tone_db(out: &[f32], freq: f32, fundamental: f32) -> f32 {
        let tail = &out[out.len() - 4_800..];
        to_db((power_at(tail, freq) / power_at(tail, fundamental)).sqrt())
    }

    /// Oberton Nummer `n` eines Sinus mit Spitze `level` in dB gegen den Grundton.
    pub(crate) fn harmonic_db(fx: &mut impl Effect, freq: f32, level: f32, n: u32) -> f32 {
        let out = render(fx, &scaled(&sine(freq, 9_600), level));
        tone_db(&out, freq * n as f32, freq)
    }

    /// Laenge der Verzoegerung mit der groessten Korrelation zwischen Ein und Ausgang.
    pub(crate) fn measured_latency(fx: &mut impl Effect) -> usize {
        let input = scaled(&noise(4_000, 3), 0.01);
        let out = render(fx, &input);
        let score = |lag: usize| -> f32 {
            input
                .iter()
                .zip(&out[lag..])
                .map(|(a, b)| a * b)
                .sum::<f32>()
        };
        (0..600)
            .max_by(|a, b| score(*a).total_cmp(&score(*b)))
            .unwrap()
    }

    /// Dreht jeden stetigen Regler im Klang von einer Grenze zur anderen und prueft auf Spruenge.
    pub(crate) fn assert_no_clicks<T: RackEffect>(build: impl Fn(f32) -> T, limit: f32) {
        let params = build(SR).params();
        let input = scaled(&sine(200.0, 4_800), 0.25);
        for (i, p) in params.iter().enumerate() {
            let steady = |value| {
                let mut fx = build(SR);
                fx.set_param(i, value);
                max_step(&render(&mut fx, &input))
            };
            let bound = steady(p.min).max(steady(p.max));
            let mut fx = build(SR);
            fx.set_param(i, p.min);
            let out = run_with_change(&mut fx, &input, 2_400, |fx| fx.set_param(i, p.max));
            assert!(
                max_step(&out) < bound + limit,
                "{}: {}",
                p.name,
                max_step(&out)
            );
        }
    }

    /// Unterschied der Lautheit in dB bei einem dichten Signal mit -18 dB Effektivwert.
    pub(crate) fn default_level_change(fx: &mut impl Effect) -> f32 {
        // Rosa gefaerbtes Rauschen, naeher an Musik als weisses.
        let mut low = 0.0;
        let pink: Vec<f32> = noise(24_000, 9)
            .iter()
            .map(|x| {
                low += 0.05 * (x - low);
                low + 0.1 * x
            })
            .collect();
        let input = scaled(&pink, 0.126 / rms(&pink));
        let out = render(fx, &input);
        to_db(rms(&out[4_800..]) / rms(&input[4_800..]))
    }

    fn amp(settings: &[(usize, f32)]) -> Amp {
        let mut amp = Amp::new(SR);
        for (i, v) in settings {
            amp.set_param(*i, *v);
        }
        amp
    }

    /// Klar, Gain 0, ohne Box.
    const CLEAN: [(usize, f32); 3] = [(0, 0.0), (1, 0.0), (6, 0.0)];

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Amp::new(sr)));
    }

    #[test]
    fn halfband_round_trip_is_a_pure_delay_in_the_audible_band() {
        let mut h = Halfband::new(32);
        for freq in [100.0, 5_000.0, 15_000.0, 19_000.0] {
            h.reset();
            let input = sine(freq, 2_000);
            for (i, x) in input.iter().enumerate() {
                let pair = h.up(*x);
                let y = h.down(pair);
                if i > 200 {
                    assert!((y - input[i - h.latency()]).abs() < 2e-3, "{freq}");
                }
            }
        }
    }

    #[test]
    fn latency_matches_the_measured_delay_for_every_channel() {
        // Die Spitze der Korrelation verrutscht durch Tiefpass und Klangfilter um wenige Samples.
        for voice in 0..2 {
            let mut fx = amp(&CLEAN);
            fx.set_param(0, voice as f32);
            let measured = measured_latency(&mut fx);
            assert!(measured.abs_diff(fx.latency_samples()) <= 1, "{measured}");
        }
        assert_eq!(amp(&CLEAN).latency_samples(), 39);
    }

    #[test]
    fn gain_adds_harmonics_and_each_channel_drives_harder() {
        let third =
            |voice, gain| harmonic_db(&mut amp(&[(0, voice), (1, gain), (6, 0.0)]), 500.0, 0.25, 3);
        assert!(third(0.0, 0.0) < -40.0, "{}", third(0.0, 0.0));
        assert!(third(1.0, 0.9) > third(1.0, 0.1) + 6.0);
        assert!(third(0.0, 0.5) < third(1.0, 0.5) - 6.0);
        assert!(third(1.0, 0.5) < third(2.0, 0.5));
        assert!(third(2.0, 0.5) > -14.0);
        // Die unsymmetrische Kennlinie bringt auch gerade Obertoene.
        let second = harmonic_db(&mut amp(&[(6, 0.0)]), 500.0, 0.25, 2);
        assert!((-45.0..-6.0).contains(&second), "{second}");
    }

    #[test]
    fn oversampling_keeps_aliases_low() {
        // 5 kHz Lead: der 9. Oberton (45 kHz) laege ohne Oversampling bei 3 kHz, der 11. bei 7 kHz,
        // beide nur etwa 20 dB unter dem Grundton.
        let mut fx = amp(&[(0, 2.0), (1, 0.6), (6, 0.0)]);
        let out = render(&mut fx, &scaled(&sine(5_000.0, 14_400), 0.25));
        for alias in [3_000.0, 7_000.0] {
            let db = tone_db(&out, alias, 5_000.0);
            assert!(db < -42.0, "{alias}: {db}");
        }
    }

    #[test]
    fn tone_controls_move_their_range() {
        let quiet = |settings: &[(usize, f32)], freq| {
            let mut fx = amp(&CLEAN);
            settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
            let out = render(&mut fx, &scaled(&sine(freq, 4_800), 0.05));
            to_db(rms(&out[2_400..]))
        };
        for (index, freq, other) in [
            (2, 70.0, 5_000.0),
            (3, 550.0, 12_000.0),
            (4, 8_000.0, 100.0),
            (5, 4_000.0, 100.0),
        ] {
            let change = |f| quiet(&[(index, 12.0)], f) - quiet(&[], f);
            assert!(change(freq) > 8.0, "{index}: {}", change(freq));
            assert!(change(other).abs() < 1.5, "{index}: {}", change(other));
        }
    }

    #[test]
    fn cabinet_removes_fizz_and_rumble() {
        let at = |cab, freq| {
            let out = render(
                &mut amp(&[CLEAN[0], CLEAN[1], (6, cab)]),
                &sine(freq, 4_800),
            );
            to_db(rms(&out[2_880..]))
        };
        let [rumble, mid, fizz] = [25.0, 700.0, 10_000.0].map(|f| at(0.0, f));
        for cab in [1.0, 2.0, 3.0] {
            assert!(at(cab, 10_000.0) < fizz - 20.0);
            assert!(at(cab, 25.0) < rumble - 5.0);
            assert!((at(cab, 700.0) - mid).abs() < 4.0);
        }
        assert!(at(3.0, 50.0) > at(1.0, 50.0) + 4.0);
    }

    #[test]
    fn loudness_stays_put_over_gain_and_by_default() {
        for (voice, gain) in [
            (0, 0.0),
            (0, 1.0),
            (1, 0.0),
            (1, 1.0),
            (2, 0.0),
            (2, 1.0),
            (3, 1.0),
        ] {
            let mut fx = amp(&[(0, voice as f32), (1, gain), (6, 0.0)]);
            let db =
                to_db(rms(&render(&mut fx, &scaled(&sine(600.0, 4_800), 0.25))[2_400..]) / 0.1768);
            assert!(db.abs() < 4.5, "{voice} {gain}: {db}");
        }
        let change = default_level_change(&mut Amp::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(Amp::new, 0.02);
    }
}
