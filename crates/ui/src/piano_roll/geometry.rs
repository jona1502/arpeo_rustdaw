//! Reine Geometrie der Piano Roll ohne gpui: Tonhöhe und Tick gegen Pixel, sichtbare Tasten,
//! Zeilenhöhe, Notenrechtecke und die Velocity Spur.
//!
//! Koordinaten sind lokal zum Notenraster in logischen Pixeln. Waagerecht rechnet der
//! [`Viewport`] der Zeitleiste (Tick 0 ist der Clipanfang), senkrecht gilt: die höchste Taste
//! (127) liegt oben, jede Taste ist eine Zeile der Höhe `row_h`, `scroll_y` schiebt die Zeilen
//! nach oben. Die Funktionen sind panikfrei und allozieren nichts, außer wo es dasteht.

use std::ops::Range;

use rustdaw_model::Note;

use crate::timeline::geometry::Rect;
use crate::timeline::viewport::Viewport;

/// Zeilenhöhe einer Taste in Pixel.
pub const ROW_H: f32 = 16.0;
/// Breite der Klaviatur links.
pub const KEYS_W: f32 = 64.0;
/// Höhe der Velocity Spur, soweit der Platz reicht (siehe [`split_heights`]).
pub const VELOCITY_LANE_H: f32 = 64.0;
/// Luft über dem längsten Velocity Balken in Pixel.
pub const VELOCITY_PAD: f32 = 4.0;
/// Breite des rechten Notenrands in Pixel, an dem die Länge geändert wird.
pub const EDGE_PX: f32 = 6.0;
/// Wie weit der Zeiger in der Velocity Spur neben einem Balken liegen darf, in Pixel.
pub const VELOCITY_HIT_PX: f32 = 6.0;
/// Tonhöhe, auf die ein leerer Clip beim Öffnen scrollt (C4).
pub const DEFAULT_CENTER_PITCH: u8 = 60;
/// Höchste MIDI Tonhöhe.
pub const MAX_PITCH: u8 = 127;

/// Zahl der Tastenzeilen (Tonhöhen 0 bis 127).
const ROWS: u32 = 128;

