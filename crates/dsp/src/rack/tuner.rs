//! Tonhoehen Korrektur fuer eine einstimmige Stimme.
//!
//! Die Erkennung (YIN) steht im Modul `track`. Verschoben wird im Zeitbereich periodensynchron (PSOLA nach
//! Lent): jede Periode wird als zwei Perioden breites Stueck unveraendert kopiert und im Abstand
//! der neuen Periode wieder abgelegt. Weil der Inhalt eines Stuecks gleich bleibt, bleiben die
//! Formanten stehen, nur der Takt der Stimmbaender aendert sich.
//!
//! Die Stuecke werden Sample fuer Sample gelesen statt am Stueck gerechnet. Das haelt die Last
//! gleichmaessig und braucht nur eine halbe Periode Vorlauf. Die Latenz von 20 ms gleicht zugleich
//! die Verspaetung der Erkennung aus.
//!
//! Eine Stimme, die hoechstens 3 Cent neben der Note liegt, bleibt so. Der Effekt rueckt dann in
//! etwa einer halben Sekunde zeitgleich auf das Original, damit "Mix" keinen Kammfilter ergibt.
//! Solange korrigiert wird, schweben beide Signale beim Mischen gegeneinander.
//!
//! Stimmlose Laute und Stille laufen unveraendert durch, nur um die Latenz verzoegert. Der Wechsel
//! passiert in der Flanke eines Stuecks und ist dort phasengleich.
//!
//! Alle Puffer entstehen im Konstruktor, `process` allokiert, sperrt und paniert nicht.

#[cfg(test)]
pub(super) mod probe;
pub(super) mod track;

use super::{Param, RackEffect, Unit};
use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, coef};
use track::{Line, Sinc, TAPS, Tracker, hann};

pub(super) const NOTES: &[&str] = &[
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "H",
];
const SCALES: &[&str] = &["Chromatisch", "Dur", "Moll", "Pentatonisch"];
/// Halbtoene je Tonleiter als Bits ab dem Grundton.
const SCALE_BITS: [u16; 4] = [
    0b1111_1111_1111,
    0b1010_1011_0101,
    0b0101_1010_1101,
    0b0010_1001_0101,
];
/// Tonhoehe je Stimmlage in Hz.
const RANGES: [(f32, f32); 3] = [(62.0, 400.0), (90.0, 700.0), (150.0, 1_100.0)];

/// Regler des Effekts.
pub const PARAMS: [Param; 7] = [
    Param::choice("Grundton", NOTES, 0),
    Param::choice("Tonleiter", SCALES, 0),
    Param::linear("Tempo", (0.0, 400.0), 20.0, Unit::Ms),
    Param::percent("Natürlich", 0.2),
    Param::linear("Feinstimmung", (-100.0, 100.0), 0.0, Unit::None),
    Param::choice("Stimmlage", &["Tief", "Mittel", "Hoch"], 1),
    Param::percent("Mix", 1.0),
];

const LATENCY_SECS: f32 = 0.02;
/// Abtastrate, fuer die alle Puffer mindestens reichen.
const ROOM_SR: f32 = 192_000.0;
const MIN_SR: f32 = 8_000.0;
/// Groesster Betrag eines Eingangswerts.
const MAX_INPUT: f32 = 1.0e4;
/// Vorsprung in Halbtoenen, den eine andere Note braucht, damit nichts flattert.
const STICKY: f32 = 0.2;
/// So lange muss eine Note klingen, bis der Vorsprung voll gilt. Der Einsatz ist noch ungenau.
const SETTLE_SECS: f32 = 0.06;
/// Zeit, ueber die "Natuerlich" die mittlere Tonhoehe bildet.
const DRIFT_SECS: f32 = 0.15;
/// Bis zur ersten Zahl (Cent) gilt eine Stimme als richtig, ab der zweiten wird voll korrigiert.
const IN_TUNE: (f32, f32) = (3.0, 6.0);
/// So lange muss die Korrektur klein bleiben, damit Vibrato nicht als richtig gilt.
const CALM_SECS: f32 = 0.08;
/// Groesste Aenderung der Periode, mit der ein Versatz zum Original abgebaut wird (10 Cent).
const CATCH_UP: f64 = 0.006;
const GRAINS: usize = 8;

