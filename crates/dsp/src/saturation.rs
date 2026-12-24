//! Saettigung mit vier Kennlinien, Klangregler und 2x Oversampling.
//!
//! Signalweg pro Kanal: Vorverstaerkung (Drive), Kennlinie, Ausgangspegel,
//! Tiefpass erster Ordnung (Tone), Mischung mit dem Trockensignal. Der Ausgangspegel wirkt
//! nur auf das Effektsignal, das Trockensignal bleibt unveraendert. Die
//! Kennlinien sind weich (tanh), hart (Begrenzung bei +-1), roehrenartig
//! (unsymmetrisches tanh, danach ein Hochpass gegen Gleichanteil) und
//! Faltung (Dreieckskennlinie, die ueber +-1 zurueckfaltet).
//!
//! Oversampling: Die Kennlinie erzeugt Obertoene weit ueber die Nyquist
//! Frequenz, die sich sonst als unharmonische Spiegelungen ins Band falten.
//! Mit 2x Oversampling wird das Signal durch Nullen einfuegen auf die
//! doppelte Rate gebracht, mit einem Butterworth Tiefpass (8. Ordnung, vier
//! Biquads, Grenzfrequenz 0.4 mal Abtastrate) von den Spiegelbildern befreit,
//! verzerrt und mit dem gleichen Filter vor dem Weglassen jedes zweiten
//! Samples begrenzt.
//!
//! Der Tone Tiefpass ist ein Einpol Filter (6 dB pro Oktave) und ueberschwingt
//! nie, ein begrenztes Signal bleibt also in seinen Grenzen.
//!
//! Qualitaet: Im Test (7.3 kHz Sinus, 30 dB Drive) sinkt die staerkste
//! Spiegelung um gut 10 dB. Das Filter daempft bei der halben Abtastrate etwa 15 dB und
//! ab dem 1.5 fachen der Grenzfrequenz mehr als 28 dB. Obertoene knapp ueber
//! Nyquist werden also nur maessig, weiter entfernte stark unterdrueckt. Das
//! reicht fuer deutlich weniger hoerbare Spiegelung, ist aber kein linearphasiger
//! Halbband Filter. Es gibt Phasendrehung (Gruppenlaufzeit steigt zur
//! Grenzfrequenz) und kein Ausgleich der Latenz: bei Mischung zwischen 0 und 1
//! ist das Effektsignal gegen das Trockensignal leicht phasenverschoben. An
//! steilen Kanten schwingt das Filter ueber. Der Ausgang des Oversamplers wird
//! deshalb auf die Grenzen der gewaehlten Kennlinie beschnitten, was nur die
//! Spitzen dieses Ueberschwingens trifft.
//!
//! Alle Zustaende liegen im Konstruktor, danach gibt es keine Allokation.

use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, Switched, clamp_finite, coef, ramp_len};
use std::f32::consts::TAU;

/// Guete der vier Biquads eines Butterworth Filters 8. Ordnung.
const BUTTER8_Q: [f32; 4] = [0.5098, 0.6013, 0.9000, 2.5629];
/// Grenzfrequenz der Oversampling Filter relativ zur Abtastrate.
const OS_CUTOFF: f32 = 0.4;
/// Verschiebung des Arbeitspunktes der Roehrenkennlinie.
const TUBE_BIAS: f32 = 0.25;
/// Grenzfrequenz des Gleichanteil Filters in Hz.
const DC_HZ: f32 = 10.0;
/// Eingang wird vor der Verstaerkung begrenzt, damit nichts ueberlaeuft.
const INPUT_LIMIT: f32 = 1000.0;
/// Zeitkonstante der Parameterglaettung in Sekunden.
const SMOOTH_SECS: f32 = 0.02;
/// Dauer jeder Blende beim Wechsel eines Wahlwerts in Sekunden.
const SWITCH_SECS: f32 = 0.008;
const MIN_SR: f32 = 8_000.0;

/// Kennlinie der Saettigung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaturationMode {
    /// Weiches Begrenzen mit tanh.
    Soft,
    /// Hartes Begrenzen bei +-1.
    Hard,
    /// Unsymmetrisch, roehrenartig, mit geraden und ungeraden Obertoenen.
    Tube,
    /// Faltung am Rand statt Begrenzung, Ausgang bleibt in +-1.
    Fold,
}

