//! Tempo Spur der Zeitleiste ohne gpui (ADR 0041, Tempo Spur): Maßstab der Tempo Linie,
//! Treffertest der Punkte und Taktart Marker, Ziehen eines Punkts, neue Punkte, Menüeinträge
//! und das Anwenden einer Wahl auf die Tempo Karte.
//!
//! Alle Funktionen arbeiten auf einer Kopie der [`TempoMap`] und liefern die neue Karte. Die
//! Ansicht meldet daraus einen [`TempoEdit`] (`before` und `after`), der Besitzer wendet ihn an
//! und legt ihn in die Historie. Ein Zug ist ein Schritt, die Vorschau ändert das Projekt nicht.

use rustdaw_model::{MAX_BPM, MIN_BPM, Project, TempoCurve, TempoMap, Tick, TimeSig};

use super::looprange::snap_tick;
use super::viewport::{Snap, Viewport};
use crate::design::{TEMPO_LANE_H, TEMPO_PAD, TEMPO_SIG_H};
use crate::history::{Commands, Edit};
use rustdaw_protocol::Command;

/// Radius des Punkt Markers in Pixel.
pub const POINT_R: f32 = 4.0;
/// Fangradius um einen Punkt in Pixel.
pub const HIT_R: f32 = 8.0;
/// Weg in Pixel, bis aus einem Klick auf einen Punkt ein Zug wird.
pub const DRAG_SLOP_PX: f32 = 3.0;
/// Breite des Taktart Fähnchens in Pixel (Treffer und Zeichnung).
pub const SIG_FLAG_W: f32 = 30.0;
/// Hinweis im Streifen, solange nur der Punkt bei Tick 0 existiert.
pub const EMPTY_HINT: &str = "Doppelklick setzt einen Tempo Punkt";

/// Taktarten, die das Menü anbietet.
pub const SIG_CHOICES: [(u8, u8); 8] = [
    (2, 4),
    (3, 4),
    (4, 4),
    (5, 4),
    (6, 8),
    (7, 8),
    (9, 8),
    (12, 8),
];

/// Höhe der Fläche, in der die Tempo Linie liegt.
const PLOT_H: f32 = TEMPO_LANE_H - TEMPO_SIG_H - 2.0 * TEMPO_PAD;

/// Ob die Höhe `y` (lokal zur Zeitleiste) in der Tempo Spur liegt. `header_h` ist die Höhe des
/// ganzen Kopfbereichs, `master_h` die der Master Spur an dessen Ende.
pub fn in_lane(y: f32, header_h: f32, master_h: f32) -> bool {
    let bottom = header_h - master_h;
    y >= bottom - TEMPO_LANE_H && y < bottom
}

/// Der senkrechte Maßstab der Tempo Linie: welche BPM am unteren und oberen Rand der Fläche
/// liegen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    /// BPM am unteren Rand.
    pub lo: f64,
    /// BPM am oberen Rand.
    pub hi: f64,
}

impl Scale {
    /// Maßstab, der alle Punkte der Karte mit Luft zeigt: mindestens 20 BPM Spanne.
    pub fn for_map(map: &TempoMap) -> Scale {
        let (mut min, mut max) = (f64::MAX, f64::MIN);
        for p in map.tempo_points() {
            min = min.min(p.bpm);
            max = max.max(p.bpm);
        }
        if min > max {
            return Scale {
                lo: 110.0,
                hi: 130.0,
            };
        }
        let pad = ((max - min) * 0.25).max(10.0);
        Scale {
            lo: min - pad,
            hi: max + pad,
        }
    }

    /// BPM, die ein Pixel senkrechter Weg ausmacht.
    pub fn bpm_per_px(&self) -> f64 {
        (self.hi - self.lo) / f64::from(PLOT_H)
    }

    /// Höhe von `bpm` lokal zur Spur (0 ist der obere Rand), in die Fläche geklemmt.
    pub fn y(&self, bpm: f64) -> f32 {
        let span = (self.hi - self.lo).max(f64::EPSILON);
        let f = ((bpm - self.lo) / span).clamp(0.0, 1.0) as f32;
        TEMPO_PAD + PLOT_H * (1.0 - f)
    }
}

