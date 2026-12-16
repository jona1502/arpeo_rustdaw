//! Sampler Instrument, ohne Allokation und ohne Sperren im Audio Thread.
//!
//! Spielt ein geteiltes Sample (planar, zwei Kanaele) mit Tonhoehe ueber die
//! Abspielrate, Hermite Interpolation und Lautstaerke Huellkurve. Betriebsarten
//! sind One Shot, Gate und Loop mit optionalem Crossfade am Loop Ende.
//! Ereignisse tragen einen Sample Versatz wie beim Synth.
//!
//! Das Sample wird ueber [`Sampler::set_sample`] gesetzt. Die Methode gibt das
//! vorherige Sample zurueck, damit der Aufrufer es nicht im Audio Thread
//! freigibt, sondern an einen Collector uebergibt (siehe TECHSTACK, basedrop).
//! Stimmen, die das alte Sample spielen, werden dabei sofort gestoppt.

use std::sync::Arc;

use crate::envelope::AdsrParams;
use crate::voices::StealPolicy;

/// Sample Daten, planar. Die Puffer sind geteilt und werden nie veraendert.
#[derive(Clone, Debug)]
pub struct SampleData {
    left: Arc<[f32]>,
    right: Arc<[f32]>,
    sample_rate: f32,
}

impl SampleData {
    /// Stereo Sample, `sample_rate` ist die eigene Rate des Samples.
    pub fn new(left: Arc<[f32]>, right: Arc<[f32]>, sample_rate: f32) -> Self {
        Self {
            left,
            right,
            sample_rate: if sample_rate.is_finite() && sample_rate > 1.0 {
                sample_rate
            } else {
                44_100.0
            },
        }
    }

    /// Mono Sample, beide Kanaele teilen sich denselben Puffer.
    pub fn mono(data: Arc<[f32]>, sample_rate: f32) -> Self {
        Self::new(Arc::clone(&data), data, sample_rate)
    }

    /// Anzahl der Frames, bei ungleichen Kanaelen zaehlt der kuerzere.
    pub fn frames(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    /// Eigene Abtastrate des Samples in Hz.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
}

/// Betriebsart des Samplers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplerMode {
    /// Spielt bis zum Ende, Note aus wirkt nicht (ausser `one_shot_release`).
    OneShot,
    /// Spielt bis zum Ende oder bis Note aus, dann klingt die Huellkurve aus.
    Gate,
    /// Wiederholt den Loop Bereich bis Note aus, dann klingt die Huellkurve aus.
    Loop,
}

/// Alle Klangparameter des Samplers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerParams {
    /// Note, bei der das Sample in Originalgeschwindigkeit klingt.
    pub root_note: u8,
    /// Feinstimmung in Cent.
    pub fine_tune_cents: f32,
    /// Verschiebung in Halbtoenen.
    pub transpose: f32,
    /// Startposition im Sample in Frames.
    pub start_offset: usize,
    pub mode: SamplerMode,
    /// Loop Anfang in Frames.
    pub loop_start: usize,
    /// Loop Ende in Frames (exklusiv), `usize::MAX` heisst Ende des Samples.
    pub loop_end: usize,
    /// Laenge des Crossfades am Loop Ende in Frames. Er braucht Material vor
    /// dem Loop Anfang und ist auf `loop_start` und die Loop Laenge begrenzt.
    pub loop_crossfade: usize,
    /// 0 Anschlagstaerke wirkt nicht, 1 volle Wirkung auf die Lautstaerke.
    pub velocity_amount: f32,
    pub gain: f32,
    pub amp_env: AdsrParams,
    /// One Shot: Note aus startet trotzdem die Release Phase der Huellkurve.
    pub one_shot_release: bool,
    /// Jede neue Note blendet alle anderen Stimmen kurz aus (z. B. Hi Hat).
    pub choke: bool,
    pub steal_policy: StealPolicy,
}

impl Default for SamplerParams {
    fn default() -> Self {
        Self {
            root_note: 60,
            fine_tune_cents: 0.0,
            transpose: 0.0,
            start_offset: 0,
            mode: SamplerMode::OneShot,
            loop_start: 0,
            loop_end: usize::MAX,
            loop_crossfade: 0,
            velocity_amount: 0.7,
            gain: 1.0,
            amp_env: AdsrParams {
                attack: 0.001,
                decay: 0.1,
                sustain: 1.0,
                release: 0.05,
            },
            one_shot_release: false,
            choke: false,
            steal_policy: StealPolicy::Oldest,
        }
    }
}

/// Sampler mit `N` Stimmen. Die Umsetzung folgt im naechsten Commit.
#[derive(Clone, Debug)]
pub struct Sampler<const N: usize> {
    _voices: [u8; N],
}

