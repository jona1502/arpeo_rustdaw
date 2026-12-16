//! Kleine Pegelanzeige mit zwei senkrechten Balken.

/// Füllhöhe eines Balkens der Gesamthöhe `height` bei Anteil `frac` (0 bis 1). Werte außerhalb
/// werden geklemmt, nicht endliche Werte und negative Höhen ergeben 0.
pub fn fill_height(frac: f32, height: f32) -> f32 {
    let _ = (frac, height);
    -1.0
}

/// Farbstufe eines Balkens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Normaler Bereich.
    Ok,
    /// Nahe der Übersteuerung.
    Warn,
    /// Übersteuert.
    Clip,
}

/// Farbstufe zum Anteil: ab [`WARN_FRAC`] Warnung, ab 1,0 Übersteuerung, sonst normal.
pub fn level_of(frac: f32) -> Level {
    let _ = frac;
    Level::Clip
}

/// Ab diesem Anteil färbt sich der Balken als Warnung.
pub const WARN_FRAC: f32 = 0.9;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn fill_height_scales_and_clamps() {
        assert_eq!(fill_height(0.5, 70.0), 35.0);
        assert_eq!(fill_height(0.0, 70.0), 0.0);
        assert_eq!(fill_height(1.0, 70.0), 70.0);
        assert_eq!(fill_height(1.7, 70.0), 70.0);
        assert_eq!(fill_height(-0.3, 70.0), 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn fill_height_rejects_bad_input() {
        assert_eq!(fill_height(f32::NAN, 70.0), 0.0);
        assert_eq!(fill_height(0.5, -1.0), 0.0);
        assert_eq!(fill_height(0.5, f32::NAN), 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn level_stages() {
        assert_eq!(level_of(0.0), Level::Ok);
        assert_eq!(level_of(0.54), Level::Ok);
        assert_eq!(level_of(WARN_FRAC), Level::Warn);
        assert_eq!(level_of(0.99), Level::Warn);
        assert_eq!(level_of(1.0), Level::Clip);
        assert_eq!(level_of(f32::NAN), Level::Ok);
    }
}