/// Macht aus einem Maß einen brauchbaren Wert: endlich und nicht negativ, sonst 0.
fn positive(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Gesamthöhe aller 128 Tastenzeilen.
pub fn content_h(row_h: f32) -> f32 {
    ROWS as f32 * positive(row_h)
}

/// Größte senkrechte Scroll Position bei einem Raster der Höhe `view_h`.
pub fn max_scroll_y(row_h: f32, view_h: f32) -> f32 {
    (content_h(row_h) - positive(view_h)).max(0.0)
}

/// Klemmt `scroll_y` auf den Inhalt, ungültige Werte werden 0.
pub fn clamp_scroll_y(scroll_y: f32, row_h: f32, view_h: f32) -> f32 {
    if !scroll_y.is_finite() {
        return 0.0;
    }
    scroll_y.clamp(0.0, max_scroll_y(row_h, view_h))
}

/// Obere Kante der Zeile von `pitch`.
pub fn pitch_top(pitch: u8, row_h: f32, scroll_y: f32) -> f32 {
    let row = u32::from(MAX_PITCH.saturating_sub(pitch));
    row as f32 * row_h - scroll_y
}

/// Zeilennummer (0 oben) bei `y`, unbegrenzt und ohne Rundung auf gültige Zeilen.
fn row_at(y: f32, row_h: f32, scroll_y: f32) -> Option<f32> {
    if !(y.is_finite() && scroll_y.is_finite() && row_h.is_finite() && row_h > 0.0) {
        return None;
    }
    Some(((y + scroll_y) / row_h).floor())
}

/// Tonhöhe der Zeile bei `y`, `None` über der höchsten und unter der tiefsten Zeile.
pub fn y_to_pitch(y: f32, row_h: f32, scroll_y: f32) -> Option<u8> {
    let row = row_at(y, row_h, scroll_y)?;
    if !(0.0..ROWS as f32).contains(&row) {
        return None;
    }
    // `row` liegt in 0..128, die Umwandlung verliert nichts.
    Some(MAX_PITCH.saturating_sub(row as u8))
}

/// Wie [`y_to_pitch`], aber außerhalb zählt die nächste Randzeile (zum Ziehen über den Rand).
pub fn y_to_pitch_clamped(y: f32, row_h: f32, scroll_y: f32) -> u8 {
    let row = row_at(y, row_h, scroll_y).unwrap_or(0.0);
    MAX_PITCH.saturating_sub(row.clamp(0.0, (ROWS - 1) as f32) as u8)
}

/// Tonhöhen der (auch teilweise) sichtbaren Zeilen, aufsteigend als halb offener Bereich.
pub fn visible_pitches(row_h: f32, scroll_y: f32, view_h: f32) -> Range<u8> {
    let (view_h, scroll_y) = (positive(view_h), positive(scroll_y));
    if !(row_h.is_finite() && row_h > 0.0) || view_h == 0.0 {
        return 0..0;
    }
    let rows = ROWS as f32;
    let first = (scroll_y / row_h).floor().clamp(0.0, rows);
    let end = ((scroll_y + view_h) / row_h).ceil().clamp(first, rows);
    // Beide Werte liegen in 0..=128. Zeile `end - 1` ist die unterste sichtbare, ihre Tonhöhe
    // ist die kleinste.
    let (first, end) = (first as u32, end as u32);
    let low = u8::try_from(ROWS.saturating_sub(end)).unwrap_or(0);
    let high_excl = u8::try_from(ROWS.saturating_sub(first)).unwrap_or(0);
    low..high_excl
}

/// Scroll Position, die `pitch` in die Mitte eines Rasters der Höhe `view_h` bringt (geklemmt).
pub fn centered_scroll_y(pitch: u8, row_h: f32, view_h: f32) -> f32 {
    let center = pitch_top(pitch, row_h, 0.0) + positive(row_h) / 2.0;
    clamp_scroll_y(center - positive(view_h) / 2.0, row_h, view_h)
}

/// Scroll Position beim Öffnen: die Mitte des Tonumfangs der Noten, ohne Noten C4.
pub fn initial_scroll_y(notes: &[Note], row_h: f32, view_h: f32) -> f32 {
    let low = notes.iter().map(|n| n.pitch).min();
    let high = notes.iter().map(|n| n.pitch).max();
    let mid = match (low, high) {
        (Some(low), Some(high)) => {
            u8::try_from((u16::from(low) + u16::from(high)) / 2).unwrap_or(DEFAULT_CENTER_PITCH)
        }
        _ => DEFAULT_CENTER_PITCH,
    };
    centered_scroll_y(mid, row_h, view_h)
}

/// Teilt die Gesamthöhe in Notenraster und Velocity Spur: `(raster, spur)`. Die Spur hat
/// höchstens [`VELOCITY_LANE_H`] und nie mehr als ein Drittel der Höhe.
pub fn split_heights(total_h: f32) -> (f32, f32) {
    let total = positive(total_h);
    let lane = VELOCITY_LANE_H.min(total / 3.0);
    (total - lane, lane)
}

/// Rechteck einer Note im Raster.
pub fn note_rect(note: &Note, viewport: &Viewport, row_h: f32, scroll_y: f32) -> Rect {
    Rect::new(
        viewport.tick_to_x(note.start) as f32,
        pitch_top(note.pitch, row_h, scroll_y),
        (note.length.0 as f64 * viewport.px_per_tick()) as f32,
        row_h,
    )
}

/// Größe des rechten Rands einer Note in Ticks bei diesem Zoom, mindestens 1.
pub fn edge_zone_ticks(viewport: &Viewport) -> u64 {
    // `as` sättigt und macht aus NaN eine 0.
    ((f64::from(EDGE_PX) / viewport.px_per_tick()).round() as u64).max(1)
}

/// Länge des nutzbaren Teils der Spur, also ohne die Luft über dem längsten Balken.
fn usable_lane_h(lane_h: f32) -> f32 {
    (positive(lane_h) - VELOCITY_PAD).max(0.0)
}

/// Höhe des Velocity Balkens in einer Spur der Höhe `lane_h`.
pub fn velocity_bar_h(velocity: u8, lane_h: f32) -> f32 {
    f32::from(velocity.min(MAX_PITCH)) / f32::from(MAX_PITCH) * usable_lane_h(lane_h)
}

/// Velocity (1 bis 127) für die Höhe `y` in der Spur, `y` ab dem oberen Rand der Spur.
pub fn y_to_velocity(y: f32, lane_h: f32) -> u8 {
    let usable = usable_lane_h(lane_h);
    if !y.is_finite() || usable <= 0.0 {
        return 1;
    }
    let frac = ((positive(lane_h) - y) / usable).clamp(0.0, 1.0);
    ((frac * f32::from(MAX_PITCH)).round() as u8).clamp(1, MAX_PITCH)
}

/// Index der Note, deren Balken bei `x` (ab linkem Rand des Rasters) und `y` (ab oberem Rand der
/// Spur) liegt. Gewinnt der nächste Anfang innerhalb [`VELOCITY_HIT_PX`], bei gleichem Abstand
/// (Akkord) der Balken, dessen Spitze dem Zeiger am nächsten ist.
pub fn velocity_hit(
    notes: &[Note],
    viewport: &Viewport,
    x: f32,
    y: f32,
    lane_h: f32,
) -> Option<usize> {
    let top = |n: &Note| positive(lane_h) - velocity_bar_h(n.velocity, lane_h);
    notes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let dx = (viewport.tick_to_x(n.start) as f32 - x).abs();
            // Halbe Pixel gelten als gleich weit, damit ein Akkord nach der Spitze entscheidet.
            (dx <= VELOCITY_HIT_PX).then(|| (i, (dx * 2.0).round() as i64, (top(n) - y).abs()))
        })
        .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
        .map(|(i, _, _)| i)
}

