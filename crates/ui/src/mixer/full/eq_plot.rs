//! EQ Kurve im Inspektor des Vollbild Mixers, ohne gpui.
//!
//! Der Frequenzgang kommt aus [`crate::eq_curve`] (RBJ Biquads wie `dsp::biquad` der Engine).
//! [`EqPlot`] hält die Kurve in einem Puffer fester Größe und rechnet sie nur neu, wenn sich die
//! Bandeinstellungen geändert haben. Beim Zeichnen wird nichts gerechnet und nichts angelegt.

use crate::eq_curve::{BandKind, BandSetting, CURVE_MAX_HZ, CURVE_MIN_HZ, response_db};
use crate::fx_params::{EQ_BANDS, FxKind};

/// Stützpunkte der Kurve.
pub const PLOT_POINTS: usize = 96;
/// Pegel am oberen und unteren Rand in dB (plus und minus), wie im Entwurf.
pub const PLOT_DB: f32 = 12.0;
/// Beschriftete Frequenzen unter der Kurve.
pub const FREQ_TICKS: [(f32, &str); 10] = [
    (20.0, "20"),
    (50.0, "50"),
    (100.0, "100"),
    (200.0, "200"),
    (500.0, "500"),
    (1000.0, "1k"),
    (2000.0, "2k"),
    (5000.0, "5k"),
    (10_000.0, "10k"),
    (20_000.0, "20k"),
];
/// Beschriftete Pegel links der Kurve.
pub const DB_TICKS: [(f32, &str); 5] = [
    (12.0, "+12"),
    (6.0, "+6"),
    (0.0, "0"),
    (-6.0, "-6"),
    (-12.0, "-12"),
];

/// Die Bänder aus den 20 EQ Werten (Reihenfolge der Engine), ohne Allokation. Fehlende Werte
/// gelten als Standard.
pub fn bands_from_values(values: &[f32]) -> [BandSetting; EQ_BANDS] {
    let value = |i: usize| {
        values
            .get(i)
            .copied()
            .or_else(|| FxKind::Eq.param(i).map(|p| p.default_value()))
            .unwrap_or(0.0)
    };
    std::array::from_fn(|band| BandSetting {
        kind: BandKind::of_band(band),
        freq: value(band * 3),
        q: value(band * 3 + 1),
        gain_db: value(band * 3 + 2),
        enabled: value(EQ_BANDS * 3 + band) >= 0.5,
    })
}

/// Frequenz des Stützpunkts `i`, logarithmisch von 20 Hz bis 20 kHz.
pub fn plot_freq(i: usize) -> f32 {
    let ratio = (CURVE_MAX_HZ / CURVE_MIN_HZ).ln();
    CURVE_MIN_HZ * (ratio * i as f32 / (PLOT_POINTS - 1) as f32).exp()
}

/// Lage der Frequenz `hz` von links, 0 bis 1.
pub fn x_frac(hz: f32) -> f32 {
    if !hz.is_finite() || hz <= CURVE_MIN_HZ {
        return 0.0;
    }
    ((hz / CURVE_MIN_HZ).ln() / (CURVE_MAX_HZ / CURVE_MIN_HZ).ln()).min(1.0)
}

/// Lage des Pegels `db` von oben, 0 bis 1, geklemmt auf [`PLOT_DB`].
pub fn y_frac(db: f32) -> f32 {
    let db = if db.is_nan() { 0.0 } else { db };
    0.5 - db.clamp(-PLOT_DB, PLOT_DB) / (2.0 * PLOT_DB)
}

/// Die zwischengespeicherte Kurve eines EQ.
#[derive(Clone, Debug, PartialEq)]
pub struct EqPlot {
    /// Bänder, aus denen die Punkte stammen, `None` vor der ersten Rechnung.
    bands: Option<[BandSetting; EQ_BANDS]>,
    /// (Frequenz in Hz, Pegel in dB) je Stützpunkt.
    points: [(f32, f32); PLOT_POINTS],
    /// Je Band (Frequenz, Pegel der ganzen Kurve dort), `None` für ein abgeschaltetes Band.
    markers: [Option<(f32, f32)>; EQ_BANDS],
}

impl Default for EqPlot {
    fn default() -> Self {
        Self {
            bands: None,
            points: [(CURVE_MIN_HZ, 0.0); PLOT_POINTS],
            markers: [None; EQ_BANDS],
        }
    }
}

impl EqPlot {
    /// Übernimmt die EQ Werte. Rechnet nur, wenn sich die Bänder geändert haben, und liefert
    /// dann `true`.
    pub fn update(&mut self, values: &[f32]) -> bool {
        let bands = bands_from_values(values);
        if self.bands == Some(bands) {
            return false;
        }
        for (i, point) in self.points.iter_mut().enumerate() {
            let hz = plot_freq(i);
            *point = (hz, response_db(&bands, hz));
        }
        for (marker, band) in self.markers.iter_mut().zip(&bands) {
            *marker = band
                .enabled
                .then(|| (band.freq, response_db(&bands, band.freq)));
        }
        self.bands = Some(bands);
        true
    }