/// Tonhoehe in Halbtoenen (MIDI) aus der Frequenz und zurueck.
fn to_semis(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

pub(super) fn to_hz(semis: f32) -> f32 {
    440.0 * ((semis - 69.0) / 12.0).exp2()
}

/// Ein laufendes Stueck: zwei Perioden um eine Marke, abgelegt um `centre`.
#[derive(Clone, Copy)]
struct Grain {
    centre: f64,
    /// Breite der linken und rechten Flanke in Samples.
    left: f64,
    right: f64,
    /// Ganzzahliger Abstand, um den gelesen wird, der Bruchteil steckt in `kernel`.
    back: u64,
    kernel: [f32; TAPS],
    gain: f32,
    on: bool,
}

/// Anteil des unveraenderten Signals.
#[derive(Clone, Copy)]
enum Dry {
    On,
    Off,
    /// Klingt bis zur Zeit aus oder ein, die zweite Zahl ist die Dauer.
    Out(f64, f64),
    In(f64, f64),
}

/// Tonhoehen Korrektur mit Tonleiter.
pub struct Tuner {
    sr: f32,
    max_sr: f32,
    latency: usize,
    values: [f32; PARAMS.len()],
    mix: Smoothed,
    mix_coef: f32,
    fine: Smoothed,
    primed: bool,
    tracker: Tracker,
    sinc: Sinc,
    lines: [Line; 2],
    /// Zeit in Samples ab 0.
    now: u64,
    grains: [Grain; GRAINS],
    /// Mitte des naechsten Stuecks.
    next: f64,
    /// Flankenbreite des letzten Stuecks.
    width: f64,
    dry: Dry,
    note: Option<i32>,
    /// Alter der Note in Sekunden.
    age: f32,
    drift: f32,
    shift: f32,
    /// Groesste Korrektur der letzten Zeit in Halbtoenen.
    effort: f32,
    /// Ziel in Hz, solange ein Ton erkannt ist.
    target: Option<f32>,
}

impl Tuner {
    /// Baut die Korrektur, hier wird allokiert (nicht im Audio Thread).
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(MIN_SR, 768_000.0)
        } else {
            48_000.0
        };
        let max_sr = sr.max(ROOM_SR);
        // Latenz, halbe laengste Periode und Rand.
        let room = (max_sr * (LATENCY_SECS + 0.5 / track::MIN_HZ)) as usize + 64;
        let mut t = Self {
            sr,
            max_sr,
            latency: 0,
            values: PARAMS.map(|p| p.default),
            mix: Smoothed::new(1.0),
            mix_coef: 1.0,
            fine: Smoothed::new(0.0),
            primed: false,
            tracker: Tracker::new(sr, max_sr),
            sinc: Sinc::new(),
            lines: [Line::new(room), Line::new(room)],
            now: 0,
            grains: [Grain {
                centre: 0.0,
                left: 1.0,
                right: 1.0,
                back: 0,
                kernel: [0.0; TAPS],
                gain: 0.0,
                on: false,
            }; GRAINS],
            next: 0.0,
            width: 1.0,
            dry: Dry::On,
            note: None,
            age: 0.0,
            drift: 0.0,
            shift: 0.0,
            effort: 0.0,
            target: None,
        };
        t.set_sample_rate(sr);
        t
    }

    fn apply_range(&mut self) {
        let (low, high) = RANGES[(self.values[5] as usize).min(2)];
        self.tracker.set_range(low, high);
    }

    /// Note der Tonleiter zu `pitch`. Die laufende bleibt, bis eine andere klar naeher ist.
    fn pick_note(&self, pitch: f32) -> i32 {
        let bits = SCALE_BITS[(self.values[1] as usize).min(3)];
        let root = self.values[0] as i32;
        let allowed = |n: i32| bits >> (n - root).rem_euclid(12) & 1 == 1;
        let away = |n: i32| (pitch - n as f32).abs();
        let around = pitch.round() as i32;
        let best = (around - 3..=around + 3)
            .filter(|&n| allowed(n))
            .min_by(|&a, &b| away(a).total_cmp(&away(b)))
            .unwrap_or(around);
        let hold = STICKY * (self.age / SETTLE_SECS).min(1.0);
        match self.note {
            Some(n) if allowed(n) && away(n) < away(best) + hold => n,
            _ => best,
        }
    }

    /// Neue Auswertung der Erkennung: Zielnote und Korrektur nachfuehren.
    fn retune(&mut self) {
        let hop = self.tracker.hop_secs();
        let fine = self.fine.next(coef(0.02, 1.0 / hop)) / 100.0;
        let Some(period) = self.tracker.period() else {
            (self.note, self.target) = (None, None);
            (self.shift, self.effort) = (0.0, 0.0);
            return;
        };
        let pitch = to_semis(self.sr / period);
        let note = self.pick_note(pitch - fine);
        if self.note.is_none() || (pitch - self.drift).abs() > 0.8 {
            self.drift = pitch;
        }
        self.drift += (pitch - self.drift) * coef(DRIFT_SECS, 1.0 / hop);
        self.age = if self.note == Some(note) {
            self.age + hop
        } else {
            0.0
        };
        self.note = Some(note);
        let natural = self.values[3];
        let heard = pitch + (self.drift - pitch) * natural;
        let wanted = note as f32 + fine - heard;
        let glide = self.values[2] / 1_000.0;
        let k = if glide < hop {
            1.0
        } else {
            coef(glide, 1.0 / hop)
        };
        self.shift += (wanted - self.shift) * k;
        let calm = self.effort * (1.0 - coef(CALM_SECS, 1.0 / hop));
        self.effort = calm.max(self.shift.abs());
        self.target = Some(to_hz(pitch + self.shift));
    }

    /// Legt faellige Stuecke an oder wechselt zwischen Kopie und Korrektur.
    fn schedule(&mut self) {
        let now = self.now as f64;
        let voice = self.tracker.period().zip(self.target);
        if let Dry::Out(end, _) | Dry::In(end, _) = self.dry
            && now >= end
        {
            self.dry = match self.dry {
                Dry::Out(..) => Dry::Off,
                _ => Dry::On,
            };
        }
        match (self.dry, voice) {
            (Dry::On, Some((period, target))) => {
                // Das erste Stueck liegt genau auf der Kopie, der Einstieg ist phasengleich.
                let period = f64::from(period);
                let latency = self.latency as f64;
                let mut mark = self.tracker.mark_near(now + period - latency);
                if mark + latency <= now + 0.5 * period {
                    mark += period;
                }
                let centre = mark + latency;
                self.launch(mark, centre, period, target);
                self.dry = Dry::Out(centre, period.min(centre - now));
            }
            (Dry::Off | Dry::Out(..), Some((period, target))) => {
                let period = f64::from(period);
                if now >= self.next - period {
                    let centre = self.next;
                    let mark = self.tracker.mark_near(centre - self.latency as f64);
                    self.launch(mark, centre, period, target);
                }
            }
            (Dry::Off, None) if now >= self.next - self.width => {
                // Die Kopie uebernimmt die Stelle des naechsten Stuecks.
                let end = self.next.max(now + 0.25 * self.width);
                self.dry = Dry::In(end, end - now);
            }
            _ => {}
        }
    }

    /// Abstand zum naechsten Stueck. Ist die Stimme schon richtig, folgt er ihrer eigenen Periode
    /// und zieht den Versatz zum Original langsam auf 0. Sonst loeschen sich beide beim Mischen
    /// teilweise aus.
    fn spacing(&self, back: f64, period: f64, wanted: f64) -> f64 {
        let (still, full) = IN_TUNE;
        let ease = ((full - 100.0 * self.effort) / (full - still)).clamp(0.0, 1.0);
        let ahead = back - self.latency as f64;
        let ahead = ahead - (ahead / period).round() * period;
        let most = CATCH_UP * period;
        let follow = period - (0.1 * ahead).clamp(-most, most);
        wanted + (follow - wanted) * f64::from(ease)
    }

    fn launch(&mut self, mark: f64, centre: f64, period: f64, target: f32) {
        let spacing = self.spacing(centre - mark, period, f64::from(self.sr / target));
        self.next = centre + spacing;
        self.width = period;
        let now = self.now as f64;
        // Lesestelle = Zeit - (Mitte - Marke), nie aus der Zukunft.
        let back = (centre - mark).clamp(TAPS as f64, (self.lines[0].len() - TAPS) as f64);
        let whole = back.ceil();
        let grain = Grain {
            centre,
            left: period.min(centre - now).max(1.0),
            right: period,
            back: whole as u64,
            kernel: self.sinc.kernel((whole - back) as f32),
            gain: (spacing / period) as f32,
            on: true,
        };
        if let Some(slot) = self.grains.iter_mut().find(|g| !g.on) {
            *slot = grain;
        }
    }

    /// Ein Ausgangswert je Kanal aus Kopie und Stuecken.
    fn render(&mut self) -> ([f32; 2], [f32; 2]) {
        let now = self.now as f64;
        let copy = self.now.wrapping_sub(self.latency as u64);
        let dry = [self.lines[0].get(copy), self.lines[1].get(copy)];
        let level = match self.dry {
            Dry::On => 1.0,
            Dry::Off => 0.0,
            Dry::Out(end, len) => 1.0 - hann((end - now) / len),
            Dry::In(end, len) => hann((end - now) / len),
        } as f32;
        let mut wet = dry.map(|v| v * level);
        for g in self.grains.iter_mut().filter(|g| g.on) {
            let away = now - g.centre;
            if away >= g.right {
                g.on = false;
                continue;
            }
            let edge = if away < 0.0 {
                -away / g.left
            } else {
                away / g.right
            };
            let w = hann(edge) as f32 * g.gain;
            let at = self.now.wrapping_sub(g.back);
            for (out, line) in wet.iter_mut().zip(&self.lines) {
                *out += w * line.read(at, &g.kernel);
            }
        }
        (dry, wet)
    }
}

