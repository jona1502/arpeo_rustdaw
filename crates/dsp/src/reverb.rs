//! Algorithmischer Stereo Hall nach Freeverb: parallele Kammfilter mit
//! Daempfung, dahinter Allpaesse in Reihe.

use crate::effect::Effect;

/// Stereo Hall.
pub struct Reverb {}

impl Reverb {
    /// Legt alle Puffer fuer Abtastraten bis `max_sample_rate` an.
    pub fn new(_sample_rate: f32, _max_sample_rate: f32) -> Self {
        Self {}
    }
    /// Raumgroesse, 0 bis 1.
    pub fn set_room_size(&mut self, _room: f32) {}
    /// Daempfung hoher Frequenzen in der Fahne, 0 bis 1.
    pub fn set_damping(&mut self, _damping: f32) {}
    /// Stereobreite, 0 mono bis 1 voll.
    pub fn set_width(&mut self, _width: f32) {}
    /// Mischung, 0 trocken bis 1 nur Hall.
    pub fn set_mix(&mut self, _mix: f32) {}
    /// Vorverzoegerung in Millisekunden, bis 200.
    pub fn set_predelay_ms(&mut self, _ms: f32) {}
}

impl Effect for Reverb {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, _sr: f32) {}
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn wet_reverb() -> Reverb {
        let mut r = Reverb::new(SR, SR);
        r.set_mix(1.0);
        r.set_predelay_ms(0.0);
        r
    }

    fn run_impulse(r: &mut Reverb, len: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; len];
        l[0] = 1.0;
        let mut rr = l.clone();
        r.process(&mut l, &mut rr);
        (l, rr)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn tail_exists_decays_and_is_finite() {
        let mut r = wet_reverb();
        r.set_room_size(0.5);
        let (l, rr) = run_impulse(&mut r, 96_000 * 2);
        assert!(l.iter().chain(&rr).all(|x| x.is_finite()));
        let early = peak(&l[..24_000]);
        let late = peak(&l[l.len() - 12_000..]);
        assert!(early > 0.001, "keine Fahne: {early}");
        assert!(late < early * 0.01, "klingt nicht ab: {late} gegen {early}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bigger_room_rings_longer() {
        let late = |room: f32| {
            let mut r = wet_reverb();
            r.set_room_size(room);
            let (l, _) = run_impulse(&mut r, 48_000);
            peak(&l[36_000..])
        };
        assert!(late(0.9) > late(0.3));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mix_zero_is_dry() {
        let mut r = Reverb::new(SR, SR);
        r.set_mix(0.0);
        let src: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.07).sin() * 0.6).collect();
        let (mut l, mut rr) = (src.clone(), src.clone());
        r.process(&mut l, &mut rr);
        assert_eq!(l, src);
        assert_eq!(rr, src);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn width_controls_stereo_difference() {
        let diff = |width: f32| {
            let mut r = wet_reverb();
            r.set_width(width);
            let (l, rr) = run_impulse(&mut r, 12_000);
            l.iter().zip(&rr).map(|(a, b)| (a - b).abs()).sum::<f32>()
        };
        assert!(diff(0.0) < 1e-6);
        assert!(diff(1.0) > 0.01);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn predelay_shifts_the_onset() {
        let mut r = wet_reverb();
        r.set_predelay_ms(10.0);
        let (l, _) = run_impulse(&mut r, 4000);
        assert!(l[..480].iter().all(|x| *x == 0.0));
        assert!(peak(&l[480..]) > 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn damping_reduces_high_frequency_tail() {
        let energy = |damp: f32| {
            let mut r = wet_reverb();
            r.set_damping(damp);
            let (l, _) = run_impulse(&mut r, 24_000);
            // Differenzsignal als grobes Mass fuer hohe Anteile
            l.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>()
        };
        assert!(energy(0.9) < energy(0.1));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_tail() {
        let mut r = wet_reverb();
        let _ = run_impulse(&mut r, 1000);
        r.reset();
        let (mut l, mut rr) = (vec![0.0; 5000], vec![0.0; 5000]);
        r.process(&mut l, &mut rr);
        assert!(l.iter().chain(&rr).all(|x| *x == 0.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn loud_and_invalid_input_stays_finite() {
        let mut r = wet_reverb();
        r.set_room_size(5.0);
        r.set_damping(f32::NAN);
        r.set_predelay_ms(1.0e9);
        let mut l = vec![1.0; 48_000];
        let mut rr = vec![1.0; 48_000];
        l[10] = f32::NAN;
        rr[20] = f32::INFINITY;
        r.process(&mut l, &mut rr);
        assert!(l.iter().chain(&rr).all(|x| x.is_finite()));
        assert!(peak(&l) < 100.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sample_rate_change_is_safe() {
        let mut r = Reverb::new(44_100.0, 96_000.0);
        r.set_sample_rate(96_000.0);
        let _ = run_impulse(&mut r, 5000);
        r.set_sample_rate(1.0e9);
        r.set_sample_rate(f32::NAN);
        let (l, _) = run_impulse(&mut r, 5000);
        assert!(l.iter().all(|x| x.is_finite()));
    }
}
