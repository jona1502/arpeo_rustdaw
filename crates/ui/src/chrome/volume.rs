//! Master Lautstärke: Zuordnung von Pegel in dB zu Position auf dem Regler, Text, Farbverlauf
//! und Mausrad Schritte. Reine Funktionen ohne gpui.
//!
//! Der Regler reicht von stumm (ganz links, minus unendlich) bis +6 dB. 0 dB liegt bei 75
//! Prozent der Bahn. Links davon ist die Skala linear in dB von [`MIN_DB`] bis 0, rechts davon
//! linear in dB bis [`MAX_DB`].

use crate::theme::{Color, Theme};

/// Kleinster Pegel, den der Regler einstellt, bevor er auf stumm springt.
pub const MIN_DB: f32 = -60.0;
/// Größter Pegel des Reglers.
pub const MAX_DB: f32 = 6.0;
/// Position von 0 dB auf der Bahn, 0 bis 1.
pub const UNITY_POS: f32 = 0.75;
/// Schritt des Mausrads in dB.
pub const WHEEL_STEP_DB: f32 = 0.5;
/// Größte lineare Verstärkung (+6 dB gerundet nach oben), Wert für `SetParam`.
pub const MAX_GAIN: f32 = 2.0;
/// Unter dieser Position (1 Prozent der Bahn) gilt der Regler als ganz links, also stumm.
const SILENCE_POS: f32 = 0.01;
/// Innerhalb dieses Abstands zu 0 dB rastet das Ziehen auf 0 dB ein.
const SNAP_ZERO_DB: f32 = 0.25;
/// Position der Bahn, bis zu der der Verlauf rein grün ist (etwa -12 dB).
pub const GREEN_END: f32 = 0.55;
/// Position, ab der der Verlauf rein gelb ist.
pub const YELLOW_START: f32 = 0.65;
/// Position, ab der der Verlauf rein rot ist (kurz über 0 dB).
pub const RED_START: f32 = 0.80;

/// Position auf der Bahn (0 bis 1) für einen Pegel in dB. Stumm und alles bis [`MIN_DB`] liegt
/// ganz links, mehr als [`MAX_DB`] ganz rechts, ein ungültiger Wert bei 0 dB.
pub fn db_to_pos(db: f32) -> f32 {
    let db = if db.is_nan() { 0.0 } else { db };
    if db <= MIN_DB {
        0.0
    } else if db <= 0.0 {
        UNITY_POS * (1.0 + db / -MIN_DB)
    } else {
        UNITY_POS + (1.0 - UNITY_POS) * (db.min(MAX_DB) / MAX_DB)
    }
}

/// Pegel in dB für eine Position auf der Bahn. Ganz links (unter 1 Prozent) ist stumm, also
/// minus unendlich. Positionen außerhalb von 0 bis 1 werden geklemmt.
pub fn pos_to_db(pos: f32) -> f32 {
    if pos.is_nan() {
        return 0.0;
    }
    let pos = pos.min(1.0);
    if pos < SILENCE_POS {
        f32::NEG_INFINITY
    } else if pos <= UNITY_POS {
        MIN_DB * (1.0 - pos / UNITY_POS)
    } else {
        (pos - UNITY_POS) / (1.0 - UNITY_POS) * MAX_DB
    }
}

/// Position (0 bis 1) für eine Mausposition `x`, wenn die Bahn bei `left` beginnt und `width`
/// breit ist. Außerhalb wird geklemmt, bei Breite 0 oder weniger ist es 0.
pub fn x_to_pos(x: f32, left: f32, width: f32) -> f32 {
    if width.is_nan() || width <= 0.0 || x.is_nan() {
        return 0.0;
    }
    ((x - left) / width).clamp(0.0, 1.0)
}

/// Mausposition `x` zu einer Position auf der Bahn, Umkehrung von [`x_to_pos`].
pub fn pos_to_x(pos: f32, left: f32, width: f32) -> f32 {
    left + pos.clamp(0.0, 1.0) * width
}

/// Rundet einen gezogenen Pegel auf 0,1 dB und rastet nahe 0 dB (innerhalb 0,25 dB) auf genau
/// 0 dB ein. Stumm bleibt stumm.
pub fn snap_db(db: f32) -> f32 {
    if !db.is_finite() {
        return if db.is_nan() {
            0.0
        } else {
            db.clamp(f32::NEG_INFINITY, MAX_DB)
        };
    }
    if db.abs() < SNAP_ZERO_DB {
        return 0.0;
    }
    (db * 10.0).round() / 10.0
}

/// Ein Schritt des Mausrads: `up` hebt um [`WHEEL_STEP_DB`], sonst senkt es. Unten geht es von
/// [`MIN_DB`] auf stumm, von stumm wieder auf [`MIN_DB`], oben hört es bei [`MAX_DB`] auf.
pub fn wheel_db(db: f32, up: bool) -> f32 {
    let db = if db.is_nan() { 0.0 } else { db };
    if up {
        if db < MIN_DB {
            MIN_DB
        } else {
            (db + WHEEL_STEP_DB).min(MAX_DB)
        }
    } else if db <= MIN_DB + WHEEL_STEP_DB {
        f32::NEG_INFINITY
    } else {
        (db - WHEEL_STEP_DB).min(MAX_DB)
    }
}

