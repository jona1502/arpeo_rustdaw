//! Automation Zeilen der Zeitleiste ohne gpui (ADR 0040, Oberfläche und Undo): Maßstab zwischen
//! Wert und Höhe, Treffertest von Punkten und Segmenten, Punkt setzen, Ziehen, Rahmenauswahl,
//! Biegen, Kurvenform, Anzeige der Werte und die Linie zum Zeichnen.
//!
//! Alle Funktionen arbeiten auf einer Kopie der [`AutoLane`] und liefern die neue Lane. Die
//! Ansicht meldet daraus ein [`LaneEdit`](super::autolane_edit::LaneEdit) mit `before` und
//! `after`, der Besitzer wendet es an und legt es in die Historie. Ein Zug ist ein Schritt, die
//! Vorschau ändert das Projekt nicht.
//!
//! Werte der Lane sind normalisiert (0 bis 1). Lautstärke läuft über [`Scale::Level`] (dieselbe
//! Kennlinie wie Fader und Spurkopf Regler, der Wert ist der Anteil der Bahn), Pan über
//! [`Scale::Pan`] (`pan = 2 * Wert - 1`).

use rustdaw_model::{AutoLane, AutoMode, AutoPoint, AutoTarget, PointCurve, Project, Tick, Track};

use super::looprange::snap_tick;
use super::viewport::{Snap, Viewport};
use crate::design::LANE_PAD;
use crate::mixer::format_db;
use crate::widgets::slider::Scale;

/// Radius des Punkt Markers in Pixel.
pub const POINT_R: f32 = 4.0;
/// Fangradius um einen Punkt in Pixel.
pub const HIT_R: f32 = 8.0;
/// Senkrechter Fangabstand zur Kurve eines Segments in Pixel.
pub const SEGMENT_HIT: f32 = 6.0;
/// Weg in Pixel, bis aus einem Klick ein Zug wird.
pub const DRAG_SLOP_PX: f32 = 3.0;
/// Weg in Pixel, der das Biegen eines Segments von ganz gerade bis ganz gebogen (Betrag 1)
/// durchläuft.
pub const BEND_PX: f32 = 60.0;
/// Hinweis in einer leeren Lane.
pub const EMPTY_HINT: &str = "Klick setzt einen Punkt";
/// Schritt der Linie in Pixel, an dem sie gezeichnet wird.
const LINE_STEP_PX: f32 = 2.0;
/// Wie weit die Linie über den sichtbaren Rand hinaus gerechnet wird.
const LINE_MARGIN_PX: f32 = 50.0;

/// Ziele, die die Oberfläche als Zeile anbietet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneKind {
    /// Lautstärke der Spur.
    Volume,
    /// Pan der Spur.
    Pan,
}

impl LaneKind {
    /// Alle Arten in der Reihenfolge des Menüs.
    pub const ALL: [LaneKind; 2] = [LaneKind::Volume, LaneKind::Pan];

    /// Art und Spur des Ziels, `None` für Ziele, die diese Oberfläche nicht zeigt.
    pub fn of(target: AutoTarget) -> Option<(LaneKind, rustdaw_model::TrackId)> {
        match target {
            AutoTarget::TrackVolume(t) => Some((LaneKind::Volume, t)),
            AutoTarget::TrackPan(t) => Some((LaneKind::Pan, t)),
            _ => None,
        }
    }

    /// Das Ziel dieser Art auf `track`.
    pub fn target(self, track: rustdaw_model::TrackId) -> AutoTarget {
        match self {
            Self::Volume => AutoTarget::TrackVolume(track),
            Self::Pan => AutoTarget::TrackPan(track),
        }
    }

    /// Name für Zeile und Menü.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Volume => "Lautstärke",
            Self::Pan => "Pan",
        }
    }

    /// Die Kennlinie der Anzeige.
    pub fn scale(self) -> Scale {
        match self {
            Self::Volume => Scale::Level,
            Self::Pan => Scale::Pan,
        }
    }

    /// Der normalisierte Wert, den die Spur ohne Lane hat (fester Wert des Faders oder Pans).
    pub fn fixed_value(self, track: &Track) -> f32 {
        match self {
            Self::Volume => Scale::Level.to_frac(track.volume_db),
            Self::Pan => Scale::Pan.to_frac(track.pan),
        }
    }

    /// Der Wert in der Einheit des Ziels als Text: `-6.0 dB`, `-inf dB` oder `L 35 %`, `C`,
    /// `R 100 %`.
    pub fn value_text(self, value: f32) -> String {
        match self {
            Self::Volume => format!("{} dB", format_db(Scale::Level.from_frac(value))),
            Self::Pan => {
                let pan = Scale::Pan.from_frac(value);
                let percent = (pan.abs() * 100.0).round() as u32;
                match percent {
                    0 => "C".to_owned(),
                    n if pan < 0.0 => format!("L {n} %"),
                    n => format!("R {n} %"),
                }
            }
        }
    }
}

/// Art der Lane, `None` bei einem Ziel, das die Oberfläche nicht zeigt.
pub fn kind_of(lane: &AutoLane) -> Option<LaneKind> {
    LaneKind::of(lane.target).map(|(kind, _)| kind)
}

/// Höhe der Fläche, in der die Kurve liegt, bei einer Zeile der Höhe `h`.
fn plot_h(h: f32) -> f32 {
    (h - 2.0 * LANE_PAD).max(1.0)
}

fn clamp01(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Höhe von `value` lokal zur Zeile (0 ist der obere Rand): 1 liegt oben, 0 unten.
pub fn value_y(value: f32, h: f32) -> f32 {
    LANE_PAD + plot_h(h) * (1.0 - clamp01(value))
}

/// Wert zur Höhe `y` lokal zur Zeile, auf 0 bis 1 geklemmt. Das Gegenstück zu [`value_y`].
pub fn y_value(y: f32, h: f32) -> f32 {
    if !y.is_finite() {
        return 0.0;
    }
    clamp01(1.0 - (y - LANE_PAD) / plot_h(h))
}

/// Was unter dem Zeiger liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Ein Punkt (sein Tick).
    Point(Tick),
    /// Die Kurve zwischen dem Punkt bei diesem Tick und dem nächsten.
    Segment(Tick),
    /// Nichts.
    None,
}

fn point_xy(p: &AutoPoint, viewport: &Viewport, h: f32) -> (f32, f32) {
    (viewport.tick_to_x(p.tick) as f32, value_y(p.value, h))
}

