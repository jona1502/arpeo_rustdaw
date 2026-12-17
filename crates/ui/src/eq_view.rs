//! Rechnung zur interaktiven EQ Kurve mit Spektrum, ohne gpui (ADR 0050).
//!
//! Die Achsen: waagerecht die Frequenz logarithmisch von [`CURVE_MIN_HZ`] bis [`CURVE_MAX_HZ`],
//! senkrecht der EQ Gain von `+DB_VIEW` oben bis `-DB_VIEW` unten. Das Spektrum liegt mit eigener
//! Pegelachse ([`SPEC_MIN_DB`] bis [`SPEC_MAX_DB`] dBFS) hinter der Kurve. Hier stehen die
//! Umrechnungen zwischen Pixeln und Werten, das Greifen der Knoten, die Abbildung der FFT Bins
//! auf Spalten und die Glaettung der Anzeige. [`crate::popup::eq_plot`] zeichnet nur.

use crate::eq_curve::{BandSetting, CURVE_MAX_HZ, CURVE_MIN_HZ};
use crate::fx_params::{Control, FxKind};
use crate::widgets::knob::KnobSpec;

/// Gain am oberen und unteren Rand der Kurve in dB (plus und minus).
pub const DB_VIEW: f32 = 24.0;
/// Pegel am unteren Rand der Spektrumanzeige in dBFS.
pub const SPEC_MIN_DB: f32 = -100.0;
/// Pegel am oberen Rand der Spektrumanzeige in dBFS.
pub const SPEC_MAX_DB: f32 = -10.0;
/// Greifradius eines Knotens in Pixeln.
pub const NODE_HIT_RADIUS: f32 = 12.0;
/// Beschriftete Frequenzen.
pub const FREQ_GRID: [(f32, &str); 8] = [
    (50.0, "50"),
    (100.0, "100"),
    (200.0, "200"),
    (500.0, "500"),
    (1000.0, "1k"),
    (2000.0, "2k"),
    (5000.0, "5k"),
    (10_000.0, "10k"),
];
/// Beschriftete Gain Linien in dB.
pub const GAIN_GRID: [(f32, &str); 7] = [
    (18.0, "+18"),
    (12.0, "+12"),
    (6.0, "+6"),
    (0.0, "0"),
    (-6.0, "-6"),
    (-12.0, "-12"),
    (-18.0, "-18"),
];
/// Beschriftete Spektrumpegel in dBFS (rechter Rand).
pub const SPEC_GRID: [(f32, &str); 4] = [
    (-20.0, "-20"),
    (-40.0, "-40"),
    (-60.0, "-60"),
    (-80.0, "-80"),
];

/// Zeitkonstante der Spektrumglaettung beim Ansteigen in Sekunden.
pub const ATTACK_S: f32 = 0.04;
/// Zeitkonstante beim Abfallen in Sekunden: nach etwa 1,2 s sind 90 Prozent des Wegs gefallen.
pub const RELEASE_S: f32 = 0.5;
/// Haltezeit der Spitzenlinie in Sekunden.
pub const PEAK_HOLD_S: f32 = 1.5;
/// Fallgeschwindigkeit der Spitzenlinie nach der Haltezeit in dB je Sekunde.
pub const PEAK_FALL_DB_S: f32 = 20.0;

/// Schritt des Mausrads fuer Q: Faktor je Rastschritt.
const WHEEL_Q_FACTOR: f32 = 1.12;
/// Q Faktor je Pixel beim Ziehen mit Alt (natuerlicher Logarithmus).
const DRAG_Q_PER_PIXEL: f32 = 0.02;
const MIN_Q: f32 = 0.1;
const MAX_Q: f32 = 20.0;

fn finite_or(x: f32, default: f32) -> f32 {
    if x.is_finite() { x } else { default }
}

/// Lage der Frequenz `hz` von links in Pixeln bei der Breite `w`, geklemmt auf `0..=w`.
pub fn x_of_freq(hz: f32, w: f32) -> f32 {
    if !hz.is_finite() || hz <= CURVE_MIN_HZ {
        return 0.0;
    }
    if hz >= CURVE_MAX_HZ {
        return w;
    }
    w * (hz / CURVE_MIN_HZ).ln() / (CURVE_MAX_HZ / CURVE_MIN_HZ).ln()
}