/// Text des Pegels: "-6.0 dB", "0.0 dB", "+3.5 dB" und "-inf dB" für stumm.
pub fn db_text(db: f32) -> String {
    let db = if db.is_nan() { 0.0 } else { db };
    if db <= MIN_DB {
        return "-inf dB".to_owned();
    }
    let tenths = (db.min(MAX_DB) * 10.0).round() / 10.0;
    if tenths == 0.0 {
        "0.0 dB".to_owned()
    } else if tenths > 0.0 {
        format!("+{tenths:.1} dB")
    } else {
        format!("{tenths:.1} dB")
    }
}

/// Lineare Verstärkung zum Pegel, 0.0 für stumm, höchstens [`MAX_GAIN`].
pub fn db_to_gain(db: f32) -> f32 {
    let db = if db.is_nan() { 0.0 } else { db };
    if db <= MIN_DB {
        0.0
    } else {
        10f32.powf(db.min(MAX_DB) / 20.0).min(MAX_GAIN)
    }
}

/// Pegel in dB zur linearen Verstärkung, minus unendlich bei 0 oder weniger.
pub fn gain_to_db(gain: f32) -> f32 {
    if gain.is_nan() || gain <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * gain.log10()
    }
}

/// Farbe des Verlaufs an einer Position der Bahn: grün bis etwa -12 dB, dann über Gelb bis
/// 0 dB, kurz darüber Übergang nach Rot.
pub fn color_at(pos: f32, theme: &Theme) -> Color {
    // Anteil von `b` im Übergang von `a` nach `b` in Prozent.
    let blend = |a: Color, b: Color, from: f32, to: f32| {
        let percent = ((pos - from) / (to - from) * 100.0)
            .round()
            .clamp(0.0, 100.0);
        a.mix(b, percent as u8)
    };
    if pos.is_nan() || pos <= GREEN_END {
        theme.meter_ok
    } else if pos < YELLOW_START {
        blend(theme.meter_ok, theme.meter_warn, GREEN_END, YELLOW_START)
    } else if pos <= UNITY_POS {
        theme.meter_warn
    } else if pos < RED_START {
        blend(theme.meter_warn, theme.meter_clip, UNITY_POS, RED_START)
    } else {
        theme.meter_clip
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn zero_db_is_at_75_percent() {
        assert!(close(db_to_pos(0.0), 0.75));
        assert!(close(pos_to_db(0.75), 0.0));
    }

    #[test]
    fn the_ends_of_the_scale() {
        assert_eq!(db_to_pos(f32::NEG_INFINITY), 0.0);
        assert_eq!(db_to_pos(MIN_DB), 0.0);
        assert_eq!(db_to_pos(MAX_DB), 1.0);
        assert_eq!(db_to_pos(40.0), 1.0);
        assert_eq!(pos_to_db(0.0), f32::NEG_INFINITY);
        assert_eq!(pos_to_db(0.005), f32::NEG_INFINITY);
        assert!(close(pos_to_db(1.0), MAX_DB));
    }

    #[test]
    fn db_and_position_round_trip() {
        for db in [-59.0, -40.0, -30.0, -12.0, -6.0, -0.5, 0.0, 0.5, 3.0, 6.0] {
            let back = pos_to_db(db_to_pos(db));
            assert!(close(back, db), "{db} -> {back}");
        }
    }

    #[test]
    fn position_is_monotonic() {
        let mut last = -1.0;
        for i in 0..=120 {
            let db = -60.0 + 0.55 * i as f32;
            let pos = db_to_pos(db);
            assert!(pos >= last, "{db}");
            last = pos;
        }
    }

    #[test]
    fn out_of_range_and_garbage_are_clamped() {
        assert_eq!(pos_to_db(-1.0), f32::NEG_INFINITY);
        assert!(close(pos_to_db(2.0), MAX_DB));
        assert!(close(db_to_pos(f32::NAN), 0.75));
        assert!(close(pos_to_db(f32::NAN), 0.0));
        assert_eq!(db_to_pos(f32::INFINITY), 1.0);
    }

    #[test]
    fn mouse_x_maps_to_the_track_and_back() {
        assert!(close(x_to_pos(100.0, 100.0, 140.0), 0.0));
        assert!(close(x_to_pos(240.0, 100.0, 140.0), 1.0));
        assert!(close(x_to_pos(170.0, 100.0, 140.0), 0.5));
        assert_eq!(x_to_pos(50.0, 100.0, 140.0), 0.0);
        assert_eq!(x_to_pos(500.0, 100.0, 140.0), 1.0);
        assert_eq!(x_to_pos(150.0, 100.0, 0.0), 0.0);
        assert_eq!(x_to_pos(150.0, 100.0, -5.0), 0.0);
        assert_eq!(x_to_pos(f32::NAN, 100.0, 140.0), 0.0);
        assert!(close(pos_to_x(0.5, 100.0, 140.0), 170.0));
        assert!(close(
            pos_to_x(x_to_pos(123.0, 100.0, 140.0), 100.0, 140.0),
            123.0
        ));
    }

    #[test]
    fn dragging_snaps_to_tenths_and_to_zero() {
        assert!(close(snap_db(-6.04), -6.0));
        assert!(close(snap_db(-6.06), -6.1));
        assert_eq!(snap_db(0.2), 0.0);
        assert_eq!(snap_db(-0.2), 0.0);
        assert!(close(snap_db(0.4), 0.4));
        assert_eq!(snap_db(f32::NEG_INFINITY), f32::NEG_INFINITY);
    }

    #[test]
    fn wheel_moves_by_half_a_db_and_clamps() {
        assert!(close(wheel_db(0.0, true), 0.5));
        assert!(close(wheel_db(0.0, false), -0.5));
        assert!(close(wheel_db(-6.0, true), -5.5));
        assert!(close(wheel_db(5.8, true), MAX_DB));
        assert!(close(wheel_db(MAX_DB, true), MAX_DB));
    }

    #[test]
    fn wheel_goes_to_silence_at_the_bottom_and_back() {
        assert_eq!(wheel_db(MIN_DB, false), f32::NEG_INFINITY);
        assert_eq!(wheel_db(MIN_DB + 0.2, false), f32::NEG_INFINITY);
        assert_eq!(wheel_db(f32::NEG_INFINITY, false), f32::NEG_INFINITY);
        assert!(close(wheel_db(f32::NEG_INFINITY, true), MIN_DB));
    }

    #[test]
    fn db_text_has_one_decimal_and_a_sign_above_zero() {
        assert_eq!(db_text(-6.0), "-6.0 dB");
        assert_eq!(db_text(0.0), "0.0 dB");
        assert_eq!(db_text(3.5), "+3.5 dB");
        assert_eq!(db_text(-12.04), "-12.0 dB");
        assert_eq!(db_text(-0.04), "0.0 dB");
        assert_eq!(db_text(f32::NEG_INFINITY), "-inf dB");
        assert_eq!(db_text(MIN_DB - 10.0), "-inf dB");
        assert_eq!(db_text(f32::NAN), "0.0 dB");
    }

    #[test]
    fn gain_is_linear_and_bounded() {
        assert!(close(db_to_gain(0.0), 1.0));
        assert!(close(db_to_gain(-6.0206), 0.5));
        assert_eq!(db_to_gain(f32::NEG_INFINITY), 0.0);
        assert_eq!(db_to_gain(MIN_DB - 1.0), 0.0);
        assert!(db_to_gain(MAX_DB) <= MAX_GAIN);
        assert!(db_to_gain(MAX_DB) > 1.9);
        assert!(db_to_gain(100.0) <= MAX_GAIN);
        assert!(close(gain_to_db(1.0), 0.0));
        assert!(close(gain_to_db(0.5), -6.0206));
        assert_eq!(gain_to_db(0.0), f32::NEG_INFINITY);
        assert_eq!(gain_to_db(-1.0), f32::NEG_INFINITY);
    }

    #[test]
    fn gradient_is_green_then_yellow_then_red() {
        let t = Theme::dark();
        assert_eq!(color_at(0.0, &t), t.meter_ok);
        assert_eq!(color_at(GREEN_END, &t), t.meter_ok);
        assert_eq!(color_at(YELLOW_START, &t), t.meter_warn);
        assert_eq!(color_at(UNITY_POS, &t), t.meter_warn);
        assert_eq!(color_at(RED_START, &t), t.meter_clip);
        assert_eq!(color_at(1.0, &t), t.meter_clip);
        assert_eq!(color_at(5.0, &t), t.meter_clip);
        assert_eq!(color_at(-1.0, &t), t.meter_ok);
        assert_eq!(color_at(f32::NAN, &t), t.meter_ok);
    }

    #[test]
    fn gradient_blends_between_the_stops() {
        let t = Theme::dark();
        let mid = color_at((GREEN_END + YELLOW_START) / 2.0, &t);
        assert_ne!(mid, t.meter_ok);
        assert_ne!(mid, t.meter_warn);
        let mid = color_at((UNITY_POS + RED_START) / 2.0, &t);
        assert_ne!(mid, t.meter_warn);
        assert_ne!(mid, t.meter_clip);
    }

    #[test]
    fn stops_are_ordered_and_zero_db_sits_in_the_yellow_part() {
        const {
            assert!(GREEN_END < YELLOW_START);
            assert!(YELLOW_START <= UNITY_POS);
            assert!(UNITY_POS < RED_START);
            assert!(RED_START < 1.0);
        }
    }
}
