//! Künstliche Signale für die Tests der Werksketten.

use std::f32::consts::TAU;

/// Abtastrate aller Signale.
pub const SR: f32 = 48_000.0;

/// Rauschen, bei jedem Lauf dasselbe.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

fn render(seconds: usize, mut sample: impl FnMut(f32) -> f32) -> Vec<f32> {
    let n = seconds * SR as usize;
    (0..n).map(|i| sample(i as f32 / SR)).collect()
}

/// Bringt die Spitze auf `db`.
fn peak_at(mut signal: Vec<f32>, db: f32) -> Vec<f32> {
    let peak = signal.iter().fold(0.0_f32, |p, v| p.max(v.abs()));
    let gain = 10.0_f32.powf(db / 20.0) / peak;
    signal.iter_mut().for_each(|v| *v *= gain);
    signal
}

/// Singende Stimme: Obertöne mit Formanten, zwei Silben je Sekunde, dazwischen ein S.
fn voice(seconds: usize) -> Vec<f32> {
    let notes = [196.0, 220.0, 246.9, 220.0, 174.6, 196.0, 220.0, 164.8];
    let mut noise = Noise(7);
    let (mut phase, mut last) = (0.0_f32, 0.0_f32);
    let signal = render(seconds, |t| {
        let beat = t * 2.0;
        let (note, at) = (beat as usize, beat.fract());
        let f0 = notes[note % notes.len()] * (1.0 + 0.004 * (TAU * 5.5 * t).sin());
        phase = (phase + f0 / SR).fract();
        let formant = |f: f32, center: f32, width: f32| (-((f - center) / width).powi(2)).exp();
        let mut tone = 0.0;
        for h in 1..=24 {
            let f = f0 * h as f32;
            let level = formant(f, 600.0, 250.0)
                + 0.5 * formant(f, 1_300.0, 300.0)
                + 0.25 * formant(f, 2_900.0, 500.0)
                + 0.15 / h as f32;
            tone += level * (TAU * phase * h as f32).sin();
        }
        let envelope = if at < 0.75 {
            (at / 0.05).min(1.0) * ((0.75 - at) / 0.1).min(1.0) * (0.7 + 0.3 * (note % 3) as f32)
        } else {
            0.0
        };
        // Die Differenz zweier Werte hebt die Höhen, wie bei einem S.
        let white = noise.next();
        let hiss = white - last;
        last = white;
        let s = if (0.8..0.95).contains(&at) { 0.25 } else { 0.0 };
        tone * envelope + hiss * s
    });
    peak_at(signal, -9.0)
}

fn drums(seconds: usize) -> Vec<f32> {
    let mut noise = Noise(11);
    let signal = render(seconds, |t| {
        let hit = |every: f32, offset: f32| (t + every - offset) % every;
        let kick = hit(1.0, 0.0);
        let snare = hit(1.0, 0.5);
        let hat = hit(0.25, 0.0);
        let white = noise.next();
        let body = (TAU * (50.0 * kick + 6.0 * (1.0 - (-kick * 30.0).exp()))).sin();
        body * (-kick * 9.0).exp()
            + 0.6 * (white + (TAU * 190.0 * snare).sin()) * (-snare * 18.0).exp()
            + 0.15 * white * (-hat * 60.0).exp()
    });
    peak_at(signal, -6.0)
}

fn plucked(
    seconds: usize,
    notes: &'static [f32],
    per_second: f32,
    harmonics: u32,
    decay: f32,
) -> Vec<f32> {
    let signal = render(seconds, |t| {
        let beat = t * per_second;
        let f0 = notes[beat as usize % notes.len()];
        let at = beat.fract() / per_second;
        (1..=harmonics)
            .map(|h| {
                let h = h as f32;
                (TAU * f0 * h * at).sin() / h * (-at * decay * (1.0 + 0.3 * h)).exp()
            })
            .sum::<f32>()
            * (at / 0.003).min(1.0)
            // Der alte Ton klingt aus, bevor der nächste kommt, sonst knackst schon der Eingang.
            * ((1.0 / per_second - at) / 0.005).min(1.0)
    });
    peak_at(signal, -9.0)
}

fn bass(seconds: usize) -> Vec<f32> {
    plucked(seconds, &[55.0, 55.0, 73.4, 49.0], 2.0, 10, 1.5)
}

fn guitar(seconds: usize) -> Vec<f32> {
    plucked(
        seconds,
        &[196.0, 246.9, 293.7, 392.0, 329.6, 246.9],
        4.0,
        16,
        2.5,
    )
}

/// `seconds` Sekunden Signal, das zur Werkskette `name` passt.
pub fn signal_for(name: &str, seconds: usize) -> Vec<f32> {
    match name {
        "Drum Bus" => drums(seconds),
        "Bass" => bass(seconds),
        "Akustikgitarre" => guitar(seconds),
        "Mastering" => {
            let parts = [
                drums(seconds),
                bass(seconds),
                guitar(seconds),
                voice(seconds),
            ];
            let mix = (0..parts[0].len()).map(|i| parts.iter().map(|p| p[i]).sum());
            peak_at(mix.collect(), -6.0)
        }
        _ => voice(seconds),
    }
}
