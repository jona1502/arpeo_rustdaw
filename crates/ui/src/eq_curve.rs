//! Frequenzgang des EQ aus den Bandeinstellungen, für die Kurve im EQ Fenster.
//!
//! Reine Rechnung ohne gpui. Die Bänder sind RBJ Biquads (Audio EQ Cookbook) wie in der
//! Engine (`dsp::biquad`): Low Shelf, drei Peaks, High Shelf. Der Frequenzgang ist der Betrag
//! von H(e^jw) bei einer festen Abtastrate, die Pegel der Bänder addieren sich in dB.

/// Abtastrate, bei der die Kurve gerechnet wird. Unterhalb von 10 kHz ist sie davon fast
/// unabhängig, nahe der Nyquist Frequenz weicht sie von der Engine bei anderer Rate ab.
pub const CURVE_RATE: f32 = 48_000.0;
/// Kleinste Frequenz der Kurve in Hz.
pub const CURVE_MIN_HZ: f32 = 20.0;
/// Größte Frequenz der Kurve in Hz.
pub const CURVE_MAX_HZ: f32 = 20_000.0;

/// Art eines EQ Bandes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandKind {
    /// Tiefen Shelf.
    LowShelf,
    /// Glocke.
    Peak,
    /// Höhen Shelf.
    HighShelf,
}

impl BandKind {
    /// Die Art des Bandes 0 bis 4: Low Shelf, drei Peaks, High Shelf.
    pub fn of_band(_band: usize) -> Self {
        todo!()
    }
}

/// Einstellung eines Bandes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandSetting {
    /// Art des Bandes.
    pub kind: BandKind,
    /// Frequenz in Hz.
    pub freq: f32,
    /// Güte.
    pub q: f32,
    /// Gain in dB.
    pub gain_db: f32,
    /// Ob das Band wirkt.
    pub enabled: bool,
}

/// Pegel eines einzelnen Bandes bei `freq_hz` in dB. Ein abgeschaltetes Band und nicht
/// endliche Eingaben ergeben 0 dB.
pub fn band_response_db(_band: &BandSetting, _freq_hz: f32) -> f32 {
    todo!()
}

/// Pegel aller Bänder zusammen bei `freq_hz` in dB.
pub fn response_db(_bands: &[BandSetting], _freq_hz: f32) -> f32 {
    todo!()
}

/// `count` Punkte der Kurve, logarithmisch verteilt von [`CURVE_MIN_HZ`] bis [`CURVE_MAX_HZ`],
/// als (Frequenz in Hz, Pegel in dB). Bei weniger als 2 Punkten wird 2 genommen.
pub fn curve(_bands: &[BandSetting], _count: usize) -> Vec<(f32, f32)> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(kind: BandKind, freq: f32, q: f32, gain_db: f32) -> BandSetting {
        BandSetting {
            kind,
            freq,
            q,
            gain_db,
            enabled: true,
        }
    }

    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bands_zero_to_four_are_shelf_peaks_shelf() {
        assert_eq!(BandKind::of_band(0), BandKind::LowShelf);
        assert_eq!(BandKind::of_band(1), BandKind::Peak);
        assert_eq!(BandKind::of_band(3), BandKind::Peak);
        assert_eq!(BandKind::of_band(4), BandKind::HighShelf);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn flat_settings_give_zero_db_everywhere() {
        let bands = [
            band(BandKind::LowShelf, 100.0, 0.707, 0.0),
            band(BandKind::Peak, 1500.0, 1.0, 0.0),
            band(BandKind::HighShelf, 8000.0, 0.707, 0.0),
        ];
        for f in [20.0, 100.0, 1000.0, 8000.0, 20_000.0] {
            assert!(near(response_db(&bands, f), 0.0, 1e-3), "{f}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn peak_has_its_gain_at_the_centre_and_none_far_away() {
        let b = band(BandKind::Peak, 1000.0, 1.0, 6.0);
        assert!(near(band_response_db(&b, 1000.0), 6.0, 0.05));
        assert!(near(band_response_db(&b, 20.0), 0.0, 0.2));
        assert!(near(band_response_db(&b, 20_000.0), 0.0, 0.5));
        let cut = band(BandKind::Peak, 1000.0, 1.0, -9.0);
        assert!(near(band_response_db(&cut, 1000.0), -9.0, 0.05));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn higher_q_makes_the_peak_narrower() {
        let wide = band(BandKind::Peak, 1000.0, 0.5, 6.0);
        let narrow = band(BandKind::Peak, 1000.0, 5.0, 6.0);
        assert!(band_response_db(&wide, 2000.0) > band_response_db(&narrow, 2000.0) + 1.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn shelves_reach_their_gain_at_the_far_end_and_half_at_the_corner() {
        let low = band(BandKind::LowShelf, 200.0, 0.707, 6.0);
        assert!(near(band_response_db(&low, 20.0), 6.0, 0.2));
        assert!(near(band_response_db(&low, 200.0), 3.0, 0.2));
        assert!(near(band_response_db(&low, 10_000.0), 0.0, 0.2));
        let high = band(BandKind::HighShelf, 4000.0, 0.707, -6.0);
        assert!(near(band_response_db(&high, 20_000.0), -6.0, 0.6));
        assert!(near(band_response_db(&high, 4000.0), -3.0, 0.2));
        assert!(near(band_response_db(&high, 100.0), 0.0, 0.2));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn disabled_band_and_bad_input_are_neutral() {
        let mut b = band(BandKind::Peak, 1000.0, 1.0, 12.0);
        b.enabled = false;
        assert_eq!(band_response_db(&b, 1000.0), 0.0);
        b.enabled = true;
        assert_eq!(band_response_db(&b, f32::NAN), 0.0);
        assert_eq!(band_response_db(&b, -5.0), 0.0);
        let nan = band(BandKind::Peak, f32::NAN, f32::NAN, f32::NAN);
        assert!(band_response_db(&nan, 1000.0).is_finite());
        // Werte außerhalb des Bereichs werden wie in der Engine geklemmt.
        let wild = band(BandKind::Peak, 1000.0, 1.0, 500.0);
        assert!(near(band_response_db(&wild, 1000.0), 36.0, 0.1));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bands_add_up_in_db() {
        let a = band(BandKind::Peak, 1000.0, 1.0, 6.0);
        let b = band(BandKind::Peak, 1000.0, 1.0, -2.0);
        assert!(near(response_db(&[a, b], 1000.0), 4.0, 0.1));
        assert_eq!(response_db(&[], 1000.0), 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn curve_is_log_spaced_from_20_hz_to_20_khz() {
        let c = curve(&[band(BandKind::Peak, 1000.0, 1.0, 6.0)], 100);
        assert_eq!(c.len(), 100);
        assert!(near(c[0].0, CURVE_MIN_HZ, 1e-3));
        assert!(near(c[99].0, CURVE_MAX_HZ, 1.0));
        let r1 = c[1].0 / c[0].0;
        let r2 = c[99].0 / c[98].0;
        assert!(near(r1, r2, 1e-3));
        let top = c.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        assert!(near(top, 6.0, 0.3));
        assert_eq!(curve(&[], 0).len(), 2);
    }
}
