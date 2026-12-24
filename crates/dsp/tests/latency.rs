//! Latenz aller Studio Effekte, des Limiters und der Rauschunterdrueckung: gemeldet gleich
//! gemessen, und nie mehr als 4 ms.

use rustdaw_dsp::denoise::Denoise;
use rustdaw_dsp::effect::Effect;
use rustdaw_dsp::limiter::Limiter;
use rustdaw_dsp::rack::RackKind;

const RATES: [f32; 5] = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0];
/// Mehr darf kein Effekt verzoegern.
const LIMIT_MS: f32 = 4.0;

/// Weisses Rauschen (xorshift), leise genug, dass Dynamik und Kennlinien kaum eingreifen.
fn noise(len: usize) -> Vec<f32> {
    let mut x = 5u32;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 - 0.5) * 0.04
        })
        .collect()
}

/// Versatz mit der groessten Korrelation zum Eingang und deren Hoehe, 1 ist unveraendert.
fn measure(fx: &mut dyn Effect, reach: usize) -> (usize, f32) {
    // Der Anfang zaehlt nicht mit, dort lernen und blenden manche Effekte noch.
    const SKIP: usize = 4_096;
    const LEN: usize = SKIP + 6_144;
    let x = noise(LEN);
    let mut l = x.clone();
    l.resize(LEN + reach, 0.0);
    let mut r = l.clone();
    for (l, r) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        fx.process(l, r);
    }
    let x = &x[SKIP..];
    let score = |lag: usize| -> f32 { x.iter().zip(&l[SKIP + lag..]).map(|(a, b)| a * b).sum() };
    let own: f32 = x.iter().map(|v| v * v).sum();
    (0..reach)
        .map(|lag| (lag, score(lag) / own))
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .unwrap()
}

/// Alle Effekte zu einer Abtastrate mit Namen und gemeldeter Latenz.
fn all(sr: f32) -> Vec<(String, usize, Box<dyn Effect>)> {
    let mut list: Vec<(String, usize, Box<dyn Effect>)> = Vec::new();
    for &kind in RackKind::ALL {
        let told = kind.build(sr).latency_samples();
        list.push((kind.name().into(), told, Box::new(Boxed(kind.build(sr)))));
    }
    let limiter = Limiter::new(sr, sr, 0.5);
    list.push((
        "Limiter".into(),
        limiter.latency_samples(),
        Box::new(limiter),
    ));
    let mut denoise = Denoise::new(sr);
    // Sonst senkt er das Rauschen, mit dem gemessen wird.
    denoise.set_strength(0.0);
    list.push((
        "Denoise".into(),
        denoise.latency_samples(),
        Box::new(denoise),
    ));
    list
}

struct Boxed(Box<dyn rustdaw_dsp::rack::RackEffect>);

impl Effect for Boxed {
    fn reset(&mut self) {
        self.0.reset();
    }
    fn set_sample_rate(&mut self, sr: f32) {
        self.0.set_sample_rate(sr);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.0.process(left, right);
    }
}

#[test]
fn every_effect_delays_by_exactly_what_it_reports() {
    for sr in [32_000.0, 44_100.0, 48_000.0, 64_000.0, 96_000.0] {
        for (name, told, mut fx) in all(sr) {
            let (lag, height) = measure(&mut *fx, told + 500);
            println!("{name} {sr}: gemeldet {told}, gemessen {lag}, Hoehe {height:.3}");
            // Effekte, die das Signal faerben, verschieben die Spitze der Korrelation um die
            // Gruppenlaufzeit ihrer Klangfilter. Mehr als 0,15 ms waere eine echte Verzoegerung.
            let slack = if (height.abs() - 1.0).abs() < 0.005 {
                0
            } else {
                (0.000_15 * sr) as usize
            };
            assert!(
                lag.abs_diff(told) <= slack,
                "{name} {sr}: {told} gemeldet, {lag} gemessen"
            );
        }
    }
}

#[test]
fn no_effect_needs_more_than_four_milliseconds() {
    for sr in RATES {
        for (name, told, _) in all(sr) {
            // `Tune` darf im normalen Betrieb laenger brauchen, zum Mitsingen gibt es dort einen
            // eigenen Modus ohne Verzoegerung (Entscheidung des Nutzers).
            if name == RackKind::Tuner.name() {
                continue;
            }
            let ms = told as f32 * 1_000.0 / sr;
            assert!(ms <= LIMIT_MS, "{name} {sr}: {ms:.2} ms");
        }
    }
}

#[test]
fn no_unusual_rate_exceeds_the_limit() {
    let mut late = Vec::new();
    for sr in [
        8_000.0, 11_025.0, 16_000.0, 22_050.0, 24_000.0, 32_000.0, 37_800.0, 50_000.0, 64_000.0,
        128_000.0, 176_400.0, 352_800.0, 384_000.0,
    ] {
        for (name, told, _) in all(sr) {
            let ms = told as f32 * 1_000.0 / sr;
            if name != "Tune" && ms > LIMIT_MS {
                late.push(format!("{name} bei {sr}: {ms:.2} ms"));
            }
        }
    }
    assert!(late.is_empty(), "{}", late.join("\n"));
}