/// Was unter dem Zeiger liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Ein Tempo Punkt.
    Point(Tick),
    /// Ein Taktart Marker (Takt ab 1).
    Sig(u32),
    /// Nichts.
    None,
}

/// Obere Kante des Taktart Streifens lokal zur Spur.
pub fn sig_strip_top() -> f32 {
    TEMPO_LANE_H - TEMPO_SIG_H
}

/// Treffer bei `(x, y)`, `y` lokal zur Spur. Der Streifen unten gehört den Taktart Markern, darüber
/// den Punkten (der nächste innerhalb von [`HIT_R`]).
pub fn hit(map: &TempoMap, viewport: &Viewport, scale: &Scale, x: f32, y: f32) -> Hit {
    if !(x.is_finite() && y.is_finite()) {
        return Hit::None;
    }
    if y >= sig_strip_top() {
        return map
            .time_sigs()
            .iter()
            .rev()
            .find(|c| {
                let bx = viewport.tick_to_x(map.bar_start_tick(c.bar)) as f32;
                x >= bx - 2.0 && x < bx + SIG_FLAG_W
            })
            .map_or(Hit::None, |c| Hit::Sig(c.bar));
    }
    let mut best: Option<(f32, Tick)> = None;
    for p in map.tempo_points() {
        let dx = viewport.tick_to_x(p.tick) as f32 - x;
        let dy = scale.y(p.bpm) - y;
        let d = (dx * dx + dy * dy).sqrt();
        if d <= HIT_R && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, p.tick));
        }
    }
    best.map_or(Hit::None, |(_, t)| Hit::Point(t))
}

/// Takt (ab 1), in dem `x` liegt.
pub fn bar_at(map: &TempoMap, viewport: &Viewport, x: f32) -> u32 {
    map.tick_to_barbeat(viewport.x_to_tick(f64::from(x)))
        .bar
        .max(1)
}

/// Neue Karte mit einem Punkt bei `x` (auf `snap` gerastet, mit dem Tempo, das dort schon gilt).
/// `None` bei Tick 0 oder wenn dort schon ein Punkt liegt.
pub fn add_point(project: &Project, snap: Snap, viewport: &Viewport, x: f32) -> Option<TempoMap> {
    if !x.is_finite() {
        return None;
    }
    let map = &project.tempo_map;
    let tick = snap_tick(project, snap, viewport.x_to_tick(f64::from(x)));
    if tick == Tick::ZERO || map.tempo_points().iter().any(|p| p.tick == tick) {
        return None;
    }
    let mut out = map.clone();
    out.set_tempo(tick, map.tempo_at(tick).round().clamp(MIN_BPM, MAX_BPM));
    Some(out)
}

/// Liest ein Tempo aus dem Eingabefeld: Zahl mit Punkt oder Komma, auf [`MIN_BPM`] bis
/// [`MAX_BPM`] geklemmt. `None` bei Unsinn.
pub fn parse_bpm(text: &str) -> Option<f64> {
    let v: f64 = text.trim().replace(',', ".").parse().ok()?;
    (v.is_finite() && v > 0.0).then(|| v.clamp(MIN_BPM, MAX_BPM))
}

