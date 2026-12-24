//! Subtraktiver Synth, ohne Allokation und ohne Sperren im Audio Thread.
//!
//! Pro Stimme zwei Oszillatoren, ein Filter mit Huellkurve und eine
//! Lautstaerke Huellkurve. Ein globaler LFO moduliert Tonhoehe und Grenzfrequenz.
//! Ereignisse tragen einen Sample Versatz und greifen sample genau im Block.

use crate::envelope::{Adsr, AdsrParams};
use crate::events::EventQueue;
use crate::lfo::{Lfo, LfoShape};
use crate::osc::{Oscillator, Waveform};
use crate::svf::{FilterMode, Svf};
use crate::voices::{AssignKind, NoteOff, StealPolicy, VoiceMode, VoicePool};

/// Alle Klangparameter des Synths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SynthParams {
    pub osc1_wave: Waveform,
    pub osc2_wave: Waveform,
    /// Pulsbreite fuer beide Oszillatoren, 0.01 bis 0.99.
    pub pulse_width: f32,
    /// Verstimmung von Oszillator 2 in Cent.
    pub osc2_detune_cents: f32,
    /// Verschiebung von Oszillator 2 in Halbtoenen.
    pub osc2_semitones: f32,
    /// 0 nur Oszillator 1, 1 nur Oszillator 2.
    pub osc_mix: f32,
    pub filter_mode: FilterMode,
    pub cutoff_hz: f32,
    /// Resonanz von 0 bis 1.
    pub resonance: f32,
    /// Einfluss der Filter Huellkurve auf die Grenzfrequenz in Oktaven.
    pub filter_env_amount: f32,
    pub amp_env: AdsrParams,
    pub filter_env: AdsrParams,
    pub lfo_shape: LfoShape,
    pub lfo_rate_hz: f32,
    /// LFO Tiefe auf die Tonhoehe in Halbtoenen.
    pub lfo_to_pitch: f32,
    /// LFO Tiefe auf die Grenzfrequenz in Oktaven.
    pub lfo_to_cutoff: f32,
    /// 0 Anschlagstaerke wirkt nicht, 1 volle Wirkung auf die Lautstaerke.
    pub velocity_amount: f32,
    pub gain: f32,
    /// Verteilung der Stimmen im Stereobild, 0 mittig, 1 voll.
    pub stereo_spread: f32,
    pub voice_mode: VoiceMode,
    pub steal_policy: StealPolicy,
}

impl Default for SynthParams {
    fn default() -> Self {
        Self {
            osc1_wave: Waveform::Saw,
            osc2_wave: Waveform::Saw,
            pulse_width: 0.5,
            osc2_detune_cents: 7.0,
            osc2_semitones: 0.0,
            osc_mix: 0.5,
            filter_mode: FilterMode::LowPass,
            cutoff_hz: 2000.0,
            resonance: 0.2,
            filter_env_amount: 2.0,
            amp_env: AdsrParams {
                attack: 0.005,
                decay: 0.2,
                sustain: 0.8,
                release: 0.2,
            },
            filter_env: AdsrParams {
                attack: 0.005,
                decay: 0.3,
                sustain: 0.3,
                release: 0.2,
            },
            lfo_shape: LfoShape::Sine,
            lfo_rate_hz: 5.0,
            lfo_to_pitch: 0.0,
            lfo_to_cutoff: 0.0,
            velocity_amount: 0.7,
            gain: 0.3,
            stereo_spread: 0.3,
            voice_mode: VoiceMode::Poly,
            steal_policy: StealPolicy::Oldest,
        }
    }
}

/// Kapazitaet der Ereigniswarteschlange pro Block.
const EVENT_CAP: usize = 256;

/// Groesse der Teilbloecke, in denen der LFO und die Stimmen rechnen.
const CHUNK: usize = 64;

/// Begrenzt Oktaven und Halbtonwerte, damit `exp2` nie ueberlaeuft.
const MAX_OCTAVES: f32 = 10.0;

#[derive(Clone, Copy, Debug)]
enum EventKind {
    NoteOn { note: u8, velocity: f32 },
    NoteOff { note: u8 },
    Sustain(bool),
}

