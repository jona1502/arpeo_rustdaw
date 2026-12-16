//! Mitlaufen der Zeitleiste mit dem Abspielkopf, ohne gpui.
//!
//! Regeln (siehe ADR 0011, Nachtrag Mitlaufen):
//!
//! * **Seitenweise.** Läuft die Wiedergabe und ist Mitlaufen an, bleibt der Ausschnitt stehen,
//!   bis der Kopf [`TRIGGER`] (90 %) der sichtbaren Breite überschreitet. Dann springt der
//!   Ausschnitt so, dass der Kopf bei [`LANDING`] (10 %) steht. Dazwischen bewegt sich der
//!   Ausschnitt nie, es gibt kein Dauerruckeln.
//! * **Sprünge.** Liegt der Kopf links vom Ausschnitt (Schleifen Wrap, Seek zurück) oder
//!   rechts hinter dem Rand (Seek nach vorn), gilt dieselbe Landung bei 10 %. Beginnt die Schleife
//!   am Anfang des Songs, klemmt der Ausschnitt bei Tick 0.
//! * **Pause.** Scrollt der Nutzer während der Wiedergabe von Hand, pausiert das Mitlaufen. Es
//!   läuft wieder, sobald der Kopf nach dem Verlassen des Ausschnitts wieder darin erscheint
//!   (durch Scrollen oder weil ein Wrap ihn zurückbringt), oder wenn die Wiedergabe neu startet,
//!   oder wenn Mitlaufen aus und wieder an geschaltet wird. Bleibt der Kopf beim Scrollen im
//!   Ausschnitt, pausiert es, bis er ihn einmal verlassen hat und zurück ist.
//! * **Stillstand.** Ohne Wiedergabe bewegt sich der Ausschnitt nie von selbst.

use rustdaw_model::Tick;

use super::viewport::Viewport;

/// Anteil der sichtbaren Breite, ab dem der Ausschnitt weiterspringt.
pub const TRIGGER: f64 = 0.9;

/// Anteil der sichtbaren Breite, an dem der Kopf nach dem Sprung steht.
pub const LANDING: f64 = 0.1;

/// Ob der Kopf im sichtbaren Ausschnitt liegt (Rand inklusive).
pub fn playhead_in_view(viewport: &Viewport, playhead: Tick) -> bool {
    let x = viewport.tick_to_x(playhead);
    x >= 0.0 && x <= viewport.width_px()
}

/// Neue Scroll Position (Ticks), wenn der Ausschnitt dem Kopf folgen muss, sonst `None`.
pub fn follow_target(viewport: &Viewport, playhead: Tick) -> Option<f64> {
    let width = viewport.width_px();
    if width <= 0.0 {
        return None;
    }
    let x = viewport.tick_to_x(playhead);
    if x >= 0.0 && x <= TRIGGER * width {
        return None;
    }
    let target = (playhead.0 as f64 - LANDING * width / viewport.px_per_tick()).max(0.0);
    // Steht der Ausschnitt schon dort (Kopf am Songanfang), gibt es nichts zu tun.
    ((target - viewport.scroll_ticks()).abs() > 1e-9).then_some(target)
}

/// Zustand des Mitlaufens: Schalter, Pause und die letzte bekannte Wiedergabe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Follow {
    enabled: bool,
    paused: Option<Paused>,
    was_playing: bool,
}

/// Pause nach Hand Scrollen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Paused {
    /// Der Kopf hat den Ausschnitt seit der Pause verlassen, sein Wiedererscheinen beendet sie.
    left_view: bool,
}

impl Default for Follow {
    fn default() -> Self {
        Self::new()
    }
}

impl Follow {
    /// Neu: eingeschaltet, nicht pausiert.
    pub fn new() -> Self {
        Self {
            enabled: true,
            paused: None,
            was_playing: false,
        }
    }

