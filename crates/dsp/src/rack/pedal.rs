//! Verzerrer nach Art von Bodenpedalen.

#[cfg(test)]
mod tests {
    use super::super::amp::tests::{
        default_level_change, harmonic_db, measured_latency, render, scaled, tone_db,
    };
    use super::super::tuner::probe;
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, sine, to_db};

    fn pedal(settings: &[(usize, f32)]) -> Pedal {
        let mut fx = Pedal::new(SR);
        for (i, v) in settings {
            fx.set_param(*i, *v);
        }
        fx
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Pedal::new(sr)));
    }

    #[test]
    fn no_knob_clicks() {
        // Fuzz verstaerkt am meisten, die Vorgabe prueft `check_knobs`.
        checks::turn_every_knob(|| Box::new(pedal(&[(KIND, 2.0)])));
        probe::check_knobs(|| Box::new(Pedal::new(SR)));
    }

    #[test]
    fn reset_equals_a_new_instance() {
        probe::check_reset(|| pedal(&[(KIND, 2.0), (DRIVE, 0.8), (MIX, 0.5)]));
    }

    #[test]
    fn block_length_does_not_change_the_sound() {
        let x = scaled(&noise(12_000, 4), 0.3);
        let whole = render(&mut pedal(&[(KIND, 1.0)]), &x);
        let mut fx = pedal(&[(KIND, 1.0)]);
        let mut parts = x.clone();
        let mut rest = &mut parts[..];
        for len in [0, 1, 7, 2_048].into_iter().cycle() {
            let (now, later) = rest.split_at_mut(len.min(rest.len()));
            fx.process(now, &mut now.to_vec());
            rest = later;
            if rest.is_empty() {
                break;
            }
        }
        assert_eq!(whole, parts);
    }

    #[test]
    fn dry_mix_is_the_input_after_the_latency() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = Pedal::new(sr);
            fx.set_param(MIX, 0.0);
            let x = noise(4_000, 2);
            let d = fx.latency_samples();
            assert_eq!(d, 39);
            assert_eq!(render(&mut fx, &x)[d..], x[..x.len() - d]);
        }
        // Der sauberste Klang liegt auf derselben Verzoegerung.
        let measured = measured_latency(&mut pedal(&[(KIND, 3.0), (DRIVE, 0.0)]));
        assert_eq!(measured, 39);
    }

    #[test]
    fn kinds_differ_in_their_harmonics() {
        let harmonic = |kind, drive, n| {
            harmonic_db(&mut pedal(&[(KIND, kind), (DRIVE, drive)]), 500.0, 0.25, n)
        };
        let thirds = [3.0, 0.0, 1.0, 2.0].map(|kind| harmonic(kind, 0.0, 3));
        assert!(thirds[0] < -35.0, "{thirds:?}");
        assert!(thirds.windows(2).all(|w| w[0] < w[1] - 1.5), "{thirds:?}");
        for kind in 0..4 {
            let kind = kind as f32;
            let (some, much) = (harmonic(kind, 0.0, 3), harmonic(kind, 1.0, 3));
            assert!(much > some + 1.0, "{kind}: {some} {much}");
        }
        // Der verschobene Arbeitspunkt gibt dem Fuzz auch gerade Obertoene.
        let even = harmonic(2.0, 0.0, 2);
        assert!((-40.0..-10.0).contains(&even), "{even}");
    }

    #[test]
    fn overdrive_keeps_the_bass_cleaner_than_the_mids() {
        let third = |f| harmonic_db(&mut pedal(&[(DRIVE, 0.2)]), f, 0.25, 3);
        assert!(third(80.0) < third(1_000.0) - 6.0);
    }

    #[test]
    fn aliases_stay_low_even_in_full_fuzz() {
        for kind in 0..4 {
            for freq in [2_900.0, 5_100.0, 7_300.0] {
                let mut fx = pedal(&[(KIND, kind as f32), (DRIVE, 1.0)]);
                let out = render(&mut fx, &scaled(&sine(freq, 14_400), 0.25));
                // Alle 100 Hz bis 16 kHz, was kein Oberton ist, ist eine Spiegelung.
                let worst = (1..160)
                    .map(|k| k as f32 * 100.0)
                    .filter(|f| f % freq != 0.0)
                    .map(|f| tone_db(&out, f, freq))
                    .fold(f32::MIN, f32::max);
                println!("{kind} {freq}: {worst:.1} dB");
                assert!(worst < -55.0, "{kind} {freq}: {worst}");
            }
        }
    }

    #[test]
    fn loudness_stays_put_over_drive() {
        for kind in 0..4 {
            for drive in [0.0, 0.5, 1.0] {
                for (freq, limit) in [(300.0, 3.5), (600.0, 1.0), (1_200.0, 2.0)] {
                    let mut fx = pedal(&[(KIND, kind as f32), (DRIVE, drive)]);
                    let out = render(&mut fx, &scaled(&sine(freq, 4_800), 0.25));
                    let db = to_db(rms(&out[2_400..]) / 0.1768);
                    assert!(db.abs() < limit, "{kind} {drive} {freq}: {db}");
                }
            }
            let change = default_level_change(&mut pedal(&[(KIND, kind as f32)]));
            println!("{kind}: {change:.1} dB");
            assert!(change.abs() < 3.0, "{kind}: {change}");
        }
    }

    #[test]
    fn tone_and_lows_move_their_range() {
        let at = |settings: &[(usize, f32)], freq| {
            let mut fx = pedal(&[(KIND, 3.0), (DRIVE, 0.0)]);
            settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
            let out = render(&mut fx, &scaled(&sine(freq, 9_600), 0.03));
            to_db(rms(&out[4_800..]))
        };
        let change = |i, v, f| at(&[(i, v)], f) - at(&[], f);
        assert!(change(TONE, 1.0, 8_000.0) > 12.0);
        assert!(change(TONE, 0.0, 8_000.0) < -12.0);
        assert!(change(TONE, 1.0, 100.0).abs() < 0.5);
        assert!(change(LOWS, 12.0, 50.0) > 10.0);
        assert!(change(LOWS, -12.0, 50.0) < -10.0);
        assert!(change(LOWS, 12.0, 3_000.0).abs() < 0.5);
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(Pedal::new(sr)));
    }
}