/// Eine Stimme mit zwei Oszillatoren, Filter und zwei Huellkurven.
#[derive(Clone, Debug)]
struct Voice {
    osc1: Oscillator,
    osc2: Oscillator,
    filter: Svf,
    amp: Adsr,
    fenv: Adsr,
    /// Grundfrequenz der Note in Hz.
    freq: f32,
    vel_gain: f32,
    pan_l: f32,
    pan_r: f32,
    active: bool,
}

impl Voice {
    fn new(sample_rate: f32) -> Self {
        Self {
            osc1: Oscillator::new(sample_rate),
            osc2: Oscillator::new(sample_rate),
            filter: Svf::new(sample_rate),
            amp: Adsr::new(sample_rate),
            fenv: Adsr::new(sample_rate),
            freq: 440.0,
            vel_gain: 1.0,
            pan_l: 1.0,
            pan_r: 1.0,
            active: false,
        }
    }
}

fn finite_or(v: f32, default: f32) -> f32 {
    if v.is_finite() { v } else { default }
}

/// Frequenz einer MIDI Note in Hz.
fn note_to_hz(note: u8) -> f32 {
    440.0 * ((note as f32 - 69.0) / 12.0).exp2()
}

/// `2^x` mit begrenztem Exponenten.
fn exp2_clamped(octaves: f32) -> f32 {
    finite_or(octaves, 0.0)
        .clamp(-MAX_OCTAVES, MAX_OCTAVES)
        .exp2()
}

/// Subtraktiver Synth mit `N` Stimmen.
#[derive(Clone, Debug)]
pub struct Synth<const N: usize> {
    params: SynthParams,
    voices: [Voice; N],
    pool: VoicePool<N>,
    lfo: Lfo,
    events: EventQueue<EventKind, EVENT_CAP>,
    /// Note Aus, die nicht mehr in die Warteschlange passten, ein Bit je Tonhoehe 0 bis 255.
    /// Sie greifen, sobald alles davor Eingereihte ausgefuehrt ist.
    late_offs: [u128; 2],
}

