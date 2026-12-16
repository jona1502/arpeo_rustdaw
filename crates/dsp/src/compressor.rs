//! Stereo Kompressor (Feed Forward) mit weichem Knie, Sidechain und Parallelmix.

use crate::effect::Effect;

/// Art der Pegelerkennung im Detektor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectorMode {
    /// Momentaner Spitzenpegel.
    Peak,
    /// Effektivwert ueber ein kurzes Fenster.
    Rms,
}

/// Stereo Kompressor. Platzhalter, die Umsetzung folgt im naechsten Commit.
pub struct Compressor {
    _sample_rate: f32,
}

impl Compressor {
    /// Neuer Kompressor mit neutralen Voreinstellungen.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            _sample_rate: sample_rate,
        }
    }

    /// Schwelle in dB.
    pub fn set_threshold_db(&mut self, _db: f32) {}

    /// Verhaeltnis 1:1 bis 100:1, ab 100 gilt es als unendlich (Limiting).
    pub fn set_ratio(&mut self, _ratio: f32) {}

    /// Kniebreite in dB, 0 ist hartes Knie.
    pub fn set_knee_db(&mut self, _db: f32) {}

    /// Anstiegszeit in Millisekunden.
    pub fn set_attack_ms(&mut self, _ms: f32) {}

    /// Rueckstellzeit in Millisekunden.
    pub fn set_release_ms(&mut self, _ms: f32) {}

    /// Programmabhaengige Rueckstellzeit ein oder aus.
    pub fn set_auto_release(&mut self, _on: bool) {}

    /// Ausgleichsverstaerkung in dB.
    pub fn set_makeup_db(&mut self, _db: f32) {}

    /// Automatischen Ausgleich ein oder aus.
    pub fn set_auto_makeup(&mut self, _on: bool) {}

    /// Anteil des bearbeiteten Signals, 0 trocken bis 1 voll bearbeitet.
    pub fn set_mix(&mut self, _mix: f32) {}

    /// Kopplung der Kanaele, 0 getrennt bis 1 gemeinsame Absenkung.
    pub fn set_stereo_link(&mut self, _link: f32) {}

    /// Wahl zwischen Spitzen und Effektivwert Erkennung.
    pub fn set_detector(&mut self, _mode: DetectorMode) {}

    /// Hochpass im Detektor in Hz, 0 schaltet ihn aus.
    pub fn set_sidechain_hpf_hz(&mut self, _hz: f32) {}

    /// Uebernimmt geglaettete Parameter ohne Uebergang.
    pub fn snap(&mut self) {}

    /// Aktuelle Pegelabsenkung in dB als positive Zahl, fuer die Anzeige.
    pub fn gain_reduction_db(&self) -> f32 {
        0.0
    }

    /// Bearbeitet das Signal, der Detektor hoert auf das Schluesselsignal.
    pub fn process_sidechain(
        &mut self,
        _left: &mut [f32],
        _right: &mut [f32],
        _sc_left: &[f32],
        _sc_right: &[f32],
    ) {
    }
}

impl Effect for Compressor {
    fn reset(&mut self) {}

