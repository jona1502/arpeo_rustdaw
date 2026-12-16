//! Maße des Vollbild Mixers ohne gpui: Kanalzug, Abschnitte, Fader Höhe und dB Skala.
//!
//! Die Werte folgen dem Entwurf (Pixel bei 1672 Breite). Die Breite eines Kanalzugs ist fest,
//! nur die Fader Bahn wächst mit der Höhe des Fensters.

use crate::design::{TITLEBAR_H, TRANSPORT_H};
use crate::mixer::db_to_position;
use crate::mixer::full::filter::{Rows, Sections};

/// Breite eines Kanalzugs.
pub const STRIP_W: f32 = 122.0;
/// Abstand zwischen zwei Kanalzügen.
pub const STRIP_GAP: f32 = 4.0;
/// Höhe der oberen Leiste mit Reitern und Filtern.
pub const SUBBAR_H: f32 = 48.0;
/// Rand um die Kanalzüge.
pub const AREA_PAD: f32 = 10.0;
/// Innenabstand oben und unten im Kanalzug.
pub const STRIP_PAD: f32 = 8.0;
/// Abstand zwischen den Abschnitten eines Kanalzugs.
pub const SECTION_GAP: f32 = 10.0;
/// Kopfzeile mit Farbe und Name.
pub const HEADER_H: f32 = 30.0;
/// Feld für den Ausgang.
pub const OUTPUT_H: f32 = 26.0;
/// Zeile der Insert Liste.
pub const INSERT_ROW_H: f32 = 24.0;
/// Zeile der Send Liste.
pub const SEND_ROW_H: f32 = 24.0;
/// Abstand zwischen zwei Zeilen einer Liste.
pub const ROW_GAP: f32 = 6.0;
/// Beschriftung "Sends" über der Send Liste.
pub const SECTION_LABEL_H: f32 = 16.0;
/// Pan Regler mit Beschriftung darunter.
pub const PAN_BLOCK_H: f32 = 52.0;
/// Durchmesser des Pan Reglers.
pub const PAN_KNOB: f32 = 30.0;
/// Feld mit dem Pegel in dB.
pub const READOUT_H: f32 = 24.0;
/// Zeile mit M, S und R.
pub const BUTTONS_H: f32 = 26.0;
/// Kleinste Fader Bahn, darunter scrollt der Bereich senkrecht.
pub const FADER_MIN_H: f32 = 120.0;
/// Größte Fader Bahn.
pub const FADER_MAX_H: f32 = 420.0;
/// Zahl der Plätze in der Liste "alle" (zehn Plätze und die Zeile "+").
pub const ALL_ROWS: usize = 11;
/// Kleinster Abstand zweier Beschriftungen der dB Skala.
pub const MIN_TICK_GAP: f32 = 11.0;
/// Die Marken der Skala neben dem Fader von oben nach unten, wie im Entwurf.
pub const FADER_TICKS_DB: [f32; 10] = [
    6.0,
    0.0,
    -6.0,
    -12.0,
    -18.0,
    -24.0,
    -30.0,
    -36.0,
    -48.0,
    f32::NEG_INFINITY,
];

/// Höhe einer Liste mit `rows` Zeilen der Höhe `row_h`, fehlende Liste 0.
pub fn list_height(rows: Rows, row_h: f32) -> f32 {
    let n = match rows {
        Rows::Hidden => 0,
        Rows::Compact(n) => n,
        Rows::All => ALL_ROWS,
    };
    if n == 0 {
        return 0.0;
    }
    n as f32 * row_h + (n - 1) as f32 * ROW_GAP
}

/// Höhe aller festen Teile eines Kanalzugs ohne Fader Bahn.
pub fn fixed_height(sections: Sections) -> f32 {
    // Kopf, Ausgang, Pan, Pegelfeld, Fader und Knöpfe gibt es immer.
    let mut parts = 6;
    let mut h = HEADER_H + OUTPUT_H + PAN_BLOCK_H + READOUT_H + BUTTONS_H;
    if sections.inserts != Rows::Hidden {
        parts += 1;
        h += list_height(sections.inserts, INSERT_ROW_H);
    }
    if sections.sends != Rows::Hidden {
        parts += 1;
        h += SECTION_LABEL_H + list_height(sections.sends, SEND_ROW_H);
    }
    h + 2.0 * STRIP_PAD + (parts - 1) as f32 * SECTION_GAP
}

