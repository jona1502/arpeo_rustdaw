//! Messung, wie weit der Ausgang hinter der Stimme liegt, und wie schnell ein Einsatz sitzt.

use super::Tuner;
use super::bench::{cases, clicks, phrase, sing};
use super::probe::{cents_off, db, level_at, note_hz, run, voice};
use crate::effect::Effect;
use crate::rack::RackEffect;
use crate::testutil::{SR, noise};

/// Langsam schwankender Pegel, dessen Verlauf sich nicht wiederholt.
fn breath(len: usize) -> Vec<f32> {
    let mut low = (0.0f32, 0.0f32);
    noise(len, 11)
        .iter()
        .map(|v| {
            low.0 += (v - low.0) * 0.008;
            low.1 += (low.0 - low.1) * 0.008;
            (1.0 + 6.0 * low.1).clamp(0.2, 2.0)
        })
        .collect()
}

/// Mittlerer Rueckstand des Ausgangs in ms aus der Kreuzkorrelation der Huellkurven.
pub fn lag_ms(build: &dyn Fn() -> Tuner, midi: f64) -> f64 {
    let hz = note_hz(midi);
    let x: Vec<f32> = voice(SR, 3.0, |_| hz)
        .iter()
        .zip(breath(144_000))
        .map(|(v, g)| v * g)
        .collect();
    let y = run(&mut build(), &x).0;
    // Mittlere Leistung ueber genau vier Perioden, die Schwebung faellt dabei heraus.
    let envelope = |x: &[f32]| -> Vec<f64> {
        let width = (4.0 * f64::from(SR) / hz).round() as usize;
        let mut sum: f64 = x[..width].iter().map(|v| f64::from(v * v)).sum();
        let all = (width..x.len()).map(|i| {
            sum += f64::from(x[i] * x[i]) - f64::from(x[i - width] * x[i - width]);
            sum.max(0.0).sqrt()
        });
        all.collect()
    };
    let (a, b) = (envelope(&x), envelope(&y));
    let part = 24_000..130_000;
    let score = |lag: i32| {
        let shifted = |i: usize| b[(i as i32 + lag) as usize];
        let n = part.len() as f64 / 7.0;
        let (mut ma, mut mb) = (0.0, 0.0);
        for i in part.clone().step_by(7) {
            ma += a[i] / n;
            mb += shifted(i) / n;
        }
        let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
        for i in part.clone().step_by(7) {
            let (p, q) = (a[i] - ma, shifted(i) - mb);
            ab += p * q;
            aa += p * p;
            bb += q * q;
        }
        ab / (aa * bb).sqrt()
    };
    let best = (-480..=1_920)
        .step_by(12)
        .max_by(|&a, &b| score(a).total_cmp(&score(b)));
    f64::from(best.unwrap_or(0)) / f64::from(SR) * 1e3
}

/// Zeit in ms vom Einsatz einer Stimme bis zur richtigen Note: Anzeige und Ausgang.
pub fn onset_ms(build: &dyn Fn() -> Tuner, midi: f64, hiss: f32) -> (f64, f64) {
    let start = 24_000;
    let sung = voice(SR, 0.4, |_| note_hz(midi + 0.4));
    let mut x: Vec<f32> = noise(start + sung.len(), 3)
        .iter()
        .map(|v| v * hiss)
        .collect();
    for (i, v) in sung.iter().enumerate() {
        x[start + i] += v * (i as f32 / 240.0).min(1.0);
    }
    let mut fx = build();
    let (mut y, mut other) = (x.clone(), x);
    let mut shown = 999.0;
    for (n, (l, r)) in y.chunks_mut(24).zip(other.chunks_mut(24)).enumerate() {
        fx.process(l, r);
        let right = (fx.reading().tone).is_some_and(|t| t.note == Some(midi as i32));
        if right && shown == 999.0 {
            shown = ((n + 1) * 24 - start.min((n + 1) * 24)) as f64 / f64::from(SR) * 1e3;
        }
    }
    // Der Ausgang sitzt nach dem letzten Fenster aus vier Perioden, das daneben liegt.
    let width = ((4.0 * f64::from(SR) / note_hz(midi)) as usize).max(1_200);
    let off = (start..start + 9_600)
        .step_by(24)
        .rfind(|&at| cents_off(&y[at..at + width], SR, note_hz(midi)).abs() > 15.0);
    let heard = off.map_or(0.0, |at| {
        (at + width / 2 - start) as f64 / f64::from(SR) * 1e3
    });
    (shown, heard)
}

