//! Stereo Delay mit Tempo Sync, Ping Pong und Daempfung im Rueckkopplungspfad.

use crate::effect::Effect;

/// Notenwert fuer die Tempo Synchronisation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteDivision {
    /// Ganze Note.
    Whole,
    /// Halbe Note.
    Half,
    /// Viertelnote.
    Quarter,
    /// Achtelnote.
    Eighth,
    /// Sechzehntelnote.
    Sixteenth,
    /// Punktierte Achtel.
    DottedEighth,
    /// Achteltriole.
    TripletEighth,
}

/// Stereo Delay.
pub struct Delay {}

impl Delay {
    /// Legt den Puffer fuer `max_time_ms` bei `max_sample_rate` an.
    pub fn new(_sample_rate: f32, _max_sample_rate: f32, _max_time_ms: f32) -> Self {
        Self {}
    }
    /// Delayzeit in Millisekunden.
    pub fn set_time_ms(&mut self, _ms: f32) {}
    /// Delayzeit als Notenwert bei gegebenem Tempo.
    pub fn set_sync(&mut self, _division: NoteDivision, _bpm: f32) {}
    /// Rueckkopplung, 0 bis 0.95.
    pub fn set_feedback(&mut self, _feedback: f32) {}
    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, _mix: f32) {}
    /// Schaltet Ping Pong ein oder aus.
    pub fn set_ping_pong(&mut self, _on: bool) {}
    /// Grenzfrequenz der Daempfung im Rueckkopplungspfad.
    pub fn set_damping_hz(&mut self, _hz: f32) {}
}

impl Effect for Delay {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, _sr: f32) {}
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn delay() -> Delay {
        Delay::new(SR, SR, 4000.0)
    }

    fn impulse(len: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; len];
        l[0] = 1.0;
        (l.clone(), l)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn impulse_appears_at_delay_offset() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.0);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(2000);
        d.process(&mut l, &mut r);
        let offset = 480; // 10 ms bei 48 kHz
        for (i, (a, b)) in l.iter().zip(&r).enumerate() {
            let want = if i == offset { 1.0 } else { 0.0 };
            assert!((a - want).abs() < 1e-5, "links bei {i}: {a}");
            assert!((b - want).abs() < 1e-5, "rechts bei {i}: {b}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn feedback_repeats_and_decays() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.5);
        d.set_damping_hz(20_000.0);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(2000);
        d.process(&mut l, &mut r);
        let first = l[480].abs();
        let second = l[960].abs();
        let third = l[1440].abs();
        assert!(first > 0.9);
        assert!(second > 0.1 && second < first);
        assert!(third > 0.01 && third < second);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn long_run_decays_to_silence() {
        let mut d = delay();
        d.set_time_ms(5.0);
        d.set_feedback(0.9);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(48_000);
        d.process(&mut l, &mut r);
        let (mut l, mut r) = (vec![0.0; 48_000 * 4], vec![0.0; 48_000 * 4]);
        d.process(&mut l, &mut r);
        let tail = l[l.len() - 1000..]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(tail < 1e-3, "Schwanz {tail}");
        assert!(l.iter().all(|x| x.is_finite()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mix_zero_is_dry() {
        let mut d = delay();
        d.set_mix(0.0);
        d.set_time_ms(3.0);
        let src: Vec<f32> = (0..500).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
        let (mut l, mut r) = (src.clone(), src.clone());
        d.process(&mut l, &mut r);
        assert_eq!(l, src);
        assert_eq!(r, src);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sync_quarter_note_at_120_bpm_is_500_ms() {
        let mut d = delay();
        d.set_sync(NoteDivision::Quarter, 120.0);
        d.set_feedback(0.0);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(30_000);
        d.process(&mut l, &mut r);
        assert!((l[24_000] - 1.0).abs() < 1e-5);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn ping_pong_alternates_channels() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.6);
        d.set_damping_hz(20_000.0);
        d.set_ping_pong(true);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(2000);
        d.process(&mut l, &mut r);
        assert!(l[480].abs() > 0.5 && r[480].abs() < 1e-5);
        assert!(r[960].abs() > 0.1 && l[960].abs() < 1e-5);
        assert!(l[1440].abs() > 0.01 && r[1440].abs() < 1e-5);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn damping_darkens_repeats() {
        let run = |hz: f32| {
            let mut d = delay();
            d.set_time_ms(10.0);
            d.set_feedback(0.8);
            d.set_damping_hz(hz);
            d.set_mix(1.0);
            let (mut l, mut r) = impulse(1500);
            d.process(&mut l, &mut r);
            l[960].abs()
        };
        assert!(run(500.0) < run(18_000.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn time_change_is_smooth() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.0);
        d.set_mix(1.0);
        let mut l = vec![0.0; 48_000];
        let mut r = l.clone();
        let mut prev = 0.0f32;
        // Sinus einspeisen, Zeit mitten im Lauf umstellen
        for i in 0..10 {
            if i == 5 {
                d.set_time_ms(25.0);
            }
            for j in 0..4800 {
                let n = i * 4800 + j;
                l[n] = (n as f32 * 0.05).sin();
                r[n] = l[n];
            }
            let (a, b) = (
                &mut l[i * 4800..(i + 1) * 4800],
                &mut r[i * 4800..(i + 1) * 4800],
            );
            d.process(a, b);
        }
        for x in &l[..48_000] {
            assert!((x - prev).abs() < 0.2, "Sprung {prev} -> {x}");
            prev = *x;
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extreme_values_never_panic_and_stay_finite() {
        let mut d = delay();
        d.set_time_ms(1.0e9);
        d.set_feedback(5.0);
        d.set_mix(3.0);
        d.set_damping_hz(f32::NAN);
        let mut l = vec![f32::NAN; 300];
        let mut r = vec![f32::INFINITY; 200];
        d.process(&mut l, &mut r);
        assert!(l[..200].iter().chain(&r).all(|x| x.is_finite()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_tail() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.8);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(100);
        d.process(&mut l, &mut r);
        d.reset();
        let (mut l, mut r) = (vec![0.0; 2000], vec![0.0; 2000]);
        d.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }
}
