//! Parametrischer Equalizer aus fuenf Biquad Baendern.

use crate::biquad::{FilterKind, StereoBiquad};
use crate::effect::Effect;
use crate::smooth::{Ramp, ramp_len};

/// Anzahl der Baender.
pub const NUM_BANDS: usize = 5;
/// Index des Low Shelf.
pub const LOW_SHELF: usize = 0;
/// Indizes der drei Peak Baender.
pub const PEAK_1: usize = 1;
pub const PEAK_2: usize = 2;
pub const PEAK_3: usize = 3;
/// Index des High Shelf.
pub const HIGH_SHELF: usize = 4;

const KINDS: [FilterKind; NUM_BANDS] = [
    FilterKind::LowShelf,
    FilterKind::Peak,
    FilterKind::Peak,
    FilterKind::Peak,
    FilterKind::HighShelf,
];

/// Dauer der Blende beim Schalten und bei einer grossen Aenderung eines Bandes in Sekunden.
const FADE_SECS: f32 = 0.02;
/// So lange laeuft ein neues Filter mindestens und hoechstens schon mit, bevor es zu hoeren ist, in
/// Sekunden. Dazwischen richtet es sich nach seinem Einschwingen.
const WARM_SECS: [f32; 2] = [0.01, 0.1];

const DEFAULT_FREQS: [f32; NUM_BANDS] = [100.0, 300.0, 1500.0, 5000.0, 8000.0];

/// Parameter eines Bandes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandParams {
    pub freq: f32,
    pub q: f32,
    pub gain_db: f32,
}

impl BandParams {
    pub fn new(freq: f32, q: f32, gain_db: f32) -> Self {
        Self { freq, q, gain_db }
    }
}

struct Band {
    /// Gewuenschte Werte.
    params: BandParams,
    /// Werte, die `filter` hat oder zu denen es gleitet.
    applied: BandParams,
    /// Anteil des Bandes, 0 ist aus.
    on: Ramp,
    filter: StereoBiquad,
    /// Filter mit den Werten vor der letzten grossen Aenderung.
    old: StereoBiquad,
    /// Anteil von `filter` gegenueber `old`.
    change: Ramp,
    /// Das Filter war aus und beginnt mit dem naechsten Sample.
    fresh: bool,
    /// So viele Samples laeuft `filter` noch ungehoert mit.
    warm: u32,
    warm_len: [u32; 2],
}

/// Ob ein Filter auf dem Weg von `a` nach `b` hoerbar durch die Werte dazwischen zwitschert.
fn is_far(a: BandParams, b: BandParams) -> bool {
    let octaves = |a: f32, b: f32| (a.max(1e-3) / b.max(1e-3)).log2().abs();
    octaves(a.freq, b.freq) > 0.5 || octaves(a.q, b.q) > 1.0 || (a.gain_db - b.gain_db).abs() > 6.0
}

/// Weicher Anfang und weiches Ende einer Blende.
fn ease(g: f32) -> f32 {
    g * g * (3.0 - 2.0 * g)
}

impl Band {
    fn is_off(&self) -> bool {
        self.on.is_settled() && self.on.get() <= 0.0
    }

    /// Uebernimmt die gewuenschten Werte ohne Uebergang.
    fn snap(&mut self) {
        self.apply();
        self.filter.snap();
        self.on.snap();
        self.change.set_target(1.0);
        self.change.snap();
        self.warm = 0;
    }

    fn apply(&mut self) {
        self.applied = self.params;
        let p = self.params;
        self.filter.set_params(p.freq, p.q, p.gain_db);
    }

