//! Pegelanzeige ohne gpui: Umrechnung nach Dezibel, Peak Hold mit Abfall, Balkenhöhe.

use rustdaw_protocol::Event;

/// Untergrenze der Anzeige in Dezibel. Alles darunter gilt als Stille.
pub const FLOOR_DB: f32 = -60.0;
/// Standard Abfallrate des gehaltenen Peaks in Dezibel pro Sekunde.
pub const FALL_DB_PER_S: f32 = 20.0;

/// Rechnet eine lineare Amplitude in Dezibel um, nach unten auf [`FLOOR_DB`] begrenzt.
/// 1.0 ergibt 0 dB. Null, negative und nicht endliche Werte ergeben [`FLOOR_DB`].
pub fn linear_to_db(_linear: f32) -> f32 {
    todo!()
}

/// Bildet Dezibel auf die Balkenhöhe 0 bis 1 ab: [`FLOOR_DB`] ist 0, 0 dB ist 1, linear in dB.
pub fn db_to_fraction(_db: f32) -> f32 {
    todo!()
}

/// Gehaltene Pegel beider Kanäle. Ein neuer Peak setzt den Wert sofort hoch, danach fällt er
/// mit konstanter Rate in dB pro Sekunde bis [`FLOOR_DB`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeterState {
    left_db: f32,
    right_db: f32,
    fall_db_per_s: f32,
}

impl Default for MeterState {
    fn default() -> Self {
        todo!()
    }
}

impl MeterState {
    /// Zustand in Stille mit der Standard Abfallrate [`FALL_DB_PER_S`].
    pub fn new() -> Self {
        todo!()
    }

    /// Wie [`MeterState::new`], aber mit eigener Abfallrate in dB pro Sekunde.
    pub fn with_fall_rate(_db_per_s: f32) -> Self {
        todo!()
    }

    /// Lässt die gehaltenen Werte um `dt` Sekunden fallen. Negative und nicht endliche
    /// Zeiten ändern nichts. Die Zeit kommt von außen, damit der Zustand testbar bleibt.
    pub fn tick(&mut self, _dt: f32) {
        todo!()
    }

    /// Übernimmt lineare Peaks, ein Wert wirkt nur, wenn er über dem gehaltenen liegt.
    pub fn push_peaks(&mut self, _peak_l: f32, _peak_r: f32) {
        todo!()
    }

    /// Übernimmt [`Event::Level`] für [`MeterTarget::Master`], alles andere ändert nichts.
    pub fn apply(&mut self, _event: Event) {
        todo!()
    }

    /// Gehaltener Pegel links in dB.
    pub fn left_db(&self) -> f32 {
        todo!()
    }

    /// Gehaltener Pegel rechts in dB.
    pub fn right_db(&self) -> f32 {
        todo!()
    }

    /// Balkenhöhe links, 0 bis 1.
    pub fn left_bar(&self) -> f32 {
        todo!()
    }

    /// Balkenhöhe rechts, 0 bis 1.
    pub fn right_bar(&self) -> f32 {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::TrackId;
    use rustdaw_protocol::{Level, MeterTarget};

    fn level(peak_l: f32, peak_r: f32) -> Level {
        Level {
            peak_l,
            peak_r,
            rms_l: 0.0,
            rms_r: 0.0,
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn unity_is_0_db_and_half_is_about_minus_6() {
        assert!(close(linear_to_db(1.0), 0.0));
        assert!(close(linear_to_db(0.5), -6.0206));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn zero_and_tiny_values_give_the_floor() {
        assert_eq!(linear_to_db(0.0), FLOOR_DB);
        assert_eq!(linear_to_db(1e-9), FLOOR_DB);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn garbage_input_never_gives_nan() {
        for x in [-1.0, -0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let db = linear_to_db(x);
            assert!(!db.is_nan(), "{x}");
            assert_eq!(db, FLOOR_DB, "{x}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn fraction_maps_floor_to_0_and_0_db_to_1() {
        assert_eq!(db_to_fraction(FLOOR_DB), 0.0);
        assert_eq!(db_to_fraction(0.0), 1.0);
        assert!(close(db_to_fraction(-30.0), 0.5));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn fraction_stays_in_0_to_1() {
        for db in [-1000.0, -60.1, 0.1, 12.0, 1000.0, f32::NAN] {
            let f = db_to_fraction(db);
            assert!((0.0..=1.0).contains(&f), "{db} -> {f}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn new_state_is_silent() {
        let m = MeterState::new();
        assert_eq!(m.left_db(), FLOOR_DB);
        assert_eq!(m.right_db(), FLOOR_DB);
        assert_eq!(m.left_bar(), 0.0);
        assert_eq!(m.right_bar(), 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn peak_rises_at_once() {
        let mut m = MeterState::new();
        m.push_peaks(1.0, 0.5);
        assert!(close(m.left_db(), 0.0));
        assert!(close(m.right_db(), -6.0206));
        assert_eq!(m.left_bar(), 1.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn held_peak_falls_with_the_set_rate() {
        let mut m = MeterState::with_fall_rate(20.0);
        m.push_peaks(1.0, 1.0);
        m.tick(0.5);
        assert!(close(m.left_db(), -10.0));
        m.tick(1.0);
        assert!(close(m.left_db(), -30.0));
        assert!(close(m.left_bar(), 0.5));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn faster_rate_falls_faster() {
        let mut m = MeterState::with_fall_rate(40.0);
        m.push_peaks(1.0, 1.0);
        m.tick(0.5);
        assert!(close(m.right_db(), -20.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn fall_stops_at_the_floor() {
        let mut m = MeterState::new();
        m.push_peaks(1.0, 1.0);
        m.tick(1000.0);
        assert_eq!(m.left_db(), FLOOR_DB);
        assert_eq!(m.left_bar(), 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn lower_peak_does_not_pull_the_held_value_down() {
        let mut m = MeterState::new();
        m.push_peaks(1.0, 1.0);
        m.tick(0.5);
        m.push_peaks(0.1, 0.1); // -20 dB, gehalten sind -10 dB
        assert!(close(m.left_db(), -10.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bad_time_steps_change_nothing() {
        let mut m = MeterState::new();
        m.push_peaks(1.0, 1.0);
        let before = m;
        for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            m.tick(dt);
            assert_eq!(m, before, "{dt}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn level_event_for_master_updates_both_channels() {
        let mut m = MeterState::new();
        m.apply(Event::Level {
            target: MeterTarget::Master,
            level: level(1.0, 0.1),
        });
        assert!(close(m.left_db(), 0.0));
        assert!(close(m.right_db(), -20.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn track_levels_and_other_events_are_ignored() {
        let mut m = MeterState::new();
        m.apply(Event::Level {
            target: MeterTarget::Track(TrackId(0)),
            level: level(1.0, 1.0),
        });
        m.apply(Event::Playhead { step: 3 });
        assert_eq!(m, MeterState::new());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bars_stay_in_0_to_1_for_extreme_levels() {
        let mut m = MeterState::new();
        m.push_peaks(1000.0, f32::NAN);
        for bar in [m.left_bar(), m.right_bar()] {
            assert!((0.0..=1.0).contains(&bar), "{bar}");
        }
    }
}