/// Höhe für die Kanalzüge bei einem Fenster der Höhe `viewport_h`: ohne Titel- und
/// Transportleiste, obere Leiste und Rand. Nie negativ.
pub fn area_height(viewport_h: f32) -> f32 {
    let h = viewport_h - TITLEBAR_H - TRANSPORT_H - SUBBAR_H - 2.0 * AREA_PAD;
    if h.is_finite() { h.max(0.0) } else { 0.0 }
}

/// Höhe der Fader Bahn für eine Fläche der Höhe `area_h`, geklemmt auf [`FADER_MIN_H`] bis
/// [`FADER_MAX_H`]. Nicht endliche Eingaben ergeben die kleinste Höhe.
pub fn fader_height(area_h: f32, sections: Sections) -> f32 {
    let h = area_h - fixed_height(sections);
    if h.is_finite() {
        h.clamp(FADER_MIN_H, FADER_MAX_H)
    } else {
        FADER_MIN_H
    }
}

/// Eine Marke der dB Skala.
#[derive(Clone, Debug, PartialEq)]
pub struct FaderTick {
    /// Pegel der Marke, die unterste ist minus unendlich.
    pub db: f32,
    /// Abstand von der Oberkante der Bahn.
    pub y: f32,
    /// Beschriftung: "6", "0", "-12", "-∞".
    pub label: String,
}

/// Beschriftung einer Marke: ganze dB ohne Plus, minus unendlich als "-∞".
pub fn tick_label(db: f32) -> String {
    if db.is_finite() {
        // Als ganze Zahl gibt es kein -0.
        format!("{}", db.round() as i32)
    } else {
        "-∞".to_string()
    }
}

/// Die Marken für eine Bahn der Höhe `height` auf der Kennlinie des Faders. Von oben nach
/// unten fällt jede Marke weg, die näher als `min_gap` an der vorigen liegt. "-∞" bleibt
/// immer und verdrängt bei Bedarf die Marke darüber.
pub fn fader_ticks(height: f32, min_gap: f32) -> Vec<FaderTick> {
    if !(height.is_finite() && height > 0.0) {
        return Vec::new();
    }
    let tick = |db: f32| FaderTick {
        db,
        y: (1.0 - db_to_position(db)) * height,
        label: tick_label(db),
    };
    let Some((&last, rest)) = FADER_TICKS_DB.split_last() else {
        return Vec::new();
    };
    let mut kept: Vec<FaderTick> = Vec::new();
    for &db in rest {
        let t = tick(db);
        if kept.last().is_none_or(|k| t.y - k.y >= min_gap) {
            kept.push(t);
        }
    }
    let bottom = tick(last);
    // "-∞" bleibt, die Marken darüber weichen, nur die oberste nie.
    while kept.len() > 1 && kept.last().is_some_and(|k| bottom.y - k.y < min_gap) {
        kept.pop();
    }
    kept.push(bottom);
    kept
}