impl Effect for Tuner {
    fn reset(&mut self) {
        self.tracker.reset();
        for line in &mut self.lines {
            line.clear();
        }
        for g in &mut self.grains {
            g.on = false;
        }
        self.now = 0;
        self.dry = Dry::On;
        (self.note, self.target) = (None, None);
        (self.shift, self.effort) = (0.0, 0.0);
        self.mix.snap();
        self.fine.snap();
        self.primed = false;
    }

    /// Aendert auch [`RackEffect::latency_samples`], loescht den Zustand und allokiert nicht.
    fn set_sample_rate(&mut self, sr: f32) {
        if !sr.is_finite() {
            return;
        }
        self.sr = sr.clamp(MIN_SR, self.max_sr);
        self.latency = (self.sr * LATENCY_SECS).round() as usize;
        self.mix_coef = coef(0.01, self.sr);
        self.tracker.set_sample_rate(self.sr);
        self.apply_range();
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r].map(|v| sanitize(v).clamp(-MAX_INPUT, MAX_INPUT));
            for (line, v) in self.lines.iter_mut().zip(x) {
                line.put(self.now, v);
            }
            // Leicht ungleich, damit gegenphasige Seiten sich nicht ausloeschen.
            if self.tracker.push(0.55 * x[0] + 0.45 * x[1]) {
                self.retune();
            }
            self.schedule();
            let (dry, wet) = self.render();
            let mix = self.mix.next(self.mix_coef);
            *l = sanitize(dry[0] + (wet[0] - dry[0]) * mix);
            *r = sanitize(dry[1] + (wet[1] - dry[1]) * mix);
            self.now += 1;
        }
    }
}