impl<const N: usize> Sampler<N> {
    /// Neuer Sampler ohne Sample, `sample_rate` ist die Rate der Engine.
    pub fn new(_sample_rate: f32) -> Self {
        Self { _voices: [0; N] }
    }

    /// Uebernimmt neue Parameter.
    pub fn set_params(&mut self, _params: &SamplerParams) {
        unimplemented!()
    }

    /// Setzt oder entfernt das Sample und gibt das vorherige zurueck.
    #[must_use = "das alte Sample darf nicht im Audio Thread freigegeben werden"]
    pub fn set_sample(&mut self, _sample: Option<SampleData>) -> Option<SampleData> {
        unimplemented!()
    }

    /// Note an mit Sample Versatz.
    pub fn note_on(&mut self, _note: u8, _velocity: f32, _sample_offset: usize) {
        unimplemented!()
    }

    /// Note aus mit Sample Versatz.
    pub fn note_off(&mut self, _note: u8, _sample_offset: usize) {
        unimplemented!()
    }

    /// Laesst alle Noten ausklingen.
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

    fn env() -> AdsrParams {
        AdsrParams {
            attack: 0.0,
            decay: 0.0,
            sustain: 1.0,
            release: 0.005,
        }
    }

    fn mono(v: Vec<f32>, rate: f32) -> SampleData {
        SampleData::mono(v.into(), rate)
    }