/// Text der Eingabe für das Tempo eines Punkts.
pub fn bpm_input_text(bpm: f64) -> String {
    let t = format!("{bpm:.2}");
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Neue Karte mit dem Tempo `bpm` am Punkt bei `tick`, `None` ohne Punkt oder ohne Änderung.
pub fn set_point_bpm(map: &TempoMap, tick: Tick, bpm: f64) -> Option<TempoMap> {
    if !map.tempo_points().iter().any(|p| p.tick == tick) {
        return None;
    }
    let mut out = map.clone();
    out.set_tempo(tick, bpm);
    (out != *map).then_some(out)
}

/// Ein laufender Zug an einem Tempo Punkt. Ziehen ändert das Tempo, mit Alt wandert der Punkt in
/// der Zeit (auf das Raster). Der Punkt bei Tick 0 bleibt zeitlich fest.
#[derive(Clone, Debug)]
pub struct TempoDrag {
    start: TempoMap,
    start_tick: Tick,
    tick: Tick,
    start_bpm: f64,
    bpm: f64,
    down: (f32, f32),
    /// Tick unter dem Zeiger beim Anfassen minus Tick des Punkts.
    grab: f64,
    scale: Scale,
    moved: bool,
}

impl TempoDrag {
    /// Beginnt den Zug am Punkt bei `tick`. `None`, wenn dort kein Punkt liegt.
    pub fn begin(map: &TempoMap, tick: Tick, x: f32, y: f32, viewport: &Viewport) -> Option<Self> {
        let point = map.tempo_points().iter().find(|p| p.tick == tick)?;
        Some(Self {
            start: map.clone(),
            start_tick: tick,
            tick,
            start_bpm: point.bpm,
            bpm: point.bpm,
            down: (x, y),
            grab: viewport.x_to_tick_f64(f64::from(x)) - tick.0 as f64,
            scale: Scale::for_map(map),
            moved: false,
        })
    }

    /// Der Maßstab beim Anfassen, die Vorschau zeichnet damit.
    pub fn scale(&self) -> Scale {
        self.scale
    }

    /// Ob der Zeiger schon weiter als die Klickschwelle weg ist.
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Nimmt eine Mausbewegung auf. Ohne `alt` folgt das Tempo der Höhe (ganze BPM), mit `alt`
    /// folgt der Tick dem Zeiger, gerastet auf `snap`. Ein Ziel ohne Platz (Tick 0 oder ein
    /// anderer Punkt) lässt den Tick, wo er war.
    pub fn update(
        &mut self,
        project: &Project,
        snap: Snap,
        viewport: &Viewport,
        x: f32,
        y: f32,
        alt: bool,
    ) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        if !self.moved {
            if (x - self.down.0).abs() <= DRAG_SLOP_PX && (y - self.down.1).abs() <= DRAG_SLOP_PX {
                return;
            }
            self.moved = true;
        }
        if alt {
            if self.start_tick == Tick::ZERO {
                return;
            }
            let raw = (viewport.x_to_tick_f64(f64::from(x)) - self.grab).max(0.0);
            let target = snap_tick(project, snap, Tick(raw.round() as u64));
            let taken = self
                .start
                .tempo_points()
                .iter()
                .any(|p| p.tick == target && p.tick != self.start_tick);
            if target != Tick::ZERO && !taken {
                self.tick = target;
            }
        } else {
            let bpm = self.start_bpm + f64::from(self.down.1 - y) * self.scale.bpm_per_px();
            self.bpm = bpm.round().clamp(MIN_BPM, MAX_BPM);
        }
    }

    /// Tick und Tempo des Punkts im Moment.
    pub fn current(&self) -> (Tick, f64) {
        (self.tick, self.bpm)
    }

    /// Die Karte mit dem bewegten Punkt.
    pub fn preview(&self) -> TempoMap {
        let mut map = self.start.clone();
        if self.tick != self.start_tick {
            map.move_tempo(self.start_tick, self.tick);
        }
        map.set_tempo(self.tick, self.bpm);
        map
    }

    /// Ergebnis beim Loslassen, `None` ohne echten Zug oder ohne Änderung.
    pub fn finish(&self) -> Option<TempoMap> {
        if !self.moved {
            return None;
        }
        let out = self.preview();
        (out != self.start).then_some(out)
    }
}

/// Eine Wahl im Menü der Tempo Spur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Verlauf des Punkts bei `tick` setzen.
    Curve(Tick, TempoCurve),
    /// Punkt bei `tick` löschen.
    DeletePoint(Tick),
    /// Taktart ab Takt `bar` setzen.
    Sig(u32, TimeSig),
    /// Taktart Wechsel bei Takt `bar` entfernen.
    RemoveSig(u32),
}

/// Ein Eintrag im Menü.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Text.
    pub label: String,
    /// Was die Wahl tut.
    pub action: Action,
    /// Trägt einen Haken (aktueller Wert).
    pub checked: bool,
    /// Wählbar.
    pub enabled: bool,
}