/// Breite von `count` Kanalzügen samt Abständen.
pub fn strips_width(count: usize) -> f32 {
    if count == 0 {
        return 0.0;
    }
    count as f32 * STRIP_W + (count - 1) as f32 * STRIP_GAP
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::full::filter::{MixerTab, sections};

    #[test]
    fn lists_grow_with_rows_and_vanish_when_hidden() {
        assert_eq!(list_height(Rows::Hidden, 24.0), 0.0);
        assert_eq!(list_height(Rows::Compact(1), 24.0), 24.0);
        assert_eq!(
            list_height(Rows::Compact(3), 24.0),
            3.0 * 24.0 + 2.0 * ROW_GAP
        );
        assert_eq!(
            list_height(Rows::All, 24.0),
            ALL_ROWS as f32 * 24.0 + (ALL_ROWS - 1) as f32 * ROW_GAP
        );
        assert_eq!(list_height(Rows::Compact(0), 24.0), 0.0);
    }

    #[test]
    fn fixed_height_counts_every_part() {
        let c = sections(MixerTab::Channels);
        let expected = 2.0 * STRIP_PAD
            + HEADER_H
            + OUTPUT_H
            + list_height(c.inserts, INSERT_ROW_H)
            + SECTION_LABEL_H
            + list_height(c.sends, SEND_ROW_H)
            + PAN_BLOCK_H
            + READOUT_H
            + BUTTONS_H
            + 7.0 * SECTION_GAP;
        assert!((fixed_height(c) - expected).abs() < 1e-3);
        // Ohne Inserts fällt ein Abstand weg, die Sends sind länger.
        assert!(fixed_height(sections(MixerTab::Inserts)) > fixed_height(c));
        assert!(fixed_height(sections(MixerTab::Sends)) > fixed_height(c));
    }

    #[test]
    fn area_is_the_window_minus_bars_and_never_negative() {
        let h = area_height(941.0);
        assert!((h - (941.0 - TITLEBAR_H - TRANSPORT_H - SUBBAR_H - 2.0 * AREA_PAD)).abs() < 1e-3);
        assert_eq!(area_height(10.0), 0.0);
        assert_eq!(area_height(f32::NAN), 0.0);
    }

    #[test]
    fn fader_takes_the_rest_within_limits() {
        let c = sections(MixerTab::Channels);
        let fixed = fixed_height(c);
        assert!((fader_height(fixed + 200.0, c) - 200.0).abs() < 1e-3);
        assert_eq!(fader_height(fixed + 10.0, c), FADER_MIN_H);
        assert_eq!(fader_height(fixed + 5000.0, c), FADER_MAX_H);
        assert_eq!(fader_height(f32::NAN, c), FADER_MIN_H);
        assert_eq!(fader_height(f32::INFINITY, c), FADER_MIN_H);
    }

    #[test]
    fn tick_labels_match_the_design() {
        assert_eq!(tick_label(6.0), "6");
        assert_eq!(tick_label(0.0), "0");
        assert_eq!(tick_label(-0.0), "0");
        assert_eq!(tick_label(-48.0), "-48");
        assert_eq!(tick_label(f32::NEG_INFINITY), "-∞");
        assert_eq!(tick_label(f32::NAN), "-∞");
    }

    #[test]
    fn tall_fader_shows_every_tick_on_the_fader_curve() {
        let ticks = fader_ticks(400.0, MIN_TICK_GAP);
        let labels: Vec<_> = ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "6", "0", "-6", "-12", "-18", "-24", "-30", "-36", "-48", "-∞"
            ]
        );
        assert_eq!(ticks[0].y, 0.0);
        assert!((ticks[1].y - 100.0).abs() < 1e-3, "0 dB bei drei Vierteln");
        assert_eq!(ticks[9].y, 400.0);
        for t in &ticks[..9] {
            assert!((t.y - (1.0 - db_to_position(t.db)) * 400.0).abs() < 1e-3);
        }
    }

    #[test]
    fn short_fader_drops_crowded_ticks_but_keeps_minus_infinity() {
        let labels: Vec<_> = fader_ticks(120.0, 11.0)
            .into_iter()
            .map(|t| t.label)
            .collect();
        assert_eq!(labels, ["6", "0", "-6", "-12", "-24", "-36", "-∞"]);
        // Ganz eng: "-∞" verdrängt die Marke darüber.
        let tight: Vec<_> = fader_ticks(20.0, 11.0)
            .into_iter()
            .map(|t| t.label)
            .collect();
        assert_eq!(tight.first().map(String::as_str), Some("6"));
        assert_eq!(tight.last().map(String::as_str), Some("-∞"));
        assert!(tight.len() <= 2);
    }

    #[test]
    fn odd_heights_give_no_ticks() {
        assert!(fader_ticks(0.0, 11.0).is_empty());
        assert!(fader_ticks(f32::NAN, 11.0).is_empty());
        assert!(fader_ticks(-5.0, 11.0).is_empty());
    }

    #[test]
    fn strips_width_counts_gaps_between() {
        assert_eq!(strips_width(0), 0.0);
        assert_eq!(strips_width(1), STRIP_W);
        assert_eq!(strips_width(3), 3.0 * STRIP_W + 2.0 * STRIP_GAP);
    }
}