/// Treffer bei `(x, y)`, beide lokal zur Zeile der Höhe `h`. Ein Punkt (der nächste innerhalb
/// von [`HIT_R`]) geht vor der Kurve, die Kurve gilt zwischen zwei Punkten nur, solange `y` höchstens
/// [`SEGMENT_HIT`] von ihrem Wert (`AutoLane::value_at`) entfernt liegt.
pub fn hit(lane: &AutoLane, viewport: &Viewport, h: f32, x: f32, y: f32) -> Hit {
    if !(x.is_finite() && y.is_finite()) {
        return Hit::None;
    }
    let mut best: Option<(f32, Tick)> = None;
    for p in &lane.points {
        let (px, py) = point_xy(p, viewport, h);
        let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
        if d <= HIT_R && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, p.tick));
        }
    }
    if let Some((_, tick)) = best {
        return Hit::Point(tick);
    }
    let tick = viewport.x_to_tick(f64::from(x));
    let right = lane.points.partition_point(|p| p.tick <= tick);
    let (Some(left_ix), Some(_)) = (right.checked_sub(1), lane.points.get(right)) else {
        return Hit::None;
    };
    let on_curve = lane
        .value_at(tick)
        .is_some_and(|v| (value_y(v, h) - y).abs() <= SEGMENT_HIT);
    if on_curve {
        lane.points
            .get(left_ix)
            .map_or(Hit::None, |p| Hit::Segment(p.tick))
    } else {
        Hit::None
    }
}

/// Neue Lane mit einem Punkt bei `x` (auf `snap` gerastet, ohne `free`) und dem Wert der Höhe
/// `y`. Ein Punkt nach einer Stufe (`Hold`) wird selbst eine Stufe, sonst ist er `Linear`.
/// `None`, wenn auf diesem Tick schon ein Punkt liegt, mit dem Tick zurück sonst.
pub fn add_point(
    lane: &AutoLane,
    project: &Project,
    snap: Snap,
    free: bool,
    viewport: &Viewport,
    h: f32,
    (x, y): (f32, f32),
) -> Option<(AutoLane, Tick)> {
    if !(x.is_finite() && y.is_finite()) {
        return None;
    }
    let raw = viewport.x_to_tick(f64::from(x));
    let tick = if free {
        raw
    } else {
        snap_tick(project, snap, raw)
    };
    if lane.points.iter().any(|p| p.tick == tick) {
        return None;
    }
    let before = lane.points.partition_point(|p| p.tick < tick);
    let curve = match before.checked_sub(1).and_then(|i| lane.points.get(i)) {
        Some(prev) if prev.curve == PointCurve::Hold => PointCurve::Hold,
        _ => PointCurve::Linear,
    };
    let mut out = lane.clone();
    out.insert_point(AutoPoint {
        tick,
        value: y_value(y, h),
        curve,
    });
    Some((out, tick))
}

/// Neue Lane ohne die Punkte bei `ticks`, `None` wenn keiner davon existiert.
pub fn delete_points(lane: &AutoLane, ticks: &[Tick]) -> Option<AutoLane> {
    let mut out = lane.clone();
    out.points.retain(|p| !ticks.contains(&p.tick));
    (out.points.len() != lane.points.len()).then_some(out)
}

/// Neue Lane mit dem Verlauf `curve` für das Segment, das beim Punkt bei `tick` beginnt. `None`
/// ohne den Punkt oder ohne Änderung.
pub fn set_curve(lane: &AutoLane, tick: Tick, curve: PointCurve) -> Option<AutoLane> {
    let mut out = lane.clone();
    let point = out.points.iter_mut().find(|p| p.tick == tick)?;
    point.curve = curve;
    (out != *lane).then_some(out)
}

/// Neue Lane mit dem anderen Modus: `Off` wird `Read` und umgekehrt (Touch, Latch und Write
/// gibt es in dieser Oberfläche nicht, sie zählen als `Read`).
pub fn toggle_mode(lane: &AutoLane) -> AutoLane {
    let mut out = lane.clone();
    out.mode = if lane.mode == AutoMode::Off {
        AutoMode::Read
    } else {
        AutoMode::Off
    };
    out
}

/// Ein Zug an einem oder mehreren Punkten. Der Tick des Hauptpunkts folgt dem Zeiger (auf das
/// Raster, ohne `free` frei), sein Wert der Höhe. Alle Punkte der Auswahl bewegen sich um
/// denselben Abstand, die Werte bleiben dabei in 0 bis 1.
#[derive(Clone, Debug)]
pub struct PointDrag {
    start: AutoLane,
    moving: Vec<AutoPoint>,
    primary: Tick,
    primary_value: f32,
    down: (f32, f32),
    /// Tick unter dem Zeiger beim Anfassen minus Tick des Hauptpunkts.
    grab_ticks: f64,
    /// Wert unter dem Zeiger beim Anfassen minus Wert des Hauptpunkts.
    grab_value: f32,
    h: f32,
    d_tick: i64,
    d_value: f32,
    moved: bool,
}

impl PointDrag {
    /// Beginnt den Zug am Punkt `primary`. `selection` sind die Ticks aller gewählten Punkte,
    /// `primary` gehört immer dazu. `None`, wenn es den Punkt nicht gibt.
    pub fn begin(
        lane: &AutoLane,
        selection: &[Tick],
        primary: Tick,
        viewport: &Viewport,
        h: f32,
        (x, y): (f32, f32),
    ) -> Option<Self> {
        let main = lane.points.iter().find(|p| p.tick == primary)?;
        let moving: Vec<AutoPoint> = lane
            .points
            .iter()
            .filter(|p| p.tick == primary || selection.contains(&p.tick))
            .copied()
            .collect();
        Some(Self {
            start: lane.clone(),
            moving,
            primary,
            primary_value: main.value,
            down: (x, y),
            grab_ticks: viewport.x_to_tick_f64(f64::from(x)) - primary.0 as f64,
            grab_value: y_value(y, h) - main.value,
            h,
            d_tick: 0,
            d_value: 0.0,
            moved: false,
        })
    }

    /// Ob der Zeiger schon weiter als die Klickschwelle weg ist.
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Nimmt eine Mausbewegung auf. `free` (Umschalt) lässt den Tick ohne Raster folgen.
    pub fn update(
        &mut self,
        project: &Project,
        snap: Snap,
        free: bool,
        viewport: &Viewport,
        (x, y): (f32, f32),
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
        let raw = (viewport.x_to_tick_f64(f64::from(x)) - self.grab_ticks)
            .round()
            .max(0.0);
        let raw = Tick(raw as u64);
        let target = if free {
            raw
        } else {
            snap_tick(project, snap, raw)
        };
        let delta = i64::try_from(target.0)
            .unwrap_or(i64::MAX)
            .saturating_sub(i64::try_from(self.primary.0).unwrap_or(i64::MAX));
        // Kein Punkt vor Tick 0.
        let first = self.moving.first().map_or(0, |p| p.tick.0);
        self.d_tick = delta.max(-i64::try_from(first).unwrap_or(i64::MAX));
        let lo = self.moving.iter().map(|p| p.value).fold(1.0_f32, f32::min);
        let hi = self.moving.iter().map(|p| p.value).fold(0.0_f32, f32::max);
        let wanted = y_value(y, self.h) - self.grab_value - self.primary_value;
        self.d_value = wanted.clamp(-lo, 1.0 - hi);
    }

