//! Pruefsignale nach EBU Tech 3341 (Lautheit, True Peak) und Tech 3342 (Lautheitsspanne),
//! kuenstlich nachgebildet, fuer die laufende Messung.
//!
//! Dazu eine eigene Rechnung nach ITU-R BS.1770 ([`reference`]) und die Offline Messung von
//! ebur128 ohne Histogramm als Vergleich an einem Signal, das weder Ton noch Stille ist.

use rustdaw_analysis::{LiveLoudness, LiveReading, loudness};

/// Stuecke in Frames, wie sie ein Geraet oder ein Ring liefern kann.
const CHUNKS: [usize; 7] = [1, 37, 64, 441, 512, 4096, 9999];
const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// Misst `parts` aus (Pegel in dBFS, Sekunden) eines Tons mit 1 kHz auf beiden Kanaelen.
fn tones(rate: u32, parts: &[(f64, f64)]) -> LiveLoudness {
    let mut meter = LiveLoudness::new(rate).unwrap();
    let mut sizes = CHUNKS.iter().cycle();
    let mut buf = Vec::new();
    let mut want = 2 * sizes.next().unwrap();
    let step = std::f64::consts::TAU * 1000.0 / f64::from(rate);
    let mut n = 0u64;
    for &(db, seconds) in parts {
        let amp = 10f64.powf(db / 20.0);
        for _ in 0..(seconds * f64::from(rate)).round() as usize {
            let v = (amp * (step * n as f64).sin()) as f32;
            n += 1;
            buf.extend_from_slice(&[v, v]);
            if buf.len() >= want {
                meter.add_interleaved(&buf);
                buf.clear();
                want = 2 * sizes.next().unwrap();
            }
        }
    }
    meter.add_interleaved(&buf);
    meter
}

fn near(got: f64, want: f64, tolerance: f64, what: &str) {
    assert!(
        (got - want).abs() <= tolerance,
        "{what}: {got} statt {want}"
    );
}

#[test]
fn a_steady_tone_reads_its_level_everywhere() {
    for (level, rates) in [(-23.0, &RATES[..]), (-33.0, &RATES[..2])] {
        for &rate in rates {
            // Nach 5 s sind alle Fenster voll, die Norm spielt den Ton 20 s lang.
            let r = tones(rate, &[(level, 5.0)]).reading();
            for (value, name) in [
                (r.integrated_lufs, "I"),
                (r.short_term_lufs, "S"),
                (r.momentary_lufs, "M"),
                (r.max_short_term_lufs, "S max"),
                (r.max_momentary_lufs, "M max"),
            ] {
                near(value, level, 0.1, &format!("{rate} {name}"));
            }
        }
    }
}

#[test]
fn quiet_parts_are_gated_out_of_the_integrated_loudness() {
    let quiet = [(-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0)];
    let silent = [
        (-72.0, 10.0),
        (-36.0, 10.0),
        (-23.0, 60.0),
        (-36.0, 10.0),
        (-72.0, 10.0),
    ];
    let close = [(-26.0, 20.0), (-20.0, 20.1), (-26.0, 20.0)];
    let all = [&quiet[..], &silent, &close];
    for (rate, cases) in [(44_100, &all[..]), (192_000, &all[..1])] {
        for case in cases {
            let r = tones(rate, case).reading();
            near(r.integrated_lufs, -23.0, 0.1, &format!("{rate} {case:?}"));
        }
    }
}

#[test]
fn short_term_and_momentary_bridge_a_pattern_as_long_as_their_window() {
    let short: Vec<_> = [(-20.0, 1.34), (-30.0, 1.66)].repeat(5);
    let momentary: Vec<_> = [(-20.0, 0.18), (-30.0, 0.22)].repeat(25);
    for rate in RATES {
        let r = tones(rate, &short).reading();
        near(r.short_term_lufs, -23.0, 0.1, "S");
        near(r.max_short_term_lufs, -23.0, 0.1, "S max");
        let r = tones(rate, &momentary).reading();
        near(r.momentary_lufs, -23.0, 0.1, "M");
        near(r.max_momentary_lufs, -23.0, 0.1, "M max");
    }
}