/// Groesste und mittlere Abweichung der ersten 14 Teiltoene in dB von einer Stimme, die gleich
/// auf der Zielnote gesungen haette.
pub fn colour_db(build: &dyn Fn() -> Tuner, sung: f64, goal: f64) -> (f64, f64) {
    let y = run(&mut build(), &voice(SR, 1.2, |_| note_hz(sung))).0;
    let ideal = voice(SR, 1.2, |_| note_hz(goal));
    let all: Vec<f64> = (1..=14)
        .map(|k| note_hz(goal) * f64::from(k))
        .filter(|f| *f < 6_000.0)
        .map(|f| db(level_at(&y[28_800..], SR, f) / level_at(&ideal[28_800..], SR, f)))
        .collect();
    let square = all.iter().map(|v| v * v).sum::<f64>() / all.len() as f64;
    (
        all.iter().fold(0.0, |m, v| f64::max(m, v.abs())),
        square.sqrt(),
    )
}

/// Baut den Effekt im Modus "Hart".
fn hard(live: bool) -> Tuner {
    let mut fx = Tuner::new(SR);
    fx.set_param(super::MODE, 1.0);
    fx.set_param(super::LIVE, f32::from(live));
    fx
}

#[test]
fn the_switch_moves_the_latency_at_once() {
    let mut fx = Tuner::new(SR);
    assert_eq!((fx.latency_samples(), fx.max_latency_samples()), (960, 960));
    fx.set_param(super::LIVE, 1.0);
    assert_eq!((fx.latency_samples(), fx.max_latency_samples()), (0, 960));
}

#[test]
fn live_passes_unvoiced_sound_without_any_delay() {
    let x: Vec<f32> = noise(24_000, 5).iter().map(|v| v * 0.3).collect();
    let (l, r) = run(&mut hard(true), &x);
    assert!(l == x && r == x);
}

#[test]
fn live_stays_within_one_period_of_the_voice() {
    for midi in [45.0, 55.0, 67.0] {
        let period = 1e3 / note_hz(midi);
        let right = lag_ms(&|| hard(true), midi);
        let wrong = lag_ms(&|| hard(true), midi + 0.4);
        println!("Note {midi}: Rueckstand {right:.2} und {wrong:.2} ms, Periode {period:.2} ms");
        assert!(right < 0.5 && wrong < period + 0.3, "{midi}");
    }
}

#[test]
fn live_finds_the_note_soon_after_the_onset() {
    // Zwei Perioden sind das Mindeste, dazu kommen Filter und Takt der Auswertung.
    for (midi, most) in [(45.0, 22.0), (50.0, 18.0), (55.0, 16.0), (67.0, 16.0)] {
        for hiss in [0.0, 0.003] {
            let (shown, _) = onset_ms(&|| hard(true), midi, hiss);
            println!("Note {midi}: {shown:.1} ms");
            assert!(shown <= most, "{midi} {hiss}: {shown}");
        }
    }
}

/// Umschalten mitten im Ton, im Rauschen und in der Stille.
#[test]
fn switching_live_does_not_click_and_keeps_the_tone() {
    let mut x = voice(SR, 1.0, |_| note_hz(57.3));
    let len = x.len();
    for (i, v) in x.iter_mut().enumerate() {
        *v *= (i.min(len - i) as f32 / 960.0).min(1.0);
    }
    x.extend(noise(24_000, 9).iter().map(|v| 0.01 * v));
    let mut fx = hard(false);
    let (mut y, mut other) = (x.clone(), x.clone());
    for (n, (l, r)) in y.chunks_mut(64).zip(other.chunks_mut(64)).enumerate() {
        if n % 90 == 89 {
            let live = n / 90 % 2 == 0;
            let tone = fx.reading().tone;
            fx.set_param(super::LIVE, f32::from(live));
            assert_eq!(fx.reading().tone, tone);
        }
        fx.process(l, r);
    }
    let found: Vec<usize> = (0..y.len() / 4_800)
        .filter(|p| clicks(&y[p * 4_800..][..4_800], &x[p * 4_800..][..4_800]) > 0)
        .collect();
    assert!(found.is_empty(), "Knackser in den Zehnteln {found:?}");
}

#[test]
fn uneven_periods_do_not_sound_an_octave_low() {
    let hz = 307.0;
    let x: Vec<f32> = (0..48_000)
        .map(|i| {
            let p = std::f64::consts::TAU * hz / f64::from(SR) * f64::from(i);
            let tone = 0.14 * p.cos() + 0.28 * (2.0 * p).cos() + 0.2 * (3.0 * p).cos();
            (tone + 0.035 * (1.5 * p).sin()) as f32
        })
        .collect();
    for live in [false, true] {
        let y = run(&mut hard(live), &x).0;
        let goal = note_hz(63.0);
        let level = |k: f64| level_at(&y[24_000..], SR, goal * k);
        let rest = db(level(2.5) / level(3.0));
        println!("Live {live}: zwischen den Teiltoenen {rest:.1} dB");
        assert!(rest < -30.0, "{live}: {rest}");
    }
}

