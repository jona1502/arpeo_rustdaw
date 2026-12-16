//! Klangquellen. Alles wird vorab in Puffer gerechnet, damit der Audio Thread
//! spaeter nur noch liest und nie rechnen oder allozieren muss.

use std::f32::consts::PI;

/// Kleiner, schneller Zufallsgenerator fuer Rauschen (xorshift).
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Bassdrum, Sinus mit fallender Tonhoehe und exponentieller Huellkurve.
pub fn kick(sr: f32) -> Vec<f32> {
    let len = (sr * 0.45) as usize;
    let mut phase = 0.0f32;
    (0..len)
        .map(|i| {
            let t = i as f32 / sr;
            let freq = 45.0 + 110.0 * (-t * 28.0).exp();
            phase += 2.0 * PI * freq / sr;
            let env = (-t * 9.0).exp();
            let click = if i < 40 { 0.4 } else { 0.0 };
            (phase.sin() * env * 0.95 + click).clamp(-1.0, 1.0)
        })
        .collect()
}

/// Snare, Rauschen plus ein tiefer Ton.
pub fn snare(sr: f32) -> Vec<f32> {
    let len = (sr * 0.25) as usize;
    let mut n = Noise(0x1234_5678);
    (0..len)
        .map(|i| {
            let t = i as f32 / sr;
            let noise = n.next() * (-t * 22.0).exp();
            let tone = (2.0 * PI * 185.0 * t).sin() * (-t * 30.0).exp();
            (noise * 0.6 + tone * 0.5).clamp(-1.0, 1.0)
        })
        .collect()
}

/// Hi Hat, hochpass gefiltertes Rauschen mit sehr kurzer Huellkurve.
pub fn hat(sr: f32) -> Vec<f32> {
    let len = (sr * 0.08) as usize;
    let mut n = Noise(0x9e37_79b9);
    let mut prev = 0.0f32;
    (0..len)
        .map(|i| {
            let t = i as f32 / sr;
            let raw = n.next();
            let hp = raw - prev; // simpler Hochpass durch Differenz
            prev = raw;
            (hp * 0.5 * (-t * 70.0).exp()).clamp(-1.0, 1.0)
        })
        .collect()
}