#[test]
fn the_maxima_find_a_burst_wherever_it_starts() {
    for (rate, every) in [(44_100, 5), (48_000, 1), (192_000, 9)] {
        for i in (0..20).step_by(every) {
            let at = f64::from(i);
            let r = tones(rate, &[(-200.0, 0.15 * at), (-23.0, 3.0), (-200.0, 1.0)]).reading();
            near(
                r.max_short_term_lufs,
                -23.0,
                0.1,
                &format!("{rate} S max {i}"),
            );
            let r = tones(rate, &[(-200.0, 0.02 * at), (-23.0, 0.4), (-200.0, 1.0)]).reading();
            near(
                r.max_momentary_lufs,
                -23.0,
                0.1,
                &format!("{rate} M max {i}"),
            );
        }
    }
}

#[test]
fn the_loudness_range_matches_the_ebu_cases() {
    let cases: [(&[f64], f64); 4] = [
        (&[-20.0, -30.0], 10.0),
        (&[-20.0, -15.0], 5.0),
        (&[-40.0, -20.0], 20.0),
        (&[-50.0, -35.0, -20.0, -35.0, -50.0], 15.0),
    ];
    for (rate, cases) in [(44_100, &cases[..]), (192_000, &cases[..1])] {
        for &(levels, want) in cases {
            let parts: Vec<_> = levels.iter().map(|&l| (l, 20.0)).collect();
            let r = tones(rate, &parts).reading();
            near(r.range_lu, want, 1.0, &format!("{rate} {levels:?}"));
        }
    }
}

/// Misst `f(n)` auf beiden Kanaelen, eine Zehntelsekunde ein- und ausgeblendet.
fn peak_of(rate: u32, f: impl Fn(f64) -> f64) -> LiveReading {
    let fade = f64::from(rate) / 10.0;
    let n = rate as usize;
    let mut signal = Vec::with_capacity(2 * n);
    for i in 0..n {
        let i = i as f64;
        let gain = (i / fade).min((n as f64 - i) / fade).min(1.0);
        let v = (gain * f(i)) as f32;
        signal.extend_from_slice(&[v, v]);
    }
    let mut meter = LiveLoudness::new(rate).unwrap();
    let mut rest = &signal[..];
    for size in CHUNKS.iter().cycle() {
        if rest.is_empty() {
            break;
        }
        let (now, later) = rest.split_at((2 * size).min(rest.len()));
        meter.add_interleaved(now);
        rest = later;
    }
    meter.reading()
}

/// Toene, deren Abtastwerte die Spitze verfehlen: Teiler der Rate, Phase in Grad, Amplitude.
const PEAKS: [(f64, f64, f64); 5] = [
    (4.0, 0.0, 0.5),
    (4.0, 45.0, 0.5),
    (6.0, 60.0, 0.5),
    (8.0, 67.5, 0.5),
    (4.0, 45.0, 1.41),
];

#[test]
fn the_true_peak_between_the_samples_is_found_at_every_rate() {
    for rate in RATES {
        for (divider, phase, amp) in PEAKS {
            let r = peak_of(rate, |n| {
                amp * (std::f64::consts::TAU * n / divider + phase.to_radians()).sin()
            });
            let want = 20.0 * amp.log10();
            for got in [r.true_peak_dbtp, r.true_peaks_dbtp[0], r.true_peaks_dbtp[1]] {
                let off = got - want;
                assert!(
                    (-0.4..=0.2).contains(&off),
                    "{rate}/{divider} {phase}°: {got} statt {want}"
                );
            }
        }
        // Zum Vergleich: die Abtastwerte selbst liegen 3 dB darunter.
        let r = peak_of(rate, |n| {
            (std::f64::consts::TAU * n / 4.0 + std::f64::consts::FRAC_PI_4).sin()
        });
        near(r.sample_peaks_dbfs[0], -3.01, 0.01, "Sample Peak");
    }
}

/// Ein Signal mit Anschlaegen, Pausen und zwei verschiedenen Kanaelen. Das Rauschen faellt zur
/// halben Rate hin ab wie jede Aufnahme: direkt darunter liest auch eine vierfache Rate zu wenig.
fn beat(rate: u32, seconds: f64) -> Vec<f32> {
    let sr = f64::from(rate);
    let mut seed = 1u32;
    let mut last = [0.0f64; 4];
    let mut out = Vec::new();
    for i in 0..(seconds * sr) as usize {
        let t = i as f64 / sr;
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        last.rotate_right(1);
        last[0] = f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0;
        let noise = (last[0] + 3.0 * last[1] + 3.0 * last[2] + last[3]) / 4.0;
        let tau = std::f64::consts::TAU;
        let kick = (-12.0 * (t % 0.5)).exp() * (tau * 55.0 * t).sin();
        let hat = (-60.0 * (t % 0.25)).exp() * noise;
        let pad = if t % 8.0 < 6.0 {
            0.1 * (tau * 440.0 * t).sin()
        } else {
            0.0
        };
        out.push((0.7 * kick + 0.3 * hat + pad) as f32);
        out.push((0.7 * kick - 0.2 * hat + 0.5 * pad) as f32);
    }
    out
}