/// Die Frequenz an der Stelle `x` (Pixel von links), geklemmt auf den Bereich der Kurve.
pub fn freq_of_x(x: f32, w: f32) -> f32 {
    if w <= 0.0 {
        return CURVE_MIN_HZ;
    }
    let frac = (finite_or(x, 0.0) / w).clamp(0.0, 1.0);
    CURVE_MIN_HZ * ((CURVE_MAX_HZ / CURVE_MIN_HZ).ln() * frac).exp()
}

/// Lage des Gains `db` von oben in Pixeln bei der Hoehe `h`, geklemmt auf `+-DB_VIEW`.
pub fn y_of_gain(db: f32, h: f32) -> f32 {
    h * (0.5 - finite_or(db, 0.0).clamp(-DB_VIEW, DB_VIEW) / (2.0 * DB_VIEW))
}

/// Der Gain an der Stelle `y` (Pixel von oben), geklemmt auf `+-DB_VIEW`.
pub fn gain_of_y(y: f32, h: f32) -> f32 {
    if h <= 0.0 {
        return 0.0;
    }
    ((0.5 - finite_or(y, h / 2.0) / h) * 2.0 * DB_VIEW).clamp(-DB_VIEW, DB_VIEW)
}

/// Lage des Spektrumpegels `db` von oben in Pixeln, geklemmt, nicht endlich liegt unten.
pub fn y_of_spec(db: f32, h: f32) -> f32 {
    let db = finite_or(db, SPEC_MIN_DB).clamp(SPEC_MIN_DB, SPEC_MAX_DB);
    h * (SPEC_MAX_DB - db) / (SPEC_MAX_DB - SPEC_MIN_DB)
}

/// Frequenz und Gain, die ein Knoten an einer Stelle der Flaeche bedeutet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeEdit {
    /// Frequenz in Hz.
    pub freq: f32,
    /// Gain in dB.
    pub gain_db: f32,
}

/// Wert des Knotens an der Stelle (`x`, `y`) einer Flaeche der Groesse `w` mal `h`. Die Werte
/// liegen immer im Bereich der Regler.
pub fn node_to_params(x: f32, y: f32, w: f32, h: f32) -> NodeEdit {
    NodeEdit {
        freq: freq_of_x(x, w),
        gain_db: gain_of_y(y, h),
    }
}

/// Neues Q nach `notches` Rastschritten des Mausrads (nach oben positiv: schmaler).
pub fn q_after_wheel(q: f32, notches: f32) -> f32 {
    let q = finite_or(q, 1.0);
    (q * WHEEL_Q_FACTOR.powf(finite_or(notches, 0.0))).clamp(MIN_Q, MAX_Q)
}

/// Neues Q, wenn man mit Alt um `dy` Pixel zieht (nach oben negativ: schmaler).
pub fn q_after_drag(q: f32, dy: f32) -> f32 {
    let q = finite_or(q, 1.0);
    (q * (-finite_or(dy, 0.0) * DRAG_Q_PER_PIXEL).exp()).clamp(MIN_Q, MAX_Q)
}

/// Ort des Knotens eines Bandes in Pixeln.
pub fn node_pos(band: &BandSetting, w: f32, h: f32) -> (f32, f32) {
    (x_of_freq(band.freq, w), y_of_gain(band.gain_db, h))
}

/// Das Band, dessen Knoten der Maus `pos` am naechsten liegt, wenn er im Greifradius liegt.
/// Abgeschaltete Baender bleiben greifbar.
pub fn hit_node(bands: &[BandSetting], pos: (f32, f32), w: f32, h: f32) -> Option<usize> {
    bands
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (x, y) = node_pos(b, w, h);
            (i, (x - pos.0).hypot(y - pos.1))
        })
        .filter(|&(_, d)| d <= NODE_HIT_RADIUS)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Die Reglerspezifikation des EQ Feldes (0 Frequenz, 1 Guete, 2 Gain).
fn eq_spec(field: usize) -> Option<KnobSpec> {
    match FxKind::Eq.param(field)?.control {
        Control::Knob(spec) => Some(spec),
        _ => None,
    }
}

/// Text fuer den Hinweis an einem Knoten: "Peak 2  1,5 kHz  +3,0 dB  Q 1,00".
pub fn tooltip(name: &str, band: &BandSetting) -> String {
    let part =
        |field: usize, value: f32| eq_spec(field).map_or_else(String::new, |s| s.format(value));
    let mut text = format!(
        "{name}  {}  {}  Q {}",
        part(0, band.freq),
        part(2, band.gain_db),
        part(1, band.q)
    );
    if !band.enabled {
        text.push_str("  (aus)");
    }
    text
}