    /// Geht zu den gewuenschten Werten: kleine Aenderungen gleiten, grosse blenden zu einem zweiten
    /// Filter, das leer anlaeuft und ungehoert einschwingt.
    fn follow(&mut self) {
        if self.is_off() || !is_far(self.applied, self.params) {
            self.apply();
            return;
        }
        std::mem::swap(&mut self.old, &mut self.filter);
        self.apply();
        self.filter.snap();
        self.filter.reset();
        self.warm = self.filter.settling(self.warm_len);
        self.change.set_target(0.0);
        self.change.snap();
        self.change.set_target(1.0);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for i in 0..left.len().min(right.len()) {
            let (Some(l), Some(r)) = (left.get_mut(i), right.get_mut(i)) else {
                return;
            };
            if self.change.is_settled() && self.applied != self.params {
                self.follow();
            }
            if self.is_off() {
                return;
            }
            if self.fresh {
                self.fresh = false;
                self.warm = self.filter.settling(self.warm_len);
            }
            if self.on.is_settled() && self.change.is_settled() {
                if let (Some(l), Some(r)) = (left.get_mut(i..), right.get_mut(i..)) {
                    self.filter.process(l, r);
                }
                return;
            }
            let audible = self.warm == 0;
            self.warm = self.warm.saturating_sub(1);
            let step = |r: &mut Ramp| ease(if audible { r.tick() } else { r.get() });
            let (dry_l, dry_r) = (*l, *r);
            let one = std::slice::from_mut;
            self.filter.process(one(l), one(r));
            if !self.change.is_settled() {
                let (mut old_l, mut old_r) = (dry_l, dry_r);
                self.old.process(one(&mut old_l), one(&mut old_r));
                let g = step(&mut self.change);
                *l = old_l + (*l - old_l) * g;
                *r = old_r + (*r - old_r) * g;
            }
            if !self.on.is_settled() {
                // Nur das Einblenden wartet auf das Filter.
                let g = if self.on.target() > 0.0 {
                    step(&mut self.on)
                } else {
                    ease(self.on.tick())
                };
                *l = dry_l + (*l - dry_l) * g;
                *r = dry_r + (*r - dry_r) * g;
            }
        }
    }
}

/// Low Shelf, drei Peaks und High Shelf, jedes Band einzeln abschaltbar.
///
/// Standardmaessig sind alle Baender aktiv und stehen auf 0 dB, der EQ
/// klingt dann neutral.
pub struct ParametricEq {
    bands: [Band; NUM_BANDS],
    /// Ob schon ein Frame lief. Bis dahin gelten neue Werte sofort.
    primed: bool,
}

impl ParametricEq {
    pub fn new(sr: f32) -> Self {
        let bands = std::array::from_fn(|i| {
            let params = BandParams::new(
                DEFAULT_FREQS.get(i).copied().unwrap_or(1000.0),
                if i == LOW_SHELF || i == HIGH_SHELF {
                    std::f32::consts::FRAC_1_SQRT_2
                } else {
                    1.0
                },
                0.0,
            );
            let kind = KINDS.get(i).copied().unwrap_or(FilterKind::Peak);
            let filter = || StereoBiquad::new(sr, kind, params.freq, params.q, params.gain_db);
            Band {
                params,
                applied: params,
                on: Ramp::new(1.0, ramp_len(FADE_SECS, sr)),
                filter: filter(),
                old: filter(),
                change: Ramp::new(1.0, ramp_len(FADE_SECS, sr)),
                fresh: false,
                warm: 0,
                warm_len: WARM_SECS.map(|s| ramp_len(s, sr)),
            }
        });
        Self {
            bands,
            primed: false,
        }
    }

    /// Setzt ein Band. Ein ungueltiger Index wird ignoriert, ungueltige
    /// Werte begrenzt der Filter. Grosse Aenderungen blenden in 20 ms, weitere folgen danach.
    pub fn set_band(&mut self, index: usize, params: BandParams) {
        if let Some(b) = self.bands.get_mut(index) {
            b.params = params;
            if !self.primed {
                b.apply();
                b.filter.snap();
            }
        }
    }

    /// Parameter eines Bandes, `None` bei ungueltigem Index.
    pub fn band(&self, index: usize) -> Option<BandParams> {
        self.bands.get(index).map(|b| b.params)
    }

    /// Schaltet ein Band ein oder aus (Bypass). Beim Einschalten laeuft
    /// der Filter leer an und blendet ein, sobald er eingeschwungen ist.
    pub fn set_enabled(&mut self, index: usize, on: bool) {
        if let Some(b) = self.bands.get_mut(index) {
            if on && b.is_off() {
                // Was sich im Aus geaendert hat, gilt sofort, eine Blende von frueher ist vorbei.
                b.snap();
                b.filter.reset();
                b.fresh = self.primed;
            }
            b.on.set_target(if on { 1.0 } else { 0.0 });
            if !self.primed {
                b.on.snap();
            }
        }
    }

    /// Ob das Band aktiv ist. Ungueltiger Index ergibt false.
    pub fn enabled(&self, index: usize) -> bool {
        self.bands.get(index).is_some_and(|b| b.on.target() > 0.5)
    }