    fn sine(freq: f32, rate: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| {
                (std::f64::consts::TAU * f64::from(freq) * i as f64 / f64::from(rate)).sin() as f32
            })
            .collect()
    }

    fn sampler(data: SampleData, mode: SamplerMode) -> Sampler<4> {
        let mut s = Sampler::new(SR);
        s.set_params(&SamplerParams {
            mode,
            amp_env: env(),
            velocity_amount: 0.0,
            ..SamplerParams::default()
        });
        drop(s.set_sample(Some(data)));
        s
    }

    fn block(s: &mut Sampler<4>, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![1.0; n];
        let mut r = vec![1.0; n];
        s.render(&mut l, &mut r);
        (l, r)
    }

    /// Indizes, an denen das Signal von unten nach oben durch 0 geht.
    fn up_crossings(x: &[f32]) -> Vec<usize> {
        (1..x.len())
            .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
            .collect()
    }

    /// Vergleich mit Toleranz, die Huellkurve erreicht 1.0 nur auf ein ULP genau.
    fn same(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
    }

    fn nonzero(x: &[f32]) -> usize {
        x.iter().filter(|v| **v != 0.0).count()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn root_note_plays_original_speed_sample_exact() {
        let src: Vec<f32> = (0..500).map(|i| ((i as f32) * 0.37).sin() * 0.8).collect();
        let mut s = sampler(mono(src.clone(), SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        let (l, r) = block(&mut s, 600);
        assert!(same(&l[..500], &src));
        assert!(same(&r[..500], &src));
        assert!(l[500..].iter().all(|v| *v == 0.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn octave_up_halves_length_and_doubles_frequency() {
        let mut s = sampler(mono(vec![0.5; 4800], SR), SamplerMode::OneShot);
        s.note_on(72, 1.0, 0);
        let (l, _) = block(&mut s, 6000);
        let n = nonzero(&l);
        assert!((2398..=2402).contains(&n), "length {n}");

        let wave = mono(sine(440.0, SR, 9600), SR);
        let mut at_root = sampler(wave.clone(), SamplerMode::OneShot);
        at_root.note_on(60, 1.0, 0);
        let (a, _) = block(&mut at_root, 4800);
        let mut up = sampler(wave, SamplerMode::OneShot);
        up.note_on(72, 1.0, 0);
        let (b, _) = block(&mut up, 4800);
        let (ca, cb) = (up_crossings(&a).len(), up_crossings(&b).len());
        assert!((43..=45).contains(&ca), "{ca}");
        assert!((87..=89).contains(&cb), "{cb}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sample_rate_conversion_keeps_pitch() {
        let mut s = sampler(
            mono(sine(1000.0, 44_100.0, 22_050), 44_100.0),
            SamplerMode::OneShot,
        );
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 12_000);
        let c = up_crossings(&l);
        assert!(c.len() > 200);
        let span = (c[c.len() - 1] - c[0]) as f32 / SR;
        let freq = (c.len() - 1) as f32 / span;
        assert!((freq - 1000.0).abs() < 5.0, "{freq}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn fine_tune_and_transpose_shift_pitch() {
        let wave = mono(sine(440.0, SR, 9600), SR);
        let count = |transpose: f32, cents: f32| {
            let mut s = sampler(wave.clone(), SamplerMode::OneShot);
            let mut p = SamplerParams {
                mode: SamplerMode::OneShot,
                amp_env: env(),
                ..SamplerParams::default()
            };
            p.transpose = transpose;
            p.fine_tune_cents = cents;
            s.set_params(&p);
            s.note_on(60, 1.0, 0);
            let (l, _) = block(&mut s, 4800);
            up_crossings(&l).len()
        };
        assert!((43..=45).contains(&count(0.0, 0.0)));
        assert!((87..=89).contains(&count(12.0, 0.0)));
        assert!((87..=89).contains(&count(0.0, 1200.0)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn one_shot_plays_to_end_and_ignores_note_off() {
        let mut s = sampler(mono(vec![0.5; 1000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        s.note_off(60, 100);
        let (l, _) = block(&mut s, 1500);
        assert!(same(&l[..1000], &[0.5; 1000]));
        assert!(l[1000..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn one_shot_release_option_lets_note_off_fade_out() {
        let mut s = sampler(mono(vec![0.5; 20_000], SR), SamplerMode::OneShot);
        let mut p = SamplerParams {
            mode: SamplerMode::OneShot,
            amp_env: env(),
            one_shot_release: true,
            ..SamplerParams::default()
        };
        p.velocity_amount = 0.0;
        s.set_params(&p);
        s.note_on(60, 1.0, 0);
        s.note_off(60, 100);
        let (l, _) = block(&mut s, 1000);
        assert!((l[99] - 0.5).abs() < 1e-6);
        assert!(l[500..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn gate_releases_on_note_off() {
        let mut s = sampler(mono(vec![1.0; 48_000], SR), SamplerMode::Gate);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 1000);
        assert!(same(&l, &[1.0; 1000]));
        s.note_off(60, 0);
        let (l, _) = block(&mut s, 1000);
        // Release 5 ms sind 240 Samples.
        assert!(l[0] > 0.9 && l[100] < l[0] && l[100] > 0.0);
        assert!(l[400..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn gate_stops_at_sample_end() {
        let mut s = sampler(mono(vec![1.0; 300], SR), SamplerMode::Gate);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 600);
        assert_eq!(nonzero(&l), 300);
        assert_eq!(s.active_voices(), 0);
    }

    fn loop_sampler(crossfade: usize) -> Sampler<4> {
        let mut s = sampler(mono(sine(300.0, SR, 4800), SR), SamplerMode::Loop);
        s.set_params(&SamplerParams {
            mode: SamplerMode::Loop,
            amp_env: env(),
            velocity_amount: 0.0,
            loop_start: 1000,
            loop_end: 3000,
            loop_crossfade: crossfade,
            ..SamplerParams::default()
        });
        s
    }

    fn max_step(x: &[f32]) -> f32 {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn loop_with_crossfade_has_no_discontinuity() {
        let mut s = loop_sampler(500);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 20_000);
        // Eine Sinus Periode bei 300 Hz springt hoechstens um etwa 0.04 pro Sample.
        assert!(max_step(&l[100..]) < 0.1, "{}", max_step(&l[100..]));
        let tail: f32 = l[19_000..].iter().map(|v| v * v).sum::<f32>() / 1000.0;
        assert!(tail > 0.05, "loop verstummt: {tail}");
        assert_eq!(s.active_voices(), 1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn loop_without_crossfade_clicks_and_release_ends_loop() {
        let mut s = loop_sampler(0);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 8000);
        assert!(max_step(&l[100..]) > 0.5);
        s.note_off(60, 0);
        let (l, _) = block(&mut s, 1000);
        assert!(l[400..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn choke_cuts_previous_voice() {
        let run = |choke: bool| {
            let mut s = sampler(mono(vec![1.0; 48_000], SR), SamplerMode::Gate);
            s.set_params(&SamplerParams {
                mode: SamplerMode::Gate,
                amp_env: env(),
                velocity_amount: 0.0,
                choke,
                ..SamplerParams::default()
            });
            s.note_on(60, 1.0, 0);
            block(&mut s, 100);
            s.note_on(62, 1.0, 0);
            let (l, _) = block(&mut s, 600);
            (l, s.active_voices())
        };
        let (l, voices) = run(true);
        assert_eq!(voices, 1);
        assert!(l[0] > 1.5, "kurzes Ueberblenden: {}", l[0]);
        assert!(l[300..].iter().all(|v| (*v - 1.0).abs() < 1e-3));
        assert!(l.windows(2).all(|w| w[1] <= w[0] + 1e-3));
        let (l, voices) = run(false);
        assert_eq!(voices, 2);
        assert!(l[300..].iter().all(|v| (*v - 2.0).abs() < 1e-3));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn note_at_sample_offset_starts_exactly_there() {
        let mut s = sampler(mono(vec![0.5; 1000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 100);
        let (l, r) = block(&mut s, 256);
        for x in [&l, &r] {
            assert!(x[..100].iter().all(|v| *v == 0.0));
            assert!((x[100] - 0.5).abs() < 1e-6);
        }
        // Versatz ueber die Blockgrenze hinweg.
        let mut s = sampler(mono(vec![0.5; 1000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 300);
        let (l, _) = block(&mut s, 256);
        assert!(l.iter().all(|v| *v == 0.0));
        let (l, _) = block(&mut s, 256);
        assert!(l[..44].iter().all(|v| *v == 0.0));
        assert!((l[44] - 0.5).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn more_notes_than_voices_steals() {
        let mut s: Sampler<2> = Sampler::new(SR);
        s.set_params(&SamplerParams {
            mode: SamplerMode::Gate,
            amp_env: env(),
            velocity_amount: 0.0,
            ..SamplerParams::default()
        });
        drop(s.set_sample(Some(mono(vec![1.0; 48_000], SR))));
        for n in [60, 62, 64] {
            s.note_on(n, 1.0, 0);
        }
        let mut l = vec![0.0; 1000];
        let mut r = vec![0.0; 1000];
        s.render(&mut l, &mut r);
        assert_eq!(s.active_voices(), 2);
        assert!(l.iter().all(|v| v.is_finite() && *v <= 2.0 + 1e-3));
        // Die geklaute Stimme blendet aus und die dritte Note startet danach.
        assert!((l[999] - 2.0).abs() < 1e-3, "{}", l[999]);
        for n in 0..100u8 {
            s.note_on(n, 1.0, 0);
        }
        s.render(&mut l, &mut r);
        assert!(s.active_voices() <= 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn empty_or_missing_sample_is_silent_and_safe() {
        let mut s: Sampler<4> = Sampler::new(SR);
        s.note_on(60, 1.0, 0);
        let (l, r) = block(&mut s, 256);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);

        drop(s.set_sample(Some(mono(Vec::new(), SR))));
        s.note_on(60, 1.0, 0);
        s.note_off(60, 10);
        let (l, r) = block(&mut s, 256);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn start_offset_skips_the_beginning() {
        let src: Vec<f32> = (0..500).map(|i| 0.001 * (i + 1) as f32).collect();
        let mut s = sampler(mono(src.clone(), SR), SamplerMode::OneShot);
        s.set_params(&SamplerParams {
            start_offset: 100,
            amp_env: env(),
            velocity_amount: 0.0,
            ..SamplerParams::default()
        });
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 600);
        assert!(same(&l[..400], &src[100..]));
        assert!(l[400..].iter().all(|v| *v == 0.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn velocity_scales_amplitude() {
        let mut s = sampler(mono(vec![1.0; 1000], SR), SamplerMode::OneShot);
        s.set_params(&SamplerParams {
            amp_env: env(),
            velocity_amount: 1.0,
            ..SamplerParams::default()
        });
        s.note_on(60, 0.5, 0);
        let (l, _) = block(&mut s, 100);
        assert!((l[50] - 0.5).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn set_sample_returns_old_sample_and_stops_voices() {
        let first = mono(vec![0.5; 1000], SR);
        let mut s = sampler(first, SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        block(&mut s, 10);
        assert_eq!(s.active_voices(), 1);
        let old = s.set_sample(Some(mono(vec![0.25; 1000], SR)));
        assert_eq!(old.map(|d| d.frames()), Some(1000));
        assert_eq!(s.active_voices(), 0);
        s.note_on(60, 1.0, 0);
        let (l, _) = block(&mut s, 10);
        assert!((l[5] - 0.25).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn all_notes_off_releases_and_unequal_buffers_are_safe() {
        let mut s = sampler(mono(vec![1.0; 48_000], SR), SamplerMode::OneShot);
        s.note_on(60, 1.0, 0);
        block(&mut s, 100);
        s.all_notes_off();
        let (l, _) = block(&mut s, 600);
        assert!(l[400..].iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);

        s.note_on(60, 1.0, 0);
        let mut l = vec![1.0; 100];
        let mut r = vec![1.0; 60];
        s.render(&mut l, &mut r);
        assert!((l[0] - 1.0).abs() < 1e-6);
        assert!((r[59] - 1.0).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn non_finite_sample_data_is_sanitized() {
        let mut s = sampler(
            mono(vec![f32::NAN, f32::INFINITY, 0.5, 0.5, 0.5], SR),
            SamplerMode::OneShot,
        );
        s.note_on(60, 1.0, 0);
        let (l, r) = block(&mut s, 64);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    }
}