    /// Die Stützpunkte.
    pub fn points(&self) -> &[(f32, f32); PLOT_POINTS] {
        &self.points
    }

    /// Die Punkte der Bänder auf der Kurve.
    pub fn markers(&self) -> &[Option<(f32, f32)>; EQ_BANDS] {
        &self.markers
    }

    /// Pegel der ganzen Kurve bei `hz` in dB, 0 vor der ersten Rechnung.
    pub fn db_at(&self, hz: f32) -> f32 {
        self.bands.as_ref().map_or(0.0, |b| response_db(b, hz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EQ Werte: alle Bänder auf Standard (0 dB), dann `edit` angewendet.
    fn values(edit: impl FnOnce(&mut Vec<f32>)) -> Vec<f32> {
        let mut v = crate::fx_values::defaults(FxKind::Eq);
        edit(&mut v);
        v
    }

    #[test]
    fn flat_eq_is_a_zero_line_from_20_hz_to_20_khz() {
        let mut plot = EqPlot::default();
        assert!(plot.update(&values(|_| {})));
        let points = plot.points();
        assert!((points[0].0 - 20.0).abs() < 1e-3);
        assert!((points[PLOT_POINTS - 1].0 - 20_000.0).abs() < 0.5);
        assert!(points.windows(2).all(|w| w[1].0 > w[0].0));
        assert!(points.iter().all(|p| p.1.abs() < 1e-3), "{points:?}");
    }

    #[test]
    fn peak_band_matches_the_rbj_reference() {
        // Peak 2: 1 kHz, Q 1, +6 dB. Referenz aus dem Audio EQ Cookbook bei 48 kHz.
        let mut plot = EqPlot::default();
        plot.update(&values(|v| {
            v[6] = 1000.0;
            v[7] = 1.0;
            v[8] = 6.0;
        }));
        assert!((plot.db_at(1000.0) - 6.0).abs() < 0.01);
        assert!((plot.db_at(2000.0) - 1.866).abs() < 0.01);
        assert!((plot.db_at(500.0) - 1.879).abs() < 0.01);
        let marker = plot.markers()[2].expect("Band an");
        assert!((marker.0 - 1000.0).abs() < 1e-3 && (marker.1 - 6.0).abs() < 0.01);
    }

    #[test]
    fn low_shelf_matches_the_rbj_reference() {
        // Low Shelf: 100 Hz, Q 0,707, +12 dB.
        let mut plot = EqPlot::default();
        plot.update(&values(|v| {
            v[0] = 100.0;
            v[1] = std::f32::consts::FRAC_1_SQRT_2;
            v[2] = 12.0;
        }));
        assert!((plot.points()[0].1 - 11.974).abs() < 0.01);
        assert!((plot.db_at(100.0) - 6.0).abs() < 0.01);
        assert!(plot.db_at(1000.0).abs() < 0.01);
    }

    #[test]
    fn points_match_the_effect_window_curve() {
        let v = values(|v| {
            v[2] = -4.0;
            v[11] = 5.0;
            v[14] = 3.0;
        });
        let mut plot = EqPlot::default();
        plot.update(&v);
        let reference = crate::eq_curve::curve(&crate::fx_values::eq_settings(&v), PLOT_POINTS);
        for (a, b) in plot.points().iter().zip(&reference) {
            assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 1e-3);
        }
    }

    #[test]
    fn unchanged_bands_are_not_recomputed_and_disabled_bands_have_no_marker() {
        let mut plot = EqPlot::default();
        let mut v = values(|v| v[8] = 6.0);
        assert!(plot.update(&v));
        assert!(!plot.update(&v), "gleiche Werte rechnen nicht neu");
        v[EQ_BANDS * 3 + 2] = 0.0;
        assert!(plot.update(&v));
        assert_eq!(plot.markers()[2], None);
        assert!(plot.points().iter().all(|p| p.1.abs() < 1e-3));
    }

    #[test]
    fn plot_coordinates_span_the_range() {
        assert!(x_frac(20.0).abs() < 1e-6);
        assert!((x_frac(20_000.0) - 1.0).abs() < 1e-6);
        assert!((x_frac(632.455_5) - 0.5).abs() < 1e-3);
        assert!(y_frac(PLOT_DB).abs() < 1e-6);
        assert!((y_frac(0.0) - 0.5).abs() < 1e-6);
        assert!((y_frac(-40.0) - 1.0).abs() < 1e-6, "geklemmt");
        assert!((plot_freq(0) - 20.0).abs() < 1e-3);
    }
}
