//! Raumhall durch Faltung mit berechneten Raeumen.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, sine, to_db};

    const ROOM: usize = 0;
    const SIZE: usize = 1;
    const LENGTH: usize = 2;
    const PREDELAY: usize = 3;
    const DAMPING: usize = 4;
    const CUT: usize = 5;
    const WIDTH: usize = 6;
    const MIX: usize = 7;

    /// Vorgaben, nur Hall und ohne Hochpass, dazu `changes`.
    fn wet_at(sr: f32, changes: &[(usize, f32)]) -> Room {
        let mut fx = Room::new(sr);
        for &(i, v) in [(MIX, 1.0), (CUT, 20.0)].iter().chain(changes) {
            fx.set_param(i, v);
        }
        fx
    }

    fn wet(changes: &[(usize, f32)]) -> Room {
        wet_at(SR, changes)
    }

    fn impulse(fx: &mut Room, len: usize) -> [Vec<f32>; 2] {
        let mut x = [vec![0.0; len], vec![0.0; len]];
        x.iter_mut().for_each(|x| x[0] = 1.0);
        let [l, r] = &mut x;
        fx.process(l, r);
        x
    }

    fn spec(room: usize, length: f32, damping: f32) -> Spec {
        Spec {
            room,
            size: 1.0,
            length,
            damping,
        }
    }

    /// Rauschen mit etwa gleicher Leistung je Oktave, wie Musik.
    fn pink(len: usize, seed: u32) -> Vec<f32> {
        let mut poles = [0.0; 3];
        let mut x = noise(len, seed);
        for x in &mut x {
            let steps = [(0.997_65, 0.099), (0.963, 0.296_5), (0.57, 1.052_7)];
            for (p, (keep, add)) in poles.iter_mut().zip(steps) {
                *p = *p * keep + *x * add;
            }
            *x = 0.1 * (poles.iter().sum::<f32>() + *x * 0.185);
        }
        x
    }

    /// Abklingzeit in Sekunden aus der Energie, die nach jedem Zeitpunkt noch kommt.
    fn decay_secs(x: &[f32], sr: f32) -> f32 {
        let mut left: Vec<f64> = x.iter().map(|v| f64::from(*v).powi(2)).collect();
        for i in (0..left.len() - 1).rev() {
            left[i] += left[i + 1];
        }
        let at = |db: f64| {
            let goal = left[0] * 10f64.powf(db / 10.0);
            left.iter().position(|v| *v <= goal).unwrap() as f32
        };
        2.0 * (at(-35.0) - at(-5.0)) / sr
    }

    fn band_decay(x: &[f32], sr: f32, hz: f32) -> f32 {
        // Steil, sonst klingen am Ende nur noch die Nachbarn mit laengerer Zeit.
        let mut x = x.to_vec();
        for _ in 0..3 {
            Biquad::new(sr, FilterKind::BandPass, hz, 3.0, 0.0).process(&mut x);
        }
        decay_secs(&x, sr)
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Room::new(sr)));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        checks::turn_every_knob(|| Box::new(Room::new(SR)));
    }

    #[test]
    fn partitions_add_up_to_the_plain_convolution_and_swap_filters() {
        const BLOCK: usize = 16;
        let levels = [(1, 15), (8, 14), (64, 2)];
        let answers = [noise(4_080, 1), noise(4_080, 2)];
        let mut conv = Convolver::new(BLOCK, &levels, 0.5);
        let fill = |conv: &mut Convolver, slot: usize, h: &[f32]| {
            let mut at = 0;
            for (level, (scale, parts)) in levels.into_iter().enumerate() {
                for part in 0..parts {
                    let next = at + scale * BLOCK;
                    for side in 0..2 {
                        conv.load(slot, level, part, side, &h[at..next]);
                    }
                    at = next;
                }
                conv.finish(level);
            }
            assert_eq!(at, h.len());
        };
        fill(&mut conv, 0, &answers[0]);
        let input = [noise(18_000, 3), noise(18_000, 4)];
        let mut out = [vec![], vec![]];
        for i in 0..18_000 {
            if i == 6_003 {
                let slot = conv.begin_next();
                fill(&mut conv, slot, &answers[1]);
            }
            let (y, full) = conv.tick([input[0][i], input[1][i]]);
            out.iter_mut().zip(y).for_each(|(o, y)| o.push(y));
            if full {
                conv.step();
            }
        }
        assert!(conv.is_idle() && conv.front() == 1);
        let plain = |side: usize, h: &[f32], at: usize| -> f32 {
            let x = &input[side][..(at + 1).saturating_sub(BLOCK)];
            x.iter().rev().zip(h).map(|(x, h)| x * h).sum()
        };
        for (side, out) in out.iter().enumerate() {
            for (range, h) in [(0..6_000, &answers[0]), (12_000..18_000, &answers[1])] {
                for at in range.step_by(37) {
                    let (is, goal) = (out[at], plain(side, h, at));
                    assert!((is - goal).abs() < 2e-3, "{side} {at}: {is} statt {goal}");
                }
            }
        }
    }

    #[test]
    fn the_dry_signal_passes_at_once_and_unchanged() {
        let mut fx = Room::new(SR);
        fx.set_param(MIX, 0.0);
        let input = [noise(9_600, 1), noise(9_600, 2)];
        let [mut l, mut r] = input.clone();
        fx.process(&mut l, &mut r);
        assert_eq!([l, r], input);
        assert_eq!(fx.latency_samples(), 0);
    }

    #[test]
    fn every_room_decays_in_its_time() {
        for (room, length) in [(0, 1.0), (1, 1.0), (2, 0.4), (3, 0.3)] {
            let goal = spec(room, length, 0.4);
            let mut fx = wet(&[(ROOM, room as f32), (LENGTH, length)]);
            let [l, _] = impulse(&mut fx, (goal.decay() * 1.3 * SR) as usize);
            for hz in [500.0, 4_000.0] {
                let ratio = band_decay(&l, SR, hz) / goal.decay_at(hz);
                assert!((ratio - 1.0).abs() < 0.15, "{room} {hz} Hz: {ratio}");
            }
        }
    }

    #[test]
    fn damping_shortens_the_highs_only() {
        let decay = |damping: f32, hz: f32| {
            let [l, _] = impulse(&mut wet(&[(DAMPING, damping)]), 40_000);
            band_decay(&l, SR, hz)
        };
        assert!((decay(1.0, 300.0) / decay(0.0, 300.0) - 1.0).abs() < 0.12);
        assert!(decay(1.0, 5_000.0) < 0.4 * decay(0.0, 5_000.0));
    }

    #[test]
    fn reflections_come_where_the_box_puts_them() {
        for size in [0.5, 1.0, 1.5] {
            let model = Model::new(&SHAPES[2]);
            let [l, r] = impulse(
                &mut wet(&[(ROOM, 2.0), (SIZE, size), (DAMPING, 0.0)]),
                4_800,
            );
            for (x, images) in [l, r].iter().zip(&model.images) {
                let first = images.iter().map(|i| i.metres).fold(f32::MAX, f32::min);
                let at = ((first - model.direct) * size / SOUND + LEAD_SECS) * SR;
                let onset = x.iter().position(|v| v.abs() > 1e-3).unwrap() as f32;
                assert!((onset - at).abs() < 4.0, "{size}: {onset} statt {at}");
            }
        }
    }

    #[test]
    fn single_echoes_turn_into_a_dense_tail() {
        // Anteil der Werte ausserhalb der Standardabweichung, bei dichtem Rauschen 0,317.
        let [l, _] = impulse(&mut wet(&[(ROOM, 2.0), (DAMPING, 0.0)]), 24_000);
        let density = |from: usize| {
            let part = &l[from..from + 960];
            let sigma = rms(part);
            part.iter().filter(|v| v.abs() > sigma).count() as f32 / 960.0 / 0.317
        };
        assert!(density(400) < 0.5, "{}", density(400));
        for from in [7_200, 12_000, 20_000] {
            assert!(density(from) > 0.85, "ab {from}: {}", density(from));
        }
    }

    #[test]
    fn the_energy_falls_without_a_step_from_echoes_to_noise() {
        // Die Uebergabe und die Grenzen der Partitionen duerfen nicht als Stufe zu hoeren sein.
        let [l, r] = impulse(&mut wet(&[(ROOM, 2.0), (DAMPING, 0.0)]), 33_600);
        let mut bands = [l, r];
        for x in &mut bands {
            Biquad::new(SR, FilterKind::LowPass, 2_000.0, 0.7, 0.0).process(x);
        }
        let rate = -60.0 / spec(2, 1.0, 0.0).decay_at(1_000.0);
        let db: Vec<f32> = (0..14)
            .map(|i| {
                let part = 2_400 * i..2_400 * (i + 1);
                let power: f32 = bands.iter().map(|x| rms(&x[part.clone()]).powi(2)).sum();
                10.0 * power.log10() - rate * 0.05 * i as f32
            })
            .collect();
        let mean = db.iter().sum::<f32>() / 14.0;
        assert!(db.iter().all(|v| (v - mean).abs() < 3.0), "{db:?}");
    }

    #[test]
    fn the_level_does_not_depend_on_room_or_length() {
        for changes in [
            [(ROOM, 0.0), (LENGTH, 1.0)],
            [(ROOM, 1.0), (LENGTH, 0.4)],
            [(ROOM, 2.0), (LENGTH, 0.4)],
            [(ROOM, 3.0), (LENGTH, 0.3)],
        ] {
            let (mut l, mut r) = (pink(72_000, 3), pink(72_000, 4));
            let input = rms(&l[48_000..]);
            wet(&changes).process(&mut l, &mut r);
            let db = to_db(rms(&l[48_000..]) / input / WET_LEVEL);
            // Der Sollpegel gilt fuer gleiche Leistung je Oktave von 100 Hz bis 10 kHz.
            assert!((db + 1.7).abs() < 1.0, "{changes:?}: {db}");
        }
    }

    #[test]
    fn a_new_room_takes_over_completely() {
        let input = [noise(48_000, 5), noise(48_000, 6)];
        let run = |fx: &mut Room, from: usize, to: usize| {
            let [mut l, mut r] = input.each_ref().map(|x| x[from..to].to_vec());
            fx.process(&mut l, &mut r);
            l
        };
        let mut fx = wet(&[(ROOM, 1.0)]);
        run(&mut fx, 0, 14_000);
        for (i, v) in [(ROOM, 0.0), (SIZE, 1.3), (DAMPING, 0.1)] {
            fx.set_param(i, v);
        }
        run(&mut fx, 14_000, 40_000);
        let moved = run(&mut fx, 40_000, 48_000);
        let mut fresh = wet(&[(ROOM, 0.0), (SIZE, 1.3), (DAMPING, 0.1)]);
        run(&mut fresh, 0, 40_000);
        let goal = run(&mut fresh, 40_000, 48_000);
        let error: Vec<f32> = moved.iter().zip(&goal).map(|(a, b)| a - b).collect();
        assert!(to_db(rms(&error) / rms(&goal)) < -80.0);
    }

    #[test]
    fn reset_and_block_sizes_leave_no_trace() {
        let input = [noise(40_000, 7), noise(40_000, 8)];
        let changes = [(ROOM, 3.0), (PREDELAY, 30.0)];
        let [mut l, mut r] = input.clone();
        let mut fresh = wet(&changes);
        fresh.process(&mut l, &mut r);

        let mut fx = wet(&[(ROOM, 0.0)]);
        let [mut a, mut b] = input.clone();
        fx.process(&mut a[..20_000], &mut b[..20_000]);
        changes.iter().for_each(|&(i, v)| fx.set_param(i, v));
        // Mitten im Wechsel.
        fx.process(&mut a[20_000..23_000], &mut b[20_000..23_000]);
        fx.reset();
        let [mut a, mut b] = input;
        let mut at = 0;
        for len in [0, 1, 7, 2_048, 64].into_iter().cycle() {
            let end = (at + len).min(a.len());
            fx.process(&mut a[at..end], &mut b[at..end]);
            at = end;
            if at == a.len() {
                break;
            }
        }
        assert!(a == l && b == r);
    }

    #[test]
    fn every_sample_rate_gives_the_same_room() {
        let mut first = None;
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = wet_at(sr, &[(ROOM, 0.0)]);
            let [l, _] = impulse(&mut fx, (0.4 * sr) as usize);
            assert!(l[..(0.003 * sr) as usize].iter().all(|v| v.abs() < 1e-3));
            let ratio = band_decay(&l, sr, 1_000.0) / spec(0, 1.0, 0.4).decay_at(1_000.0);
            assert!((ratio - 1.0).abs() < 0.15, "{sr}: {ratio}");
            // Der Pegel eines Impulses in einem festen Band sinkt mit der Dauer eines Samples.
            let mut low = l.clone();
            Biquad::new(sr, FilterKind::LowPass, 2_000.0, 0.7, 0.0).process(&mut low);
            let db = 10.0 * (low.iter().map(|v| v * v).sum::<f32>() * sr).log10();
            let change = db - *first.get_or_insert(db);
            assert!(change.abs() < 1.5, "{sr}: {change}");
        }
    }

    #[test]
    fn predelay_shifts_the_hall_and_counts_as_silent_gap() {
        let onset = |ms: f32| {
            let [l, _] = impulse(&mut wet(&[(PREDELAY, ms)]), 12_000);
            l.iter().position(|v| v.abs() > 1e-3).unwrap()
        };
        assert_eq!(onset(150.0), onset(0.0) + 7_200);
        assert!(wet(&[(PREDELAY, 150.0)]).silent_gap_ms() * 48.0 > onset(150.0) as f32);
    }

    #[test]
    fn width_goes_from_mono_to_independent_sides() {
        let [l, r] = impulse(&mut wet(&[]), 24_000);
        let product: f32 = l.iter().zip(&r).map(|(a, b)| a * b).sum();
        let similar = product / (rms(&l) * rms(&r) * 24_000.0);
        assert!(similar.abs() < 0.25, "{similar}");
        let (mut l, mut r) = (noise(9_600, 1), noise(9_600, 2));
        wet(&[(WIDTH, 0.0)]).process(&mut l, &mut r);
        assert_eq!(l, r);
    }

    #[test]
    fn the_high_pass_keeps_bass_out_of_the_hall() {
        let level = |cut: f32| {
            let (mut l, mut r) = (sine(60.0, 24_000), sine(60.0, 24_000));
            wet(&[(ROOM, 0.0), (CUT, cut)]).process(&mut l, &mut r);
            rms(&l[14_400..])
        };
        assert!(to_db(level(500.0) / level(20.0)) < -30.0);
    }

    #[test]
    fn defaults_keep_the_level() {
        let input = noise(48_000, 5);
        let (mut l, mut r) = (input.clone(), noise(48_000, 6));
        Room::new(SR).process(&mut l, &mut r);
        let change = to_db(rms(&l[24_000..]) / rms(&input[24_000..]));
        assert!((0.0..3.0).contains(&change), "{change}");
    }

    #[test]
    fn moving_the_room_all_the_time_stays_smooth() {
        let (mut l, mut r) = (sine(100.0, 48_000), sine(100.0, 48_000));
        let mut fx = wet(&[(ROOM, 1.0)]);
        for (i, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
            fx.set_param(SIZE, 0.5 + 0.01 * i as f32);
            fx.set_param(DAMPING, 1.0 - 0.01 * i as f32);
            fx.process(l, r);
        }
        // Ein Sinus von 100 Hz mit Spitze 1 macht Schritte von 0,013.
        assert!(
            max_step(&l) < 0.05 && rms(&l[4_800..]) > 0.1,
            "{}",
            max_step(&l)
        );
    }
}
