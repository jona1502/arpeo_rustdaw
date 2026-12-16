//! Subtraktiver Synth, ohne Allokation und ohne Sperren im Audio Thread.
//!
//! Pro Stimme zwei Oszillatoren, ein Filter mit Huellkurve und eine
//! Lautstaerke Huellkurve. Ein globaler LFO moduliert Tonhoehe und Grenzfrequenz.
//! Ereignisse tragen einen Sample Versatz und greifen sample genau im Block.

use crate::envelope::AdsrParams;
use crate::lfo::LfoShape;
use crate::osc::Waveform;
use crate::svf::FilterMode;
use crate::voices::{StealPolicy, VoiceMode};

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

/// Subtraktiver Synth mit `N` Stimmen.
#[derive(Clone, Debug)]
pub struct Synth<const N: usize>;

impl<const N: usize> Synth<N> {
    /// Neuer Synth mit Standardklang.
    pub fn new(_sample_rate: f32) -> Self {
        Self
    }

    /// Uebernimmt neue Klangparameter.
    pub fn set_params(&mut self, _params: &SynthParams) {
        unimplemented!()
    }

    /// Note an, `sample_offset` zaehlt ab dem Anfang des naechsten `render` Blocks.
    pub fn note_on(&mut self, _note: u8, _velocity: f32, _sample_offset: usize) {
        unimplemented!()
    }

    /// Note aus, `sample_offset` zaehlt ab dem Anfang des naechsten `render` Blocks.
    pub fn note_off(&mut self, _note: u8, _sample_offset: usize) {
        unimplemented!()
    }

    /// Sustain Pedal.
    pub fn sustain_pedal(&mut self, _down: bool, _sample_offset: usize) {
        unimplemented!()
    }

    /// Laesst alle Noten sofort ausklingen und verwirft wartende Ereignisse.
    pub fn all_notes_off(&mut self) {
        unimplemented!()
    }

    /// Anzahl der klingenden Stimmen.
    pub fn active_voices(&self) -> usize {
        unimplemented!()
    }

    /// Rechnet einen Block und ueberschreibt die Puffer.
    pub fn render(&mut self, _left: &mut [f32], _right: &mut [f32]) {
        unimplemented!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    #[ignore = "implemented in next commit"]
    fn silent_without_notes() {
        let mut s = synth(quick());
        let (l, r) = block(&mut s, 512);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn note_on_produces_finite_sound_on_both_channels() {
        let mut s = synth(quick());
        s.note_on(60, 1.0, 0);
        let (l, r) = block(&mut s, 4800);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert!(energy(&l) > 1.0 && energy(&r) > 1.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
                0 => b.note_on(57, 0.8, 10),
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn mismatched_buffer_lengths_do_not_panic() {
        let mut s = synth(quick());
        s.note_on(60, 1.0, 0);
        let mut l = vec![1.0; 100];
        let mut r = vec![1.0; 40];
        s.render(&mut l, &mut r);
        s.render(&mut [], &mut []);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn event_queue_overflow_is_safe() {
        let mut s = synth(quick());
        for i in 0..1000usize {
            s.note_on((i % 100) as u8, 1.0, i + 1);
            s.note_off((i % 100) as u8, i + 2);
        }
        let (l, _) = block(&mut s, 512);
        assert!(l.iter().all(|v| v.is_finite()));
    }
}