    /// Tick und Wert des Hauptpunkts im Moment, für die Anzeige.
    pub fn current(&self) -> (Tick, f32) {
        (
            Tick(self.primary.0.saturating_add_signed(self.d_tick)),
            clamp01(self.primary_value + self.d_value),
        )
    }

    /// Die Ticks der bewegten Punkte im Moment (die neue Auswahl).
    pub fn selection(&self) -> Vec<Tick> {
        self.moving
            .iter()
            .map(|p| Tick(p.tick.0.saturating_add_signed(self.d_tick)))
            .collect()
    }

    /// Die Lane mit den bewegten Punkten. Ein Punkt, der auf einem anderen landet, ersetzt ihn.
    pub fn preview(&self) -> AutoLane {
        let mut lane = self.start.clone();
        for p in &self.moving {
            lane.remove_point(p.tick);
        }
        for p in &self.moving {
            lane.insert_point(AutoPoint {
                tick: Tick(p.tick.0.saturating_add_signed(self.d_tick)),
                value: clamp01(p.value + self.d_value),
                curve: p.curve,
            });
        }
        lane
    }

    /// Ergebnis beim Loslassen: die neue Lane, `None` ohne echten Zug oder ohne Änderung.
    pub fn finish(&self) -> Option<AutoLane> {
        if !self.moved {
            return None;
        }
        let out = self.preview();
        (out != self.start).then_some(out)
    }
}

/// Ein Zug im Segment mit Alt: biegt den Verlauf ([`PointCurve::Bend`]). Nach oben ziehen hebt
/// die Kurve in der Mitte an, nach unten senkt sie.
#[derive(Clone, Debug)]
pub struct BendDrag {
    start: AutoLane,
    tick: Tick,
    start_bend: f32,
    /// `1.0` bei steigendem, `-1.0` bei fallendem Segment.
    direction: f32,
    down_y: f32,
    bend: f32,
    moved: bool,
}

impl BendDrag {
    /// Beginnt das Biegen des Segments, das beim Punkt `tick` beginnt. `None` ohne den Punkt,
    /// ohne Nachbarn rechts und bei einem Segment mit gleichen Werten (es gibt nichts zu biegen).
    pub fn begin(lane: &AutoLane, tick: Tick, y: f32) -> Option<Self> {
        let ix = lane.points.iter().position(|p| p.tick == tick)?;
        let a = lane.points.get(ix)?;
        let b = lane.points.get(ix + 1)?;
        let direction = if b.value > a.value {
            1.0
        } else if b.value < a.value {
            -1.0
        } else {
            return None;
        };
        let start_bend = match a.curve {
            PointCurve::Bend(v) if v.is_finite() => v.clamp(-1.0, 1.0),
            _ => 0.0,
        };
        Some(Self {
            start: lane.clone(),
            tick,
            start_bend,
            direction,
            down_y: y,
            bend: start_bend,
            moved: false,
        })
    }

    /// Nimmt eine Mausbewegung auf. Die Krümmung bleibt in -1 bis 1.
    pub fn update(&mut self, y: f32) {
        if !y.is_finite() {
            return;
        }
        if !self.moved {
            if (y - self.down_y).abs() <= DRAG_SLOP_PX {
                return;
            }
            self.moved = true;
        }
        // `shape` wächst mit der Krümmung: bei einem steigenden Segment liegt die Kurve dann
        // tiefer, bei einem fallenden höher. Nach oben ziehen soll sie anheben.
        let up = self.down_y - y;
        self.bend = (self.start_bend - self.direction * up / BEND_PX).clamp(-1.0, 1.0);
    }

    /// Die Krümmung im Moment.
    pub fn bend(&self) -> f32 {
        self.bend
    }

    /// Die Lane mit der gebogenen Kurve.
    pub fn preview(&self) -> AutoLane {
        if !self.moved {
            return self.start.clone();
        }
        set_curve(&self.start, self.tick, PointCurve::Bend(self.bend))
            .unwrap_or_else(|| self.start.clone())
    }

    /// Ergebnis beim Loslassen, `None` ohne echten Zug oder ohne Änderung.
    pub fn finish(&self) -> Option<AutoLane> {
        if !self.moved {
            return None;
        }
        set_curve(&self.start, self.tick, PointCurve::Bend(self.bend))
    }
}

/// Rahmen der Rahmenauswahl in einer Lane. Ohne Zug (Klick) setzt der Besitzer stattdessen einen
/// Punkt.
#[derive(Clone, Debug)]
pub struct Marquee {
    anchor: (f32, f32),
    cur: (f32, f32),
    base: Vec<Tick>,
    moved: bool,
}

impl Marquee {
    /// Beginnt bei `anchor`. `base` sind die schon gewählten Ticks, die bei `extend` (Umschalt
    /// oder Strg) erhalten bleiben.
    pub fn begin(anchor: (f32, f32), base: Vec<Tick>) -> Self {
        Self {
            anchor,
            cur: anchor,
            base,
            moved: false,
        }
    }

    /// Nimmt eine Mausbewegung auf.
    pub fn update(&mut self, at: (f32, f32)) {
        if !(at.0.is_finite() && at.1.is_finite()) {
            return;
        }
        if !self.moved
            && (at.0 - self.anchor.0).abs() <= DRAG_SLOP_PX
            && (at.1 - self.anchor.1).abs() <= DRAG_SLOP_PX
        {
            return;
        }
        self.moved = true;
        self.cur = at;
    }

    /// Ob der Rahmen schon aufgezogen wurde.
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Der Rahmen als `(links, oben, rechts, unten)`.
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        (
            self.anchor.0.min(self.cur.0),
            self.anchor.1.min(self.cur.1),
            self.anchor.0.max(self.cur.0),
            self.anchor.1.max(self.cur.1),
        )
    }

    /// Die Auswahl: alle Punkte im Rahmen, dazu die Ausgangsauswahl, wenn `keep_base`.
    pub fn selection(
        &self,
        lane: &AutoLane,
        viewport: &Viewport,
        h: f32,
        keep_base: bool,
    ) -> Vec<Tick> {
        let (l, t, r, b) = self.bounds();
        let mut out: Vec<Tick> = if keep_base {
            self.base
                .iter()
                .copied()
                .filter(|tick| lane.points.iter().any(|p| p.tick == *tick))
                .collect()
        } else {
            Vec::new()
        };
        for p in &lane.points {
            let (x, y) = point_xy(p, viewport, h);
            if x >= l && x <= r && y >= t && y <= b && !out.contains(&p.tick) {
                out.push(p.tick);
            }
        }
        out.sort();
        out
    }
}

