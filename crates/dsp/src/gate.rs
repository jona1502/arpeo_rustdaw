//! Noise Gate und Expander mit Hold, Hysterese, Detektor Filtern und externem Schluessel.
//!
//! Dies ist erst das Geruest, die Wirkung folgt im naechsten Commit.

use crate::effect::Effect;

/// Stereo Gate (Platzhalter).
pub struct Gate {
    sr: f32,
}

impl Gate {
    /// Neues Gate.
    pub fn new(sample_rate: f32) -> Self {
        Self { sr: sample_rate }
    }

    /// Schwelle in dB.
    pub fn set_threshold_db(&mut self, _db: f32) {}

    /// Tiefe (Absenkung) in dB.
    pub fn set_range_db(&mut self, _db: f32) {}

    /// Verhaeltnis des Expanders.
    pub fn set_ratio(&mut self, _ratio: f32) {}

    /// Anstiegszeit in ms.
    pub fn set_attack_ms(&mut self, _ms: f32) {}

    /// Haltezeit in ms.
    pub fn set_hold_ms(&mut self, _ms: f32) {}

    /// Rueckstellzeit in ms.
    pub fn set_release_ms(&mut self, _ms: f32) {}

    /// Hysterese in dB.
    pub fn set_hysteresis_db(&mut self, _db: f32) {}

    /// Hochpass im Detektor in Hz.
    pub fn set_sidechain_hpf_hz(&mut self, _hz: f32) {}

    /// Tiefpass im Detektor in Hz.
    pub fn set_sidechain_lpf_hz(&mut self, _hz: f32) {}

    /// Ob das Gate offen ist.
    pub fn is_open(&self) -> bool {
        false
    }

    /// Aktuelle Absenkung in dB als positive Zahl.
    pub fn gain_reduction_db(&self) -> f32 {
        0.0
    }

    /// Bearbeitet das Signal mit externem Schluessel.
    pub fn process_sidechain(
        &mut self,
        _left: &mut [f32],
        _right: &mut [f32],
        _sc_left: &[f32],
        _sc_right: &[f32],
    ) {
    }
}

impl Effect for Gate {
    fn reset(&mut self) {}

