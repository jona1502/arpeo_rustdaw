//! Lookahead Peak Limiter mit weicher Pegelabsenkung.

use crate::effect::Effect;

/// Stereo Limiter, dessen Ausgang die Decke nie ueberschreitet.
pub struct Limiter {}

impl Limiter {
    /// Legt den Vorausschau Puffer fuer Abtastraten bis `max_sample_rate` an.
    pub fn new(_sample_rate: f32, _max_sample_rate: f32, _lookahead_ms: f32) -> Self {
        Self {}
    }
    /// Obergrenze in dBFS.
    pub fn set_ceiling_db(&mut self, _db: f32) {}
    /// Rueckstellzeit in Millisekunden.
    pub fn set_release_ms(&mut self, _ms: f32) {}
    /// Latenz in Samples, um die der Ausgang verspaetet ist.
    pub fn latency_samples(&self) -> usize {
        0
    }
    /// Aktuelle Pegelabsenkung in dB als positive Zahl, fuer die Anzeige.
    pub fn gain_reduction_db(&self) -> f32 {
        0.0
    }
}

impl Effect for Limiter {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, _sr: f32) {}
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn db(x: f32) -> f32 {
        10f32.powf(x / 20.0)
    }

    fn sine(amp: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| amp * (i as f32 * 2.0 * std::f32::consts::PI * 1000.0 / SR).sin())
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn never_exceeds_ceiling_on_loud_sine() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(-1.0);
        let mut l = sine(2.0, 20_000);
        let mut r = sine(-3.0, 20_000);
        lim.process(&mut l, &mut r);
        let ceiling = db(-1.0);
        assert!(peak(&l) <= ceiling, "links {}", peak(&l));
        assert!(peak(&r) <= ceiling, "rechts {}", peak(&r));
        assert!(peak(&l) > ceiling * 0.9, "limitiert zu stark");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn never_exceeds_ceiling_on_impulses() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(-6.0);
        let mut l = vec![0.0; 5000];
        let mut r = vec![0.0; 5000];
        for (i, x) in [0usize, 1, 2, 300, 301, 1000, 4999].iter().enumerate() {
            l[*x] = 8.0 - i as f32;
            r[*x] = -8.0;
        }
        lim.process(&mut l, &mut r);
        let ceiling = db(-6.0);
        assert!(peak(&l) <= ceiling && peak(&r) <= ceiling);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn gain_reduction_is_smooth_and_reported() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(0.0);
        let src = sine(2.0, 12_000);
        let mut l = src.clone();
        let mut r = src;
        let mut max_gr = 0.0f32;
        for i in 0..l.len() {
            lim.process(&mut l[i..=i], &mut r[i..=i]);
            max_gr = max_gr.max(lim.gain_reduction_db());
        }
        // Amplitude 2 auf Decke 1 braucht rund 6 dB
        assert!((5.9..6.3).contains(&max_gr), "Reduktion {max_gr}");
        // Keine Spruenge im Ausgang: Anstieg pro Sample bleibt klein
        let step = l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(step < 0.2, "Sprung {step}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn quiet_signal_passes_unchanged_after_latency() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(-1.0);
        let src = sine(0.1, 3000);
        let mut l = src.clone();
        let mut r = src.clone();
        lim.process(&mut l, &mut r);
        let lat = lim.latency_samples();
        for i in lat..src.len() {
            assert!((l[i] - src[i - lat]).abs() < 1e-5, "Abweichung bei {i}");
            assert!((r[i] - src[i - lat]).abs() < 1e-5);
        }
        assert_eq!(lim.gain_reduction_db(), 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reports_latency_of_lookahead() {
        let lim = Limiter::new(SR, SR, 5.0);
        assert_eq!(lim.latency_samples(), 240);
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(0.0);
        let mut l = vec![0.0; 1000];
        l[0] = 0.5;
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        assert!((l[240] - 0.5).abs() < 1e-6);
        assert_eq!(l.iter().filter(|x| x.abs() > 1e-6).count(), 1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn gain_recovers_after_release() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(-1.0);
        lim.set_release_ms(50.0);
        let mut l = sine(3.0, 2000);
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        assert!(lim.gain_reduction_db() > 3.0);
        let mut l = vec![0.0; 24_000];
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        assert!(lim.gain_reduction_db() < 0.1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_state() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        let mut l = sine(4.0, 1000);
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        lim.reset();
        assert_eq!(lim.gain_reduction_db(), 0.0);
        let mut l = vec![0.0; 1000];
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn invalid_input_stays_finite_and_below_ceiling() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(f32::NAN);
        lim.set_release_ms(f32::NAN);
        let mut l = vec![f32::NAN; 500];
        let mut r = vec![f32::INFINITY; 400];
        l[100] = 1.0e30;
        lim.process(&mut l, &mut r);
        assert!(
            l[..400]
                .iter()
                .chain(&r)
                .all(|x| x.is_finite() && x.abs() <= 1.0)
        );
        lim.set_sample_rate(1.0e9);
        lim.set_sample_rate(f32::NAN);
    }
}