/// Die Wahl der Punkte nach einem Klick auf den Punkt bei `tick`: mit `extend` wird er
/// umgeschaltet, sonst gewählt (eine Auswahl, die ihn schon enthält, bleibt für den Zug heil).
/// Gibt die neue Auswahl und zurück, ob der Punkt danach gewählt ist.
pub fn click_selection(current: &[Tick], tick: Tick, extend: bool) -> (Vec<Tick>, bool) {
    let selected = current.contains(&tick);
    match (extend, selected) {
        (true, true) => (
            current.iter().copied().filter(|t| *t != tick).collect(),
            false,
        ),
        (true, false) => {
            let mut out = current.to_vec();
            out.push(tick);
            out.sort();
            (out, true)
        }
        (false, true) => (current.to_vec(), true),
        (false, false) => (vec![tick], true),
    }
}

/// Ein Eintrag im Menü einer Lane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Verlauf des Segments setzen, das beim Punkt bei `tick` beginnt.
    Curve(Tick, PointCurve),
    /// Den Punkt bei `tick` löschen.
    DeletePoint(Tick),
    /// Alle gewählten Punkte löschen.
    DeleteSelected,
    /// Die ganze Lane entfernen.
    RemoveLane,
}

/// Eine Zeile des Menüs.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Text.
    pub label: String,
    /// Was die Wahl tut.
    pub action: Action,
    /// Trägt einen Haken (aktueller Wert).
    pub checked: bool,
}

/// Die Verläufe, die das Menü anbietet, in dieser Reihenfolge.
pub const CURVE_CHOICES: [(&str, PointCurve); 5] = [
    ("Hold (Stufe)", PointCurve::Hold),
    ("Linear", PointCurve::Linear),
    ("Ease In", PointCurve::EaseIn),
    ("Ease Out", PointCurve::EaseOut),
    ("S Kurve", PointCurve::SCurve),
];

/// Das Menü für `target`: bei einem Segment die Verläufe, bei einem Punkt Löschen (bei einem
/// gewählten Punkt alle gewählten), zuletzt immer "Lane entfernen".
pub fn menu(lane: &AutoLane, target: Hit, selected: &[Tick]) -> Vec<Entry> {
    let mut out = Vec::new();
    match target {
        Hit::Segment(tick) => {
            let current = lane.points.iter().find(|p| p.tick == tick).map(|p| p.curve);
            for (label, curve) in CURVE_CHOICES {
                out.push(Entry {
                    label: label.to_owned(),
                    action: Action::Curve(tick, curve),
                    checked: current == Some(curve),
                });
            }
        }
        Hit::Point(tick) => {
            let many = selected.len() > 1 && selected.contains(&tick);
            out.push(if many {
                Entry {
                    label: format!("{} Punkte löschen", selected.len()),
                    action: Action::DeleteSelected,
                    checked: false,
                }
            } else {
                Entry {
                    label: "Punkt löschen".to_owned(),
                    action: Action::DeletePoint(tick),
                    checked: false,
                }
            });
        }
        Hit::None => {}
    }
    out.push(Entry {
        label: "Lane entfernen".to_owned(),
        action: Action::RemoveLane,
        checked: false,
    });
    out
}

/// Wendet eine Wahl an. `None`, wenn sich die Lane nicht ändert (und bei `RemoveLane`, das der
/// Besitzer selbst erledigt).
pub fn apply(lane: &AutoLane, action: Action, selected: &[Tick]) -> Option<AutoLane> {
    match action {
        Action::Curve(tick, curve) => set_curve(lane, tick, curve),
        Action::DeletePoint(tick) => delete_points(lane, &[tick]),
        Action::DeleteSelected => delete_points(lane, selected),
        Action::RemoveLane => None,
    }
}