    /// Springt ohne Glaettung auf alle Zielparameter.
    pub fn snap(&mut self) {
        for b in &mut self.bands {
            b.snap();
        }
    }
}

impl Effect for ParametricEq {
    fn reset(&mut self) {
        for b in &mut self.bands {
            b.snap();
            b.filter.reset();
            b.fresh = false;
        }
        self.primed = false;
    }

    fn set_sample_rate(&mut self, sr: f32) {
        for b in &mut self.bands {
            b.filter.set_sample_rate(sr);
            b.old.set_sample_rate(sr);
            b.change = Ramp::new(1.0, ramp_len(FADE_SECS, sr));
            b.warm_len = WARM_SECS.map(|s| ramp_len(s, sr));
            let on = b.on.target();
            b.on = Ramp::new(on, ramp_len(FADE_SECS, sr));
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed |= !left.is_empty();
        for b in &mut self.bands {
            b.process(left, right);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, gain_db_at, rms, run_with_change, sine, turn_click};

    #[test]
    fn flat_by_default() {
        let mut eq = ParametricEq::new(SR);
        for freq in [50.0, 300.0, 1500.0, 5000.0, 15_000.0] {
            assert!(gain_db_at(&mut eq, freq).abs() < 0.01, "freq {freq}");
        }
    }

    #[test]
    fn peak_band_boosts_at_center() {
        let mut eq = ParametricEq::new(SR);
        eq.set_band(PEAK_2, BandParams::new(1500.0, 4.0, 6.0));
        eq.snap();
        assert!((gain_db_at(&mut eq, 1500.0) - 6.0).abs() < 0.3);
        assert!(gain_db_at(&mut eq, 100.0).abs() < 0.5);
        assert!(gain_db_at(&mut eq, 15_000.0).abs() < 0.5);
    }

    #[test]
    fn shelves_and_peak_combine() {
        let mut eq = ParametricEq::new(SR);
        eq.set_band(LOW_SHELF, BandParams::new(150.0, 0.707, 6.0));
        eq.set_band(PEAK_1, BandParams::new(1000.0, 4.0, -6.0));
        eq.set_band(HIGH_SHELF, BandParams::new(8000.0, 0.707, -6.0));
        eq.snap();
        assert!((gain_db_at(&mut eq, 30.0) - 6.0).abs() < 1.0);
        assert!((gain_db_at(&mut eq, 1000.0) + 6.0).abs() < 1.0);
        assert!((gain_db_at(&mut eq, 20_000.0) + 6.0).abs() < 1.0);
    }

    #[test]
    fn bypassed_band_does_nothing() {
        let mut eq = ParametricEq::new(SR);
        eq.set_band(PEAK_2, BandParams::new(1500.0, 4.0, 6.0));
        eq.set_enabled(PEAK_2, false);
        eq.snap();
        assert!(!eq.enabled(PEAK_2));
        assert!(gain_db_at(&mut eq, 1500.0).abs() < 0.01);
        eq.set_enabled(PEAK_2, true);
        let _ = gain_db_at(&mut eq, 1500.0);
        assert!((gain_db_at(&mut eq, 1500.0) - 6.0).abs() < 0.3);
    }

    #[test]
    fn invalid_band_index_is_ignored() {
        let mut eq = ParametricEq::new(SR);
        eq.set_band(99, BandParams::new(1000.0, 1.0, 6.0));
        eq.set_enabled(99, false);
        assert!(!eq.enabled(99));
        assert!(eq.band(99).is_none());
        assert!(gain_db_at(&mut eq, 1000.0).abs() < 0.01);
    }

    #[test]
    fn extreme_params_stay_finite() {
        let bad = [0.0, -1.0, 1e9, f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        let noise = sine(997.0, 2400);
        for &v in &bad {
            let mut eq = ParametricEq::new(SR);
            for b in 0..NUM_BANDS {
                eq.set_band(b, BandParams::new(v, v, 1e6));
            }
            let mut l = noise.clone();
            let mut r = noise.clone();
            eq.process(&mut l, &mut r);
            assert!(
                l.iter()
                    .chain(r.iter())
                    .all(|x| x.is_finite() && x.abs() < 1e6),
                "param {v}"
            );
        }
    }

    #[test]
    fn nan_input_gives_finite_output() {
        let mut eq = ParametricEq::new(SR);
        eq.set_band(PEAK_1, BandParams::new(1000.0, 1.0, 6.0));
        let mut l = [0.5, f32::NAN, f32::INFINITY, 0.1];
        let mut r = l;
        eq.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    }

    #[test]
    fn reset_clears_state() {
        let mut eq = ParametricEq::new(SR);
        eq.set_band(PEAK_2, BandParams::new(200.0, 10.0, 12.0));
        eq.snap();
        let mut l = sine(200.0, 2000);
        let mut r = l.clone();
        eq.process(&mut l, &mut r);
        assert!(rms(&l) > 0.5);
        eq.reset();
        let mut l = [0.0; 256];
        let mut r = [0.0; 256];
        eq.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    fn sample_rate_change_keeps_response() {
        let mut eq = ParametricEq::new(44_100.0);
        eq.set_band(PEAK_2, BandParams::new(1500.0, 4.0, 6.0));
        eq.set_sample_rate(SR);
        eq.snap();
        assert!((gain_db_at(&mut eq, 1500.0) - 6.0).abs() < 0.3);
    }

    #[test]
    fn unequal_lengths_do_not_panic() {
        let mut eq = ParametricEq::new(SR);
        let mut l = [0.1; 8];
        let mut r = [0.1; 3];
        eq.process(&mut l, &mut r);
        eq.process(&mut [], &mut r);
    }

    /// Spruenge der Frequenz oder des Pegels duerfen auch bei steilen, lauten Baendern nicht durch
    /// alles dazwischen zwitschern.
    #[test]
    fn big_changes_do_not_chirp() {
        let loud = |band: usize, freq: f32, gain: f32| {
            let mut eq = ParametricEq::new(SR);
            eq.set_band(band, BandParams::new(freq, 4.0, gain));
            eq
        };
        for hz in [41.3, 223.7] {
            for band in 0..NUM_BANDS {
                let freq = turn_click(
                    || loud(band, 20.0, 14.0),
                    |eq, t| eq.set_band(band, BandParams::new(20.0 * 1_000f32.powf(t), 4.0, 14.0)),
                    hz,
                );
                assert!(freq < 1.0, "{hz} Hz, Band {band}, Frequenz: {freq}");
                let gain = turn_click(
                    || loud(band, 100.0, -36.0),
                    |eq, t| eq.set_band(band, BandParams::new(100.0, 4.0, 72.0 * t - 36.0)),
                    hz,
                );
                assert!(gain < 1.0, "{hz} Hz, Band {band}, Pegel: {gain}");
            }
        }
    }

    #[test]
    fn switching_a_band_before_loud_ones_does_not_click() {
        // Die Baender dahinter heben genau das an, was ein Knick beim Schalten anregt.
        let make = || {
            let mut eq = ParametricEq::new(SR);
            for band in 0..NUM_BANDS {
                eq.set_band(band, BandParams::new(2_520.0, 4.0, 14.4));
            }
            eq
        };
        for band in 0..NUM_BANDS {
            let click = turn_click(make, |eq, t| eq.set_enabled(band, t >= 0.5), 41.3);
            assert!(click < 1.0, "Band {band}: {click}");
        }
    }

    #[test]
    fn a_big_change_ends_on_the_last_value() {
        let last = BandParams::new(200.0, 2.0, 9.0);
        let mut eq = ParametricEq::new(SR);
        eq.process(&mut [0.0; 64], &mut [0.0; 64]);
        for freq in [5_000.0, 60.0, 12_000.0] {
            eq.set_band(PEAK_1, BandParams::new(freq, 2.0, -9.0));
            eq.process(&mut [0.0; 64], &mut [0.0; 64]);
        }
        eq.set_band(PEAK_1, last);
        eq.process(&mut [0.0; 9_600], &mut [0.0; 9_600]);
        let mut fresh = ParametricEq::new(SR);
        fresh.set_band(PEAK_1, last);
        let (a, b) = (gain_db_at(&mut eq, 200.0), gain_db_at(&mut fresh, 200.0));
        assert!((a - b).abs() < 1e-3, "{a} {b}");
    }

    /// Groesster Pegel, waehrend sich ein Band von `from` nach `to` bewegt, im Verhaeltnis zum
    /// groessten Pegel davor, danach und im Eingang.
    fn burst(hz: f32, change: impl Fn(&mut ParametricEq, bool)) -> f32 {
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        let mut eq = ParametricEq::new(SR);
        change(&mut eq, false);
        let input: Vec<f32> = sine(hz, 96_000).iter().map(|x| x * 0.3).collect();
        let out = run_with_change(&mut eq, &input, 48_017, |eq| change(eq, true));
        let steady = peak(&out[38_400..48_000])
            .max(peak(&out[86_400..]))
            .max(0.3);
        peak(&out[48_000..86_400]) / steady
    }

    /// Tiefe Baender mit viel Anhebung schwingen lange ein. Das darf in der Blende nicht lauter
    /// sein als der Klang davor oder danach.
    #[test]
    fn low_loud_bands_do_not_burst() {
        for band in 0..NUM_BANDS {
            for freq in [20.0, 45.0, 100.0] {
                for gain in [24.0, 36.0, -36.0] {
                    for hz in [41.3, 223.7, 1_003.0, 5_001.0] {
                        let to = BandParams::new(freq, 0.7, gain);
                        let flat = BandParams::new(freq, 0.7, 0.0);
                        let turned =
                            burst(hz, |eq, on| eq.set_band(band, if on { to } else { flat }));
                        assert!(
                            turned < 1.15,
                            "Band {band}, {freq} Hz, {gain} dB, Ton {hz}: gedreht {turned}"
                        );
                        let switched = burst(hz, |eq, on| {
                            eq.set_band(band, to);
                            eq.set_enabled(band, on);
                        });
                        assert!(
                            switched < 1.15,
                            "Band {band}, {freq} Hz, {gain} dB, Ton {hz}: geschaltet {switched}"
                        );
                    }
                }
            }
        }
    }

    /// Ein Band, das aus war, kommt nur mit seinen neuen Werten wieder, auch wenn es mitten in
    /// einer Blende ausging.
    #[test]
    fn a_band_changed_while_off_comes_back_without_its_old_filter() {
        for (fade, late) in [(false, false), (true, false), (false, true)] {
            let mut eq = ParametricEq::new(SR);
            eq.set_band(PEAK_2, BandParams::new(1_000.0, 1.0, 24.0));
            let input: Vec<f32> = sine(1_000.0, 48_000).iter().map(|x| x * 0.1).collect();
            let mut out = input.clone();
            for (n, l) in out.chunks_mut(480).enumerate() {
                match n {
                    // Die Blende zu den letzten Werten laeuft noch, wenn das Band schon aus ist.
                    30 => eq.set_enabled(PEAK_2, false),
                    31 if fade => eq.set_band(PEAK_2, BandParams::new(1_000.0, 1.0, 12.0)),
                    40 if !late => eq.set_band(PEAK_2, BandParams::new(1_000.0, 1.0, 0.0)),
                    50 => {
                        // Aendern und Einschalten vor demselben Block.
                        eq.set_band(PEAK_2, BandParams::new(1_000.0, 1.0, 0.0));
                        eq.set_enabled(PEAK_2, true);
                    }
                    _ => {}
                }
                let mut r = l.to_vec();
                eq.process(l, &mut r);
            }
            let off = out[40 * 480..].iter().zip(&input[40 * 480..]);
            let off = off.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off < 1e-3, "in der Blende {fade}, spaet {late}: {off}");
        }
    }

    /// Ausschalten wartet nicht, bis ein neues Filter eingeschwungen ist.
    #[test]
    fn switching_off_does_not_wait_for_a_new_filter() {
        let mut eq = ParametricEq::new(SR);
        eq.set_band(LOW_SHELF, BandParams::new(20.0, 0.7, 12.0));
        let input: Vec<f32> = sine(100.0, 4_800).iter().map(|x| x * 0.1).collect();
        let mut out = input.clone();
        let mut right = input.clone();
        eq.process(&mut out[..960], &mut right[..960]);
        eq.set_band(LOW_SHELF, BandParams::new(20.0, 0.7, -12.0));
        eq.process(&mut out[960..1_920], &mut right[960..1_920]);
        eq.set_enabled(LOW_SHELF, false);
        eq.process(&mut out[1_920..], &mut right[1_920..]);
        assert_eq!(out[2_900..], input[2_900..]);
    }
}
