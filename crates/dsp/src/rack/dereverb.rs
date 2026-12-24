//! Raumhall in einer Aufnahme senken.

#[cfg(test)]
mod tests {
    use super::super::tuner::probe;
    use super::super::util::probe::scaled;
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, to_db};

    fn dereverb(sr: f32, settings: &[(usize, f32)]) -> Dereverb {
        let mut fx = Dereverb::new(sr);
        for (i, v) in settings {
            fx.set_param(*i, *v);
        }
        fx
    }

    /// Dauer einer Silbe samt Pause und der Silbe allein in Sekunden.
    const SYLLABLE: (f32, f32) = (0.5, 0.22);

    /// Trockene Silben einer Stimme mit Pausen.
    fn speech(sr: f32, count: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for i in 0..count {
            let base = 130.0 + 25.0 * (i % 3) as f64;
            let mut x = probe::voice(sr, SYLLABLE.0, |t| base + 30.0 * t);
            for (n, v) in x.iter_mut().enumerate() {
                let t = n as f32 / sr;
                *v *= smoothstep(t / 0.008) * smoothstep((SYLLABLE.1 - t) / 0.02);
            }
            out.extend(x);
        }
        out
    }

    /// Kuenstlicher spaeter Hall: abklingendes Rauschen als Impulsantwort, gefaltet ueber die FFT.
    /// Er beginnt 30 ms nach dem Direktschall und hat im Dauerton den Pegel `db` gegen ihn.
    fn reverb(x: &[f32], sr: f32, rt60: f32, db: f32) -> Vec<f32> {
        let tail = (rt60 * sr) as usize;
        let gap = (0.030 * sr) as usize;
        let mut response = vec![0.0; gap];
        response.extend(
            noise(tail, 77)
                .iter()
                .enumerate()
                .map(|(i, v)| v * 10.0f32.powf(-3.0 * i as f32 / tail as f32)),
        );
        let energy: f32 = response.iter().map(|v| v * v).sum();
        let level = db_gain(db) / energy.sqrt();
        let n = (x.len() + response.len()).next_power_of_two();
        let mut planner = RealFftPlanner::<f32>::new();
        let (forward, inverse) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
        let spectrum = |v: &[f32]| {
            let mut v = v.to_vec();
            v.resize(n, 0.0);
            let mut out = forward.make_output_vec();
            forward.process(&mut v, &mut out).unwrap();
            out
        };
        let mut product = spectrum(x);
        for (a, b) in product.iter_mut().zip(spectrum(&response)) {
            *a *= b * (level / n as f32);
        }
        product[0].im = 0.0;
        product[n / 2].im = 0.0;
        let mut out = inverse.make_output_vec();
        inverse.process(&mut product, &mut out).unwrap();
        out.truncate(x.len());
        out
    }

    fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(a, b)| a + b).collect()
    }

    /// Ausgang ohne die Latenz.
    fn aligned(fx: &mut Dereverb, x: &[f32]) -> Vec<f32> {
        let d = fx.latency_samples();
        let mut padded = x.to_vec();
        padded.extend(vec![0.0; d]);
        probe::run(fx, &padded).0.split_off(d)
    }

    /// Pegel in den Pausen ab der dritten Silbe als Effektivwert.
    fn gaps(x: &[f32], sr: f32) -> f32 {
        let chunks = x.chunks_exact((SYLLABLE.0 * sr) as usize).skip(2);
        let picked: Vec<f32> = chunks
            .flat_map(|c| &c[(0.28 * sr) as usize..(0.48 * sr) as usize])
            .copied()
            .collect();
        rms(&picked)
    }

    /// Faktor des trockenen Signals in `x` und Verhaeltnis zum ganzen Rest, beides in dB.
    fn direct_part(x: &[f32], dry: &[f32]) -> (f32, f32) {
        let product = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let factor = product(x, dry) / product(dry, dry);
        let rest: Vec<f32> = x.iter().zip(dry).map(|(x, d)| x - factor * d).collect();
        (to_db(factor), to_db(factor * rms(dry) / rms(&rest)))
    }

    /// Aenderungen durch den Effekt in dB.
    #[derive(Debug)]
    struct Change {
        /// Fahnen in den Pausen.
        gaps: f32,
        /// Direktschall und Hall, jeder fuer sich mit der Gewichtung der Mischung gerechnet.
        direct: f32,
        late: f32,
        /// Verhaeltnis des trockenen Signals zu allem anderen, Verzerrungen eingeschlossen.
        total: f32,
    }

    impl Change {
        /// Gewinn beim Verhaeltnis von Direktschall zu Hall.
        fn gain(&self) -> f32 {
            self.direct - self.late
        }
    }

    /// Trockene Stimme und ihr Hall.
    struct Scene {
        sr: f32,
        dry: Vec<f32>,
        late: Vec<f32>,
    }

    fn scene(sr: f32, rt60: f32, db: f32) -> Scene {
        let dry = speech(sr, 6);
        let late = reverb(&dry, sr, rt60, db);
        Scene { sr, dry, late }
    }

    fn change(scene: &Scene, settings: &[(usize, f32)]) -> Change {
        let Scene { sr, dry, late } = scene;
        let sr = *sr;
        let wet = add(dry, late);
        let from = dry.len() / 4;
        // Beide Kanaele teilen die Gewichtung. Rechts laeuft sehr leise ein Teil allein mit und
        // zeigt, was mit ihm geschieht.
        let part = |part: &[f32]| {
            let mut fx = dereverb(sr, settings);
            let d = fx.latency_samples();
            let (mut l, mut r) = (wet.clone(), scaled(part, -50.0));
            fx.process(&mut l, &mut r);
            let end = wet.len() - d;
            (
                l.split_off(d),
                to_db(rms(&r[from + d..]) / rms(&part[from..end])) + 50.0,
            )
        };
        let (out, direct) = part(dry);
        let (_, late) = part(late);
        let end = out.len();
        let change = Change {
            gaps: to_db(gaps(&out, sr) / gaps(&wet[..end], sr)),
            direct,
            late,
            total: direct_part(&out[from..], &dry[from..end]).1
                - direct_part(&wet[from..end], &dry[from..end]).1,
        };
        println!(
            "{sr} {settings:?}: Gewinn {:.1} {change:.1?}",
            change.gain()
        );
        change
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Dereverb::new(sr)));
    }

    #[test]
    fn no_knob_clicks() {
        checks::turn_every_knob(|| Box::new(Dereverb::new(SR)));
    }

    #[test]
    fn reset_equals_a_new_instance() {
        probe::check_reset(|| dereverb(SR, &[(AMOUNT, 1.0)]));
    }

    #[test]
    fn zero_amount_is_the_input_after_the_latency_in_any_block() {
        for (sr, latency) in [
            (44_100.0, 1_024),
            (48_000.0, 1_024),
            (96_000.0, 2_048),
            (192_000.0, 4_096),
        ] {
            let mut fx = dereverb(sr, &[(AMOUNT, 0.0)]);
            assert_eq!(fx.latency_samples(), latency);
            let x = noise(4 * latency + 2_056, 3);
            let (mut l, mut r) = (x.clone(), scaled(&x, -6.0));
            let mut at = 0;
            for len in [0, 1, 7, 2_048, 4 * latency] {
                fx.process(&mut l[at..at + len], &mut r[at..at + len]);
                at += len;
            }
            let error: Vec<f32> = l[latency..].iter().zip(&x).map(|(a, b)| a - b).collect();
            let db = to_db(rms(&error) / rms(&x));
            assert!(db < -100.0, "{sr}: {db}");
        }
    }

    #[test]
    fn reverb_falls_against_the_direct_sound() {
        for (sr, rt60, db) in [
            (SR, 0.8, -6.0),
            (SR, 0.5, -10.0),
            (SR, 1.5, -3.0),
            (44_100.0, 0.8, -6.0),
            (96_000.0, 0.8, -6.0),
        ] {
            let c = change(&scene(sr, rt60, db), &[(AMOUNT, 1.0), (DECAY, rt60 * 1e3)]);
            assert!(c.gain() > 1.5 && c.gaps < -6.0, "{sr} {rt60} {db}: {c:?}");
            assert!(c.direct > -2.8 && c.total > 0.3, "{sr} {rt60} {db}: {c:?}");
        }
    }

    #[test]
    fn the_default_helps_and_the_amount_scales() {
        let room = scene(SR, 0.8, -6.0);
        let steps = [0.0, 0.3, 0.6, 1.0].map(|a| change(&room, &[(AMOUNT, a)]));
        assert!(steps[0].gaps.abs() < 0.1 && steps[0].gain().abs() < 0.1);
        assert!(steps.windows(2).all(|w| w[1].gain() > w[0].gain() + 0.3));
        assert!(steps[2].gain() > 2.0 && steps[2].gaps < -7.0, "{steps:?}");
        assert!(steps[2].direct > -1.5, "{steps:?}");
    }

    #[test]
    fn a_wrong_decay_time_stays_safe() {
        let room = scene(SR, 0.8, -6.0);
        for decay in [300.0, 2_500.0] {
            let c = change(&room, &[(AMOUNT, 1.0), (DECAY, decay)]);
            assert!(c.gain() > 0.5 && c.direct > -2.0, "{decay}: {c:?}");
        }
    }

    #[test]
    fn a_dry_recording_stays_almost_untouched() {
        let dry = speech(SR, 6);
        for (amount, limit) in [(0.6, -25.0), (1.0, -20.0)] {
            let out = aligned(&mut dereverb(SR, &[(AMOUNT, amount)]), &dry);
            let from = dry.len() / 4;
            let error: Vec<f32> = out.iter().zip(&dry).map(|(a, b)| a - b).collect();
            let db = to_db(rms(&error[from..]) / rms(&dry[from..]));
            println!("{amount}: Abweichung {db:.1} dB");
            assert!(db < limit, "{amount}: {db}");
        }
    }

    #[test]
    fn a_held_tone_is_not_taken_for_reverb() {
        let x = probe::voice(SR, 3.0, |_| 220.0);
        let out = aligned(&mut dereverb(SR, &[(AMOUNT, 1.0)]), &x);
        let from = x.len() / 2;
        let db = to_db(rms(&out[from..]) / rms(&x[from..]));
        assert!(db.abs() < 0.2, "{db}");
    }

    #[test]
    fn protecting_onsets_keeps_more_of_the_attack() {
        let dry = speech(SR, 6);
        let wet = add(&dry, &reverb(&dry, SR, 1.5, 0.0));
        let len = (SYLLABLE.0 * SR) as usize;
        let start = |x: &[f32]| -> Vec<f32> {
            let chunks = x.chunks_exact(len).skip(2);
            chunks.flat_map(|c| &c[..1_440]).copied().collect()
        };
        let kept = |guard| {
            let settings = [(AMOUNT, 1.0), (DECAY, 1_500.0), (ONSETS, guard)];
            let out = aligned(&mut dereverb(SR, &settings), &wet);
            direct_part(&start(&out), &start(&dry)).0
        };
        let (off, on) = (kept(0.0), kept(1.0));
        println!("ohne {off:.2} dB, mit {on:.2} dB");
        assert!(on > off + 0.3 && on > -1.5, "{off} {on}");
    }

    #[test]
    fn the_stereo_image_stays() {
        let dry = speech(SR, 5);
        let wet = add(&dry, &reverb(&dry, SR, 0.8, -6.0));
        let (mut l, mut r) = (wet.clone(), scaled(&wet, -6.0));
        dereverb(SR, &[(AMOUNT, 1.0)]).process(&mut l, &mut r);
        for (a, b) in l.iter().zip(&r) {
            assert!((a * db_gain(-6.0) - b).abs() < 1e-5);
        }
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(Dereverb::new(sr)));
    }
}