/// Die Linie der Lane als Punkte `(x, y)` lokal zur Zeile der Höhe `h` bei einer Breite
/// `width`. Sie folgt [`PointCurve::shape`] (dieselbe Formel wie `AutoLane::value_at`): vor
/// dem ersten und nach dem letzten Punkt waagrecht, bei `Hold` mit senkrechtem Sprung am nächsten
/// Punkt. Eine leere Lane ergibt eine waagrechte Linie auf `fixed` (der feste Wert der Spur).
pub fn polyline(
    lane: &AutoLane,
    viewport: &Viewport,
    h: f32,
    width: f32,
    fixed: f32,
) -> Vec<(f32, f32)> {
    let Some(first) = lane.points.first() else {
        let y = value_y(fixed, h);
        return vec![(0.0, y), (width, y)];
    };
    let Some(last) = lane.points.last() else {
        return Vec::new();
    };
    let (x0, y0) = point_xy(first, viewport, h);
    let mut out = vec![(x0.min(0.0), y0), (x0, y0)];
    let mut reached_right = false;
    for pair in lane.points.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let ((xa, ya), (xb, yb)) = (point_xy(a, viewport, h), point_xy(b, viewport, h));
        if xb < -LINE_MARGIN_PX {
            out.push((xb, yb));
            continue;
        }
        if xa > width + LINE_MARGIN_PX {
            reached_right = true;
            break;
        }
        if a.curve == PointCurve::Hold {
            out.push((xb, ya));
            out.push((xb, yb));
            continue;
        }
        let span = (xb - xa).max(f32::EPSILON);
        let t0 = ((-LINE_MARGIN_PX - xa) / span).clamp(0.0, 1.0);
        let t1 = ((width + LINE_MARGIN_PX - xa) / span).clamp(0.0, 1.0);
        let n = (((t1 - t0) * span / LINE_STEP_PX).ceil() as usize).clamp(1, 2048);
        for k in 0..=n {
            let t = t0 + (t1 - t0) * k as f32 / n as f32;
            let v = a.value + (b.value - a.value) * a.curve.shape(t);
            out.push((xa + span * t, value_y(v, h)));
        }
    }
    if !reached_right {
        let (xl, yl) = point_xy(last, viewport, h);
        out.push((width.max(xl), yl));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{LaneId, TrackId};

    const H: f32 = 64.0;

    fn vp() -> Viewport {
        // Ein Takt (3840 Ticks) sind 96 Pixel.
        Viewport::new(1200.0, 0.025)
    }

    fn x_of(tick: u64) -> f32 {
        vp().tick_to_x(Tick(tick)) as f32
    }

    fn pt(tick: u64, value: f32, curve: PointCurve) -> AutoPoint {
        AutoPoint {
            tick: Tick(tick),
            value,
            curve,
        }
    }

    fn lane(points: &[(u64, f32)]) -> AutoLane {
        let mut l = AutoLane::new(LaneId(0), AutoTarget::TrackVolume(TrackId(0)));
        for &(t, v) in points {
            l.insert_point(pt(t, v, PointCurve::Linear));
        }
        l
    }

    fn ticks(l: &AutoLane) -> Vec<u64> {
        l.points.iter().map(|p| p.tick.0).collect()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    // ---- Maßstab und Anzeige ----

    #[test]
    fn value_and_height_are_inverse_and_one_is_on_top() {
        for v in [0.0, 0.25, 0.5, 0.75, 1.0] {
            assert!(close(y_value(value_y(v, H), H), v), "{v}");
        }
        assert!(value_y(1.0, H) < value_y(0.0, H));
        assert_eq!(value_y(1.0, H), LANE_PAD);
        assert_eq!(value_y(0.0, H), H - LANE_PAD);
    }

    #[test]
    fn heights_outside_the_plot_clamp_to_zero_and_one() {
        assert_eq!(y_value(-50.0, H), 1.0);
        assert_eq!(y_value(500.0, H), 0.0);
        assert_eq!(y_value(f32::NAN, H), 0.0);
        assert_eq!(value_y(f32::NAN, H), value_y(0.0, H));
    }

    #[test]
    fn volume_text_follows_the_fader_curve() {
        let k = LaneKind::Volume;
        // 0,75 der Bahn sind 0 dB, 0,5 sind -12 dB, 1 sind +6 dB, 0 ist minus unendlich.
        assert_eq!(k.value_text(0.75), "0.0 dB");
        assert_eq!(k.value_text(0.5), "-12.0 dB");
        assert_eq!(k.value_text(1.0), "+6.0 dB");
        assert_eq!(k.value_text(0.0), "-inf dB");
        for v in [0.1, 0.33, 0.6, 0.9] {
            let db = Scale::Level.from_frac(v);
            assert_eq!(k.value_text(v), format!("{} dB", format_db(db)), "{v}");
        }
    }

    #[test]
    fn pan_text_is_two_times_value_minus_one() {
        let k = LaneKind::Pan;
        assert_eq!(k.value_text(0.5), "C");
        assert_eq!(k.value_text(0.0), "L 100 %");
        assert_eq!(k.value_text(1.0), "R 100 %");
        assert_eq!(k.value_text(0.325), "L 35 %");
        assert_eq!(k.value_text(0.75), "R 50 %");
        for v in [0.1, 0.3, 0.8] {
            assert!(close(Scale::Pan.from_frac(v), 2.0 * v - 1.0));
        }
    }

    #[test]
    fn the_fixed_value_is_the_normalised_track_value() {
        let mut t = Track::new(
            TrackId(0),
            "A",
            rustdaw_model::Rgb(0, 0, 0),
            rustdaw_model::TrackKind::Audio,
        );
        t.volume_db = -12.0;
        t.pan = -0.5;
        assert!(close(LaneKind::Volume.fixed_value(&t), 0.5));
        assert!(close(LaneKind::Pan.fixed_value(&t), 0.25));
    }

    #[test]
    fn kinds_map_to_their_targets_and_back() {
        for kind in LaneKind::ALL {
            let target = kind.target(TrackId(7));
            assert_eq!(LaneKind::of(target), Some((kind, TrackId(7))));
        }
        assert_eq!(LaneKind::of(AutoTarget::MasterVolume), None);
        assert_eq!(LaneKind::of(AutoTarget::TrackMute(TrackId(1))), None);
    }

    // ---- Treffertest ----

    #[test]
    fn a_click_on_a_point_hits_it_and_one_far_away_does_not() {
        let l = lane(&[(0, 0.2), (3840, 0.8)]);
        let (x, y) = (x_of(3840), value_y(0.8, H));
        assert_eq!(hit(&l, &vp(), H, x + 3.0, y - 2.0), Hit::Point(Tick(3840)));
        assert_eq!(hit(&l, &vp(), H, f32::NAN, y), Hit::None);
        // Zu weit weg vom Punkt und nicht auf der Kurve (rechts vom letzten Punkt).
        assert_eq!(hit(&l, &vp(), H, x + HIT_R + 4.0, y), Hit::None);
    }

    #[test]
    fn the_nearest_of_two_close_points_wins() {
        let l = lane(&[(0, 0.5), (60, 0.5)]);
        let y = value_y(0.5, H);
        // 60 Ticks sind 1,5 Pixel: der Punkt rechts ist näher.
        assert_eq!(hit(&l, &vp(), H, x_of(60) + 0.5, y), Hit::Point(Tick(60)));
    }

    #[test]
    fn a_click_on_the_curve_between_two_points_hits_the_segment() {
        let l = lane(&[(0, 0.0), (3840, 1.0)]);
        // Mitte der Linearen: Wert 0,5.
        let (x, y) = (x_of(1920), value_y(0.5, H));
        assert_eq!(hit(&l, &vp(), H, x, y + 3.0), Hit::Segment(Tick::ZERO));
        assert_eq!(hit(&l, &vp(), H, x, y + SEGMENT_HIT + 2.0), Hit::None);
    }

    #[test]
    fn the_segment_hit_follows_the_curve_shape() {
        let mut l = lane(&[(0, 0.0), (3840, 1.0)]);
        l.points[0].curve = PointCurve::EaseIn;
        // Bei der Hälfte liegt EaseIn auf 0,25.
        let x = x_of(1920);
        assert_eq!(
            hit(&l, &vp(), H, x, value_y(0.25, H)),
            Hit::Segment(Tick::ZERO)
        );
        assert_eq!(hit(&l, &vp(), H, x, value_y(0.75, H)), Hit::None);
    }

    #[test]
    fn no_segment_before_the_first_or_after_the_last_point() {
        let l = lane(&[(1920, 0.5), (3840, 0.5)]);
        let y = value_y(0.5, H);
        assert_eq!(hit(&l, &vp(), H, x_of(960), y), Hit::None);
        assert_eq!(hit(&l, &vp(), H, x_of(5000), y), Hit::None);
        assert_eq!(hit(&lane(&[]), &vp(), H, 10.0, y), Hit::None);
    }

    // ---- Punkt setzen ----

    fn project() -> Project {
        Project::new("t")
    }

    #[test]
    fn a_new_point_snaps_to_the_grid_and_takes_the_value_of_the_height() {
        let l = lane(&[]);
        // Ein Takt (3840) sind 96 Pixel, Snap Viertel (960): Pixel 25 liegt bei Tick 1000.
        let (out, tick) = add_point(
            &l,
            &project(),
            Snap::Div(4),
            false,
            &vp(),
            H,
            (25.0, value_y(0.75, H)),
        )
        .unwrap();
        assert_eq!(tick, Tick(960));
        assert_eq!(ticks(&out), [960]);
        assert!(close(out.points[0].value, 0.75));
        assert_eq!(out.points[0].curve, PointCurve::Linear);
    }

    #[test]
    fn a_free_point_keeps_the_exact_tick() {
        let (out, tick) = add_point(
            &lane(&[]),
            &project(),
            Snap::Bar,
            true,
            &vp(),
            H,
            (25.0, 30.0),
        )
        .unwrap();
        assert_eq!(tick, vp().x_to_tick(25.0));
        assert_ne!(tick.0 % 3840, 0);
        assert_eq!(out.points.len(), 1);
    }

    #[test]
    fn no_point_on_a_tick_that_has_one_and_values_stay_in_range() {
        let l = lane(&[(960, 0.5)]);
        let none = add_point(&l, &project(), Snap::Div(4), false, &vp(), H, (25.0, 30.0));
        assert!(none.is_none());
        let (out, _) =
            add_point(&l, &project(), Snap::Off, true, &vp(), H, (70.0, -500.0)).unwrap();
        assert_eq!(out.points.last().map(|p| p.value), Some(1.0));
        let (out, _) = add_point(&l, &project(), Snap::Off, true, &vp(), H, (70.0, 900.0)).unwrap();
        assert_eq!(out.points.last().map(|p| p.value), Some(0.0));
        assert!(add_point(&l, &project(), Snap::Off, true, &vp(), H, (f32::NAN, 1.0)).is_none());
    }

    #[test]
    fn a_point_after_a_hold_becomes_a_hold() {
        let mut l = lane(&[(0, 0.2)]);
        l.points[0].curve = PointCurve::Hold;
        let (out, _) = add_point(&l, &project(), Snap::Off, true, &vp(), H, (50.0, 20.0)).unwrap();
        assert_eq!(out.points[1].curve, PointCurve::Hold);
    }

    // ---- Auswahl, Löschen, Kurvenform ----

    #[test]
    fn clicking_selects_toggles_and_keeps_an_existing_selection() {
        let t = Tick;
        assert_eq!(click_selection(&[], t(10), false), (vec![t(10)], true));
        assert_eq!(click_selection(&[t(10)], t(20), false), (vec![t(20)], true));
        assert_eq!(
            click_selection(&[t(10), t(20)], t(20), false),
            (vec![t(10), t(20)], true),
            "ein gewählter Punkt behält die Auswahl für den Zug"
        );
        assert_eq!(
            click_selection(&[t(20)], t(10), true),
            (vec![t(10), t(20)], true)
        );
        assert_eq!(
            click_selection(&[t(10), t(20)], t(10), true),
            (vec![t(20)], false)
        );
    }

    #[test]
    fn deleting_removes_the_selected_points_only() {
        let l = lane(&[(0, 0.1), (100, 0.2), (200, 0.3)]);
        let out = delete_points(&l, &[Tick(0), Tick(200)]).unwrap();
        assert_eq!(ticks(&out), [100]);
        assert!(delete_points(&l, &[Tick(5)]).is_none());
        assert!(delete_points(&l, &[]).is_none());
    }

    #[test]
    fn setting_a_curve_changes_only_that_point() {
        let l = lane(&[(0, 0.0), (100, 1.0), (200, 0.5)]);
        let out = set_curve(&l, Tick(100), PointCurve::SCurve).unwrap();
        assert_eq!(out.points[1].curve, PointCurve::SCurve);
        assert_eq!(out.points[0].curve, PointCurve::Linear);
        assert!(set_curve(&l, Tick(100), PointCurve::Linear).is_none());
        assert!(set_curve(&l, Tick(7), PointCurve::Hold).is_none());
    }

    #[test]
    fn the_mode_toggles_between_off_and_read() {
        let mut l = lane(&[]);
        assert_eq!(l.mode, AutoMode::Read);
        l = toggle_mode(&l);
        assert_eq!(l.mode, AutoMode::Off);
        assert_eq!(toggle_mode(&l).mode, AutoMode::Read);
        l.mode = AutoMode::Write;
        assert_eq!(toggle_mode(&l).mode, AutoMode::Off);
    }

    // ---- Ziehen ----

    fn drag_at(l: &AutoLane, sel: &[Tick], primary: u64) -> PointDrag {
        let p = l.points.iter().find(|p| p.tick == Tick(primary)).unwrap();
        PointDrag::begin(
            l,
            sel,
            Tick(primary),
            &vp(),
            H,
            (x_of(primary), value_y(p.value, H)),
        )
        .unwrap()
    }

    #[test]
    fn a_click_without_movement_is_not_a_drag() {
        let l = lane(&[(960, 0.5)]);
        let mut d = drag_at(&l, &[Tick(960)], 960);
        d.update(
            &project(),
            Snap::Div(4),
            false,
            &vp(),
            (x_of(960) + 1.0, value_y(0.5, H) + 1.0),
        );
        assert!(!d.moved());
        assert_eq!(d.finish(), None);
    }

    #[test]
    fn dragging_moves_in_time_with_snap_and_in_value() {
        let l = lane(&[(960, 0.5)]);
        let mut d = drag_at(&l, &[Tick(960)], 960);
        // 1000 Ticks weiter rechts rastet auf 1920, der Wert folgt der Höhe.
        let x = x_of(960 + 1000);
        d.update(&project(), Snap::Div(4), false, &vp(), (x, value_y(0.9, H)));
        let out = d.finish().unwrap();
        assert_eq!(ticks(&out), [1920]);
        assert!(close(out.points[0].value, 0.9));
        assert_eq!(d.selection(), [Tick(1920)]);
        assert_eq!(d.current().0, Tick(1920));
    }

    #[test]
    fn shift_drags_without_snap() {
        let l = lane(&[(960, 0.5)]);
        let mut d = drag_at(&l, &[Tick(960)], 960);
        let x = x_of(960 + 1000);
        d.update(
            &project(),
            Snap::Div(4),
            true,
            &vp(),
            (x, value_y(0.5, H) + 8.0),
        );
        let out = d.finish().unwrap();
        assert_eq!(ticks(&out), [1960]);
    }

    #[test]
    fn a_drag_keeps_values_between_zero_and_one_and_ticks_non_negative() {
        let l = lane(&[(960, 0.5)]);
        let mut d = drag_at(&l, &[Tick(960)], 960);
        d.update(&project(), Snap::Off, true, &vp(), (-3000.0, -900.0));
        let out = d.finish().unwrap();
        assert_eq!(out.points[0].tick, Tick::ZERO);
        assert_eq!(out.points[0].value, 1.0);
        d.update(&project(), Snap::Off, true, &vp(), (200.0, 9000.0));
        assert_eq!(d.finish().unwrap().points[0].value, 0.0);
        d.update(&project(), Snap::Off, true, &vp(), (f32::NAN, 5.0));
        assert!(d.finish().is_some(), "NaN lässt den Stand, wie er war");
    }

    #[test]
    fn a_group_moves_together_and_keeps_its_spacing_inside_the_range() {
        let l = lane(&[(960, 0.2), (1920, 0.9), (4000, 0.5)]);
        let sel = [Tick(960), Tick(1920)];
        let mut d = drag_at(&l, &sel, 960);
        // Der Wert des Hauptpunkts will auf 1,0: der Abstand begrenzt auf den höchsten Punkt (0,9).
        d.update(
            &project(),
            Snap::Off,
            true,
            &vp(),
            (x_of(960) + 10.0, value_y(1.0, H)),
        );
        let out = d.finish().unwrap();
        let v: Vec<f32> = out.points.iter().map(|p| p.value).collect();
        assert!(close(v[1] - v[0], 0.7), "Abstand bleibt: {v:?}");
        assert!(v.iter().all(|x| (0.0..=1.0).contains(x)));
        assert!(close(v[1], 1.0));
        assert_eq!(v[2], 0.5, "der dritte Punkt ist nicht gewählt");
        assert_eq!(out.points.len(), 3);
    }

    #[test]
    fn a_group_cannot_move_before_tick_zero() {
        let l = lane(&[(480, 0.2), (1920, 0.9)]);
        let mut d = drag_at(&l, &[Tick(480), Tick(1920)], 1920);
        d.update(
            &project(),
            Snap::Off,
            true,
            &vp(),
            (x_of(0), value_y(0.9, H)),
        );
        let out = d.finish().unwrap();
        assert_eq!(ticks(&out), [0, 1440]);
    }

    #[test]
    fn a_point_dropped_on_another_replaces_it() {
        let l = lane(&[(960, 0.2), (1920, 0.9)]);
        let mut d = drag_at(&l, &[Tick(960)], 960);
        d.update(
            &project(),
            Snap::Off,
            true,
            &vp(),
            (x_of(1920), value_y(0.2, H)),
        );
        let out = d.finish().unwrap();
        assert_eq!(out.points.len(), 1);
        assert_eq!(out.points[0].tick, Tick(1920));
    }

    #[test]
    fn the_preview_does_not_change_the_start_lane() {
        let l = lane(&[(960, 0.5)]);
        let mut d = drag_at(&l, &[Tick(960)], 960);
        d.update(&project(), Snap::Off, true, &vp(), (x_of(5000), 5.0));
        assert_eq!(ticks(&d.preview()), [d.current().0.0]);
        assert_eq!(ticks(&l), [960]);
    }

    #[test]
    fn begin_needs_an_existing_point() {
        let l = lane(&[(960, 0.5)]);
        assert!(PointDrag::begin(&l, &[], Tick(5), &vp(), H, (0.0, 0.0)).is_none());
    }

    // ---- Biegen ----

    #[test]
    fn bending_a_rising_segment_up_lifts_the_middle() {
        let l = lane(&[(0, 0.0), (3840, 1.0)]);
        let mut b = BendDrag::begin(&l, Tick::ZERO, 30.0).unwrap();
        b.update(30.0 - 30.0);
        let out = b.finish().unwrap();
        let mid = out.value_at(Tick(1920)).unwrap();
        assert!(mid > 0.5, "nach oben ziehen hebt die Mitte: {mid}");
        assert!(matches!(out.points[0].curve, PointCurve::Bend(v) if v < 0.0));
    }

    #[test]
    fn bending_a_falling_segment_up_lifts_the_middle_too() {
        let l = lane(&[(0, 1.0), (3840, 0.0)]);
        let mut b = BendDrag::begin(&l, Tick::ZERO, 30.0).unwrap();
        b.update(0.0);
        let mid = b.preview().value_at(Tick(1920)).unwrap();
        assert!(mid > 0.5, "{mid}");
        b.update(60.0);
        let mid = b.preview().value_at(Tick(1920)).unwrap();
        assert!(mid < 0.5, "nach unten senkt: {mid}");
    }

    #[test]
    fn the_bend_stays_between_minus_one_and_one() {
        let l = lane(&[(0, 0.0), (3840, 1.0)]);
        let mut b = BendDrag::begin(&l, Tick::ZERO, 30.0).unwrap();
        b.update(-100000.0);
        assert_eq!(b.bend(), -1.0);
        b.update(100000.0);
        assert_eq!(b.bend(), 1.0);
        b.update(f32::NAN);
        assert_eq!(b.bend(), 1.0);
    }

    #[test]
    fn bending_continues_from_the_current_bend_and_needs_a_slope() {
        let mut l = lane(&[(0, 0.0), (3840, 1.0)]);
        l.points[0].curve = PointCurve::Bend(0.5);
        let b = BendDrag::begin(&l, Tick::ZERO, 30.0).unwrap();
        assert_eq!(b.bend(), 0.5);
        // Gleiche Werte, kein Nachbar, kein Punkt: nichts zu biegen.
        assert!(BendDrag::begin(&lane(&[(0, 0.5), (100, 0.5)]), Tick::ZERO, 0.0).is_none());
        assert!(BendDrag::begin(&l, Tick(3840), 0.0).is_none());
        assert!(BendDrag::begin(&l, Tick(9), 0.0).is_none());
    }

    #[test]
    fn a_bend_click_without_movement_changes_nothing() {
        let l = lane(&[(0, 0.0), (3840, 1.0)]);
        let mut b = BendDrag::begin(&l, Tick::ZERO, 30.0).unwrap();
        b.update(31.0);
        assert_eq!(b.finish(), None);
        assert_eq!(b.preview(), l);
    }

    // ---- Rahmenauswahl ----

    #[test]
    fn the_marquee_selects_points_inside_and_extends_the_old_selection() {
        let l = lane(&[(0, 0.5), (960, 0.5), (1920, 0.5), (3840, 0.5)]);
        let y = value_y(0.5, H);
        let mut m = Marquee::begin((x_of(900), y - 10.0), vec![Tick(0)]);
        m.update((x_of(2000), y + 10.0));
        assert!(m.moved());
        assert_eq!(m.selection(&l, &vp(), H, false), [Tick(960), Tick(1920)]);
        assert_eq!(
            m.selection(&l, &vp(), H, true),
            [Tick(0), Tick(960), Tick(1920)]
        );
    }

    #[test]
    fn a_marquee_without_movement_is_a_click() {
        let mut m = Marquee::begin((10.0, 10.0), Vec::new());
        m.update((11.0, 11.0));
        assert!(!m.moved());
        // Gegen die Richtung gezogen gilt derselbe Rahmen.
        m.update((2.0, 2.0));
        assert_eq!(m.bounds(), (2.0, 2.0, 10.0, 10.0));
    }

    #[test]
    fn a_marquee_drops_old_ticks_that_no_longer_exist() {
        let l = lane(&[(0, 0.5)]);
        let m = Marquee::begin((0.0, 0.0), vec![Tick(77)]);
        assert!(m.selection(&l, &vp(), H, true).is_empty());
    }

    // ---- Menü ----

    #[test]
    fn the_segment_menu_offers_the_five_shapes_with_the_current_one_checked() {
        let mut l = lane(&[(0, 0.0), (100, 1.0)]);
        l.points[0].curve = PointCurve::EaseOut;
        let m = menu(&l, Hit::Segment(Tick::ZERO), &[]);
        assert_eq!(m.len(), 6);
        let checked: Vec<_> = m.iter().filter(|e| e.checked).collect();
        assert_eq!(checked.len(), 1);
        assert_eq!(
            checked[0].action,
            Action::Curve(Tick::ZERO, PointCurve::EaseOut)
        );
        assert_eq!(m.last().map(|e| e.action), Some(Action::RemoveLane));
    }

    #[test]
    fn the_point_menu_deletes_one_or_the_whole_selection() {
        let l = lane(&[(0, 0.0), (100, 1.0), (200, 0.5)]);
        let one = menu(&l, Hit::Point(Tick(100)), &[]);
        assert_eq!(one[0].action, Action::DeletePoint(Tick(100)));
        let sel = [Tick(0), Tick(100)];
        let many = menu(&l, Hit::Point(Tick(100)), &sel);
        assert_eq!(many[0].action, Action::DeleteSelected);
        assert_eq!(many[0].label, "2 Punkte löschen");
        // Ein Punkt außerhalb der Auswahl löscht nur sich.
        let other = menu(&l, Hit::Point(Tick(200)), &sel);
        assert_eq!(other[0].action, Action::DeletePoint(Tick(200)));
        assert_eq!(menu(&l, Hit::None, &sel).len(), 1);
    }

    #[test]
    fn apply_runs_the_chosen_action() {
        let l = lane(&[(0, 0.0), (100, 1.0), (200, 0.5)]);
        let out = apply(&l, Action::Curve(Tick::ZERO, PointCurve::Hold), &[]).unwrap();
        assert_eq!(out.points[0].curve, PointCurve::Hold);
        let out = apply(&l, Action::DeletePoint(Tick(100)), &[]).unwrap();
        assert_eq!(ticks(&out), [0, 200]);
        let out = apply(&l, Action::DeleteSelected, &[Tick(0), Tick(200)]).unwrap();
        assert_eq!(ticks(&out), [100]);
        assert_eq!(apply(&l, Action::RemoveLane, &[]), None);
        assert_eq!(apply(&l, Action::DeleteSelected, &[]), None);
    }

    // ---- Linie ----

    #[test]
    fn an_empty_lane_draws_a_flat_line_at_the_fixed_value() {
        let line = polyline(&lane(&[]), &vp(), H, 300.0, 0.75);
        let y = value_y(0.75, H);
        assert_eq!(line, [(0.0, y), (300.0, y)]);
    }

    #[test]
    fn the_line_is_flat_before_the_first_and_after_the_last_point() {
        let l = lane(&[(1920, 0.2), (3840, 0.8)]);
        let line = polyline(&l, &vp(), H, 600.0, 0.5);
        let first = line[0];
        assert_eq!(first, (0.0, value_y(0.2, H)));
        assert_eq!(line[1], (x_of(1920), value_y(0.2, H)));
        let last = *line.last().unwrap();
        assert_eq!(last, (600.0, value_y(0.8, H)));
    }

    #[test]
    fn the_line_follows_value_at_for_every_curve() {
        for curve in [
            PointCurve::Linear,
            PointCurve::EaseIn,
            PointCurve::EaseOut,
            PointCurve::SCurve,
            PointCurve::Bend(0.7),
            PointCurve::Bend(-0.4),
        ] {
            let mut l = lane(&[(0, 0.1), (7680, 0.9)]);
            l.points[0].curve = curve;
            let line = polyline(&l, &vp(), H, 400.0, 0.5);
            for &(x, y) in line.iter().filter(|(x, _)| *x > 0.0 && *x < 190.0) {
                let v = l.value_at(vp().x_to_tick(f64::from(x))).unwrap();
                assert!((value_y(v, H) - y).abs() < 0.2, "{curve:?} bei x={x}");
            }
        }
    }

    #[test]
    fn a_hold_draws_a_vertical_step_at_the_next_point() {
        let mut l = lane(&[(0, 0.2), (3840, 0.8)]);
        l.points[0].curve = PointCurve::Hold;
        let line = polyline(&l, &vp(), H, 400.0, 0.5);
        let x = x_of(3840);
        assert!(line.contains(&(x, value_y(0.2, H))));
        assert!(line.contains(&(x, value_y(0.8, H))));
    }

    #[test]
    fn a_zoomed_in_segment_is_sampled_only_where_it_is_visible() {
        // 100 Pixel je Tick: das Segment ist Millionen Pixel breit.
        let wide = Viewport::new(800.0, 100.0);
        let l = lane(&[(0, 0.0), (1_000_000, 1.0)]);
        let line = polyline(&l, &wide, H, 800.0, 0.5);
        assert!(line.len() < 5000, "{}", line.len());
        assert!(line.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
    }

    #[test]
    fn segments_left_of_the_view_do_not_blow_up_the_line() {
        let mut v = vp();
        v.set_scroll_ticks(100_000.0);
        let l = lane(&[(0, 0.1), (3840, 0.9), (7680, 0.2), (200_000, 0.6)]);
        let line = polyline(&l, &v, H, 400.0, 0.5);
        assert!(line.len() < 5000);
        assert!(line.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
    }

    #[test]
    fn a_lane_that_starts_right_of_the_view_stops_at_the_edge() {
        let l = lane(&[(0, 0.1), (10_000_000, 0.9), (20_000_000, 0.2)]);
        let line = polyline(&l, &vp(), H, 400.0, 0.5);
        assert!(line.len() < 5000);
        assert!(line.iter().all(|(x, _)| x.is_finite()));
    }
}