/// Bildet die Pegel der FFT Bins (linear in Hz, 0 Hz bis Nyquist) auf `out.len()` Spalten ab, die
/// logarithmisch von [`CURVE_MIN_HZ`] bis [`CURVE_MAX_HZ`] laufen. Eine Spalte, die mehrere Bins
/// deckt, nimmt deren Maximum, eine schmalere interpoliert zwischen den Nachbarbins, damit unten
/// keine Treppen entstehen. Ergebnis in `SPEC_MIN_DB..=0`.
pub fn bins_to_columns(bins: &[f32], sample_rate: f32, out: &mut [f32]) {
    out.fill(SPEC_MIN_DB);
    if bins.len() < 2 || !sample_rate.is_finite() || sample_rate <= 0.0 || out.is_empty() {
        return;
    }
    let level = |i: usize| {
        let v = bins.get(i).copied().unwrap_or(SPEC_MIN_DB);
        if v.is_finite() {
            v.clamp(SPEC_MIN_DB, 0.0)
        } else {
            SPEC_MIN_DB
        }
    };
    let last = bins.len() - 1;
    // Die FFT Groesse ist doppelt so gross wie die Zahl der Bins ohne den letzten.
    let per_hz = (2 * last) as f32 / sample_rate;
    let n = out.len() as f32;
    let span = (CURVE_MAX_HZ / CURVE_MIN_HZ).ln();
    let bin_at = |frac: f32| CURVE_MIN_HZ * (span * frac).exp() * per_hz;
    for (c, dst) in out.iter_mut().enumerate() {
        let lo = bin_at(c as f32 / n).min(last as f32);
        let hi = bin_at((c + 1) as f32 / n).min(last as f32);
        *dst = if hi - lo >= 1.0 {
            (lo.floor() as usize..=(hi.ceil() as usize).min(last))
                .map(level)
                .fold(SPEC_MIN_DB, f32::max)
        } else {
            let centre = 0.5 * (lo + hi);
            let i = centre.floor() as usize;
            let t = centre - i as f32;
            level(i) * (1.0 - t) + level((i + 1).min(last)) * t
        };
    }
}

/// Glaettet das Spektrum der Anzeige: schnell nach oben, langsam nach unten, dazu eine
/// Spitzenlinie, die haelt und dann faellt. Die Zeitkonstanten gelten in Sekunden und sind
/// unabhaengig von der Bildrate.
#[derive(Clone, Debug)]
pub struct SpectrumSmoother {
    levels: Vec<f32>,
    peaks: Vec<f32>,
    hold: Vec<f32>,
}

impl SpectrumSmoother {
    /// Ein Glaetter fuer `columns` Spalten, alles steht auf dem Boden.
    pub fn new(columns: usize) -> Self {
        Self {
            levels: vec![SPEC_MIN_DB; columns],
            peaks: vec![SPEC_MIN_DB; columns],
            hold: vec![0.0; columns],
        }
    }

    /// Die geglaetteten Pegel je Spalte in dBFS.
    pub fn levels(&self) -> &[f32] {
        &self.levels
    }

    /// Die Spitzenlinie je Spalte in dBFS.
    pub fn peaks(&self) -> &[f32] {
        &self.peaks
    }

    /// Alles zurueck auf den Boden.
    pub fn reset(&mut self) {
        self.levels.fill(SPEC_MIN_DB);
        self.peaks.fill(SPEC_MIN_DB);
        self.hold.fill(0.0);
    }

    /// Ob alle Pegel und Spitzen unten angekommen sind (dann gibt es nichts zu zeichnen).
    pub fn at_floor(&self) -> bool {
        self.levels
            .iter()
            .chain(&self.peaks)
            .all(|&v| v <= SPEC_MIN_DB + 0.05)
    }

