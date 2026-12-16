//! Feste Maße des Fensterrahmens in logischen Pixeln.

/// Höhe der oberen Leiste (später Transportleiste).
pub const TOP_BAR_HEIGHT: f32 = 48.0;

/// Breite der linken Seitenleiste.
pub const SIDEBAR_WIDTH: f32 = 240.0;

/// Höhe der unteren Statusleiste.
pub const STATUS_BAR_HEIGHT: f32 = 24.0;

#[cfg(test)]
mod tests {
    use super::*;

    /// Startbreite des Fensters, nur für den Test.
    const START_WIDTH: f32 = 1280.0;

    #[test]
    fn constants_are_positive() {
        const {
            assert!(TOP_BAR_HEIGHT > 0.0);
            assert!(SIDEBAR_WIDTH > 0.0);
            assert!(STATUS_BAR_HEIGHT > 0.0);
        }
    }

    #[test]
    fn sidebar_is_narrower_than_half_of_start_width() {
        const {
            assert!(SIDEBAR_WIDTH < START_WIDTH / 2.0);
        }
    }
}
