//! Ladeanzeige auf Audio Clips, ohne gpui (ADR 0019, Nachtrag Ladeanzeige).
//!
//! Ein Clip, dessen Quelle die app noch dekodiert, liegt gedämpft auf der Zeitleiste, mit der
//! Beschriftung [`LOADING_LABEL`] und einem Balken am unteren Rand, in dem ein Stück hin und her
//! läuft (ohne Fortschritt, der Dekoder meldet keinen). Ein gescheiterter Clip trägt einen
//! roten Rahmen und [`FAILED_LABEL`], unter dem Zeiger mit dem Grund.

use std::time::Duration;

use super::geometry::Rect;

/// Beschriftung eines ladenden Clips.
pub const LOADING_LABEL: &str = "lädt…";
/// Beschriftung eines gescheiterten Clips.
pub const FAILED_LABEL: &str = "Fehler";
/// Dauer eines Durchlaufs des Balkens.
pub const LOAD_PERIOD: Duration = Duration::from_millis(1_200);
/// Abstand zwischen zwei Bildern der Animation, so oft zeichnet die Zeitleiste neu, solange
/// etwas lädt.
pub const LOAD_FRAME: Duration = Duration::from_millis(100);
/// Höhe des Balkens in Pixel.
pub const LOAD_BAR_H: f32 = 3.0;
/// Abstand des Balkens vom Clip Rand in Pixel.
pub const LOAD_BAR_INSET: f32 = 4.0;
/// Anteil des laufenden Stücks an der Breite des Balkens.
pub const LOAD_SEGMENT: f32 = 0.3;

/// Stelle der Animation zwischen 0 (einschließlich) und 1 (ausschließlich) nach `elapsed`.
pub fn load_phase(elapsed: Duration) -> f32 {
    let period = LOAD_PERIOD.as_millis();
    let within = elapsed.as_millis() % period;
    (within as f64 / period as f64) as f32
}

/// Balken und laufendes Stück im Clip `clip` bei `phase`, `None` wenn der Clip zu klein ist.
/// Das Stück läuft von links hinein und rechts hinaus und bleibt im Balken.
pub fn load_bar(clip: Rect, phase: f32) -> Option<(Rect, Rect)> {
    let width = clip.w - 2.0 * LOAD_BAR_INSET;
    if width < 4.0 || clip.h < LOAD_BAR_H + 2.0 * LOAD_BAR_INSET + 2.0 {
        return None;
    }
    let bar = Rect::new(
        clip.x + LOAD_BAR_INSET,
        clip.y + clip.h - LOAD_BAR_INSET - LOAD_BAR_H,
        width,
        LOAD_BAR_H,
    );
    // Die rechte Kante des Stücks läuft von der linken Kante des Balkens bis eine Stückbreite
    // hinter die rechte, dort abgeschnitten.
    let segment = width * LOAD_SEGMENT;
    let phase = if phase.is_finite() {
        phase.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let right = bar.x + phase * (width + segment);
    let left = (right - segment).max(bar.x);
    let right = right.min(bar.x + width);
    Some((bar, Rect::new(left, bar.y, right - left, LOAD_BAR_H)))
}

/// Beschriftung eines gescheiterten Clips, unter dem Zeiger mit Grund.
pub fn failed_label(reason: &str, hovered: bool) -> String {
    if hovered && !reason.is_empty() {
        format!("{FAILED_LABEL}: {reason}")
    } else {
        FAILED_LABEL.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phase_wraps_every_period() {
        assert_eq!(load_phase(Duration::ZERO), 0.0);
        assert!((load_phase(LOAD_PERIOD / 2) - 0.5).abs() < 1e-6);
        assert!(load_phase(LOAD_PERIOD).abs() < 1e-6);
        let p = load_phase(Duration::from_secs(3_600) + LOAD_PERIOD / 4);
        assert!((p - 0.25).abs() < 1e-3, "{p}");
        for ms in (0..5_000).step_by(37) {
            let p = load_phase(Duration::from_millis(ms));
            assert!((0.0..1.0).contains(&p), "{ms}: {p}");
        }
    }

    #[test]
    fn the_bar_sits_at_the_bottom_and_the_segment_stays_inside() {
        let clip = Rect::new(100.0, 20.0, 200.0, 60.0);
        let (bar, _) = load_bar(clip, 0.0).expect("groß genug");
        assert_eq!(bar.x, 100.0 + LOAD_BAR_INSET);
        assert_eq!(bar.w, 200.0 - 2.0 * LOAD_BAR_INSET);
        assert_eq!(bar.h, LOAD_BAR_H);
        assert_eq!(bar.y + bar.h, 20.0 + 60.0 - LOAD_BAR_INSET);
        let mut last = f32::MIN;
        for step in 0..100 {
            let (bar, seg) = load_bar(clip, step as f32 / 100.0).unwrap();
            assert!(
                seg.x >= bar.x && seg.x + seg.w <= bar.x + bar.w + 1e-3,
                "{step}"
            );
            assert!(seg.w <= bar.w * LOAD_SEGMENT + 1e-3);
            assert_eq!((seg.y, seg.h), (bar.y, bar.h));
            // Das Stück läuft nach rechts.
            assert!(seg.x + seg.w >= last, "{step}");
            last = seg.x + seg.w;
        }
    }

    #[test]
    fn tiny_clips_get_no_bar() {
        assert!(load_bar(Rect::new(0.0, 0.0, 10.0, 60.0), 0.5).is_none());
        assert!(load_bar(Rect::new(0.0, 0.0, 200.0, 8.0), 0.5).is_none());
    }

    #[test]
    fn a_failed_clip_names_its_reason_under_the_pointer() {
        assert_eq!(failed_label("Datei fehlt", false), FAILED_LABEL);
        assert_eq!(failed_label("Datei fehlt", true), "Fehler: Datei fehlt");
        assert_eq!(failed_label("", true), FAILED_LABEL);
    }
}