impl RackEffect for Tuner {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(value) = PARAMS.get(index).and_then(|p| p.accept(value)) else {
            return;
        };
        self.values[index] = value;
        match index {
            4 => self.fine.set(value, -100.0, 100.0, !self.primed),
            5 => self.apply_range(),
            6 => self.mix.set(value, 0.0, 1.0, !self.primed),
            _ => {}
        }
    }

    fn latency_samples(&self) -> usize {
        self.latency
    }

    fn silent_gap_ms(&self) -> f32 {
        // Latenz und die laengste Flanke danach.
        2_000.0 * LATENCY_SECS
    }
}

#[cfg(test)]
mod tests {
    use super::probe::*;
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise};
    use std::f64::consts::TAU;

    #[test]
    fn passes_the_shared_checks() {
        checks::check(|sr| Box::new(Tuner::new(sr)));
    }

    #[test]
    fn scales_only_offer_their_notes_and_hold_the_current_one() {
        let mut t = Tuner::new(48_000.0);
        t.set_param(0, 9.0); // A
        t.set_param(1, 2.0); // Moll
        // A Moll hat dieselben Noten wie C Dur.
        for pitch in 40..80 {
            let n = t.pick_note(pitch as f32 + 0.01).rem_euclid(12);
            assert!([0, 2, 4, 5, 7, 9, 11].contains(&n), "{pitch} {n}");
        }
        t.set_param(1, 0.0);
        (t.note, t.age) = (Some(60), 1.0);
        assert_eq!((t.pick_note(60.55), t.pick_note(60.65)), (60, 61));
    }

    #[test]
    fn unvoiced_sound_passes_bit_exact_after_the_latency() {
        let mut t = Tuner::new(48_000.0);
        t.set_param(2, 0.0);
        let x: Vec<f32> = noise(24_000, 5).iter().map(|v| v * 0.3).collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        t.process(&mut l, &mut r);
        let d = t.latency_samples();
        assert!(d as f32 <= 0.025 * 48_000.0);
        assert_eq!(l[d..], x[..x.len() - d]);
        assert_eq!(r[d..], x[..x.len() - d]);
    }

    /// Groesster Fehler in Cent, wenn jede Note der drei Stimmlagen um `wrong` daneben liegt.
    fn worst_cents(sr: f32, wrong: f64) -> f64 {
        let ranges = [[41, 48, 55], [48, 57, 69], [60, 69, 79]];
        let mut worst = 0.0f64;
        for (range, notes) in ranges.iter().enumerate() {
            for &note in notes {
                let mut fx = Tuner::new(sr);
                for (i, v) in [(2, 0.0), (3, 0.0), (5, range as f32)] {
                    fx.set_param(i, v);
                }
                let x = voice(sr, 0.5, |_| note_hz(f64::from(note) + wrong / 100.0));
                let (l, _) = run(&mut fx, &x);
                let off = cents_off(&l[l.len() / 2..], sr, note_hz(f64::from(note)));
                worst = worst.max(off.abs());
            }
        }
        println!("{sr} Hz, {wrong:+} Cent gesungen: hoechstens {worst:.2} Cent Fehler");
        worst
    }

    #[test]
    fn hard_tuning_lifts_a_flat_voice_to_the_note() {
        assert!(worst_cents(SR, -40.0) < 1.0);
    }

    #[test]
    fn hard_tuning_lowers_a_sharp_voice_to_the_note() {
        assert!(worst_cents(SR, 45.0) < 1.0);
    }

    #[test]
    fn hard_tuning_works_at_another_rate() {
        assert!(worst_cents(44_100.0, -20.0) < 1.0);
    }

    #[test]
    fn tuning_holds_with_a_breathy_voice() {
        let mut seed = 1u32;
        for note in [45.0, 57.0, 69.0] {
            let mut x = voice(SR, 1.0, |_| note_hz(note + 0.3));
            let loud = rms(&x) as f32;
            for v in &mut x {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v += (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * loud * 0.087;
            }
            let mut fx = Tuner::new(SR);
            for (i, v) in [(2, 0.0), (3, 0.0)] {
                fx.set_param(i, v);
            }
            let (l, _) = run(&mut fx, &x);
            let off = cents_off(&l[24_000..], SR, note_hz(note));
            let dirt = off_grid_db(&l[24_000..], SR, note_hz(note));
            println!("Hauchig {note}: {off:.2} Cent, Reste {dirt:.1} dB");
            assert!(off.abs() < 5.0 && dirt < -25.0, "{note}: {off} {dirt}");
        }
    }

    #[test]
    fn tuning_follows_the_scale_and_fine_tune() {
        let mut fx = Tuner::new(SR);
        // C Dur, Cis gesungen mit Zug nach oben: es muss D werden, 20 Cent hoeher.
        for (i, v) in [(1, 1.0), (2, 0.0), (3, 0.0), (4, 20.0)] {
            fx.set_param(i, v);
        }
        let x = voice(SR, 1.0, |_| note_hz(61.4));
        let (l, _) = run(&mut fx, &x);
        let off = cents_off(&l[24_000..], SR, note_hz(62.2));
        assert!(off.abs() < 3.0, "{off}");
    }

    #[test]
    fn tuning_keeps_the_formants_and_the_level() {
        let mut fx = Tuner::new(SR);
        for (i, v) in [(1, 3.0), (2, 0.0), (3, 0.0)] {
            fx.set_param(i, v);
        }
        // Pentatonik in C kennt kein F, das zu hohe F geht 1.3 Halbtoene hinauf zu G.
        let sung = 53.7;
        let x = voice(SR, 1.2, |_| note_hz(sung));
        let (l, _) = run(&mut fx, &x);
        let (tail, dry) = (&l[28_800..], &x[28_800..]);
        let target = note_hz(55.0);
        assert!(cents_off(tail, SR, target).abs() < 3.0);
        // Vergleich mit derselben Stimme, die gleich richtig gesungen haette.
        let ideal = voice(SR, 1.2, |_| target);
        let worst = (1..=14)
            .map(|k| target * f64::from(k))
            .map(|f| db(level_at(tail, SR, f) / level_at(&ideal[28_800..], SR, f)).abs())
            .fold(0.0, f64::max);
        println!(
            "Tuner Teiltoene gegen die Stimme auf der Zielnote: hoechstens {worst:.1} dB daneben"
        );
        assert!(worst < 3.0, "{worst}");
        let gain = db(rms(tail) / rms(dry));
        assert!(gain.abs() < 2.0, "{gain} dB");
        let dirt = off_grid_db(tail, SR, target);
        println!("Tuner Reste zwischen den Teiltoenen: {dirt:.1} dB");
        assert!(dirt < -40.0, "{dirt}");
    }

    /// Groesste Abweichung der Tonhoehe von ihrem Mittel in Cent, in Fenstern von 40 ms.
    fn vibrato_depth(x: &[f32], f0: f64) -> f64 {
        let pitches: Vec<f64> = x
            .windows(1_920)
            .step_by(960)
            .map(|w| {
                // Grobe Fenster: Schwerpunkt der Spitze ueber 200 Cent.
                let at = |c: i32| level_at(w, SR, f0 * (f64::from(c) / 1_200.0).exp2());
                let best = (-20..=20)
                    .map(|c| c * 10)
                    .max_by(|&a, &b| at(a).total_cmp(&at(b)));
                f64::from(best.unwrap_or(0))
            })
            .collect();
        let mean = pitches.iter().sum::<f64>() / pitches.len() as f64;
        pitches.iter().map(|p| (p - mean).abs()).fold(0.0, f64::max)
    }

    #[test]
    fn natural_lets_vibrato_through_and_hard_removes_it() {
        let sung = |t: f64| note_hz(69.15 + 0.35 * (TAU * 5.5 * t).sin());
        let x = voice(SR, 2.0, sung);
        let depth = |natural: f32| {
            let mut fx = Tuner::new(SR);
            for (i, v) in [(2, 0.0), (3, natural)] {
                fx.set_param(i, v);
            }
            let (l, _) = run(&mut fx, &x);
            vibrato_depth(&l[48_000..], 440.0)
        };
        let (hard, natural) = (depth(0.0), depth(1.0));
        println!("Vibrato hart {hard:.0} Cent, natuerlich {natural:.0} Cent");
        assert!(hard <= 12.0, "{hard}");
        assert!((25.0..=50.0).contains(&natural), "{natural}");
    }

    /// Eine Stimme genau auf der Note braucht keine Korrektur, das Trockensignal darf sich mit
    /// dem Effekt nicht ausloeschen.
    #[test]
    fn half_mix_of_a_voice_in_tune_does_not_comb() {
        let mut worst = (0.0f64, f64::MIN);
        for (note, off) in [
            (40.0, 0.0),
            (45.0, 0.01),
            (57.0, 0.0),
            (60.0, -0.01),
            (64.0, 0.0),
            (69.0, 0.0),
        ] {
            let x = voice(SR, 1.0, |_| note_hz(note + off));
            let mut fx = Tuner::new(SR);
            for (i, v) in [(2, 0.0), (5, if note < 45.0 { 0.0 } else { 1.0 }), (6, 0.5)] {
                fx.set_param(i, v);
            }
            let (l, _) = run(&mut fx, &x);
            let dry = &x[24_000 - fx.latency_samples()..];
            let rest: Vec<f32> = l[24_000..].iter().zip(dry).map(|(a, b)| a - b).collect();
            let gain = db(rms(&l[24_000..]) / rms(&x[24_000..]));
            let rest = db(rms(&rest) / rms(&x));
            println!("Mix 50 % auf Note {note}: {gain:.2} dB, Abweichung {rest:.1} dB");
            worst = (worst.0.max(gain.abs()), worst.1.max(rest));
        }
        assert!(worst.0 < 0.5 && worst.1 < -15.0, "{worst:.1?}");
    }

    #[test]
    fn after_reset_it_sounds_like_a_fresh_one() {
        check_reset(|| {
            let mut fx = Tuner::new(SR);
            fx.set_param(1, 1.0);
            fx.set_param(4, 30.0);
            fx
        });
    }

    #[test]
    fn slow_tempo_glides_to_the_note() {
        let mut fx = Tuner::new(SR);
        for (i, v) in [(2, 300.0), (3, 0.0)] {
            fx.set_param(i, v);
        }
        let x = voice(SR, 3.0, |_| note_hz(69.4));
        let (l, _) = run(&mut fx, &x);
        let early = cents_off(&l[4_800..14_400], SR, 440.0);
        let late = cents_off(&l[110_000..], SR, 440.0);
        assert!(early > 15.0 && late.abs() < 3.0, "{early} {late}");
    }

    /// Uebergaenge zwischen Rauschen, Ton und Stille duerfen nicht knacken.
    #[test]
    fn tuner_switches_between_voice_and_noise_without_jumps() {
        let mut fx = Tuner::new(SR);
        fx.set_param(2, 0.0);
        let tone = voice(SR, 0.2, |_| note_hz(57.4));
        let mut x = Vec::new();
        for _ in 0..8 {
            // Weiche Raender, damit nur der Effekt knacken kann.
            x.extend(tone.iter().enumerate().map(|(i, v)| {
                let edge = i.min(tone.len() - 1 - i) as f32 / 480.0;
                v * edge.min(1.0)
            }));
            x.extend([0.0; 2_400]);
        }
        let (l, _) = run(&mut fx, &x);
        let step = |x: &[f32]| {
            x.windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                .fold(0.0, f32::max)
        };
        assert!(step(&l) < 1.4 * step(&x), "{} {}", step(&l), step(&x));
    }

    #[test]
    fn factory_settings_keep_the_level() {
        let gain = factory_gain_db(Box::new(Tuner::new(SR)));
        assert!(gain.abs() < 3.0, "{gain}");
    }

    #[test]
    fn without_mix_the_input_comes_back_bit_exact_after_the_latency() {
        let mut fx = Tuner::new(SR);
        fx.set_param(6, 0.0);
        let x = noise(12_000, 3);
        let d = fx.latency_samples();
        assert_eq!(run(&mut fx, &x).0[d..], x[..x.len() - d]);
    }

    #[test]
    fn moving_a_knob_does_not_click() {
        check_knobs(|| Box::new(Tuner::new(SR)));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| {
            let mut fx = Tuner::new(sr);
            fx.set_param(5, 0.0);
            Box::new(fx)
        });
    }
}