/// Kennlinie ohne Verstaerkung und ohne Filter.
fn shape(mode: SaturationMode, x: f32) -> f32 {
    match mode {
        SaturationMode::Soft => x.tanh(),
        SaturationMode::Hard => x.clamp(-1.0, 1.0),
        SaturationMode::Tube => {
            // Steigung 1 im Ursprung, positive Halbwelle staerker begrenzt.
            let b = TUBE_BIAS;
            let slope = 1.0 - b.tanh() * b.tanh();
            ((x + b).tanh() - b.tanh()) / slope
        }
        SaturationMode::Fold => {
            let t = (x + 1.0).rem_euclid(4.0);
            if t < 2.0 { t - 1.0 } else { 3.0 - t }
        }
    }
}

/// Vier Biquads in Reihe, zusammen ein Butterworth Tiefpass 8. Ordnung.
struct Butter8 {
    stages: [Biquad; 4],
}

impl Butter8 {
    fn new(sr: f32, freq: f32) -> Self {
        Self {
            stages: BUTTER8_Q.map(|q| Biquad::new(sr, FilterKind::LowPass, freq, q, 0.0)),
        }
    }

    fn reset(&mut self) {
        for s in self.stages.iter_mut() {
            s.reset();
        }
    }

    fn tick(&mut self, x: f32) -> f32 {
        self.stages.iter_mut().fold(x, |v, s| s.process_sample(v))
    }
}

/// Oversampling Filterpaar und Tiefpass (Tone) eines Kanals.
struct Channel {
    up: Butter8,
    down: Butter8,
    lp: f32,
    dc_x: f32,
    dc_y: f32,
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            up: Butter8::new(sr * 2.0, sr * OS_CUTOFF),
            down: Butter8::new(sr * 2.0, sr * OS_CUTOFF),
            lp: 0.0,
            dc_x: 0.0,
            dc_y: 0.0,
        }
    }

    fn reset(&mut self) {
        self.up.reset();
        self.down.reset();
        self.lp = 0.0;
        self.dc_x = 0.0;
        self.dc_y = 0.0;
    }
}

/// Stereo Saettigung.
pub struct Saturation {
    sample_rate: f32,
    max_sample_rate: f32,
    smooth_k: f32,
    dc_r: f32,
    primed: bool,
    /// Kennlinie und ob das Oversampling laeuft.
    choice: Switched<(SaturationMode, bool)>,
    limits: (f32, f32),
    drive_db: f32,
    output_db: f32,
    tone_hz: f32,
    drive: Smoothed,
    tone: Smoothed,
    output: Smoothed,
    mix: Smoothed,
    left: Channel,
    right: Channel,
}

/// Koeffizient des Einpol Tiefpasses fuer die Grenzfrequenz `hz`.
fn tone_coef(hz: f32, sr: f32) -> f32 {
    1.0 - (-TAU * hz / sr).exp()
}

