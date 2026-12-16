//! Feste Maße des Fensterrahmens in logischen Pixeln.

/// Höhe der oberen Leiste (später Transportleiste).
pub const TOP_BAR_HEIGHT: f32 = 48.0;

/// Breite der linken Seitenleiste.
pub const SIDEBAR_WIDTH: f32 = 240.0;

/// Höhe der unteren Statusleiste.
pub const STATUS_BAR_HEIGHT: f32 = 24.0;

/// Breite der Griffzone zwischen einem Dock und dem Hauptbereich.
pub const DOCK_HANDLE_SIZE: f32 = 4.0;

/// Kleinste Größe eines sichtbaren Docks (Breite links und rechts, Höhe unten).
pub const DOCK_MIN_SIZE: f32 = 160.0;

/// Größter Anteil der Fensterbreite bzw. -höhe, den ein einzelnes Dock einnehmen darf.
pub const DOCK_MAX_FRACTION: f32 = 0.45;

/// Mindestbreite des Hauptbereichs.
pub const MAIN_MIN_WIDTH: f32 = 320.0;

/// Mindesthöhe des Hauptbereichs.
pub const MAIN_MIN_HEIGHT: f32 = 200.0;

/// Standardbreite des rechten Docks.
pub const RIGHT_DOCK_WIDTH: f32 = 280.0;

/// Standardhöhe des unteren Docks. Reicht für Fader und Meter eines Mixer Kanalzugs, die
/// Insert Zeilen darüber erreicht man per Scrollen.
pub const BOTTOM_DOCK_HEIGHT: f32 = 320.0;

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
