//! Die Takte des Songs in der Piano Roll, ohne gpui: Rasterlinien mit Taktzahlen passend zur Lage
//! des Clips und die Stelle des Abspielkopfs im Clip.
//!
//! Der [`Viewport`] der Piano Roll zählt ab dem Clipanfang. Ein Clip, der bei Takt 5 beginnt, zeigt
//! links die 5, einer mitten im Takt die Linien dort, wo der Song sie hat. Wechselt im Clip die
//! Taktart, folgen ihr Linien und Zahlen, eingerastet wird mit der Taktart am Clipanfang.

use rustdaw_model::{TempoMap, Tick};

use crate::timeline::viewport::{GridKind, Snap, Viewport};

/// Höhe des Lineals über dem Notenraster in Pixel.
pub const RULER_H: f32 = 20.0;

/// Eine senkrechte Linie des Rasters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RulerLine {
    /// Lage ab dem linken Rand des Rasters in Pixel.
    pub x: f64,
    /// Takt, Schlag oder Unterteilung.
    pub kind: GridKind,
    /// Takt des Songs, in dem die Linie liegt, ab 1.
    pub bar: u32,
    /// Ob im Lineal die Taktzahl steht.
    pub labeled: bool,
}

/// Lage von `start` in seinem Takt.
pub fn bar_phase(tempo: &TempoMap, start: Tick) -> Tick {
    let bar = tempo.tick_to_barbeat(start).bar;
    start.saturating_sub(tempo.bar_start_tick(bar))
}

/// Stelle des Abspielkopfs ab dem Clipanfang, `None` davor.
pub fn clip_position(playhead: Tick, clip_start: Tick) -> Option<Tick> {
    playhead.0.checked_sub(clip_start.0).map(Tick)
}

/// Die sichtbaren Linien eines Clips, der bei `clip_start` beginnt, von links nach rechts.
pub fn song_lines(
    viewport: &Viewport,
    clip_start: Tick,
    tempo: &TempoMap,
    snap: Snap,
) -> Vec<RulerLine> {
    let ppt = viewport.px_per_tick();
    let left = clip_start.0 as f64 + viewport.scroll_ticks();
    let right = left + viewport.width_px() / ppt;
    let sigs = tempo.time_sigs();
    let mut out = Vec::new();
    for (i, change) in sigs.iter().enumerate() {
        let start = tempo.bar_start_tick(change.bar);
        let end = sigs.get(i + 1).map(|next| tempo.bar_start_tick(next.bar));
        let from = left.max(start.0 as f64);
        let to = end.map_or(right, |end| right.min(end.0 as f64));
        if to < from {
            continue;
        }
        // Ein eigener Ausschnitt je Taktart, er zählt ab ihrem ersten Takt.
        let mut part = Viewport::new((to - from) * ppt, ppt);
        part.set_scroll_ticks(from - start.0 as f64);
        out.extend(
            part.grid_lines(change.sig, snap)
                .filter(|line| end.is_none_or(|end| start.saturating_add(line.tick) < end))
                .map(|line| RulerLine {
                    x: line.x + (from - left) * ppt,
                    kind: line.kind,
                    bar: change.bar.saturating_add(line.bar.saturating_sub(1)),
                    labeled: line.labeled,
                }),
        );
    }
    out
}

#[cfg(test)]
#[path = "ruler_tests.rs"]
mod tests;