fn db_to_lin(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

impl Saturation {
    /// Legt die Saettigung fuer `max_sample_rate` an.
    pub fn new(sample_rate: f32, max_sample_rate: f32) -> Self {
        let max_sample_rate = clamp_finite(48_000.0, max_sample_rate, MIN_SR, 384_000.0);
        let sr = clamp_finite(48_000.0, sample_rate, MIN_SR, max_sample_rate);
        let mut fx = Self {
            sample_rate: sr,
            max_sample_rate,
            smooth_k: coef(SMOOTH_SECS, sr),
            dc_r: 0.0,
            primed: false,
            choice: Switched::new((SaturationMode::Soft, true), 1),
            limits: limits(SaturationMode::Soft),
            drive_db: 6.0,
            output_db: 0.0,
            tone_hz: 20_000.0,
            drive: Smoothed::new(db_to_lin(6.0)),
            tone: Smoothed::new(tone_coef(20_000.0, sr)),
            output: Smoothed::new(1.0),
            mix: Smoothed::new(1.0),
            left: Channel::new(sr),
            right: Channel::new(sr),
        };
        fx.update_rates();
        fx
    }

    /// Waehlt die Kennlinie. Mitten im Ton blendet der Effekt dafuer kurz aus.
    pub fn set_mode(&mut self, mode: SaturationMode) {
        let (_, oversampling) = self.choice.wanted();
        self.choose((mode, oversampling));
    }

    fn choose(&mut self, choice: (SaturationMode, bool)) {
        self.choice.set(choice, !self.primed);
        self.limits = limits(self.choice.get().0);
    }

    /// Vorverstaerkung in dB, 0 bis 40.
    pub fn set_drive_db(&mut self, db: f32) {
        self.drive_db = clamp_finite(self.drive_db, db, 0.0, 40.0);
        self.drive
            .set(db_to_lin(self.drive_db), 1.0, 100.0, !self.primed);
    }

    /// Ausgangspegel des Effektsignals in dB, -24 bis 12.
    pub fn set_output_db(&mut self, db: f32) {
        self.output_db = clamp_finite(self.output_db, db, -24.0, 12.0);
        self.output
            .set(db_to_lin(self.output_db), 0.0, 4.0, !self.primed);
    }

    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {
        self.mix.set(mix, 0.0, 1.0, !self.primed);
    }

    /// Grenzfrequenz des Tiefpasses nach der Kennlinie in Hz, 200 bis 20000.
    pub fn set_tone_hz(&mut self, hz: f32) {
        self.tone_hz = clamp_finite(self.tone_hz, hz, 200.0, 20_000.0);
        self.update_tone();
    }

    /// Schaltet das 2x Oversampling ein oder aus.
    pub fn set_oversampling(&mut self, on: bool) {
        let (mode, _) = self.choice.wanted();
        self.choose((mode, on));
    }

    fn update_tone(&mut self) {
        let k = tone_coef(self.tone_hz, self.sample_rate);
        self.tone.set(k, 0.0, 1.0, !self.primed);
    }

    /// Baut Filter und Koeffizienten fuer die aktuelle Abtastrate neu auf.
    fn update_rates(&mut self) {
        let sr = self.sample_rate;
        self.smooth_k = coef(SMOOTH_SECS, sr);
        self.choice.set_len(ramp_len(SWITCH_SECS, sr));
        self.dc_r = 1.0 - TAU * DC_HZ / sr;
        self.left = Channel::new(sr);
        self.right = Channel::new(sr);
        self.primed = false;
        self.update_tone();
        self.tone.snap();
    }
}

/// Parameter eines Samples, fuer beide Kanaele gleich.
struct Frame {
    gain: f32,
    tone_k: f32,
    out: f32,
    mode: SaturationMode,
    oversampling: bool,
    dc_r: f32,
    limits: (f32, f32),
}

/// Untere und obere Grenze, die eine Kennlinie nie ueberschreitet.
fn limits(mode: SaturationMode) -> (f32, f32) {
    match mode {
        SaturationMode::Tube => (shape(mode, -INPUT_LIMIT), shape(mode, INPUT_LIMIT)),
        _ => (-1.0, 1.0),
    }
}

/// Ein Sample eines Kanals durch Verstaerkung, Kennlinie und Filter.
fn wet_sample(ch: &mut Channel, x: f32, f: &Frame) -> f32 {
    let x = sanitize(x).clamp(-INPUT_LIMIT, INPUT_LIMIT);
    let shaped = if f.oversampling {
        // Nullen einfuegen (Faktor 2 gleicht den Pegel aus), filtern, verzerren.
        let a = shape(f.mode, ch.up.tick(2.0 * x) * f.gain);
        let b = shape(f.mode, ch.up.tick(0.0) * f.gain);
        let kept = ch.down.tick(a);
        ch.down.tick(b);
        // Das Filter schwingt an steilen Kanten ueber, die Kennlinie nicht.
        kept.clamp(f.limits.0, f.limits.1)
    } else {
        shape(f.mode, x * f.gain)
    };
    let shaped = if f.mode == SaturationMode::Tube {
        // Hochpass erster Ordnung gegen den Gleichanteil der Unsymmetrie.
        let y = shaped - ch.dc_x + f.dc_r * ch.dc_y;
        ch.dc_x = shaped;
        ch.dc_y = sanitize(y);
        ch.dc_y
    } else {
        shaped
    };
    ch.lp = sanitize(ch.lp + (shaped - ch.lp) * f.tone_k);
    ch.lp * f.out
}

impl Effect for Saturation {
    fn reset(&mut self) {
        self.left.reset();
        self.right.reset();
        self.primed = false;
        self.drive.snap();
        self.tone.snap();
        self.output.snap();
        self.mix.snap();
        self.choice.snap();
        self.limits = limits(self.choice.get().0);
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let new = clamp_finite(self.sample_rate, sr, MIN_SR, self.max_sample_rate);
        if new != self.sample_rate {
            self.sample_rate = new;
            self.update_rates();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_l = sanitize(*l);
            let in_r = sanitize(*r);
            let k = self.smooth_k;
            let gain = self.drive.next(k);
            let tone_k = self.tone.next(k);
            let out = self.output.next(k);
            let (share, changed) = self.choice.tick();
            let (mode, oversampling) = self.choice.get();
            if changed {
                self.limits = limits(mode);
                self.left.reset();
                self.right.reset();
            }
            let mix = self.mix.next(k) * share;
            let frame = Frame {
                gain,
                tone_k,
                out,
                mode,
                oversampling,
                dc_r: self.dc_r,
                limits: self.limits,
            };
            let wet_l = wet_sample(&mut self.left, in_l, &frame);
            let wet_r = wet_sample(&mut self.right, in_r, &frame);
            *l = sanitize(in_l * (1.0 - mix) + wet_l * mix);
            *r = sanitize(in_r * (1.0 - mix) + wet_r * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, noise, power_at, rms, sine};

    fn run(fx: &mut Saturation, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        fx.process(&mut l, &mut r);
        (l, r)
    }

    fn plain(mode: SaturationMode, drive_db: f32, oversampling: bool) -> Saturation {
        let mut fx = Saturation::new(SR, SR);
        fx.set_mode(mode);
        fx.set_drive_db(drive_db);
        fx.set_output_db(0.0);
        fx.set_mix(1.0);
        fx.set_tone_hz(20_000.0);
        fx.set_oversampling(oversampling);
        fx
    }

    fn db(ratio: f32) -> f32 {
        20.0 * ratio.max(1e-12).log10()
    }

    #[test]
    fn shapers_have_the_expected_curves() {
        assert!((shape(SaturationMode::Soft, 0.01) - 0.01).abs() < 1e-4);
        assert!((shape(SaturationMode::Soft, 100.0) - 1.0).abs() < 1e-6);
        assert_eq!(shape(SaturationMode::Hard, 3.0), 1.0);
        assert_eq!(shape(SaturationMode::Hard, -3.0), -1.0);
        assert_eq!(shape(SaturationMode::Hard, 0.25), 0.25);
        assert_eq!(shape(SaturationMode::Tube, 0.0), 0.0);
        assert!((shape(SaturationMode::Tube, 0.001) - 0.001).abs() < 1e-5);
        // Das positive Ende wird staerker begrenzt als das negative.
        assert!(shape(SaturationMode::Tube, 2.0).abs() < shape(SaturationMode::Tube, -2.0).abs());
        assert!((shape(SaturationMode::Fold, 0.5) - 0.5).abs() < 1e-6);
        assert!((shape(SaturationMode::Fold, 1.5) - 0.5).abs() < 1e-6);
        assert!((shape(SaturationMode::Fold, -1.5) + 0.5).abs() < 1e-6);
        assert!(shape(SaturationMode::Fold, 2.0).abs() < 1e-6);
        assert!((shape(SaturationMode::Fold, 3.0) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn mix_zero_is_dry() {
        let mut fx = plain(SaturationMode::Hard, 30.0, true);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    fn soft_mode_is_linear_for_small_signals() {
        for os in [false, true] {
            let mut fx = plain(SaturationMode::Soft, 0.0, os);
            let input: Vec<f32> = sine(1000.0, 9600).iter().map(|v| v * 0.01).collect();
            let (l, _) = run(&mut fx, &input);
            let ratio = rms(&l[4800..]) / rms(&input[4800..]);
            assert!((ratio - 1.0).abs() < 0.02, "oversampling {os}: {ratio}");
        }
    }

    #[test]
    fn drive_raises_the_small_signal_gain() {
        let mut fx = plain(SaturationMode::Soft, 12.0, false);
        let input: Vec<f32> = sine(1000.0, 9600).iter().map(|v| v * 0.001).collect();
        let (l, _) = run(&mut fx, &input);
        let gain_db = db(rms(&l[4800..]) / rms(&input[4800..]));
        assert!((gain_db - 12.0).abs() < 0.3, "{gain_db}");
    }

    #[test]
    fn hard_clip_is_bounded_by_the_output_level() {
        // Auch mit Oversampling darf das Filter nicht ueber die Grenze schwingen.
        for os in [false, true] {
            let mut fx = plain(SaturationMode::Hard, 30.0, os);
            fx.set_output_db(-6.0);
            let limit = 10.0f32.powf(-6.0 / 20.0);
            let (l, r) = run(&mut fx, &sine(1000.0, 9600));
            let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak <= limit * 1.001, "oversampling {os}: {peak} > {limit}");
            assert!(peak > limit * 0.95, "clipping must reach the limit: {peak}");
        }
    }

    #[test]
    fn all_modes_stay_bounded_and_finite() {
        for mode in [
            SaturationMode::Soft,
            SaturationMode::Hard,
            SaturationMode::Tube,
            SaturationMode::Fold,
        ] {
            let mut fx = plain(mode, 40.0, true);
            let loud: Vec<f32> = noise(9600, 21).iter().map(|v| v * 4.0).collect();
            let (l, r) = run(&mut fx, &loud);
            assert!(l.iter().chain(&r).all(|v| v.is_finite()));
            let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak < 2.0, "{mode:?}: {peak}");
        }
    }

    #[test]
    fn odd_harmonics_appear_for_a_sine() {
        let mut fx = plain(SaturationMode::Soft, 20.0, true);
        let (l, _) = run(&mut fx, &sine(1000.0, 14_400));
        let tail = &l[4800..];
        let p1 = power_at(tail, 1000.0);
        let p2 = power_at(tail, 2000.0);
        let p3 = power_at(tail, 3000.0);
        assert!(p3 > p1 * 1e-3, "third harmonic too weak");
        assert!(p3 > p2 * 100.0, "even harmonics should stay far below odd");
    }

    #[test]
    fn tube_mode_adds_even_harmonics_without_dc() {
        let input: Vec<f32> = sine(1000.0, 14_400).iter().map(|v| v * 0.5).collect();
        let mut soft = plain(SaturationMode::Soft, 12.0, true);
        let mut tube = plain(SaturationMode::Tube, 12.0, true);
        let (s, _) = run(&mut soft, &input);
        let (t, _) = run(&mut tube, &input);
        let (s, t) = (&s[4800..], &t[4800..]);
        assert!(power_at(t, 2000.0) > power_at(s, 2000.0) * 100.0);
        let dc = t.iter().sum::<f32>() / t.len() as f32;
        assert!(dc.abs() < 0.01, "dc {dc}");
    }

    #[test]
    fn oversampling_reduces_aliasing_at_high_drive() {
        // 7300 Hz, hart angesteuert: die 5. Harmonische (36.5 kHz) spiegelt
        // sich ohne Oversampling auf 11.5 kHz, keine Harmonische des Tons.
        let input: Vec<f32> = sine(7300.0, 9600).iter().map(|v| v * 0.5).collect();
        let alias_db = |os: bool| {
            let mut fx = plain(SaturationMode::Soft, 30.0, os);
            let (l, _) = run(&mut fx, &input);
            db(power_at(&l[4800..], 11_500.0).sqrt())
        };
        let (off, on) = (alias_db(false), alias_db(true));
        assert!(on < off - 10.0, "without {off} dB, with {on} dB");
    }

    #[test]
    fn tone_lowpass_darkens_the_output() {
        let input: Vec<f32> = sine(8000.0, 9600).iter().map(|v| v * 0.1).collect();
        let level = |tone: f32| {
            let mut fx = plain(SaturationMode::Soft, 0.0, false);
            fx.set_tone_hz(tone);
            let (l, _) = run(&mut fx, &input);
            rms(&l[4800..])
        };
        assert!(level(1000.0) < level(20_000.0) * 0.2);
    }

    #[test]
    fn nan_input_gives_finite_output() {
        let mut fx = plain(SaturationMode::Tube, 20.0, true);
        let mut l = vec![f32::NAN; 512];
        let mut r = vec![f32::INFINITY; 512];
        fx.process(&mut l, &mut r);
        let (l2, r2) = run(&mut fx, &sine(440.0, 2048));
        assert!(
            l.iter()
                .chain(&r)
                .chain(&l2)
                .chain(&r2)
                .all(|v| v.is_finite())
        );
    }

    #[test]
    fn nan_params_are_ignored() {
        let input = noise(4800, 3);
        let mut a = Saturation::new(SR, SR);
        let mut b = Saturation::new(SR, SR);
        b.set_drive_db(f32::NAN);
        b.set_output_db(f32::INFINITY);
        b.set_mix(f32::NAN);
        b.set_tone_hz(f32::NAN);
        b.set_sample_rate(f32::NAN);
        assert_eq!(run(&mut a, &input), run(&mut b, &input));
    }

    #[test]
    fn reset_clears_state() {
        let mut fx = plain(SaturationMode::Tube, 20.0, true);
        run(&mut fx, &noise(4800, 5));
        fx.reset();
        let (l, r) = run(&mut fx, &vec![0.0; 4800]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
