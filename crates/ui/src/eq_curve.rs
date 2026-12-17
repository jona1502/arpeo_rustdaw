//! Frequenzgang des EQ aus den Bandeinstellungen, für die Kurve im EQ Fenster.
//!
//! Reine Rechnung ohne gpui. Die Bänder sind RBJ Biquads (Audio EQ Cookbook) wie in der
//! Engine (`dsp::biquad`): Low Shelf, drei Peaks, High Shelf. Der Frequenzgang ist der Betrag
//! von H(e^jw) bei einer festen Abtastrate, die Pegel der Bänder addieren sich in dB.

use std::f64::consts::TAU;

/// Grenzen wie in `dsp::biquad`: kleinste Frequenz in Hz, Güte und Gain in dB.
const MIN_FREQ: f64 = 10.0;
const MIN_Q: f64 = 0.1;
const MAX_Q: f64 = 20.0;
const MAX_GAIN_DB: f64 = 36.0;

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
    pub fn of_band(band: usize) -> Self {
        match band {
            0 => Self::LowShelf,
            4 => Self::HighShelf,
            _ => Self::Peak,
        }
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
pub fn band_response_db(band: &BandSetting, freq_hz: f32) -> f32 {
    band_response_db_at(band, freq_hz, CURVE_RATE)
}

/// Wie [`band_response_db`] bei der Abtastrate `sample_rate` der Engine. Eine ungueltige Rate
/// (nicht endlich oder unter 1 kHz) gilt als [`CURVE_RATE`], wie in `dsp::biquad`.
pub fn band_response_db_at(band: &BandSetting, freq_hz: f32, sample_rate: f32) -> f32 {
    if !band.enabled || !freq_hz.is_finite() || freq_hz <= 0.0 {
        return 0.0;
    }
    let sr = if sample_rate.is_finite() && sample_rate >= 1000.0 {
        f64::from(sample_rate)
    } else {
        f64::from(CURVE_RATE)
    };
    // Nicht endliche Einstellungen wirken neutral, der Rest wird wie in der Engine geklemmt.
    let freq = finite_or(band.freq, 1000.0).clamp(MIN_FREQ, sr * 0.45);
    let q = finite_or(band.q, 1.0).clamp(MIN_Q, MAX_Q);
    let gain_db = finite_or(band.gain_db, 0.0).clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
    let w0 = TAU * freq / sr;
    let (sin, cos) = w0.sin_cos();
    let alpha = sin / (2.0 * q);
    let a = 10.0f64.powf(gain_db / 40.0);
    let (b0, b1, b2, a0, a1, a2) = match band.kind {
        BandKind::Peak => (
            1.0 + alpha * a,
            -2.0 * cos,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos,
            1.0 - alpha / a,
        ),
        BandKind::LowShelf => {
            let beta = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) - (a - 1.0) * cos + beta),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                a * ((a + 1.0) - (a - 1.0) * cos - beta),
                (a + 1.0) + (a - 1.0) * cos + beta,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                (a + 1.0) + (a - 1.0) * cos - beta,
            )
        }
        BandKind::HighShelf => {
            let beta = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) + (a - 1.0) * cos + beta),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                a * ((a + 1.0) + (a - 1.0) * cos - beta),
                (a + 1.0) - (a - 1.0) * cos + beta,
                2.0 * ((a - 1.0) - (a + 1.0) * cos),
                (a + 1.0) - (a - 1.0) * cos - beta,
            )
        }
    };
    let w = TAU * f64::from(freq_hz) / sr;
    let db = 10.0 * (power(b0, b1, b2, w) / power(a0, a1, a2, w)).log10();
    if db.is_finite() { db as f32 } else { 0.0 }
}

/// Ersetzt nicht endliche Werte durch `default`.
fn finite_or(x: f32, default: f64) -> f64 {
    if x.is_finite() { f64::from(x) } else { default }
}

/// |c0 + c1 e^-jw + c2 e^-2jw|^2.
fn power(c0: f64, c1: f64, c2: f64, w: f64) -> f64 {
    let re = c0 + c1 * w.cos() + c2 * (2.0 * w).cos();
    let im = -(c1 * w.sin() + c2 * (2.0 * w).sin());
    re * re + im * im
}