/// Positionen der Noten `values` in `notes`, aufsteigend. Jede Note der Liste wird höchstens
/// einmal vergeben, fehlende Werte fallen weg. Stellt die Auswahl nach einer Änderung wieder her,
/// bei der sich die Reihenfolge der sortierten Liste ändert.
pub fn indices_of(notes: &[Note], values: &[Note]) -> Vec<usize> {
    let mut used = vec![false; notes.len()];
    for value in values {
        let found = notes
            .iter()
            .enumerate()
            .find(|(i, n)| *n == value && used.get(*i) == Some(&false));
        if let Some((i, _)) = found
            && let Some(slot) = used.get_mut(i)
        {
            *slot = true;
        }
    }
    used.iter()
        .enumerate()
        .filter_map(|(i, used)| used.then_some(i))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::Tick;

    const RH: f32 = 16.0;

    fn n(start: u64, length: u64, pitch: u8, velocity: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity,
        }
    }

    fn viewport(ppt: f64) -> Viewport {
        Viewport::new(1000.0, ppt)
    }

    #[test]
    fn content_height_is_128_rows_and_never_negative() {
        assert_eq!(content_h(RH), 2048.0);
        assert_eq!(content_h(-4.0), 0.0);
        assert_eq!(content_h(f32::NAN), 0.0);
    }

    #[test]
    fn scroll_is_clamped_to_the_content() {
        assert_eq!(clamp_scroll_y(-5.0, RH, 200.0), 0.0);
        assert_eq!(clamp_scroll_y(1e9, RH, 200.0), 2048.0 - 200.0);
        assert_eq!(clamp_scroll_y(f32::NAN, RH, 200.0), 0.0);
        assert_eq!(clamp_scroll_y(50.0, RH, 5000.0), 0.0);
        assert_eq!(max_scroll_y(RH, 200.0), 1848.0);
    }

    #[test]
    fn highest_pitch_is_on_top() {
        assert_eq!(pitch_top(127, RH, 0.0), 0.0);
        assert_eq!(pitch_top(0, RH, 0.0), 127.0 * RH);
        assert_eq!(pitch_top(127, RH, 100.0), -100.0);
    }

    #[test]
    fn y_maps_to_the_row_below_it() {
        assert_eq!(y_to_pitch(0.0, RH, 0.0), Some(127));
        assert_eq!(y_to_pitch(15.9, RH, 0.0), Some(127));
        assert_eq!(y_to_pitch(16.0, RH, 0.0), Some(126));
        assert_eq!(y_to_pitch(0.0, RH, 32.0), Some(125));
        assert_eq!(y_to_pitch(-0.1, RH, 0.0), None);
        assert_eq!(y_to_pitch(2048.0, RH, 0.0), None);
        assert_eq!(y_to_pitch(f32::NAN, RH, 0.0), None);
        assert_eq!(y_to_pitch(10.0, 0.0, 0.0), None);
    }

    #[test]
    fn every_pitch_round_trips_through_its_row() {
        for pitch in 0..=MAX_PITCH {
            let y = pitch_top(pitch, RH, 37.5) + RH / 2.0;
            assert_eq!(y_to_pitch(y, RH, 37.5), Some(pitch));
        }
    }

    #[test]
    fn clamped_pitch_sticks_to_the_edge_rows() {
        assert_eq!(y_to_pitch_clamped(-10.0, RH, 0.0), 127);
        assert_eq!(y_to_pitch_clamped(1e9, RH, 0.0), 0);
        assert_eq!(y_to_pitch_clamped(f32::NAN, RH, 0.0), 127);
        assert_eq!(y_to_pitch_clamped(16.0, RH, 0.0), 126);
    }

    #[test]
    fn visible_pitches_include_partly_visible_rows() {
        assert_eq!(visible_pitches(RH, 0.0, 160.0), 118..128);
        assert_eq!(visible_pitches(RH, 8.0, 160.0), 117..128);
        assert_eq!(visible_pitches(RH, 1888.0, 160.0), 0..10);
        assert_eq!(visible_pitches(RH, 0.0, 0.0), 0..0);
        assert_eq!(visible_pitches(0.0, 0.0, 100.0), 0..0);
        assert_eq!(visible_pitches(RH, f32::NAN, 100.0), 121..128);
    }

    #[test]
    fn centering_a_pitch_is_clamped_at_both_ends() {
        assert_eq!(centered_scroll_y(60, RH, 160.0), 1000.0);
        assert_eq!(centered_scroll_y(127, RH, 160.0), 0.0);
        assert_eq!(centered_scroll_y(0, RH, 160.0), 1888.0);
    }

    #[test]
    fn initial_scroll_centers_the_notes_or_c4() {
        let c4 = centered_scroll_y(DEFAULT_CENTER_PITCH, RH, 160.0);
        assert_eq!(initial_scroll_y(&[], RH, 160.0), c4);
        let notes = [n(0, 10, 72, 90), n(10, 10, 76, 90)];
        assert_eq!(
            initial_scroll_y(&notes, RH, 160.0),
            centered_scroll_y(74, RH, 160.0)
        );
    }

    #[test]
    fn lane_takes_at_most_a_third_and_at_most_its_height() {
        assert_eq!(
            split_heights(300.0),
            (300.0 - VELOCITY_LANE_H, VELOCITY_LANE_H)
        );
        assert_eq!(split_heights(90.0), (60.0, 30.0));
        assert_eq!(split_heights(0.0), (0.0, 0.0));
        assert_eq!(split_heights(f32::NAN), (0.0, 0.0));
    }

    #[test]
    fn note_rect_follows_tick_pitch_and_both_scrolls() {
        let mut vp = viewport(0.1);
        let r = note_rect(&n(100, 480, 126, 90), &vp, RH, 4.0);
        assert!((r.x - 10.0).abs() < 1e-4 && (r.w - 48.0).abs() < 1e-4);
        assert_eq!((r.y, r.h), (RH - 4.0, RH));
        vp.set_scroll_ticks(100.0);
        assert!(note_rect(&n(100, 480, 126, 90), &vp, RH, 0.0).x.abs() < 1e-4);
    }

    #[test]
    fn edge_zone_is_a_fixed_pixel_width() {
        assert_eq!(edge_zone_ticks(&viewport(0.1)), 60);
        assert_eq!(edge_zone_ticks(&viewport(0.5)), 12);
        assert_eq!(edge_zone_ticks(&viewport(1.0 / 2048.0)), 12288);
    }

    #[test]
    fn velocity_bar_height_is_proportional_and_clamped() {
        assert_eq!(velocity_bar_h(127, 64.0), 64.0 - VELOCITY_PAD);
        assert_eq!(velocity_bar_h(0, 64.0), 0.0);
        assert_eq!(velocity_bar_h(255, 64.0), 64.0 - VELOCITY_PAD);
        assert_eq!(velocity_bar_h(127, 2.0), 0.0);
    }

    #[test]
    fn velocity_from_y_is_the_inverse_and_never_zero() {
        assert_eq!(y_to_velocity(64.0, 64.0), 1);
        assert_eq!(y_to_velocity(VELOCITY_PAD, 64.0), 127);
        assert_eq!(y_to_velocity(-100.0, 64.0), 127);
        assert_eq!(y_to_velocity(1000.0, 64.0), 1);
        assert_eq!(y_to_velocity(f32::NAN, 64.0), 1);
        assert_eq!(y_to_velocity(10.0, 0.0), 1);
        for v in 1..=127u8 {
            let y = 64.0 - velocity_bar_h(v, 64.0);
            assert_eq!(y_to_velocity(y, 64.0), v);
        }
    }

    #[test]
    fn velocity_hit_takes_the_nearest_start_within_reach() {
        let vp = viewport(0.1);
        let notes = [n(0, 100, 60, 90), n(960, 100, 62, 90)];
        assert_eq!(velocity_hit(&notes, &vp, 2.0, 30.0, 64.0), Some(0));
        assert_eq!(velocity_hit(&notes, &vp, 94.0, 30.0, 64.0), Some(1));
        assert_eq!(velocity_hit(&notes, &vp, 50.0, 30.0, 64.0), None);
        assert_eq!(velocity_hit(&[], &vp, 0.0, 0.0, 64.0), None);
    }

    #[test]
    fn velocity_hit_in_a_chord_takes_the_bar_nearest_to_the_pointer() {
        let vp = viewport(0.1);
        let notes = [n(0, 100, 60, 30), n(0, 100, 64, 100)];
        assert_eq!(velocity_hit(&notes, &vp, 0.0, 50.0, 64.0), Some(0));
        assert_eq!(velocity_hit(&notes, &vp, 0.0, 17.0, 64.0), Some(1));
    }

    #[test]
    fn indices_of_finds_each_value_once() {
        let (a, b, c) = (n(0, 1, 60, 80), n(1, 1, 61, 80), n(2, 1, 62, 80));
        assert_eq!(indices_of(&[a, b, c], &[c, a]), vec![0, 2]);
        assert_eq!(indices_of(&[a, b], &[n(9, 1, 1, 1)]), Vec::<usize>::new());
        assert_eq!(indices_of(&[a, a], &[a]), vec![0]);
        assert_eq!(indices_of(&[a, a], &[a, a]), vec![0, 1]);
        assert_eq!(indices_of(&[a, a], &[a, a, a]), vec![0, 1]);
    }
}