impl<const N: usize> Synth<N> {
    /// Neuer Synth mit Standardklang.
    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = if sample_rate > 1.0 {
            sample_rate
        } else {
            44_100.0
        };
        let params = SynthParams::default();
        let mut s = Self {
            params,
            voices: std::array::from_fn(|_| Voice::new(sample_rate)),
            pool: VoicePool::new(params.voice_mode, params.steal_policy),
            lfo: Lfo::new(sample_rate),
            events: EventQueue::new(),
            late_offs: [0; 2],
        };
        s.set_params(&params);
        s
    }

    /// Uebernimmt neue Klangparameter.
    pub fn set_params(&mut self, params: &SynthParams) {
        let mut p = *params;
        p.pulse_width = finite_or(p.pulse_width, 0.5).clamp(0.01, 0.99);
        p.osc_mix = finite_or(p.osc_mix, 0.5).clamp(0.0, 1.0);
        p.resonance = finite_or(p.resonance, 0.0).clamp(0.0, 1.0);
        p.velocity_amount = finite_or(p.velocity_amount, 0.0).clamp(0.0, 1.0);
        p.stereo_spread = finite_or(p.stereo_spread, 0.0).clamp(0.0, 1.0);
        p.gain = finite_or(p.gain, 0.0).clamp(0.0, 4.0);
        p.cutoff_hz = finite_or(p.cutoff_hz, 1000.0).clamp(5.0, 20_000.0);
        p.osc2_detune_cents = finite_or(p.osc2_detune_cents, 0.0);
        p.osc2_semitones = finite_or(p.osc2_semitones, 0.0);
        p.filter_env_amount = finite_or(p.filter_env_amount, 0.0);
        p.lfo_to_pitch = finite_or(p.lfo_to_pitch, 0.0);
        p.lfo_to_cutoff = finite_or(p.lfo_to_cutoff, 0.0);
        self.params = p;

        self.pool.set_mode(p.voice_mode);
        self.pool.set_policy(p.steal_policy);
        self.lfo.set_shape(p.lfo_shape);
        self.lfo.set_rate_hz(p.lfo_rate_hz);

        for (i, v) in self.voices.iter_mut().enumerate() {
            v.osc1.set_waveform(p.osc1_wave);
            v.osc2.set_waveform(p.osc2_wave);
            v.osc1.set_pulse_width(p.pulse_width);
            v.osc2.set_pulse_width(p.pulse_width);
            v.filter.set_mode(p.filter_mode);
            v.filter.set_params(p.cutoff_hz, p.resonance);
            v.amp.set_params(p.amp_env);
            v.fenv.set_params(p.filter_env);
            // Stimmen gleichmaessig von links nach rechts verteilen, mittig bei Spread 0.
            let pos = if N > 1 {
                (i as f32 / (N - 1) as f32) * 2.0 - 1.0
            } else {
                0.0
            };
            let angle = (pos * p.stereo_spread + 1.0) * std::f32::consts::FRAC_PI_4;
            v.pan_l = angle.cos() * std::f32::consts::SQRT_2;
            v.pan_r = angle.sin() * std::f32::consts::SQRT_2;
        }
    }

    /// Note an, `sample_offset` zaehlt ab dem Anfang des naechsten `render` Blocks.
    ///
    /// Ist die Warteschlange voll, wird die Note verworfen und das Ergebnis ist `false`. Wer
    /// Ein und Aus paarweise plant, laesst dann auch das passende Aus weg.
    pub fn note_on(&mut self, note: u8, velocity: f32, sample_offset: usize) -> bool {
        let velocity = finite_or(velocity, 0.0).clamp(0.0, 1.0);
        self.events
            .push(sample_offset, EventKind::NoteOn { note, velocity })
    }

    /// Note aus, `sample_offset` zaehlt ab dem Anfang des naechsten `render` Blocks.
    ///
    /// Ist die Warteschlange voll, greift das Aus erst am Ende des `render` Blocks, in dem alles
    /// schon Eingereihte ausgefuehrt ist. So kommt es nie vor ein wartendes Ein derselben
    /// Tonhoehe, und keine Note haengt.
    pub fn note_off(&mut self, note: u8, sample_offset: usize) {
        let kind = EventKind::NoteOff { note };
        if !self.events.push(sample_offset, kind)
            && let Some(bits) = self.late_offs.get_mut(usize::from(note >> 7))
        {
            *bits |= 1u128 << (note & 127);
        }
    }

    /// Fuehrt die zurueckgestellten Note Aus aus.
    fn apply_late_offs(&mut self) {
        let late = std::mem::take(&mut self.late_offs);
        for (half, mut bits) in (0u8..).zip(late) {
            while bits != 0 {
                // Kleiner als 128, passt in u8.
                let low = bits.trailing_zeros() as u8;
                bits &= bits - 1;
                self.apply(EventKind::NoteOff {
                    note: (half << 7) | low,
                });
            }
        }
    }

    /// Sustain Pedal.
    pub fn sustain_pedal(&mut self, down: bool, sample_offset: usize) {
        let kind = EventKind::Sustain(down);
        if !self.events.push(sample_offset, kind) {
            self.apply(kind);
        }
    }

    /// Laesst alle Noten sofort ausklingen und verwirft wartende Ereignisse.
    pub fn all_notes_off(&mut self) {
        self.events.clear();
        self.late_offs = [0; 2];
        let mask = self.pool.all_notes_off();
        self.release_mask(mask);
    }

    /// Laesst alle klingenden Stimmen in `seconds` ausklingen, auch die schon losgelassenen,
    /// und verwirft wartende Ereignisse. Fuer Spruenge der Wiedergabe (Seek, Schleife, Stop):
    /// kurz genug, dass nichts nachhaengt, lang genug, dass nichts knackt.
    pub fn release_all_in(&mut self, seconds: f32) {
        self.events.clear();
        self.late_offs = [0; 2];
        // Gehaltene Stimmen gelten jetzt als losgelassen, freigegeben werden sie wie sonst am
        // Ende ihrer Huellkurve in `render_chunk`.
        let _ = self.pool.all_notes_off();
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.amp.release_in(seconds);
        }
    }

    /// Anzahl der klingenden Stimmen.
    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    fn release_mask(&mut self, mask: u64) {
        for (i, v) in self.voices.iter_mut().enumerate() {
            if mask & (1u64 << i) != 0 {
                v.amp.gate_off();
                v.fenv.gate_off();
            }
        }
    }

    /// Fuehrt ein Ereignis aus.
    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::NoteOn { note, velocity } => {
                if self.pool.active_count() == 0 {
                    self.lfo.retrigger();
                }
                let a = self.pool.note_on(note);
                let amount = self.params.velocity_amount;
                let freq = note_to_hz(note);
                let Some(v) = self.voices.get_mut(a.voice) else {
                    return;
                };
                v.freq = freq;
                match a.kind {
                    AssignKind::Legato => {}
                    kind => {
                        v.vel_gain = 1.0 - amount + amount * velocity;
                        if kind == AssignKind::Fresh {
                            v.osc1.reset_phase(0.0);
                            v.osc2.reset_phase(0.0);
                            v.filter.reset();
                        }
                        v.amp.gate_on();
                        v.fenv.gate_on();
                        v.active = true;
                    }
                }
            }
            EventKind::NoteOff { note } => match self.pool.note_off(note) {
                NoteOff::Release(voice) => self.release_mask(1u64 << voice),
                NoteOff::Retarget { voice, note } => {
                    let legato = self.params.voice_mode == VoiceMode::Legato;
                    if let Some(v) = self.voices.get_mut(voice) {
                        v.freq = note_to_hz(note);
                        if !legato {
                            v.amp.gate_on();
                            v.fenv.gate_on();
                        }
                    }
                }
                NoteOff::Held(_) | NoteOff::Ignored => {}
            },
            EventKind::Sustain(down) => {
                let mask = self.pool.sustain_pedal(down);
                self.release_mask(mask);
            }
        }
    }

    /// Fuehrt alle Ereignisse aus, die bis `pos` faellig sind, in Eingangsreihenfolge.
    fn apply_due(&mut self, pos: usize) {
        while let Some(kind) = self.events.pop_due(pos) {
            self.apply(kind);
        }
    }

    /// Rechnet einen Block und ueberschreibt die Puffer.
    ///
    /// Bei unterschiedlich langen Puffern zaehlt der kuerzere.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        left.fill(0.0);
        right.fill(0.0);

        let mut pos = 0;
        while pos < len {
            self.apply_due(pos);
            let next = self.events.next_offset().unwrap_or(len);
            let end = next.clamp(pos + 1, len);
            let mut s = pos;
            while s < end {
                let n = (end - s).min(CHUNK);
                if let (Some(l), Some(r)) = (left.get_mut(s..s + n), right.get_mut(s..s + n)) {
                    self.render_chunk(l, r);
                }
                s += n;
            }
            pos = end;
        }
        // Wartende Ereignisse ruecken in den naechsten Block.
        self.events.advance(len);
        // Zurueckgestellte Aus greifen erst, wenn nichts mehr vor ihnen wartet.
        if self.events.is_empty() && self.late_offs != [0; 2] {
            self.apply_late_offs();
        }

        for s in left.iter_mut().take(len).chain(right.iter_mut().take(len)) {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
    }

    /// Rechnet bis zu `CHUNK` Samples fuer alle klingenden Stimmen.
    fn render_chunk(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len()).min(CHUNK);
        let p = self.params;
        let mut lfo = [0.0f32; CHUNK];
        let mut pitch = [1.0f32; CHUNK];
        for (m, f) in lfo.iter_mut().zip(pitch.iter_mut()).take(n) {
            *m = self.lfo.next_sample();
            *f = exp2_clamped(*m * p.lfo_to_pitch / 12.0);
        }
        let osc2_ratio = exp2_clamped((p.osc2_semitones * 100.0 + p.osc2_detune_cents) / 1200.0);

        for (i, v) in self.voices.iter_mut().enumerate() {
            if !v.active {
                continue;
            }
            for k in 0..n {
                let (m, pf) = (lfo[k], pitch[k]);
                v.osc1.set_frequency(v.freq * pf);
                v.osc2.set_frequency(v.freq * pf * osc2_ratio);
                let x = v.osc1.next_sample() * (1.0 - p.osc_mix) + v.osc2.next_sample() * p.osc_mix;

                let fe = v.fenv.next_sample();
                let oct = fe * p.filter_env_amount + m * p.lfo_to_cutoff;
                v.filter.set_cutoff(p.cutoff_hz * exp2_clamped(oct));
                let y = v.filter.process(x) * v.amp.next_sample() * v.vel_gain * p.gain;

                if let (Some(l), Some(r)) = (left.get_mut(k), right.get_mut(k)) {
                    *l += y * v.pan_l;
                    *r += y * v.pan_r;
                }
            }
            self.pool.set_level(i, v.amp.level());
            if !v.amp.is_active() {
                v.active = false;
                self.pool.mark_free(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::max_step as step;

    const SR: f32 = 48_000.0;

    fn quick() -> SynthParams {
        SynthParams {
            amp_env: AdsrParams {
                attack: 0.001,
                decay: 0.05,
                sustain: 1.0,
                release: 0.05,
            },
            // Das Dreieck startet bei -1, das erste Sample ist also nicht 0.
            osc1_wave: Waveform::Triangle,
            osc2_wave: Waveform::Triangle,
            filter_env_amount: 0.0,
            cutoff_hz: 8000.0,
            ..SynthParams::default()
        }
    }

    fn synth(params: SynthParams) -> Synth<4> {
        let mut s = Synth::new(SR);
        s.set_params(&params);
        s
    }

    fn block(s: &mut Synth<4>, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![1.0; n];
        let mut r = vec![1.0; n];
        s.render(&mut l, &mut r);
        (l, r)
    }

    fn energy(x: &[f32]) -> f32 {
        x.iter().map(|v| v * v).sum()
    }

    #[test]
    fn silent_without_notes() {
        let mut s = synth(quick());
        let (l, r) = block(&mut s, 512);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    fn note_on_produces_finite_sound_on_both_channels() {
        let mut s = synth(quick());
        s.note_on(60, 1.0, 0);
        let (l, r) = block(&mut s, 4800);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert!(energy(&l) > 1.0 && energy(&r) > 1.0);
    }

    #[test]
    fn note_at_sample_offset_starts_at_that_sample() {
        let mut s = synth(quick());
        s.note_on(60, 1.0, 100);
        let (l, r) = block(&mut s, 256);
        for x in [&l, &r] {
            assert!(x[..100].iter().all(|v| *v == 0.0));
            let first = x.iter().position(|v| *v != 0.0);
            assert_eq!(first, Some(100));
        }
    }

    #[test]
    fn offset_beyond_block_carries_into_next_block() {
        let mut s = synth(quick());
        s.note_on(60, 1.0, 300);
        let (l, _) = block(&mut s, 256);
        assert!(l.iter().all(|v| *v == 0.0));
        let (l, _) = block(&mut s, 256);
        assert!(l[..44].iter().all(|v| *v == 0.0));
        assert!(l[44] != 0.0);
    }

    #[test]
    fn block_split_gives_same_result_as_one_block() {
        let mut a = synth(quick());
        a.note_on(57, 0.8, 10);
        a.note_off(57, 400);
        a.note_on(64, 0.8, 500);
        let (la, ra) = block(&mut a, 1024);

        let mut b = synth(quick());
        let (mut lb, mut rb) = (Vec::new(), Vec::new());
        for i in 0..4 {
            match i {
                0 => {
                    b.note_on(57, 0.8, 10);
                }
                1 => {
                    b.note_off(57, 400 - 256);
                    b.note_on(64, 0.8, 500 - 256);
                }
                _ => {}
            }
            let (l, r) = block(&mut b, 256);
            lb.extend(l);
            rb.extend(r);
        }
        assert_eq!(la, lb);
        assert_eq!(ra, rb);
        assert!(energy(&la) > 1.0);
    }

    #[test]
    fn silent_after_release() {
        let mut s = synth(quick());
        for n in [48, 60, 64, 67] {
            s.note_on(n, 0.9, 0);
        }
        block(&mut s, 4800);
        assert_eq!(s.active_voices(), 4);
        for n in [48, 60, 64, 67] {
            s.note_off(n, 0);
        }
        // Release 50 ms sind 2400 Samples, danach muss alles still sein.
        block(&mut s, 4800);
        let (l, r) = block(&mut s, 1024);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn release_all_in_silences_every_voice_quickly() {
        let mut s = synth(quick());
        s.note_on(60, 1.0, 0);
        s.note_on(64, 1.0, 0);
        s.note_on(67, 1.0, 0);
        block(&mut s, 2400);
        // 64 klingt schon aus (50 ms), 60 und 67 sind gehalten, 72 wartet noch.
        s.note_off(64, 0);
        block(&mut s, 10);
        s.note_on(72, 1.0, 500);
        s.release_all_in(0.002);
        assert_eq!(s.active_voices(), 3);
        // 2 ms sind 96 Samples, danach muss alles still sein, auch die wartende Note.
        block(&mut s, 100);
        assert_eq!(s.active_voices(), 0);
        let (l, r) = block(&mut s, 1024);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
        // Danach spielt der Synth normal weiter, mit der eingestellten Release.
        s.note_on(60, 1.0, 0);
        block(&mut s, 2400);
        s.note_off(60, 0);
        block(&mut s, 1200);
        assert_eq!(s.active_voices(), 1);
    }

    #[test]
    fn note_off_releases_only_its_voice() {
        let mut s = synth(quick());
        s.note_on(60, 1.0, 0);
        s.note_on(72, 1.0, 0);
        block(&mut s, 2400);
        s.note_off(60, 0);
        block(&mut s, 4800);
        assert_eq!(s.active_voices(), 1);
        let (l, _) = block(&mut s, 2400);
        assert!(energy(&l) > 1.0);
    }

    #[test]
    fn more_notes_than_voices_stays_finite() {
        let mut s = synth(quick());
        for n in 40..70u8 {
            s.note_on(n, 1.0, n as usize);
        }
        let (l, r) = block(&mut s, 2048);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert_eq!(s.active_voices(), 4);
    }

    #[test]
    fn velocity_scales_amplitude() {
        let mut loud = synth(quick());
        let mut soft = synth(quick());
        loud.note_on(60, 1.0, 0);
        soft.note_on(60, 0.25, 0);
        let (l1, _) = block(&mut loud, 2400);
        let (l2, _) = block(&mut soft, 2400);
        assert!(energy(&l1) > energy(&l2) * 2.0);
    }

    #[test]
    fn sustain_pedal_keeps_released_note() {
        let mut s = synth(quick());
        s.sustain_pedal(true, 0);
        s.note_on(60, 1.0, 0);
        s.note_off(60, 100);
        block(&mut s, 9600);
        assert_eq!(s.active_voices(), 1);
        s.sustain_pedal(false, 0);
        block(&mut s, 9600);
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn extreme_params_never_produce_nan() {
        let p = SynthParams {
            cutoff_hz: f32::NAN,
            resonance: 5.0,
            filter_env_amount: f32::INFINITY,
            lfo_to_pitch: 1e30,
            lfo_to_cutoff: f32::NAN,
            osc2_detune_cents: f32::NAN,
            osc_mix: 9.0,
            gain: 1e10,
            ..SynthParams::default()
        };
        let mut s = synth(p);
        s.note_on(255, 5.0, 0);
        s.note_on(0, f32::NAN, 3);
        let (l, r) = block(&mut s, 4096);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    }

    #[test]
    fn mismatched_buffer_lengths_do_not_panic() {
        let mut s = synth(quick());
        s.note_on(60, 1.0, 0);
        let mut l = vec![1.0; 100];
        let mut r = vec![1.0; 40];
        s.render(&mut l, &mut r);
        s.render(&mut [], &mut []);
    }

    #[test]
    fn event_queue_overflow_is_safe() {
        let mut s = synth(quick());
        for i in 0..1000usize {
            s.note_on((i % 100) as u8, 1.0, i + 1);
            s.note_off((i % 100) as u8, i + 2);
        }
        let (l, _) = block(&mut s, 512);
        assert!(l.iter().all(|v| v.is_finite()));
    }

    /// Fuellt die Warteschlange bis auf `free` Plaetze mit wirkungslosen Ereignissen.
    fn fill_queue(s: &mut Synth<4>, free: usize) {
        for _ in 0..EVENT_CAP - free {
            s.sustain_pedal(false, 0);
        }
    }

    #[test]
    fn note_on_reports_whether_it_was_queued() {
        let mut s = synth(quick());
        fill_queue(&mut s, 1);
        assert!(s.note_on(60, 1.0, 0), "der letzte Platz");
        assert!(!s.note_on(62, 1.0, 0), "voll, verworfen");
        let (l, _) = block(&mut s, 256);
        assert!(energy(&l) > 0.0);
        assert_eq!(s.active_voices(), 1, "nur die eingereihte Note klingt");
        assert!(s.note_on(64, 1.0, 0), "nach dem Block ist wieder Platz");
    }

    #[test]
    fn a_note_off_that_does_not_fit_still_ends_its_note() {
        // Das Ein bekommt den letzten Platz, das Aus passt nicht mehr. Es darf nicht vor dem Ein
        // greifen, sonst haengt die Note.
        let mut s = synth(quick());
        fill_queue(&mut s, 1);
        assert!(s.note_on(60, 1.0, 10));
        s.note_off(60, 20);
        let (l, _) = block(&mut s, 256);
        assert!(energy(&l[10..]) > 0.0, "die Note klingt");
        // Release 50 ms: nach 0,2 s ist alles still.
        for _ in 0..40 {
            block(&mut s, 256);
        }
        assert_eq!(s.active_voices(), 0, "Note haengt");
        let (l, _) = block(&mut s, 256);
        assert_eq!(energy(&l), 0.0);
    }

    fn held(p: SynthParams) -> Synth<4> {
        let mut s = synth(p);
        s.note_on(45, 1.0, 0);
        s.note_on(52, 1.0, 0);
        block(&mut s, 4_800);
        s
    }

    /// Weicher Klang ohne Spruenge in der Welle, so faellt jedes Knacken auf.
    fn soft() -> SynthParams {
        SynthParams {
            osc1_wave: Waveform::Sine,
            osc2_wave: Waveform::Sine,
            osc2_detune_cents: 0.0,
            stereo_spread: 0.0,
            ..quick()
        }
    }

    #[test]
    fn turning_values_does_not_click() {
        let calm = {
            let mut s = held(soft());
            step(&block(&mut s, 9_600).0)
        };
        type Turn = fn(&mut SynthParams);
        let turns: [(&str, Turn, f32); 9] = [
            ("gain", |p| p.gain = 0.0, 1.5),
            ("mix", |p| p.osc_mix = 1.0, 1.5),
            ("cutoff", |p| p.cutoff_hz = 60.0, 1.5),
            ("resonance", |p| p.resonance = 1.0, 1.5),
            ("width", |p| p.width = 1.0, 2.5),
            ("drive", |p| p.drive = 1.0, 8.0),
            ("wave", |p| p.osc1_wave = Waveform::Triangle, 2.0),
            ("filter", |p| p.filter_mode = FilterMode::HighPass, 3.0),
            ("mode", |p| p.voice_mode = VoiceMode::Mono, 3.0),
        ];
        for (name, turn, allowed) in turns {
            let mut s = held(soft());
            let mut p = soft();
            turn(&mut p);
            let before = block(&mut s, 100).0;
            s.change_params(&p);
            let after = block(&mut s, 4_800).0;
            let joined = [&before[..], &after[..]].concat();
            let worst = step(&joined);
            assert!(worst < calm * allowed, "{name}: {worst} statt {calm}");
        }
    }

    #[test]
    fn a_change_reaches_exactly_its_target() {
        let mut p = quick();
        p.gain = 0.1;
        p.cutoff_hz = 777.0;
        p.width = 0.4;
        let mut s = held(quick());
        s.change_params(&p);
        block(&mut s, 2_000);
        assert_eq!(s.params, p);
        assert!(!s.changing());
        // Auch ein Wechsel, der ausblendet, und ein weiterer mitten darin.
        p.osc1_wave = Waveform::Saw;
        s.change_params(&p);
        block(&mut s, 50);
        p.gain = 0.2;
        s.change_params(&p);
        block(&mut s, 2_000);
        assert_eq!(s.params, p);
        assert!(!s.changing());
        assert_eq!(s.active_voices(), 2, "die Noten klingen weiter");
    }

    #[test]
    fn a_change_without_voices_is_immediate() {
        let mut p = quick();
        p.osc1_wave = Waveform::Saw;
        let mut a = synth(p);
        let mut b = synth(quick());
        b.change_params(&p);
        a.note_on(50, 1.0, 0);
        b.note_on(50, 1.0, 0);
        assert_eq!(block(&mut a, 512), block(&mut b, 512));
    }

    #[test]
    fn turning_keeps_held_keys_of_a_mono_line() {
        let mono = SynthParams {
            voice_mode: VoiceMode::Mono,
            ..soft()
        };
        let mut s = synth(mono);
        s.note_on(40, 1.0, 0);
        s.note_on(47, 1.0, 10);
        block(&mut s, 512);
        s.change_params(&SynthParams { gain: 0.1, ..mono });
        block(&mut s, 2_048);
        s.note_off(47, 0);
        block(&mut s, 512);
        assert_eq!(s.active_voices(), 1, "die erste Taste ist noch gehalten");
        s.note_off(40, 0);
        block(&mut s, 9_600);
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn a_new_voice_mode_leaves_no_hanging_note() {
        for mode in [VoiceMode::Mono, VoiceMode::Legato] {
            let mut s = held(soft());
            s.change_params(&SynthParams {
                voice_mode: mode,
                ..soft()
            });
            block(&mut s, 1_024);
            s.note_off(45, 0);
            s.note_off(52, 0);
            block(&mut s, 9_600);
            assert_eq!(s.active_voices(), 0, "{mode:?}");
        }
    }

    /// Frequenz aus den Nulldurchgaengen.
    fn hz(x: &[f32]) -> f32 {
        let up: Vec<usize> = (1..x.len())
            .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
            .collect();
        (up.len() - 1) as f32 * SR / (up[up.len() - 1] - up[0]) as f32
    }

    #[test]
    fn overlapping_notes_glide_and_separate_ones_do_not() {
        let p = SynthParams {
            voice_mode: VoiceMode::Legato,
            glide_seconds: 0.2,
            osc_mix: 0.0,
            ..soft()
        };
        let mut s = synth(p);
        s.note_on(45, 1.0, 0); // 110 Hz
        block(&mut s, 4_800);
        s.note_on(57, 1.0, 0); // 220 Hz
        let (x, _) = block(&mut s, 9_600);
        let middle = hz(&x[3_800..5_800]);
        assert!((140.0..172.0).contains(&middle), "unterwegs: {middle}");
        let (x, _) = block(&mut s, 9_600);
        assert!((hz(&x) - 220.0).abs() < 0.5, "angekommen: {}", hz(&x));
        s.note_off(45, 0);
        s.note_off(57, 0);
        block(&mut s, 480);
        s.note_on(45, 1.0, 0);
        let (x, _) = block(&mut s, 4_800);
        assert!((hz(&x) - 110.0).abs() < 2.0, "ohne Gleiten: {}", hz(&x));
    }

    #[test]
    fn punch_starts_high_and_falls_to_the_note() {
        let p = SynthParams {
            punch_semitones: 24.0,
            punch_seconds: 0.1,
            osc_mix: 0.0,
            ..soft()
        };
        let mut s = synth(p);
        s.note_on(45, 1.0, 0);
        let (x, _) = block(&mut s, 24_000);
        assert!(hz(&x[..960]) > 220.0, "{}", hz(&x[..960]));
        assert!((hz(&x[14_400..]) - 110.0).abs() < 0.5);
    }

    #[test]
    fn width_leaves_the_mono_sum_alone() {
        let run = |width: f32| {
            let mut s = synth(SynthParams { width, ..soft() });
            s.note_on(50, 1.0, 0);
            block(&mut s, 4_800)
        };
        let (l, r) = run(1.0);
        let (ml, mr) = run(0.0);
        assert!(l.iter().zip(&r).any(|(a, b)| (a - b).abs() > 0.05), "breit");
        for i in 0..l.len() {
            assert!(((l[i] + r[i]) - (ml[i] + mr[i])).abs() < 1e-5);
        }
    }

    #[test]
    fn drive_adds_harmonics_but_keeps_the_peak() {
        assert_eq!(shape(0.5, 0.0), 0.5);
        for drive in [0.001, 0.3, 1.0] {
            assert!((shape(1.0, drive) - 1.0).abs() < 1e-5);
            assert!(shape(0.3, drive) >= 0.3 - 1e-5);
        }
    }
}