    /// Ob Mitlaufen eingeschaltet ist.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Ob es gerade wegen Hand Scrollens pausiert.
    pub fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    /// Schaltet um. Ein Wechsel hebt die Pause auf.
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        self.paused = None;
    }

    /// Meldet Scrollen von Hand (Rad, waagrecht). `viewport` ist der Ausschnitt danach.
    pub fn manual_scroll(&mut self, viewport: &Viewport, playhead: Tick, playing: bool) {
        if !(self.enabled && playing) {
            return;
        }
        let inside = playhead_in_view(viewport, playhead);
        self.paused = match self.paused {
            // Der Kopf war weg und ist durch das Scrollen zurück: weiter mit Mitlaufen.
            Some(Paused { left_view: true }) if inside => None,
            _ => Some(Paused { left_view: !inside }),
        };
    }

    /// Ein Bild lang: liefert die neue Scroll Position, falls der Ausschnitt folgen soll.
    pub fn step(&mut self, viewport: &Viewport, playhead: Tick, playing: bool) -> Option<f64> {
        let started = playing && !self.was_playing;
        self.was_playing = playing;
        if !(self.enabled && playing) {
            return None;
        }
        if started {
            self.paused = None;
        }
        if let Some(Paused { left_view }) = self.paused {
            if !playhead_in_view(viewport, playhead) {
                self.paused = Some(Paused { left_view: true });
                return None;
            }
            if !left_view {
                return None;
            }
            self.paused = None;
        }
        follow_target(viewport, playhead)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Takt in 4/4.
    const BAR: u64 = 3840;

    /// Breite 1000 px bei 0,25 px pro Tick: 4000 Ticks sichtbar.
    fn vp(scroll: f64) -> Viewport {
        let mut v = Viewport::new(1000.0, 0.25);
        v.set_scroll_ticks(scroll);
        v
    }

    fn t(v: u64) -> Tick {
        Tick(v)
    }

    #[test]
    fn target_is_none_while_the_head_is_before_the_trigger() {
        let v = vp(0.0);
        assert_eq!(follow_target(&v, t(0)), None);
        assert_eq!(follow_target(&v, t(3000)), None);
        // 90 % von 4000 Ticks sind genau 3600.
        assert_eq!(follow_target(&v, t(3600)), None);
    }

    #[test]
    fn target_puts_the_head_at_ten_percent_after_the_trigger() {
        let v = vp(0.0);
        let s = follow_target(&v, t(3601)).expect("Sprung");
        assert!((s - (3601.0 - 400.0)).abs() < 1e-9);
        // Beim Ausschnitt mitten im Song genauso.
        let v = vp(8000.0);
        let s = follow_target(&v, t(8000 + 3700)).expect("Sprung");
        assert!((s - (11700.0 - 400.0)).abs() < 1e-9);
    }

    #[test]
    fn target_jumps_for_a_head_left_of_the_view_and_clamps_at_zero() {
        let v = vp(8000.0);
        // Wrap an den Songanfang: 10 % links davon wären negativ, der Ausschnitt klemmt bei 0.
        assert_eq!(follow_target(&v, t(200)), Some(0.0));
        // Wrap auf Takt 2: 400 Ticks davor.
        let s = follow_target(&v, t(BAR)).expect("Sprung");
        assert!((s - (BAR as f64 - 400.0)).abs() < 1e-9);
        // Wrap auf Takt 3 (7680): 400 Ticks davor.
        let s = follow_target(&v, t(2 * BAR)).expect("Sprung");
        assert!((s - (2.0 * BAR as f64 - 400.0)).abs() < 1e-9);
    }

    #[test]
    fn target_jumps_for_a_head_far_to_the_right() {
        let v = vp(0.0);
        let s = follow_target(&v, t(20_000)).expect("Sprung");
        assert!((s - 19_600.0).abs() < 1e-9);
    }

    #[test]
    fn target_ignores_a_view_without_width() {
        let v = Viewport::new(0.0, 0.25);
        assert_eq!(follow_target(&v, t(5000)), None);
    }

    #[test]
    fn in_view_includes_both_edges() {
        let v = vp(1000.0);
        assert!(playhead_in_view(&v, t(1000)));
        assert!(playhead_in_view(&v, t(5000)));
        assert!(!playhead_in_view(&v, t(999)));
        assert!(!playhead_in_view(&v, t(5001)));
    }

    #[test]
    fn follow_is_on_by_default() {
        let f = Follow::new();
        assert!(f.enabled());
        assert!(!f.is_paused());
    }

    #[test]
    fn step_scrolls_only_while_playing_and_enabled() {
        let v = vp(0.0);
        let mut f = Follow::new();
        assert_eq!(f.step(&v, t(3700), false), None);
        assert!(f.step(&v, t(3700), true).is_some());
        f.set_enabled(false);
        assert_eq!(f.step(&v, t(3700), true), None);
    }

    #[test]
    fn manual_scroll_while_playing_pauses_until_the_head_returns() {
        let mut f = Follow::new();
        assert_eq!(f.step(&vp(0.0), t(1000), true), None);
        // Nutzer scrollt weit nach rechts, der Kopf liegt links außerhalb.
        let away = vp(20_000.0);
        f.manual_scroll(&away, t(1000), true);
        assert!(f.is_paused());
        assert_eq!(f.step(&away, t(1200), true), None);
        assert!(f.is_paused());
        // Der Kopf ist wieder im Ausschnitt: das Mitlaufen gilt wieder.
        let back = vp(0.0);
        assert_eq!(f.step(&back, t(1400), true), None);
        assert!(!f.is_paused());
        assert!(f.step(&back, t(3700), true).is_some());
    }

    #[test]
    fn manual_scroll_with_the_head_still_visible_keeps_the_pause() {
        let mut f = Follow::new();
        f.step(&vp(0.0), t(1000), true);
        let v = vp(500.0);
        f.manual_scroll(&v, t(1000), true);
        assert!(f.is_paused());
        // Der Kopf läuft aus dem Bild: keine Folge, solange pausiert.
        assert_eq!(f.step(&v, t(5000), true), None);
        assert!(f.is_paused());
    }

    #[test]
    fn manual_scroll_that_brings_the_head_back_ends_the_pause() {
        let mut f = Follow::new();
        let away = vp(20_000.0);
        f.manual_scroll(&away, t(1000), true);
        f.manual_scroll(&vp(0.0), t(1000), true);
        assert!(!f.is_paused());
    }

    #[test]
    fn restarting_playback_ends_the_pause() {
        let mut f = Follow::new();
        f.step(&vp(0.0), t(0), true);
        f.manual_scroll(&vp(20_000.0), t(0), true);
        assert!(f.is_paused());
        assert_eq!(f.step(&vp(20_000.0), t(0), false), None);
        assert!(f.step(&vp(20_000.0), t(0), true).is_some());
        assert!(!f.is_paused());
    }

    #[test]
    fn toggling_resets_the_pause() {
        let mut f = Follow::new();
        f.manual_scroll(&vp(20_000.0), t(0), true);
        f.set_enabled(false);
        f.set_enabled(true);
        assert!(f.enabled());
        assert!(!f.is_paused());
    }

    #[test]
    fn manual_scroll_without_playback_or_with_follow_off_does_not_pause() {
        let mut f = Follow::new();
        f.manual_scroll(&vp(20_000.0), t(0), false);
        assert!(!f.is_paused());
        let mut g = Follow::new();
        g.set_enabled(false);
        g.manual_scroll(&vp(20_000.0), t(0), true);
        assert!(!g.is_paused());
    }

    #[test]
    fn a_loop_wrap_while_following_jumps_back_to_the_head() {
        let mut f = Follow::new();
        // Der Kopf lief bis rechts, der Ausschnitt steht bei 8000, dann Wrap auf Takt 2.
        let v = vp(8000.0);
        assert_eq!(f.step(&v, t(8000 + 1000), true), None);
        assert_eq!(f.step(&v, t(200), true), Some(0.0));
    }
}