    /// Ein Schritt von `dt` Sekunden zu den Zielpegeln `target`. Ein Ziel mit anderer Laenge,
    /// ein nicht endliches `dt` oder eines unter 0 aendert nichts, nicht endliche Ziele zaehlen
    /// als Boden.
    pub fn update(&mut self, target: &[f32], dt: f32) {
        if target.len() != self.levels.len() || !dt.is_finite() || dt < 0.0 {
            return;
        }
        let up = 1.0 - (-dt / ATTACK_S).exp();
        let down = 1.0 - (-dt / RELEASE_S).exp();
        for (((level, peak), hold), &t) in self
            .levels
            .iter_mut()
            .zip(&mut self.peaks)
            .zip(&mut self.hold)
            .zip(target)
        {
            let t = finite_or(t, SPEC_MIN_DB).clamp(SPEC_MIN_DB, 0.0);
            *level += (t - *level) * if t > *level { up } else { down };
            if *level >= *peak {
                *peak = *level;
                *hold = PEAK_HOLD_S;
            } else if *hold > 0.0 {
                *hold -= dt;
            } else {
                *peak = (*peak - PEAK_FALL_DB_S * dt).max(*level).max(SPEC_MIN_DB);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eq_curve::{BandKind, BandSetting};

    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    fn band(kind: BandKind, freq: f32, q: f32, gain_db: f32, enabled: bool) -> BandSetting {
        BandSetting {
            kind,
            freq,
            q,
            gain_db,
            enabled,
        }
    }

    #[test]
    fn frequency_axis_is_logarithmic_from_20_hz_to_20_khz() {
        let w = 640.0;
        assert!(near(x_of_freq(20.0, w), 0.0, 1e-3));
        assert!(near(x_of_freq(20_000.0, w), w, 1e-2));
        // Eine Dekade ist ein Drittel der Breite.
        assert!(near(x_of_freq(200.0, w), w / 3.0, 1e-2));
        assert!(near(x_of_freq(2000.0, w), 2.0 * w / 3.0, 1e-2));
        // Ausserhalb und kaputt wird geklemmt.
        assert_eq!(x_of_freq(1.0, w), 0.0);
        assert_eq!(x_of_freq(100_000.0, w), w);
        assert_eq!(x_of_freq(f32::NAN, w), 0.0);
    }

    #[test]
    fn frequency_and_pixel_map_both_ways() {
        let w = 640.0;
        for hz in [20.0, 33.0, 100.0, 440.0, 1000.0, 7500.0, 20_000.0] {
            let back = freq_of_x(x_of_freq(hz, w), w);
            assert!(near(back, hz, hz * 1e-3), "{hz} {back}");
        }
        for x in [0.0, 1.0, 100.0, 320.0, 639.0, 640.0] {
            assert!(near(x_of_freq(freq_of_x(x, w), w), x, 1e-2), "{x}");
        }
        assert!(near(freq_of_x(-50.0, w), 20.0, 1e-3));
        assert!(near(freq_of_x(9999.0, w), 20_000.0, 1.0));
    }

    #[test]
    fn gain_axis_has_zero_in_the_middle_and_plus_at_the_top() {
        let h = 300.0;
        assert!(near(y_of_gain(0.0, h), 150.0, 1e-3));
        assert!(near(y_of_gain(DB_VIEW, h), 0.0, 1e-3));
        assert!(near(y_of_gain(-DB_VIEW, h), h, 1e-3));
        assert!(near(y_of_gain(100.0, h), 0.0, 1e-3), "geklemmt");
        for db in [-24.0, -7.5, 0.0, 3.0, 24.0] {
            assert!(near(gain_of_y(y_of_gain(db, h), h), db, 1e-3));
        }
        assert!(near(gain_of_y(-40.0, h), DB_VIEW, 1e-3));
        assert!(near(gain_of_y(900.0, h), -DB_VIEW, 1e-3));
    }

    #[test]
    fn spectrum_axis_runs_from_floor_at_the_bottom_to_top_at_the_top() {
        let h = 300.0;
        assert!(near(y_of_spec(SPEC_MAX_DB, h), 0.0, 1e-3));
        assert!(near(y_of_spec(SPEC_MIN_DB, h), h, 1e-3));
        assert!(near(y_of_spec(-1000.0, h), h, 1e-3));
        assert!(near(y_of_spec(f32::NAN, h), h, 1e-3));
    }

    #[test]
    fn dragging_a_node_gives_frequency_and_gain_clamped_to_the_view() {
        let (w, h) = (640.0, 300.0);
        let e = node_to_params(x_of_freq(1000.0, w), y_of_gain(6.0, h), w, h);
        assert!(near(e.freq, 1000.0, 1.0));
        assert!(near(e.gain_db, 6.0, 1e-2));
        let far = node_to_params(-100.0, -100.0, w, h);
        assert!(near(far.freq, 20.0, 1e-3));
        assert!(near(far.gain_db, DB_VIEW, 1e-3));
        let far = node_to_params(5000.0, 5000.0, w, h);
        assert!(near(far.freq, 20_000.0, 1.0));
        assert!(near(far.gain_db, -DB_VIEW, 1e-3));
        let bad = node_to_params(f32::NAN, f32::NAN, w, h);
        assert!(bad.freq.is_finite() && bad.gain_db.is_finite());
    }

    #[test]
    fn q_follows_the_wheel_and_the_alt_drag_in_the_knob_range() {
        assert!(q_after_wheel(1.0, 1.0) > 1.0);
        assert!(q_after_wheel(1.0, -1.0) < 1.0);
        assert!(near(q_after_wheel(1.0, 0.0), 1.0, 1e-6));
        assert!(near(q_after_wheel(19.9, 5.0), 20.0, 1e-4));
        assert!(near(q_after_wheel(0.11, -9.0), 0.1, 1e-4));
        assert_eq!(q_after_wheel(1.0, f32::NAN), 1.0);
        // Nach oben ziehen macht schmaler, nach unten breiter.
        assert!(q_after_drag(1.0, -30.0) > 1.0);
        assert!(q_after_drag(1.0, 30.0) < 1.0);
        assert!(near(q_after_drag(1.0, 0.0), 1.0, 1e-6));
        assert!(near(q_after_drag(1.0, -10_000.0), 20.0, 1e-4));
        assert!(near(q_after_drag(1.0, 10_000.0), 0.1, 1e-4));
    }

    #[test]
    fn hit_test_takes_the_nearest_node_within_the_radius() {
        let (w, h) = (640.0, 300.0);
        let bands = [
            band(BandKind::LowShelf, 100.0, 0.7, 0.0, true),
            band(BandKind::Peak, 1000.0, 1.0, 6.0, true),
            band(BandKind::Peak, 1100.0, 1.0, 6.0, false),
            band(BandKind::HighShelf, 8000.0, 0.7, -3.0, true),
        ];
        let at = |i: usize| (x_of_freq(bands[i].freq, w), y_of_gain(bands[i].gain_db, h));
        let (x, y) = at(1);
        assert_eq!(hit_node(&bands, (x, y), w, h), Some(1));
        assert_eq!(hit_node(&bands, (x + 3.0, y - 3.0), w, h), Some(1));
        // Ein abgeschaltetes Band bleibt greifbar, damit man es wieder einschalten kann.
        let (x, y) = at(2);
        assert_eq!(hit_node(&bands, (x + 1.0, y), w, h), Some(2));
        let (x, y) = at(3);
        assert_eq!(hit_node(&bands, (x, y), w, h), Some(3));
        assert_eq!(hit_node(&bands, (x, y + NODE_HIT_RADIUS * 2.0), w, h), None);
        assert_eq!(hit_node(&[], (10.0, 10.0), w, h), None);
    }

    #[test]
    fn bins_map_to_log_columns_with_the_peak_in_the_right_one() {
        let sr = 48_000.0;
        let mut bins = vec![-100.0f32; 2049];
        // Bin 96 liegt bei 1125 Hz.
        bins[96] = -20.0;
        let mut cols = vec![0.0f32; 512];
        bins_to_columns(&bins, sr, &mut cols);
        let (at, max) = cols
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!(near(*max, -20.0, 1e-3));
        let want = (x_of_freq(1125.0, 512.0)).floor() as usize;
        assert!(at.abs_diff(want) <= 1, "{at} {want}");
    }

    #[test]
    fn low_columns_narrower_than_a_bin_interpolate_instead_of_gapping() {
        let sr = 48_000.0;
        // Rampe ueber die Bins: unten gibt es mehr Spalten als Bins.
        let bins: Vec<f32> = (0..2049).map(|i| -100.0 + i as f32 * 0.01).collect();
        let mut cols = vec![0.0f32; 1024];
        bins_to_columns(&bins, sr, &mut cols);
        assert!(cols.iter().all(|v| v.is_finite()));
        // Monoton steigend, keine Spruenge nach unten.
        for w in cols.windows(2) {
            assert!(w[1] >= w[0] - 1e-3, "{w:?}");
        }
        assert!(cols[0] >= -100.0 && *cols.last().unwrap() <= -79.0);
    }

    #[test]
    fn bad_bins_give_the_floor() {
        let mut cols = vec![1.0f32; 16];
        bins_to_columns(&[], 48_000.0, &mut cols);
        assert!(cols.iter().all(|&v| v == SPEC_MIN_DB));
        bins_to_columns(&[f32::NAN; 2049], 48_000.0, &mut cols);
        assert!(cols.iter().all(|&v| v == SPEC_MIN_DB));
        bins_to_columns(&[-10.0; 2049], f32::NAN, &mut cols);
        assert!(cols.iter().all(|&v| v == SPEC_MIN_DB));
    }

    #[test]
    fn smoothing_attacks_fast_and_releases_slowly() {
        let mut s = SpectrumSmoother::new(1);
        let up = [-20.0];
        s.update(&up, 0.1);
        let gap = -20.0 - SPEC_MIN_DB;
        assert!(s.levels()[0] > SPEC_MIN_DB + 0.9 * gap, "{}", s.levels()[0]);
        for _ in 0..30 {
            s.update(&up, 0.1);
        }
        assert!(near(s.levels()[0], -20.0, 0.1));
        // Loslassen: nach 0,1 s noch fast oben, nach 2 s fast unten.
        let down = [SPEC_MIN_DB];
        s.update(&down, 0.1);
        assert!(s.levels()[0] > -20.0 - 0.25 * gap);
        for _ in 0..19 {
            s.update(&down, 0.1);
        }
        assert!(
            s.levels()[0] < SPEC_MIN_DB + 0.05 * gap,
            "{}",
            s.levels()[0]
        );
    }

    #[test]
    fn smoothing_is_frame_rate_independent() {
        let mut a = SpectrumSmoother::new(1);
        let mut b = SpectrumSmoother::new(1);
        for _ in 0..10 {
            a.update(&[-30.0], 0.1);
        }
        for _ in 0..100 {
            b.update(&[-30.0], 0.01);
        }
        assert!(near(a.levels()[0], b.levels()[0], 0.01));
    }

    #[test]
    fn smoothing_ignores_bad_input() {
        let mut s = SpectrumSmoother::new(2);
        s.update(&[f32::NAN, -30.0], 0.1);
        assert!(s.levels().iter().all(|v| v.is_finite()));
        s.update(&[-30.0, -30.0], f32::NAN);
        s.update(&[-30.0, -30.0], -1.0);
        assert!(s.levels().iter().all(|v| v.is_finite()));
        // Eine andere Laenge aendert nichts und stuerzt nicht.
        s.update(&[-30.0], 0.1);
    }

    #[test]
    fn peak_hold_stays_then_falls_and_never_drops_below_the_level() {
        let mut s = SpectrumSmoother::new(1);
        for _ in 0..20 {
            s.update(&[-20.0], 0.05);
        }
        let top = s.peaks()[0];
        assert!(near(top, s.levels()[0], 1.0) || top >= s.levels()[0]);
        // Stille: waehrend der Haltezeit bleibt die Spitze, danach faellt sie.
        let hold_steps = (PEAK_HOLD_S / 0.05) as usize - 4;
        for _ in 0..hold_steps {
            s.update(&[SPEC_MIN_DB], 0.05);
        }
        assert!(near(s.peaks()[0], top, 1e-3), "gehalten");
        for _ in 0..200 {
            s.update(&[SPEC_MIN_DB], 0.05);
        }
        assert!(s.peaks()[0] < top - 20.0, "gefallen");
        assert!(s.peaks()[0] >= s.levels()[0]);
    }

    #[test]
    fn reset_drops_everything_to_the_floor() {
        let mut s = SpectrumSmoother::new(3);
        s.update(&[-10.0, -10.0, -10.0], 0.5);
        s.reset();
        assert!(s.levels().iter().all(|&v| v == SPEC_MIN_DB));
        assert!(s.peaks().iter().all(|&v| v == SPEC_MIN_DB));
    }

    #[test]
    fn tooltip_shows_frequency_gain_and_q() {
        let b = band(BandKind::Peak, 1500.0, 1.0, 3.0, true);
        let t = tooltip("Peak 2", &b);
        assert_eq!(t, "Peak 2  1,5 kHz  +3,0 dB  Q 1,00");
        let b = band(BandKind::LowShelf, 100.0, 0.707, -6.5, true);
        assert_eq!(
            tooltip("Low Shelf", &b),
            "Low Shelf  100 Hz  -6,5 dB  Q 0,71"
        );
        let off = band(BandKind::Peak, 1500.0, 1.0, 0.0, false);
        assert!(tooltip("Peak 1", &off).ends_with("(aus)"));
    }
}