/// Mit verschobenen Formanten liest ein Stueck auch hinter seiner Marke, dort fehlt "Live" das
/// Signal. Es darf deshalb nicht knicken.
#[test]
fn moved_formants_do_not_kink_in_live() {
    let take = sing(&phrase(55.0)[..3], cases()[1].1, 1);
    for formant in [-12.0, 12.0] {
        let [normal, live] = [(false, 960), (true, 0)].map(|(live, late)| {
            let mut fx = hard(live);
            fx.set_param(super::FORMANT, formant);
            let y = run(&mut fx, &take.x).0;
            (y[late..].windows(4).zip(&take.pitch))
                .filter(|(_, pitch)| **pitch > 0.0)
                .fold(0.0, |m, (w, _)| {
                    f32::max(m, (w[3] - 3.0 * w[2] + 3.0 * w[1] - w[0]).abs())
                })
        });
        println!("Formant {formant}: Knick {normal:.4} und {live:.4}");
        assert!(live < 1.3 * normal, "{formant}: {live} statt {normal}");
    }
}

/// Beim Springen um zwei Oktaven liegen kurz viele laute Stuecke uebereinander.
#[test]
fn no_pulse_gets_louder_than_the_voice() {
    let take = sing(&phrase(50.0)[..5], cases()[1].1, 3);
    for (live, late) in [(false, 960), (true, 0)] {
        let mut fx = hard(live);
        let (mut l, mut r) = (take.x.clone(), take.x.clone());
        for (n, (l, r)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
            if n % 60 == 0 {
                let up = if n / 60 % 2 == 0 { 12.0 } else { -12.0 };
                fx.set_param(super::TRANSPOSE, up);
            }
            fx.process(l, r);
        }
        let mut most = 0.0f32;
        for (at, y) in l[late..].iter().enumerate().skip(4_800) {
            if at % 40 == 0 {
                let near = &take.x[at - 1_200..(at + 1_200).min(take.x.len())];
                let top = near.iter().fold(0.02, |m, v| f32::max(m, v.abs()));
                let here = l[late + at..].iter().take(40);
                most = most.max(here.fold(y.abs(), |m, v| m.max(v.abs())) / top);
            }
        }
        println!("Live {live}: lautester Puls {most:.2} mal der Eingang");
        assert!(most < 1.2, "{live}: {most}");
    }
}

/// Schneller gelesene Hoehen lagen sonst gespiegelt im Hoerbaren.
#[test]
fn higher_formants_do_not_fold_treble_back() {
    let sine = |i: usize, hz: f64| (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin();
    let x = voice(SR, 1.0, |_| note_hz(57.0));
    let with: Vec<f32> = (x.iter().enumerate())
        .map(|(i, v)| v + 0.1 * sine(i, 19_000.0) as f32)
        .collect();
    let y = [&x, &with].map(|x| {
        let mut fx = hard(false);
        fx.set_param(super::FORMANT, 12.0);
        run(&mut fx, x).0
    });
    let more: Vec<f32> = y[0].iter().zip(&y[1]).map(|(a, b)| b - a).collect();
    let rest = db(super::probe::rms(&more[24_000..]) / 0.0707);
    println!("Gespiegelte Hoehen: {rest:.1} dB");
    assert!(rest < -20.0, "{rest}");
}

#[test]
#[ignore = "Messung"]
fn live_table() {
    for live in [false, true] {
        let hard = || hard(live);
        println!("Live {live}: gemeldet {} Samples", hard().latency_samples());
        for midi in [40.0, 45.0, 50.0, 55.0, 60.0, 67.0, 74.0] {
            let period = 1e3 / note_hz(midi);
            let lag = [0.0, 0.4, -0.4].map(|off| lag_ms(&hard, midi + off));
            let clean = onset_ms(&hard, midi, 0.0);
            let dirty = onset_ms(&hard, midi, 0.003);
            let colour = [0.45, -0.45].map(|off| colour_db(&hard, midi + off, midi));
            println!(
                "{:4.0} Hz Periode {period:4.1} ms: Rueckstand {lag:.2?} ms, Einsatz {clean:.0?} mit Rauschen {dirty:.0?} ms, Farbe {colour:.1?} dB",
                note_hz(midi)
            );
        }
        let wide = || {
            let mut fx = hard();
            fx.set_param(super::SCALE, 4.0);
            fx
        };
        println!(
            "Farbe bei 1.3 Halbtoenen: {:.1?} dB",
            colour_db(&wide, 53.7, 55.0)
        );
    }
}