    fn set_sample_rate(&mut self, _sr: f32) {}

    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, rms, sine, to_db};

    const DC: f32 = 0.5;

    fn db_to_lin(db: f32) -> f32 {
        10f32.powf(db / 20.0)
    }

    /// Erwartete Absenkung (<= 0) der statischen Kennlinie.
    fn static_gr(level_db: f32, thr: f32, ratio: f32, knee: f32) -> f32 {
        let slope = if ratio >= 100.0 { 0.0 } else { 1.0 / ratio } - 1.0;
        let over = level_db - thr;
        if 2.0 * over < -knee {
            0.0
        } else if 2.0 * over.abs() <= knee {
            slope * (over + knee / 2.0).powi(2) / (2.0 * knee)
        } else {
            slope * over
        }
    }

    fn fast(thr: f32, ratio: f32, knee: f32) -> Compressor {
        let mut c = Compressor::new(SR);
        c.set_threshold_db(thr);
        c.set_ratio(ratio);
        c.set_knee_db(knee);
        c.set_attack_ms(0.5);
        c.set_release_ms(20.0);
        c.snap();
        c
    }

    /// Schickt `n` Samples Gleichspannung durch und liefert das letzte Paar.
    fn dc(c: &mut Compressor, l: f32, r: f32, n: usize) -> (f32, f32) {
        let mut a = vec![l; n];
        let mut b = vec![r; n];
        c.process(&mut a, &mut b);
        (a[n - 1], b[n - 1])
    }

    fn sine_gain_db(c: &mut Compressor, amp: f32) -> f32 {
        let n = 24_000;
        let input: Vec<f32> = sine(1000.0, n).iter().map(|x| x * amp).collect();
        let mut l = input.clone();
        let mut r = input.clone();
        c.process(&mut l, &mut r);
        to_db(rms(&l[n - 4800..]) / rms(&input[n - 4800..]))
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn static_curve_rms_sine() {
        for knee in [0.0, 10.0] {
            for level in [-40.0, -30.0, -24.0, -20.0, -16.0, -10.0, -5.0, 0.0] {
                let mut c = fast(-20.0, 4.0, knee);
                c.set_detector(DetectorMode::Rms);
                let got = sine_gain_db(&mut c, db_to_lin(level));
                let want = static_gr(level, -20.0, 4.0, knee);
                assert!(
                    (got - want).abs() < 0.3,
                    "knee {knee} level {level}: got {got}, want {want}"
                );
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn static_curve_peak_dc_is_exact() {
        for knee in [0.0, 6.0, 12.0] {
            for level in [-40.0, -26.0, -20.0, -14.0, -8.0, -2.0] {
                let mut c = fast(-20.0, 3.0, knee);
                c.set_detector(DetectorMode::Peak);
                let x = db_to_lin(level);
                let (out, _) = dc(&mut c, x, x, 9600);
                let got = to_db(out / x);
                let want = static_gr(level, -20.0, 3.0, knee);
                assert!(
                    (got - want).abs() < 0.05,
                    "knee {knee} level {level}: got {got}, want {want}"
                );
                assert!((c.gain_reduction_db() + want).abs() < 0.05);
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn infinite_ratio_limits_to_threshold() {
        let mut c = fast(-20.0, 100.0, 0.0);
        let x = db_to_lin(-6.0);
        let (out, _) = dc(&mut c, x, x, 9600);
        assert!((to_db(out) + 20.0).abs() < 0.2, "out {}", to_db(out));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn attack_reaches_63_percent_in_time_constant() {
        let mut c = Compressor::new(SR);
        c.set_threshold_db(-30.0);
        c.set_ratio(100.0);
        c.set_attack_ms(20.0);
        c.set_release_ms(100.0);
        c.snap();
        let target = static_gr(to_db(DC), -30.0, 100.0, 0.0).abs();
        dc(&mut c, DC, DC, 960);
        let got = c.gain_reduction_db();
        assert!(
            (got / target - 0.632).abs() < 0.03,
            "got {got}, target {target}"
        );
        dc(&mut c, DC, DC, 9600);
        assert!((c.gain_reduction_db() / target - 1.0).abs() < 0.01);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn release_falls_to_37_percent_in_time_constant() {
        let mut c = Compressor::new(SR);
        c.set_threshold_db(-30.0);
        c.set_ratio(100.0);
        c.set_attack_ms(1.0);
        c.set_release_ms(50.0);
        c.snap();
        dc(&mut c, DC, DC, 9600);
        let start = c.gain_reduction_db();
        assert!(start > 20.0);
        dc(&mut c, 0.0, 0.0, 2400);
        let got = c.gain_reduction_db();
        assert!(
            (got / start - 0.368).abs() < 0.03,
            "got {got}, start {start}"
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn auto_release_depends_on_program() {
        let build = || {
            let mut c = Compressor::new(SR);
            c.set_threshold_db(-30.0);
            c.set_ratio(100.0);
            c.set_attack_ms(1.0);
            c.set_release_ms(50.0);
            c.set_auto_release(true);
            c.snap();
            c
        };
        // Lange, dichte Passage: Rueckstellung langsamer als eingestellt
        let mut c = build();
        dc(&mut c, DC, DC, 48_000);
        let start = c.gain_reduction_db();
        dc(&mut c, 0.0, 0.0, 2400);
        assert!(c.gain_reduction_db() / start > 0.5);
        // Kurzer Stoss: Rueckstellung schneller als eingestellt
        let mut c = build();
        dc(&mut c, DC, DC, 240);
        let start = c.gain_reduction_db();
        assert!(start > 5.0);
        dc(&mut c, 0.0, 0.0, 2400);
        assert!(c.gain_reduction_db() / start < 0.2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn ratio_one_is_unity() {
        for knee in [0.0, 12.0] {
            let mut c = fast(-30.0, 1.0, knee);
            let input = sine(440.0, 4800);
            let mut l = input.clone();
            let mut r = input.clone();
            c.process(&mut l, &mut r);
            for (a, b) in l.iter().zip(&input) {
                assert!((a - b).abs() < 1e-5);
            }
            assert!(c.gain_reduction_db() < 1e-3);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mix_zero_is_dry() {
        let mut c = fast(-40.0, 10.0, 0.0);
        c.set_makeup_db(12.0);
        c.set_mix(0.0);
        c.snap();
        let input = sine(440.0, 4800);
        let mut l = input.clone();
        let mut r = input.clone();
        c.process(&mut l, &mut r);
        for (a, b) in l.iter().zip(&input) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mix_blends_dry_and_wet() {
        let mut c = fast(-30.0, 100.0, 0.0);
        c.set_mix(0.5);
        c.snap();
        let (out, _) = dc(&mut c, DC, DC, 9600);
        let wet = db_to_lin(-30.0);
        assert!((out - 0.5 * (DC + wet)).abs() < 0.005, "out {out}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn makeup_is_applied() {
        let mut c = fast(0.0, 4.0, 0.0);
        c.set_makeup_db(6.0);
        c.snap();
        let (out, _) = dc(&mut c, 0.1, 0.1, 4800);
        assert!((to_db(out / 0.1) - 6.0).abs() < 0.05);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn auto_makeup_restores_full_scale() {
        let mut c = fast(-20.0, 4.0, 0.0);
        c.set_auto_makeup(true);
        c.snap();
        let (out, _) = dc(&mut c, 1.0, 1.0, 9600);
        assert!(to_db(out).abs() < 0.2, "out {}", to_db(out));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn stereo_link_one_gives_equal_gain() {
        let mut c = fast(-20.0, 8.0, 0.0);
        c.set_stereo_link(1.0);
        let (l, r) = dc(&mut c, 0.5, 0.01, 9600);
        let gl = l / 0.5;
        let gr = r / 0.01;
        assert!(gl < 0.5, "left not compressed: {gl}");
        assert!((gl - gr).abs() < 1e-5, "gains {gl} vs {gr}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn stereo_link_zero_is_independent_and_half_is_between() {
        let mut c = fast(-20.0, 8.0, 0.0);
        c.set_stereo_link(0.0);
        let (_, r) = dc(&mut c, 0.5, 0.01, 9600);
        assert!((r - 0.01).abs() < 1e-5, "right touched: {r}");
        let mut c = fast(-20.0, 8.0, 0.0);
        c.set_stereo_link(0.5);
        let (_, r) = dc(&mut c, 0.5, 0.01, 9600);
        assert!(r < 0.0099 && r > 0.002, "half link: {r}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sidechain_key_ducks_main() {
        let mut c = fast(-10.0, 100.0, 0.0);
        let mut main_alone = vec![0.1; 9600];
        let mut r = vec![0.1; 9600];
        c.process(&mut main_alone, &mut r);
        assert!(
            (main_alone[9599] - 0.1).abs() < 1e-5,
            "main alone compressed"
        );
        assert!(c.gain_reduction_db() < 0.01);

        let mut c = fast(-10.0, 100.0, 0.0);
        let mut l = vec![0.1; 9600];
        let mut r = vec![0.1; 9600];
        let key = vec![1.0; 9600];
        c.process_sidechain(&mut l, &mut r, &key, &key);
        let want = 0.1 * db_to_lin(static_gr(0.0, -10.0, 100.0, 0.0));
        assert!(
            (l[9599] - want).abs() < 0.002,
            "ducked {} want {want}",
            l[9599]
        );
        assert!(c.gain_reduction_db() > 9.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sidechain_hpf_reduces_low_frequency_triggering() {
        let run = |hpf: f32| {
            let mut c = fast(-20.0, 4.0, 0.0);
            c.set_detector(DetectorMode::Rms);
            c.set_sidechain_hpf_hz(hpf);
            c.snap();
            let key: Vec<f32> = sine(40.0, 24_000).iter().map(|x| x * 0.5).collect();
            let mut l = vec![0.01; 24_000];
            let mut r = vec![0.01; 24_000];
            c.process_sidechain(&mut l, &mut r, &key, &key);
            c.gain_reduction_db()
        };
        let open = run(0.0);
        let filtered = run(150.0);
        assert!(open > 5.0, "open {open}");
        assert!(filtered < 1.0, "filtered {filtered}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn non_finite_input_gives_finite_output() {
        let mut c = fast(-20.0, 4.0, 6.0);
        c.set_detector(DetectorMode::Rms);
        c.set_sidechain_hpf_hz(100.0);
        let mut l = vec![0.5, f32::NAN, f32::INFINITY, -1.0, f32::NEG_INFINITY, 0.3];
        let mut r = vec![f32::NAN, 0.2, 0.2, f32::INFINITY, 0.1, 0.1];
        let key = vec![f32::NAN, f32::INFINITY, 0.5, 0.5, f32::NAN, 0.5];
        c.process_sidechain(&mut l, &mut r, &key, &key);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        assert!(c.gain_reduction_db().is_finite());
        let (a, b) = dc(&mut c, 0.1, 0.1, 480);
        assert!(a.is_finite() && b.is_finite() && a > 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_state() {
        let mut c = fast(-30.0, 100.0, 0.0);
        c.set_detector(DetectorMode::Rms);
        dc(&mut c, DC, DC, 9600);
        assert!(c.gain_reduction_db() > 10.0);
        c.reset();
        assert_eq!(c.gain_reduction_db(), 0.0);
        let (a, _) = dc(&mut c, 0.001, 0.001, 1);
        assert!((a - 0.001).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn invalid_parameters_are_ignored_or_clamped() {
        let reference = |f: &dyn Fn(&mut Compressor)| {
            let mut c = fast(-20.0, 4.0, 6.0);
            f(&mut c);
            c.snap();
            dc(&mut c, 0.7, 0.2, 4800)
        };
        let base = reference(&|_| {});
        let bad = reference(&|c| {
            for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                c.set_threshold_db(v);
                c.set_ratio(v);
                c.set_knee_db(v);
                c.set_attack_ms(v);
                c.set_release_ms(v);
                c.set_makeup_db(v);
                c.set_mix(v);
                c.set_stereo_link(v);
                c.set_sidechain_hpf_hz(v);
                c.set_sample_rate(v);
            }
        });
        assert_eq!(base, bad);
        // Ausserhalb des Bereichs wird begrenzt
        let low = reference(&|c| c.set_ratio(0.1));
        let one = reference(&|c| c.set_ratio(1.0));
        assert_eq!(low, one);
        let high = reference(&|c| c.set_ratio(1e9));
        let inf = reference(&|c| c.set_ratio(100.0));
        assert_eq!(high, inf);
        let m = reference(&|c| c.set_mix(5.0));
        let m1 = reference(&|c| c.set_mix(1.0));
        assert_eq!(m, m1);
        let k = reference(&|c| c.set_stereo_link(-3.0));
        let k0 = reference(&|c| c.set_stereo_link(0.0));
        assert_eq!(k, k0);
        // Extreme Werte bleiben endlich
        let (a, b) = reference(&|c| {
            c.set_threshold_db(-1e9);
            c.set_attack_ms(-5.0);
            c.set_release_ms(1e12);
            c.set_makeup_db(1e9);
        });
        assert!(a.is_finite() && b.is_finite());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn unequal_lengths_and_empty_buffers_do_not_panic() {
        let mut c = fast(-20.0, 4.0, 0.0);
        c.process(&mut [], &mut []);
        let mut l = vec![0.5; 100];
        let mut r = vec![0.5; 60];
        c.process(&mut l, &mut r);
        assert_eq!(l[99], 0.5);
        let mut l = vec![0.5; 100];
        let mut r = vec![0.5; 100];
        let key = vec![0.5; 40];
        c.process_sidechain(&mut l, &mut r, &key, &key[..30]);
        assert_eq!(l[99], 0.5);
        assert_eq!(r[99], 0.5);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sample_rate_change_keeps_timing() {
        let mut c = Compressor::new(SR);
        c.set_sample_rate(96_000.0);
        c.set_threshold_db(-30.0);
        c.set_ratio(100.0);
        c.set_attack_ms(20.0);
        c.snap();
        let target = static_gr(to_db(DC), -30.0, 100.0, 0.0).abs();
        dc(&mut c, DC, DC, 1920);
        assert!((c.gain_reduction_db() / target - 0.632).abs() < 0.03);
    }
}