/// Menü eines Tempo Punkts: Step, Linear, Löschen. Linear gibt es nicht beim letzten Punkt (kein
/// Ziel), Löschen nicht bei Tick 0.
pub fn point_menu(map: &TempoMap, tick: Tick) -> Vec<Entry> {
    let points = map.tempo_points();
    let Some(ix) = points.iter().position(|p| p.tick == tick) else {
        return Vec::new();
    };
    let curve = points[ix].curve;
    let last = ix + 1 == points.len();
    vec![
        Entry {
            label: "Step (Sprung)".into(),
            action: Action::Curve(tick, TempoCurve::Step),
            checked: curve == TempoCurve::Step,
            enabled: true,
        },
        Entry {
            label: "Linear (Rampe)".into(),
            action: Action::Curve(tick, TempoCurve::Linear),
            checked: curve == TempoCurve::Linear,
            enabled: !last,
        },
        Entry {
            label: "Löschen".into(),
            action: Action::DeletePoint(tick),
            checked: false,
            enabled: tick != Tick::ZERO,
        },
    ]
}

/// Menü der Taktart ab Takt `bar`: die gängigen Taktarten und das Entfernen eines Wechsels.
pub fn sig_menu(map: &TempoMap, bar: u32) -> Vec<Entry> {
    let bar = bar.max(1);
    let now = map.time_sig_at_bar(bar);
    let mut out: Vec<Entry> = SIG_CHOICES
        .iter()
        .filter_map(|&(n, d)| TimeSig::new(n, d).ok())
        .map(|sig| Entry {
            label: format!("{}/{}", sig.num(), sig.den()),
            action: Action::Sig(bar, sig),
            checked: sig == now,
            enabled: true,
        })
        .collect();
    out.push(Entry {
        label: "Wechsel entfernen".into(),
        action: Action::RemoveSig(bar),
        checked: false,
        enabled: bar > 1 && map.time_sigs().iter().any(|c| c.bar == bar),
    });
    out
}

/// Titel des Taktart Menüs.
pub fn sig_menu_title(bar: u32) -> String {
    format!("Taktart ab Takt {}", bar.max(1))
}

/// Wendet eine Wahl an. `None`, wenn sich die Karte nicht ändert.
pub fn apply(map: &TempoMap, action: Action) -> Option<TempoMap> {
    let mut out = map.clone();
    match action {
        Action::Curve(tick, curve) => out.set_curve(tick, curve),
        Action::DeletePoint(tick) => {
            out.remove_tempo(tick);
        }
        Action::Sig(bar, sig) => out.set_time_sig(bar, sig),
        Action::RemoveSig(bar) => {
            out.remove_time_sig(bar);
        }
    }
    (out != *map).then_some(out)
}

/// Eine Änderung der Tempo Karte, ein Schritt der Historie. Das Wiederherstellen schickt der
/// Besitzer als neuen Stand an die Engine (ADR 0041, ADR 0019): `SetTempo` für das Tempo bei
/// Tick 0 hält die Transportleiste, die übrigen Punkte gehen mit dem Stand des Songs.
#[derive(Clone, Debug, PartialEq)]
pub struct TempoEdit {
    /// Die Karte vor der Änderung.
    pub before: TempoMap,
    /// Die Karte danach.
    pub after: TempoMap,
}

impl TempoEdit {
    /// Tempo am Anfang des Songs, das die Transportleiste zeigt.
    fn start_bpm(map: &TempoMap) -> f32 {
        map.tempo_at(Tick::ZERO) as f32
    }
}