/// Pegel aller Bänder zusammen bei `freq_hz` in dB.
pub fn response_db(bands: &[BandSetting], freq_hz: f32) -> f32 {
    response_db_at(bands, freq_hz, CURVE_RATE)
}

/// Pegel aller Bänder zusammen bei `freq_hz` und der Abtastrate `sample_rate` in dB.
pub fn response_db_at(bands: &[BandSetting], freq_hz: f32, sample_rate: f32) -> f32 {
    bands
        .iter()
        .map(|b| band_response_db_at(b, freq_hz, sample_rate))
        .sum()
}

/// `count` Punkte der Kurve, logarithmisch verteilt von [`CURVE_MIN_HZ`] bis [`CURVE_MAX_HZ`],
/// als (Frequenz in Hz, Pegel in dB). Bei weniger als 2 Punkten wird 2 genommen.
pub fn curve(bands: &[BandSetting], count: usize) -> Vec<(f32, f32)> {
    let count = count.max(2);
    let ratio = (CURVE_MAX_HZ / CURVE_MIN_HZ).ln();
    (0..count)
        .map(|i| {
            let freq = CURVE_MIN_HZ * (ratio * i as f32 / (count - 1) as f32).exp();
            (freq, response_db(bands, freq))
        })
        .collect()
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
    fn bands_zero_to_four_are_shelf_peaks_shelf() {
        assert_eq!(BandKind::of_band(0), BandKind::LowShelf);
        assert_eq!(BandKind::of_band(1), BandKind::Peak);
        assert_eq!(BandKind::of_band(3), BandKind::Peak);
        assert_eq!(BandKind::of_band(4), BandKind::HighShelf);
    }

    #[test]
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
    fn peak_has_its_gain_at_the_centre_and_none_far_away() {
        let b = band(BandKind::Peak, 1000.0, 1.0, 6.0);
        assert!(near(band_response_db(&b, 1000.0), 6.0, 0.05));
        assert!(near(band_response_db(&b, 20.0), 0.0, 0.2));
        assert!(near(band_response_db(&b, 20_000.0), 0.0, 0.5));
        let cut = band(BandKind::Peak, 1000.0, 1.0, -9.0);
        assert!(near(band_response_db(&cut, 1000.0), -9.0, 0.05));
    }

    #[test]
    fn higher_q_makes_the_peak_narrower() {
        let wide = band(BandKind::Peak, 1000.0, 0.5, 6.0);
        let narrow = band(BandKind::Peak, 1000.0, 5.0, 6.0);
        assert!(band_response_db(&wide, 2000.0) > band_response_db(&narrow, 2000.0) + 1.0);
    }

    #[test]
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
    fn the_response_follows_the_sample_rate_near_nyquist() {
        let high = band(BandKind::HighShelf, 8000.0, 0.707, 9.0);
        let at = |sr: f32| band_response_db_at(&high, 18_000.0, sr);
        assert!(near(at(48_000.0), band_response_db(&high, 18_000.0), 1e-4));
        // Bei 44,1 kHz liegt dieselbe Frequenz naeher an Nyquist, das Shelf ist dort anders.
        assert!((at(44_100.0) - at(96_000.0)).abs() > 0.05);
        assert!(at(f32::NAN).is_finite());
        assert!(at(0.0).is_finite());
        let peak = band(BandKind::Peak, 1000.0, 1.0, 6.0);
        assert!(near(
            band_response_db_at(&peak, 1000.0, 96_000.0),
            6.0,
            0.05
        ));
        assert!(near(
            response_db_at(&[peak, peak], 1000.0, 44_100.0),
            12.0,
            0.1
        ));
    }

    #[test]
    fn bands_add_up_in_db() {
        let a = band(BandKind::Peak, 1000.0, 1.0, 6.0);
        let b = band(BandKind::Peak, 1000.0, 1.0, -2.0);
        assert!(near(response_db(&[a, b], 1000.0), 4.0, 0.1));
        assert_eq!(response_db(&[], 1000.0), 0.0);
    }

    #[test]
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