/// Integrierte Lautheit nach BS.1770 von Hand: Filter aus den analogen Groessen der Norm,
/// Bloecke von 400 ms mit 75 % Ueberlappung, zwei Schwellen.
fn reference(signal: &[f32], rate: u32) -> f64 {
    let sr = f64::from(rate);
    let biquad = |b: [f64; 3], a: [f64; 2], x: &[f64]| -> Vec<f64> {
        let (mut z1, mut z2) = (0.0, 0.0);
        x.iter()
            .map(|&x| {
                let y = b[0] * x + z1;
                z1 = b[1] * x - a[0] * y + z2;
                z2 = b[2] * x - a[1] * y;
                y
            })
            .collect()
    };
    let shelf = {
        let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
        let k = (std::f64::consts::PI * f0 / sr).tan();
        let vh = 10f64.powf(g / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        (
            [
                (vh + vb * k / q + k * k) / a0,
                2.0 * (k * k - vh) / a0,
                (vh - vb * k / q + k * k) / a0,
            ],
            [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        )
    };
    let high = {
        let (f0, q) = (38.13547087602444, 0.5003270373238773);
        let k = (std::f64::consts::PI * f0 / sr).tan();
        let a0 = 1.0 + k / q + k * k;
        (
            [1.0, -2.0, 1.0],
            [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        )
    };
    let block = (0.4 * sr).round() as usize;
    let mut power = vec![0.0; (signal.len() / 2 - block) / (block / 4) + 1];
    for channel in 0..2 {
        let x: Vec<f64> = signal
            .iter()
            .skip(channel)
            .step_by(2)
            .map(|&v| f64::from(v))
            .collect();
        let y = biquad(high.0, high.1, &biquad(shelf.0, shelf.1, &x));
        for (i, p) in power.iter_mut().enumerate() {
            let at = i * (block / 4);
            *p += y[at..at + block].iter().map(|v| v * v).sum::<f64>() / block as f64;
        }
    }
    let lufs = |p: f64| -0.691 + 10.0 * p.log10();
    let mean = |over: f64| {
        let kept: Vec<f64> = power.iter().copied().filter(|&p| lufs(p) > over).collect();
        kept.iter().sum::<f64>() / kept.len() as f64
    };
    lufs(mean(lufs(mean(-70.0)) - 10.0))
}

/// Groesster Betrag zwischen den Abtastwerten, mit einem langen Sinc 16fach dichter gerechnet.
fn reference_peak(signal: &[f32], channel: usize) -> f64 {
    const HALF: isize = 64;
    const STEPS: usize = 16;
    let x: Vec<f64> = signal
        .iter()
        .skip(channel)
        .step_by(2)
        .map(|&v| f64::from(v))
        .collect();
    let kernels: Vec<Vec<f64>> = (0..STEPS)
        .map(|s| {
            let at = s as f64 / STEPS as f64;
            (1 - HALF..=HALF)
                .map(|k| {
                    let d = k as f64 - at;
                    let w = 0.5 + 0.5 * (std::f64::consts::PI * d / (HALF as f64 + 1.0)).cos();
                    let p = std::f64::consts::PI * d;
                    if d == 0.0 { 1.0 } else { w * p.sin() / p }
                })
                .collect()
        })
        .collect();
    // Nur wo die Abtastwerte schon laut sind, kann die Spitze liegen.
    let loud = x.iter().fold(0.0f64, |m, v| m.max(v.abs())) * 0.6;
    let mut top = 0.0f64;
    for i in HALF as usize..x.len() - HALF as usize - 1 {
        if x[i].abs().max(x[i + 1].abs()) < loud {
            continue;
        }
        let part = &x[i + 1 - HALF as usize..=i + HALF as usize];
        for kernel in &kernels {
            let v: f64 = kernel.iter().zip(part).map(|(k, x)| k * x).sum();
            top = top.max(v.abs());
        }
    }
    20.0 * top.log10()
}

#[test]
fn a_beat_agrees_with_an_own_calculation_and_the_offline_measure() {
    for rate in RATES {
        let signal = beat(rate, 9.0);
        let (left, right): (Vec<f32>, Vec<f32>) = signal
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[l, r]| (l, r))
            .unzip();
        let offline = loudness(&left, &right, rate);
        let by_hand = reference(&signal, rate);
        let peaks = [0, 1].map(|c| reference_peak(&signal, c));
        let mut last = None;
        for size in [1, 37, 512, 9999] {
            let mut meter = LiveLoudness::new(rate).unwrap();
            for part in signal.chunks(2 * size) {
                meter.add_interleaved(part);
            }
            let r = meter.reading();
            near(r.integrated_lufs, by_hand, 0.1, &format!("{rate} von Hand"));
            near(
                r.integrated_lufs,
                offline.integrated_lufs,
                0.1,
                &format!("{rate} offline"),
            );
            near(r.range_lu, offline.loudness_range, 0.2, "LRA");
            for (got, want) in r.true_peaks_dbtp.iter().zip(peaks) {
                assert!(
                    (-0.4..=0.2).contains(&(got - want)),
                    "{rate}: {got} statt {want}"
                );
            }
            // Die Groesse der Stuecke aendert nichts.
            assert_eq!(*last.get_or_insert(r), r, "{rate} {size}");
        }
    }
}

#[test]
fn ratios_come_from_the_peak_and_the_loudness() {
    let r = tones(48_000, &[(-10.0, 5.0), (-30.0, 5.0)]).reading();
    near(
        r.plr().unwrap(),
        r.true_peak_dbtp - r.integrated_lufs,
        1e-9,
        "PLR",
    );
    // Die Spitze der ersten Haelfte ist aelter als das Fenster von 3 s.
    near(r.psr().unwrap(), 0.0, 0.2, "PSR");
    assert_eq!(LiveReading::NONE.plr(), None);
    assert_eq!(LiveReading::NONE.psr(), None);
}

#[test]
fn the_distribution_counts_tenths_of_a_second_per_loudness() {
    let meter = tones(48_000, &[(-19.5, 10.0), (-29.5, 10.0)]);
    let counts = meter.distribution();
    let at = |lufs: usize| counts[60 - lufs];
    // Die ersten und die uebergehenden 3 s liegen woanders.
    assert!((65..=80).contains(&at(20)), "{counts:?}");
    assert!((65..=80).contains(&at(30)), "{counts:?}");
    assert!(counts.iter().sum::<u32>() <= 200);
}

#[test]
fn steps_name_the_place_of_a_peak() {
    let mut meter = LiveLoudness::new(48_000).unwrap();
    let mut signal = vec![0.0f32; 2 * 4_800];
    signal[2 * 3_000] = 0.9;
    let mut found = Vec::new();
    for (i, part) in signal.chunks(2 * 700).enumerate() {
        meter.add_each(part, |s| {
            if s.true_peak_dbtp > -6.0 {
                found.push(i * 700 + s.end);
            }
        });
    }
    // Schritte von 10 ms. Der Filter klingt ein paar Samples nach.
    assert!(
        found.len() <= 2 && found[0].abs_diff(3_000) <= 480,
        "{found:?}"
    );
}

/// Druckt die Abweichungen fuer die ADR: `cargo test -p rustdaw-analysis --test ebu_live -- \
/// --ignored --nocapture`.
#[test]
#[ignore = "nur Zahlen"]
fn print_the_deviations() {
    for rate in RATES {
        let signal = beat(rate, 9.0);
        let mut meter = LiveLoudness::new(rate).unwrap();
        meter.add_interleaved(&signal);
        let r = meter.reading();
        let lufs = r.integrated_lufs - reference(&signal, rate);
        let peaks = [0, 1].map(|c| r.true_peaks_dbtp[c] - reference_peak(&signal, c));
        let tones = PEAKS.map(|(divider, phase, amp)| {
            let r = peak_of(rate, |n| {
                amp * (std::f64::consts::TAU * n / divider + phase.to_radians()).sin()
            });
            r.true_peak_dbtp - 20.0 * amp.log10()
        });
        println!("{rate}: LUFS {lufs:+.3}, Schlag {peaks:+.3?}, Toene {tones:+.3?}");
    }
}