    fn set_sample_rate(&mut self, sr: f32) {
        self.sr = sr;
    }

    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, rms, sine, to_db};

    fn db_to_lin(db: f32) -> f32 {
        10f32.powf(db / 20.0)
    }

    /// Hartes Gate: -30 dB, 40 dB Tiefe, schnelle Zeiten, ohne Hold und Hysterese.
    fn gate() -> Gate {
        let mut g = Gate::new(SR);
        g.set_threshold_db(-30.0);
        g.set_range_db(40.0);
        g.set_ratio(100.0);
        g.set_attack_ms(0.1);
        g.set_hold_ms(0.0);
        g.set_release_ms(5.0);
        g.set_hysteresis_db(0.0);
        g
    }

    fn tone(amp_db: f32, n: usize) -> Vec<f32> {
        let a = db_to_lin(amp_db);
        sine(1000.0, n).iter().map(|x| x * a).collect()
    }

    fn run(g: &mut Gate, input: &[f32]) -> Vec<f32> {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        g.process(&mut l, &mut r);
        l
    }

    /// Pegel des Ausgangs gegen den Eingang im letzten Viertel, in dB.
    fn tail_gain_db(input: &[f32], out: &[f32]) -> f32 {
        let t = input.len() * 3 / 4;
        to_db(rms(&out[t..]) / rms(&input[t..]))
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn closes_below_threshold_and_attenuates_by_range() {
        let mut g = gate();
        let input = tone(-60.0, 24_000);
        let out = run(&mut g, &input);
        assert!(!g.is_open());
        let got = tail_gain_db(&input, &out);
        assert!((got + 40.0).abs() < 0.5, "got {got}");
        assert!((g.gain_reduction_db() - 40.0).abs() < 0.01);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn opens_above_threshold() {
        let mut g = gate();
        let input = tone(-10.0, 24_000);
        let out = run(&mut g, &input);
        assert!(g.is_open());
        let got = tail_gain_db(&input, &out);
        assert!(got.abs() < 0.1, "got {got}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn hold_keeps_the_gate_open() {
        let mut g = gate();
        g.set_hold_ms(50.0);
        run(&mut g, &tone(-6.0, 4800));
        assert!(g.is_open());
        // 2000 Samples Stille (42 ms) liegen innerhalb von Hold plus Detektor Abfall.
        run(&mut g, &vec![0.0; 2000]);
        assert!(g.is_open(), "Hold muss das Gate offen halten");
        run(&mut g, &vec![0.0; 3000]);
        assert!(!g.is_open(), "nach Hold muss es schliessen");

        let mut g = gate();
        run(&mut g, &tone(-6.0, 4800));
        run(&mut g, &vec![0.0; 2000]);
        assert!(!g.is_open(), "ohne Hold schliesst es sofort");
    }

    /// Anzahl der Wechsel offen/zu bei einer Amplitude, die um -30 dB mit +-2 dB schwankt.
    fn transitions(hysteresis_db: f32) -> usize {
        let mut g = gate();
        g.set_hysteresis_db(hysteresis_db);
        g.set_release_ms(10.0);
        let n = 24_000;
        let input: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                let db = -30.0 + 2.0 * (std::f32::consts::TAU * 20.0 * t).sin();
                db_to_lin(db) * (std::f32::consts::TAU * 1000.0 * t).sin()
            })
            .collect();
        let mut count = 0;
        let mut last = g.is_open();
        for chunk in input.chunks(16) {
            let mut l = chunk.to_vec();
            let mut r = chunk.to_vec();
            g.process(&mut l, &mut r);
            if g.is_open() != last {
                count += 1;
                last = g.is_open();
            }
        }
        count
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn hysteresis_prevents_chatter() {
        assert!(transitions(0.0) >= 6, "ohne Hysterese flattert das Gate");
        assert_eq!(transitions(6.0), 1, "mit Hysterese oeffnet es nur einmal");
    }

    /// Erster Index, ab dem `f` wahr wird, beim Durchlaufen von `n` Samples.
    fn first_index(g: &mut Gate, input: &[f32], f: impl Fn(&Gate) -> bool) -> usize {
        for (i, &x) in input.iter().enumerate() {
            let (mut l, mut r) = ([x], [x]);
            g.process(&mut l, &mut r);
            if f(g) {
                return i;
            }
        }
        usize::MAX
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn attack_time_is_the_full_range_travel() {
        let mut g = gate();
        g.set_range_db(80.0);
        g.set_attack_ms(10.0);
        let loud = vec![0.5; 4800];
        let t1 = first_index(&mut g, &loud, |g| g.gain_reduction_db() < 79.0);
        let mut g2 = gate();
        g2.set_range_db(80.0);
        g2.set_attack_ms(10.0);
        let t2 = first_index(&mut g2, &loud, |g| g.gain_reduction_db() < 1.0);
        let got = t2 - t1;
        // 78 dB von 80 dB in 10 ms sind 468 Samples.
        assert!((got as i32 - 468).abs() < 20, "got {got}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn release_time_is_the_full_range_travel() {
        let mut g = gate();
        g.set_range_db(80.0);
        g.set_release_ms(20.0);
        run(&mut g, &vec![0.5; 4800]);
        assert!(g.is_open());
        let silence = vec![0.0; 9600];
        let t1 = first_index(&mut g, &silence, |g| g.gain_reduction_db() > 1.0);
        let mut g2 = gate();
        g2.set_range_db(80.0);
        g2.set_release_ms(20.0);
        run(&mut g2, &vec![0.5; 4800]);
        let t2 = first_index(&mut g2, &silence, |g| g.gain_reduction_db() >= 79.0);
        let got = t2 - t1;
        // 78 dB von 80 dB in 20 ms sind 936 Samples.
        assert!((got as i32 - 936).abs() < 40, "got {got}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn external_key_opens_the_gate() {
        let n = 12_000;
        let quiet = tone(-60.0, n);
        let loud = tone(-6.0, n);
        let silent = vec![0.0; n];

        let mut g = gate();
        let (mut l, mut r) = (quiet.clone(), quiet.clone());
        g.process_sidechain(&mut l, &mut r, &loud, &loud);
        assert!(g.is_open());
        let got = tail_gain_db(&quiet, &l);
        assert!(got.abs() < 0.1, "Schluessel laut: {got}");

        let mut g = gate();
        let (mut l, mut r) = (loud.clone(), loud.clone());
        g.process_sidechain(&mut l, &mut r, &silent, &silent);
        assert!(!g.is_open());
        let got = tail_gain_db(&loud, &l);
        assert!((got + 40.0).abs() < 0.5, "Schluessel still: {got}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn expander_ratio_follows_the_curve() {
        let mut g = gate();
        g.set_range_db(80.0);
        g.set_ratio(2.0);
        // -40 dB Gleichspannung, 10 dB unter der Schwelle: bei 2:1 um 10 dB leiser.
        let out = run(&mut g, &vec![db_to_lin(-40.0); 9600]);
        let got = to_db(out[9599] / db_to_lin(-40.0));
        assert!((got + 10.0).abs() < 0.3, "got {got}");
        assert!(!g.is_open());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sidechain_filters_shape_the_detector() {
        let n = 12_000;
        let low: Vec<f32> = sine(50.0, n).iter().map(|x| x * 0.5).collect();
        let quiet = tone(-60.0, n);

        let mut g = gate();
        let (mut l, mut r) = (quiet.clone(), quiet.clone());
        g.process_sidechain(&mut l, &mut r, &low, &low);
        assert!(g.is_open(), "ohne Filter oeffnet der tiefe Schluessel");

        let mut g = gate();
        g.set_sidechain_hpf_hz(2000.0);
        let (mut l, mut r) = (quiet.clone(), quiet.clone());
        g.process_sidechain(&mut l, &mut r, &low, &low);
        assert!(!g.is_open(), "Hochpass im Detektor sperrt 50 Hz");

        let high = tone(-6.0, n);
        let mut g = gate();
        g.set_sidechain_lpf_hz(500.0);
        let (mut l, mut r) = (quiet.clone(), quiet.clone());
        g.process_sidechain(&mut l, &mut r, &high, &high);
        assert!(!g.is_open(), "Tiefpass im Detektor sperrt 1 kHz bei 500 Hz");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn non_finite_input_gives_finite_output() {
        let mut g = gate();
        let mut l = vec![f32::NAN, f32::INFINITY, -f32::INFINITY, 0.5, 0.0, 0.5];
        let mut r = l.clone();
        let key = vec![f32::NAN; 6];
        g.process_sidechain(&mut l, &mut r, &key, &key);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        g.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn setters_ignore_non_finite_and_clamp() {
        let mut g = gate();
        g.set_threshold_db(f32::NAN);
        g.set_range_db(f32::INFINITY);
        g.set_ratio(f32::NAN);
        g.set_attack_ms(f32::NAN);
        g.set_hold_ms(f32::NAN);
        g.set_release_ms(f32::NAN);
        g.set_hysteresis_db(f32::NAN);
        g.set_sidechain_hpf_hz(f32::NAN);
        g.set_sidechain_lpf_hz(f32::NAN);
        let input = tone(-60.0, 24_000);
        let out = run(&mut g, &input);
        assert!(!g.is_open());
        let got = tail_gain_db(&input, &out);
        assert!((got + 40.0).abs() < 0.5, "NaN darf nichts aendern: {got}");

        g.set_range_db(1e9);
        let out = run(&mut g, &input);
        let got = tail_gain_db(&input, &out);
        assert!(
            (got + 80.0).abs() < 0.5,
            "Tiefe wird auf 80 dB begrenzt: {got}"
        );
        g.set_threshold_db(1e9);
        g.set_ratio(-5.0);
        g.set_hysteresis_db(-5.0);
        let out = run(&mut g, &tone(-0.5, 4800));
        assert!(out.iter().all(|x| x.is_finite()));
    }
}