impl Edit for TempoEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + crate::history_size::tempo_map_heap(&self.before)
            + crate::history_size::tempo_map_heap(&self.after)
    }

    fn apply(&self, out: &mut Commands) {
        if Self::start_bpm(&self.before) != Self::start_bpm(&self.after) {
            out.push(Command::SetTempo {
                bpm: Self::start_bpm(&self.after),
            });
        }
    }

    fn revert(&self, out: &mut Commands) {
        if Self::start_bpm(&self.before) != Self::start_bpm(&self.after) {
            out.push(Command::SetTempo {
                bpm: Self::start_bpm(&self.before),
            });
        }
    }

    fn apply_project(&self, project: &mut Project) {
        project.tempo_map = self.after.clone();
    }

    fn revert_project(&self, project: &mut Project) {
        project.tempo_map = self.before.clone();
    }

    fn label(&self) -> String {
        let (b, a) = (&self.before, &self.after);
        let (nb, na) = (b.tempo_points().len(), a.tempo_points().len());
        if na > nb {
            "Tempo Punkt setzen".into()
        } else if na < nb {
            "Tempo Punkt löschen".into()
        } else if b.time_sigs() != a.time_sigs() {
            "Taktart ändern".into()
        } else {
            "Tempo ändern".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: u64 = 3840;

    fn vp() -> Viewport {
        // Ein Takt sind 96 Pixel.
        Viewport::new(1200.0, 0.025)
    }

    fn x_of(tick: u64) -> f32 {
        vp().tick_to_x(Tick(tick)) as f32
    }

    fn project(points: &[(u64, f64)]) -> Project {
        let mut p = Project::new("t");
        for &(t, bpm) in points {
            p.tempo_map.set_tempo(Tick(t), bpm);
        }
        p
    }

    #[test]
    fn the_scale_keeps_every_point_inside_the_plot() {
        let p = project(&[(0, 90.0), (BAR, 150.0)]);
        let s = Scale::for_map(&p.tempo_map);
        for bpm in [90.0, 150.0] {
            let y = s.y(bpm);
            assert!(y > TEMPO_PAD && y < TEMPO_PAD + PLOT_H, "{bpm}: {y}");
        }
        assert!(s.y(150.0) < s.y(90.0), "schneller liegt höher");
        assert_eq!(s.y(1000.0), TEMPO_PAD, "geklemmt oben");
        assert_eq!(s.y(1.0), TEMPO_PAD + PLOT_H, "geklemmt unten");
    }

    #[test]
    fn a_single_point_scale_spans_at_least_twenty_bpm() {
        let s = Scale::for_map(&TempoMap::default());
        assert!(s.hi - s.lo >= 20.0);
        assert!((s.y(120.0) - (TEMPO_PAD + PLOT_H / 2.0)).abs() < 0.01);
    }

    #[test]
    fn a_click_on_a_point_hits_it_and_one_far_away_does_not() {
        let p = project(&[(0, 100.0), (BAR, 140.0)]);
        let m = &p.tempo_map;
        let s = Scale::for_map(m);
        let (x, y) = (x_of(BAR), s.y(140.0));
        assert_eq!(hit(m, &vp(), &s, x + 3.0, y - 2.0), Hit::Point(Tick(BAR)));
        assert_eq!(hit(m, &vp(), &s, x + HIT_R + 2.0, y), Hit::None);
        assert_eq!(hit(m, &vp(), &s, x, y + HIT_R + 2.0), Hit::None);
        assert_eq!(
            hit(m, &vp(), &s, x_of(0), s.y(100.0)),
            Hit::Point(Tick::ZERO)
        );
        assert_eq!(hit(m, &vp(), &s, f32::NAN, 1.0), Hit::None);
    }

    #[test]
    fn the_nearest_of_two_close_points_wins() {
        let p = project(&[(0, 100.0), (60, 100.0)]);
        let s = Scale::for_map(&p.tempo_map);
        let y = s.y(100.0);
        // 60 Ticks sind 1,5 Pixel: der Punkt rechts ist näher.
        assert_eq!(
            hit(&p.tempo_map, &vp(), &s, x_of(60) + 0.5, y),
            Hit::Point(Tick(60))
        );
    }

    #[test]
    fn the_strip_at_the_bottom_hits_time_signature_flags() {
        let mut p = project(&[]);
        p.tempo_map
            .set_time_sig(3, TimeSig::new(3, 4).expect("3/4"));
        let m = &p.tempo_map;
        let s = Scale::for_map(m);
        let y = sig_strip_top() + 3.0;
        assert_eq!(hit(m, &vp(), &s, x_of(2 * BAR) + 10.0, y), Hit::Sig(3));
        assert_eq!(hit(m, &vp(), &s, x_of(0) + 5.0, y), Hit::Sig(1));
        assert_eq!(hit(m, &vp(), &s, x_of(BAR) + 5.0, y), Hit::None);
        // Oberhalb des Streifens zählen Marker nicht.
        assert_eq!(hit(m, &vp(), &s, x_of(2 * BAR) + 10.0, 5.0), Hit::None);
    }

    #[test]
    fn lane_membership_ends_above_the_master_lane() {
        let header = 200.0;
        assert!(in_lane(header - 1.0, header, 0.0));
        assert!(in_lane(header - TEMPO_LANE_H, header, 0.0));
        assert!(!in_lane(header - TEMPO_LANE_H - 1.0, header, 0.0));
        assert!(
            !in_lane(header - 1.0, header, 40.0),
            "Master liegt darunter"
        );
        assert!(in_lane(header - 41.0, header, 40.0));
    }

    #[test]
    fn dragging_up_raises_the_tempo_in_whole_bpm_within_the_limits() {
        let p = project(&[(0, 120.0)]);
        let s = Scale::for_map(&p.tempo_map);
        let (x, y) = (x_of(0), s.y(120.0));
        let mut d = TempoDrag::begin(&p.tempo_map, Tick::ZERO, x, y, &vp()).expect("Punkt");
        d.update(&p, Snap::Bar, &vp(), x, y - 5.0, false);
        let (tick, bpm) = d.current();
        assert_eq!(tick, Tick::ZERO);
        assert_eq!(bpm, (120.0 + 5.0 * s.bpm_per_px()).round());
        assert!(bpm > 120.0 && bpm.fract() == 0.0);
        d.update(&p, Snap::Bar, &vp(), x, y - 5000.0, false);
        assert_eq!(d.current().1, MAX_BPM);
        d.update(&p, Snap::Bar, &vp(), x, y + 5000.0, false);
        assert_eq!(d.current().1, MIN_BPM);
    }

    #[test]
    fn a_small_wobble_is_a_click_not_a_drag() {
        let p = project(&[(0, 120.0)]);
        let (x, y) = (x_of(0), 20.0);
        let mut d = TempoDrag::begin(&p.tempo_map, Tick::ZERO, x, y, &vp()).expect("Punkt");
        d.update(&p, Snap::Bar, &vp(), x + 2.0, y - 2.0, false);
        assert!(!d.moved());
        assert_eq!(d.finish(), None);
    }

    #[test]
    fn alt_drag_moves_the_point_in_time_onto_the_grid() {
        let p = project(&[(0, 100.0), (BAR, 140.0)]);
        let s = Scale::for_map(&p.tempo_map);
        let (x, y) = (x_of(BAR), s.y(140.0));
        let mut d = TempoDrag::begin(&p.tempo_map, Tick(BAR), x, y, &vp()).expect("Punkt");
        // 1,4 Takt weiter, Raster Takt: der Punkt landet bei Takt 3 (Rundung auf nächsten Takt 2).
        d.update(&p, Snap::Bar, &vp(), x + 96.0 * 1.4, y, true);
        let (tick, bpm) = d.current();
        assert_eq!(tick, Tick(2 * BAR));
        assert_eq!(bpm, 140.0, "Tempo bleibt beim Verschieben");
        let out = d.finish().expect("Änderung");
        let pts: Vec<(u64, f64)> = out
            .tempo_points()
            .iter()
            .map(|p| (p.tick.0, p.bpm))
            .collect();
        assert_eq!(pts, vec![(0, 100.0), (2 * BAR, 140.0)]);
    }

    #[test]
    fn the_point_at_tick_zero_never_moves_in_time() {
        let p = project(&[(0, 100.0), (BAR, 140.0)]);
        let s = Scale::for_map(&p.tempo_map);
        let (x, y) = (x_of(0), s.y(100.0));
        let mut d = TempoDrag::begin(&p.tempo_map, Tick::ZERO, x, y, &vp()).expect("Punkt");
        d.update(&p, Snap::Bar, &vp(), x + 300.0, y, true);
        assert_eq!(d.current().0, Tick::ZERO);
        assert_eq!(d.finish(), None);
    }

    #[test]
    fn a_point_does_not_move_onto_another_or_onto_tick_zero() {
        let p = project(&[(0, 100.0), (BAR, 140.0), (2 * BAR, 90.0)]);
        let s = Scale::for_map(&p.tempo_map);
        let (x, y) = (x_of(BAR), s.y(140.0));
        let mut d = TempoDrag::begin(&p.tempo_map, Tick(BAR), x, y, &vp()).expect("Punkt");
        d.update(&p, Snap::Bar, &vp(), x + 96.0, y, true);
        assert_eq!(d.current().0, Tick(BAR), "Takt 3 ist belegt");
        d.update(&p, Snap::Bar, &vp(), x - 96.0, y, true);
        assert_eq!(d.current().0, Tick(BAR), "Tick 0 ist belegt");
    }

    #[test]
    fn a_double_click_adds_a_snapped_point_with_the_current_tempo() {
        let p = project(&[(0, 100.0), (2 * BAR, 140.0)]);
        let out = add_point(&p, Snap::Bar, &vp(), x_of(BAR) + 7.0).expect("neuer Punkt");
        assert_eq!(out.tempo_points().len(), 3);
        assert_eq!(out.tempo_points()[1].tick, Tick(BAR));
        assert_eq!(out.tempo_points()[1].bpm, 100.0);
        assert_eq!(
            add_point(&p, Snap::Bar, &vp(), x_of(2 * BAR) + 2.0),
            None,
            "belegt"
        );
        assert_eq!(
            add_point(&p, Snap::Bar, &vp(), x_of(0) + 2.0),
            None,
            "Tick 0"
        );
        assert_eq!(add_point(&p, Snap::Bar, &vp(), f32::NAN), None);
    }

    #[test]
    fn typed_tempo_is_parsed_with_comma_and_clamped() {
        assert_eq!(parse_bpm("128"), Some(128.0));
        assert_eq!(parse_bpm(" 97,5 "), Some(97.5));
        assert_eq!(parse_bpm("5"), Some(MIN_BPM));
        assert_eq!(parse_bpm("9999"), Some(MAX_BPM));
        assert_eq!(parse_bpm(""), None);
        assert_eq!(parse_bpm("abc"), None);
        assert_eq!(parse_bpm("-3"), None);
        assert_eq!(bpm_input_text(120.0), "120");
        assert_eq!(bpm_input_text(97.5), "97.5");
    }

    #[test]
    fn setting_a_point_tempo_changes_only_that_point() {
        let p = project(&[(0, 100.0), (BAR, 140.0)]);
        let out = set_point_bpm(&p.tempo_map, Tick(BAR), 150.0).expect("Änderung");
        assert_eq!(out.tempo_at(Tick(BAR)), 150.0);
        assert_eq!(out.tempo_at(Tick::ZERO), 100.0);
        assert_eq!(set_point_bpm(&p.tempo_map, Tick(BAR), 140.0), None);
        assert_eq!(set_point_bpm(&p.tempo_map, Tick(5), 140.0), None);
    }

    #[test]
    fn the_point_menu_offers_step_linear_and_delete() {
        let p = project(&[(0, 100.0), (BAR, 140.0)]);
        let first = point_menu(&p.tempo_map, Tick::ZERO);
        assert!(first[0].checked && first[0].enabled);
        assert!(first[1].enabled, "Rampe zum nächsten Punkt");
        assert!(!first[2].enabled, "Tick 0 bleibt");
        let last = point_menu(&p.tempo_map, Tick(BAR));
        assert!(!last[1].enabled, "kein Ziel beim letzten Punkt");
        assert!(last[2].enabled);
        assert!(point_menu(&p.tempo_map, Tick(5)).is_empty());
    }

    #[test]
    fn menu_actions_change_the_curve_and_delete_points() {
        let p = project(&[(0, 100.0), (BAR, 140.0)]);
        let m = &p.tempo_map;
        let lin = apply(m, Action::Curve(Tick::ZERO, TempoCurve::Linear)).expect("Linear");
        assert_eq!(lin.tempo_points()[0].curve, TempoCurve::Linear);
        assert_eq!(
            apply(&lin, Action::Curve(Tick::ZERO, TempoCurve::Linear)),
            None
        );
        let gone = apply(m, Action::DeletePoint(Tick(BAR))).expect("gelöscht");
        assert_eq!(gone.tempo_points().len(), 1);
        assert_eq!(
            apply(m, Action::DeletePoint(Tick::ZERO)),
            None,
            "Tick 0 bleibt"
        );
    }

    #[test]
    fn time_signature_choices_set_and_remove_changes() {
        let m = TempoMap::default();
        let menu = sig_menu(&m, 3);
        assert!(menu.iter().any(|e| e.label == "4/4" && e.checked));
        let seven = menu.iter().find(|e| e.label == "7/8").expect("7/8").action;
        let out = apply(&m, seven).expect("Wechsel");
        assert_eq!(out.time_sig_at_bar(3), TimeSig::new(7, 8).expect("7/8"));
        assert_eq!(out.time_sig_at_bar(2), TimeSig::COMMON);
        let removable = sig_menu(&out, 3);
        assert!(removable.last().is_some_and(|e| e.enabled));
        let back = apply(&out, Action::RemoveSig(3)).expect("entfernt");
        assert_eq!(back, m);
        assert!(
            !sig_menu(&m, 1).last().is_some_and(|e| e.enabled),
            "Takt 1 bleibt"
        );
        assert_eq!(apply(&m, Action::RemoveSig(1)), None);
        assert_eq!(
            apply(&m, Action::Sig(3, TimeSig::COMMON)),
            Some({
                let mut x = m.clone();
                x.set_time_sig(3, TimeSig::COMMON);
                x
            })
        );
    }

    #[test]
    fn a_tempo_edit_applies_reverts_and_names_itself() {
        let before = TempoMap::default();
        let mut after = before.clone();
        after.set_tempo(Tick(BAR), 90.0);
        let e = TempoEdit {
            before: before.clone(),
            after: after.clone(),
        };
        let mut p = Project::new("t");
        e.apply_project(&mut p);
        assert_eq!(p.tempo_map, after);
        e.revert_project(&mut p);
        assert_eq!(p.tempo_map, before);
        let mut cmds = Commands::new();
        e.apply(&mut cmds);
        assert!(cmds.is_empty(), "Tempo bei Tick 0 gleich: kein Befehl");
        assert_eq!(e.label(), "Tempo Punkt setzen");
    }

    #[test]
    fn a_tempo_edit_at_tick_zero_sends_the_transport_tempo_both_ways() {
        let before = TempoMap::default();
        let mut after = before.clone();
        after.set_tempo(Tick::ZERO, 90.0);
        let e = TempoEdit { before, after };
        let (mut a, mut r) = (Commands::new(), Commands::new());
        e.apply(&mut a);
        e.revert(&mut r);
        assert_eq!(a, vec![Command::SetTempo { bpm: 90.0 }]);
        assert_eq!(r, vec![Command::SetTempo { bpm: 120.0 }]);
        assert_eq!(e.label(), "Tempo ändern");
    }

    #[test]
    fn a_gesture_is_one_history_step() {
        use crate::history::History;
        let mut project = project(&[(0, 100.0), (BAR, 140.0)]);
        let s = Scale::for_map(&project.tempo_map);
        let (x, y) = (x_of(BAR), s.y(140.0));
        let mut d = TempoDrag::begin(&project.tempo_map, Tick(BAR), x, y, &vp()).expect("Punkt");
        // Viele Bewegungen, ein Ergebnis.
        for dy in 4..20 {
            d.update(&project, Snap::Bar, &vp(), x, y - dy as f32, false);
        }
        let before = project.tempo_map.clone();
        let after = d.finish().expect("Änderung");
        let edit = TempoEdit {
            before: before.clone(),
            after: after.clone(),
        };
        edit.apply_project(&mut project);
        let mut h = History::new();
        h.push(edit);
        assert_eq!(project.tempo_map, after);
        h.undo_in(&mut project);
        assert_eq!(project.tempo_map, before, "ein Undo genügt");
        h.redo_in(&mut project);
        assert_eq!(project.tempo_map, after);
        assert!(h.undo_in(&mut project).is_some());
        assert!(h.undo_in(&mut project).is_none(), "nur ein Schritt");
    }
}
