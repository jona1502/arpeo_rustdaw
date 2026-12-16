//! Reine Viewport und Raster Logik der Zeitleiste, ohne gpui.
//!
//! Alles läuft in Ticks, nicht in Sekunden. Das Raster hängt damit nur von der Taktart ab und
//! nicht vom Tempo: eine Tempo Änderung verschiebt Linien nie, sie ändert nur, wie lang ein Tick
//! in Sekunden ist. Die Umrechnung auf Sekunden gehört der Tempo Karte im Modell, nicht hierher.
//!
//! Die Ansicht ruft pro Frame nur [`Viewport::grid_lines`] und [`Viewport::tick_to_x`] auf.
//! Der Linien Iterator hält seinen Zustand auf dem Stack, es gibt keine Allokation pro Frame.

use std::ops::Range;

use rustdaw_model::{PPQ, Tick, TimeSig};

/// Kleinster Maßstab in Pixel pro Tick.
///
/// 1/2048 Pixel pro Tick: ein 4/4 Takt (3840 Ticks) ist dann 1,9 px breit, auf 1000 px passen
/// rund 530 Takte, auf 1920 px rund 1000. Das reicht für ganze Songs in der Übersicht. Eine
/// Zweierpotenz hält die Rechnung exakt.
pub const MIN_PX_PER_TICK: f64 = 1.0 / 2048.0;

/// Größter Maßstab in Pixel pro Tick.
///
/// 0,5 Pixel pro Tick: eine Viertelnote ist 480 px breit, eine 1/32 Note (120 Ticks) noch 60 px.
/// Weiter hineinzuzoomen bringt nichts, weil kein Raster feiner als 1/32 vorgesehen ist.
pub const MAX_PX_PER_TICK: f64 = 0.5;

/// Maßstab beim Start: rund 52 px pro 4/4 Takt, etwa 20 Takte auf 1000 px wie im Entwurf.
pub const DEFAULT_PX_PER_TICK: f64 = 0.0135;

/// Mindestabstand zweier Rasterlinien in Pixel. Darunter wird ausgedünnt.
pub const MIN_LINE_SPACING_PX: f64 = 8.0;

/// Mindestabstand zweier Taktzahlen im Lineal in Pixel.
///
/// Muss größer als [`MIN_LINE_SPACING_PX`] sein, damit beschriftete Takte immer auch gezeichnete
/// Linien sind. 40 px reichen für dreistellige Zahlen mit etwas Luft.
pub const MIN_LABEL_SPACING_PX: f64 = 40.0;

/// Obergrenze für den Ausdünnungsfaktor, schützt die Schleife in [`stride`].
const MAX_STRIDE: u64 = 1 << 20;

/// Kleinste Zweierpotenz `s`, mit der `span_px * s` mindestens `min_px` erreicht.
///
/// Zweierpotenzen, damit jede gröbere Stufe eine Teilmenge der feineren ist: beim Zoomen
/// verschwinden Linien nur, sie springen nicht.
fn stride(span_px: f64, min_px: f64) -> u64 {
    let mut s = 1;
    while span_px * (s as f64) < min_px && s < MAX_STRIDE {
        s *= 2;
    }
    s
}

/// Einrast Raster der Zeitleiste, wie die Snap Auswahl im Entwurf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snap {
    /// Kein Einrasten, Tick bleibt unverändert.
    Off,
    /// Auf Taktgrenzen.
    Bar,
    /// Auf Schläge der Taktart.
    Beat,
    /// Auf `1/n` einer Ganzen Note, also `Div(4)` ist eine Viertel, `Div(16)` eine Sechzehntel.
    /// Gültig sind Teiler von 4 mal [`PPQ`], vorgesehen 2, 4, 8, 16, 32. Ungültig (zum Beispiel
    /// 0) verhält sich wie [`Snap::Off`].
    Div(u32),
    /// Triole zu `1/n`: drei Noten auf zwei reguläre, also zwei Drittel der Länge von `Div(n)`.
    Triplet(u32),
}

/// Das Raster, das beim Ziehen gilt: mit Alt ist es aus, der Zug ist dann frei (Tick genau).
/// Ohne Alt bleibt `snap`. Der Aufrufer liest Alt bei jeder Mausbewegung neu, damit das Loslassen
/// oder Drücken mitten im Zug sofort wirkt.
pub fn drag_snap(snap: Snap, alt: bool) -> Snap {
    if alt { Snap::Off } else { snap }
}

impl Snap {
    /// Raster eines neuen Songs: Sechzehntel.
    pub const DEFAULT: Snap = Snap::Div(16);

    /// Alle Stufen für die Auswahlliste, vom Gröbsten zum Feinsten, `Off` zuerst.
    pub const ALL: [Snap; 12] = [
        Snap::Off,
        Snap::Bar,
        Snap::Beat,
        Snap::Div(2),
        Snap::Div(4),
        Snap::Div(8),
        Snap::Div(16),
        Snap::Div(32),
        Snap::Triplet(4),
        Snap::Triplet(8),
        Snap::Triplet(16),
        Snap::Triplet(32),
    ];

    /// Anzeigename für die Auswahl, zum Beispiel `1/4` oder `1/8T` für die Achteltriole.
    pub fn label(&self) -> String {
        match self {
            Snap::Off => "Aus".to_owned(),
            Snap::Bar => "Takt".to_owned(),
            Snap::Beat => "Schlag".to_owned(),
            Snap::Div(n) => format!("1/{n}"),
            Snap::Triplet(n) => format!("1/{n}T"),
        }
    }

    /// Rasterweite in Ticks, `None` bei [`Snap::Off`] und ungültigen Teilern.
    pub fn step_ticks(&self, meter: TimeSig) -> Option<u64> {
        let step = match *self {
            Snap::Off => return None,
            Snap::Bar => meter.ticks_per_bar(),
            Snap::Beat => meter.ticks_per_beat(),
            Snap::Div(n) => Self::div_ticks(n)?,
            Snap::Triplet(n) => {
                let two = Self::div_ticks(n)? * 2;
                if two % 3 != 0 {
                    return None;
                }
                two / 3
            }
        };
        Some(step).filter(|s| *s > 0)
    }

    fn div_ticks(n: u32) -> Option<u64> {
        let whole = 4 * PPQ;
        let n = u64::from(n);
        (n > 0 && whole.is_multiple_of(n)).then(|| whole / n)
    }

    /// Rastet `tick` auf den nächsten Rasterpunkt, in der Mitte nach oben (bei `Div(4)` rundet 480
    /// auf 960). Bei [`Snap::Off`] unverändert. Läuft nie über, sondern sättigt bei
    /// `u64::MAX`.
    pub fn snap(&self, tick: Tick, meter: TimeSig) -> Tick {
        let Some(step) = self.step_ticks(meter) else {
            return tick;
        };
        let tick = tick.0;
        let rem = tick % step;
        let down = tick - rem;
        Tick(if rem.saturating_mul(2) >= step {
            down.saturating_add(step)
        } else {
            down
        })
    }

    /// Feinere Linien zwischen den Schlägen, die dieses Snap im Raster sichtbar machen soll.
    ///
    /// Nur wenn die Rasterweite kleiner als ein Schlag ist und den Schlag ganzzahlig teilt.
    /// Triolen fallen heraus: sie liegen nicht auf der Schlagteilung, und gemischte Linien
    /// würden das Raster unlesbar machen. Triolen rasten ein, werden aber nicht eigens gezeichnet.
    pub fn line_subdivision(&self, meter: TimeSig) -> Option<u64> {
        if matches!(self, Snap::Triplet(_)) {
            return None;
        }
        let step = self.step_ticks(meter)?;
        let beat = meter.ticks_per_beat();
        (step < beat && beat.is_multiple_of(step)).then_some(step)
    }
}

/// Art einer Rasterlinie, bestimmt Stärke und Helligkeit beim Zeichnen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridKind {
    /// Taktlinie.
    Bar,
    /// Schlaglinie innerhalb eines Takts.
    Beat,
    /// Unterteilung zwischen zwei Schlägen.
    Subdivision,
}

/// Eine sichtbare Rasterlinie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLine {
    /// Position in Ticks.
    pub tick: Tick,
    /// Horizontale Position im Viewport in Pixel, kann knapp am Rand liegen.
    pub x: f64,
    /// Art der Linie.
    pub kind: GridKind,
    /// Nummer des Takts, in dem die Linie liegt, ab 1.
    pub bar: u32,
    /// Ob im Lineal die Taktzahl [`GridLine::bar`] stehen soll. Nur bei Taktlinien und nur
    /// so oft, dass sich Zahlen nicht überlappen (jede 2., 4., 8. Zahl bei kleinem Maßstab).
    pub labeled: bool,
}

/// Iterator über die sichtbaren Rasterlinien, erzeugt von [`Viewport::grid_lines`].
///
/// Zustand ist ein paar Zahlen auf dem Stack, kein `Vec`.
#[derive(Clone, Debug)]
pub struct GridLines {
    next: Option<u64>,
    end: u64,
    step: u64,
    scroll: f64,
    px_per_tick: f64,
    bar_ticks: u64,
    beat_ticks: u64,
    label_stride: u64,
}

impl Iterator for GridLines {
    type Item = GridLine;

    fn next(&mut self) -> Option<GridLine> {
        let tick = self.next.filter(|t| *t <= self.end)?;
        self.next = tick.checked_add(self.step);
        let bar_index = tick / self.bar_ticks;
        let kind = if tick % self.bar_ticks == 0 {
            GridKind::Bar
        } else if tick % self.beat_ticks == 0 {
            GridKind::Beat
        } else {
            GridKind::Subdivision
        };
        Some(GridLine {
            tick: Tick(tick),
            x: (tick as f64 - self.scroll) * self.px_per_tick,
            kind,
            bar: u32::try_from(bar_index + 1).unwrap_or(u32::MAX),
            labeled: kind == GridKind::Bar && bar_index.is_multiple_of(self.label_stride),
        })
    }
}

/// Sichtbarer Ausschnitt der Zeitleiste: Scroll Position, Maßstab und Breite.
///
/// Felder sind privat, damit Maßstab und Scroll Position die Grenzen nie verlassen:
/// `px_per_tick` bleibt in [`MIN_PX_PER_TICK`]..=[`MAX_PX_PER_TICK`], `scroll_ticks` ist nie
/// negativ. Die Scroll Position ist `f64`, weil bei starkem Zoom ein Pixel weniger als einen
/// Tick ist und ganzzahliges Scrollen dort ruckeln würde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    scroll_ticks: f64,
    px_per_tick: f64,
    width_px: f64,
}

impl Viewport {
    /// Legt einen Viewport am Anfang des Songs an. Maßstab wird in die Grenzen geklemmt.
    pub fn new(width_px: f64, px_per_tick: f64) -> Self {
        Self {
            scroll_ticks: 0.0,
            px_per_tick: Self::clamp_zoom(px_per_tick),
            width_px: Self::clean_width(width_px),
        }
    }

    fn clamp_zoom(px_per_tick: f64) -> f64 {
        if px_per_tick.is_nan() {
            return DEFAULT_PX_PER_TICK;
        }
        px_per_tick.clamp(MIN_PX_PER_TICK, MAX_PX_PER_TICK)
    }

    fn clean_width(width_px: f64) -> f64 {
        if width_px.is_finite() {
            width_px.max(0.0)
        } else {
            0.0
        }
    }

    /// Linker Rand in Ticks, nie negativ.
    pub fn scroll_ticks(&self) -> f64 {
        self.scroll_ticks
    }

    /// Maßstab in Pixel pro Tick.
    pub fn px_per_tick(&self) -> f64 {
        self.px_per_tick
    }

    /// Breite des sichtbaren Bereichs in Pixel.
    pub fn width_px(&self) -> f64 {
        self.width_px
    }

    /// Setzt die Breite nach einer Größenänderung des Fensters. Der linke Rand bleibt stehen.
    pub fn set_width_px(&mut self, width_px: f64) {
        self.width_px = Self::clean_width(width_px);
    }

    /// Setzt den linken Rand in Ticks, negative und ungültige Werte werden zu 0.
    pub fn set_scroll_ticks(&mut self, ticks: f64) {
        self.scroll_ticks = if ticks.is_finite() {
            ticks.max(0.0)
        } else {
            0.0
        };
    }

    /// Pixel Position eines Ticks, links vom Viewport negativ.
    pub fn tick_to_x(&self, tick: Tick) -> f64 {
        (tick.0 as f64 - self.scroll_ticks) * self.px_per_tick
    }

    /// Pixel Position eines Ticks ohne Rundung, Gegenstück zu [`Viewport::x_to_tick_f64`].
    pub fn tick_f64_to_x(&self, tick: f64) -> f64 {
        (tick - self.scroll_ticks) * self.px_per_tick
    }

    /// Tick an einer Pixel Position, ohne Rundung. Für exakte Rechnung wie den Zoom Anker.
    pub fn x_to_tick_f64(&self, x: f64) -> f64 {
        self.scroll_ticks + x / self.px_per_tick
    }

    /// Tick an einer Pixel Position, auf den nächsten ganzen Tick gerundet und nie negativ.
    pub fn x_to_tick(&self, x: f64) -> Tick {
        // `as` sättigt und macht aus NaN eine 0.
        Tick(self.x_to_tick_f64(x).round().max(0.0) as u64)
    }

    /// Sichtbarer Bereich in Ticks, halb offen. Teilweise sichtbare Ticks gehören dazu.
    pub fn visible_range(&self) -> Range<Tick> {
        let start = self.scroll_ticks.floor() as u64;
        let end = (self.scroll_ticks + self.width_px / self.px_per_tick).ceil() as u64;
        Tick(start)..Tick(end)
    }

    /// Verschiebt den Ausschnitt um `dx` Pixel nach rechts (positiv) oder links, links endet
    /// bei Tick 0.
    pub fn scroll_by_px(&mut self, dx: f64) {
        if dx.is_finite() {
            self.set_scroll_ticks(self.scroll_ticks + dx / self.px_per_tick);
        }
    }

    /// Zoomt um `factor` (größer als 1 vergrößert) und hält den Tick unter `anchor_x` fest, so
    /// bleibt beim Zoomen mit dem Mausrad der Punkt unter dem Zeiger stehen.
    ///
    /// Der neue Maßstab wird auf die Grenzen geklemmt. Muss dafür die Scroll Position am linken
    /// Rand (Tick 0) klemmen, wandert der Anker, anders ist ein Zoom Out am Songanfang nicht
    /// darstellbar. Ungültige Faktoren (null, negativ, NaN, unendlich) werden ignoriert.
    pub fn zoom_at(&mut self, factor: f64, anchor_x: f64) {
        if !(factor.is_finite() && factor > 0.0 && anchor_x.is_finite()) {
            return;
        }
        let anchor_tick = self.x_to_tick_f64(anchor_x);
        self.px_per_tick = Self::clamp_zoom(self.px_per_tick * factor);
        self.set_scroll_ticks(anchor_tick - anchor_x / self.px_per_tick);
    }

    /// Passt den Ausschnitt so an, dass `range` die ganze Breite füllt. Maßstab wird geklemmt,
    /// bei einem sehr kurzen oder sehr langen Bereich füllt er die Breite dann nicht ganz. Ein
    /// leerer Bereich zählt als ein Tick, bei Breite 0 bleibt alles unverändert.
    pub fn zoom_to_fit(&mut self, range: Range<Tick>) {
        if self.width_px <= 0.0 {
            return;
        }
        let len = range.end.0.saturating_sub(range.start.0).max(1);
        self.px_per_tick = Self::clamp_zoom(self.width_px / len as f64);
        self.set_scroll_ticks(range.start.0 as f64);
    }

    /// Sichtbare Rasterlinien, von links nach rechts, für das Raster und das Lineal.
    ///
    /// Die Linien dünnen sich selbst aus. Von fein nach grob: Unterteilungen des Snaps
    /// ([`Snap::line_subdivision`]), Schläge, Takte. Jede Stufe erscheint nur, wenn ihre Linien
    /// mindestens [`MIN_LINE_SPACING_PX`] auseinander liegen. Reicht selbst ein Takt nicht,
    /// kommt nur jeder 2., 4., 8. Takt (Zweierpotenzen, damit beim Zoomen Linien nur
    /// verschwinden und nicht springen). Taktzahlen im Lineal haben mit
    /// [`MIN_LABEL_SPACING_PX`] einen eigenen, größeren Abstand, siehe [`GridLine::labeled`].
    pub fn grid_lines(&self, meter: TimeSig, snap: Snap) -> GridLines {
        let ppt = self.px_per_tick;
        let bar = meter.ticks_per_bar();
        let beat = meter.ticks_per_beat();
        let fits = |ticks: u64| ticks as f64 * ppt >= MIN_LINE_SPACING_PX;
        let step = match snap.line_subdivision(meter) {
            Some(sub) if fits(sub) => sub,
            _ if fits(beat) => beat,
            _ => bar.saturating_mul(stride(bar as f64 * ppt, MIN_LINE_SPACING_PX)),
        };
        let first = ((self.scroll_ticks / step as f64).ceil() as u64).saturating_mul(step);
        let end = (self.scroll_ticks + self.width_px / ppt).floor() as u64;
        GridLines {
            next: Some(first),
            end,
            step,
            scroll: self.scroll_ticks,
            px_per_tick: ppt,
            bar_ticks: bar,
            beat_ticks: beat,
            label_stride: stride(bar as f64 * ppt, MIN_LABEL_SPACING_PX),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M44: TimeSig = TimeSig::COMMON;

    fn sig(num: u8, den: u8) -> TimeSig {
        TimeSig::new(num, den).unwrap_or_default()
    }

    fn t(v: u64) -> Tick {
        Tick(v)
    }

    fn snapped(snap: Snap, tick: u64) -> u64 {
        snap.snap(t(tick), M44).0
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn vp(width: f64, ppt: f64, scroll: f64) -> Viewport {
        let mut v = Viewport::new(width, ppt);
        v.set_scroll_ticks(scroll);
        v
    }

    fn lines(v: &Viewport, meter: TimeSig, snap: Snap) -> Vec<GridLine> {
        v.grid_lines(meter, snap).collect()
    }

    #[test]
    fn time_sig_lengths_match_grid_assumptions() {
        assert_eq!(M44.ticks_per_beat(), 960);
        assert_eq!(M44.ticks_per_bar(), 3840);
        assert_eq!(sig(3, 4).ticks_per_bar(), 2880);
        assert_eq!(sig(6, 8).ticks_per_beat(), 480);
        assert_eq!(sig(6, 8).ticks_per_bar(), 2880);
    }

    #[test]
    fn tick_x_round_trip() {
        for ppt in [MIN_PX_PER_TICK, 0.0135, 0.1, MAX_PX_PER_TICK] {
            for scroll in [0.0, 1.0, 12345.0, 1_000_000.0] {
                let v = vp(1000.0, ppt, scroll);
                for tick in [0, 1, 959, 960, 3840, 123_456, 10_000_000] {
                    assert_eq!(
                        v.x_to_tick(v.tick_to_x(t(tick))),
                        t(tick),
                        "ppt {ppt} scroll {scroll}"
                    );
                }
            }
        }
    }

    #[test]
    fn x_to_tick_never_negative() {
        let v = vp(1000.0, 0.1, 0.0);
        assert_eq!(v.x_to_tick(-500.0), t(0));
        assert_eq!(v.x_to_tick(f64::NAN), t(0));
    }

    #[test]
    fn visible_range_covers_width() {
        let v = vp(1000.0, 0.1, 100.5);
        assert_eq!(v.visible_range(), t(100)..t(10101));
        assert_eq!(vp(0.0, 0.1, 0.0).visible_range(), t(0)..t(0));
    }

    #[test]
    fn scroll_clamps_at_zero() {
        let mut v = vp(1000.0, 0.1, 50.0);
        v.scroll_by_px(-1000.0);
        assert_eq!(v.scroll_ticks(), 0.0);
        v.scroll_by_px(100.0);
        assert!(near(v.scroll_ticks(), 1000.0));
        v.scroll_by_px(f64::NAN);
        assert!(near(v.scroll_ticks(), 1000.0));
        v.set_scroll_ticks(-5.0);
        assert_eq!(v.scroll_ticks(), 0.0);
    }

    #[test]
    fn zoom_keeps_anchor_fixed() {
        for factor in [0.5, 0.9, 1.1, 2.0, 4.0] {
            for anchor in [0.0, 100.0, 333.3, 999.0] {
                let mut v = vp(1000.0, 0.05, 50_000.0);
                let before = v.x_to_tick_f64(anchor);
                v.zoom_at(factor, anchor);
                assert!(
                    near(v.x_to_tick_f64(anchor), before),
                    "factor {factor} anchor {anchor}"
                );
                assert!(near(v.px_per_tick(), 0.05 * factor));
            }
        }
    }

    #[test]
    fn zoom_clamps_to_limits() {
        let mut v = vp(1000.0, 0.05, 0.0);
        v.zoom_at(1e9, 10.0);
        assert_eq!(v.px_per_tick(), MAX_PX_PER_TICK);
        v.zoom_at(1e-9, 10.0);
        assert_eq!(v.px_per_tick(), MIN_PX_PER_TICK);
        assert_eq!(Viewport::new(100.0, 1e9).px_per_tick(), MAX_PX_PER_TICK);
        assert_eq!(Viewport::new(100.0, 0.0).px_per_tick(), MIN_PX_PER_TICK);
    }

    #[test]
    fn zoom_ignores_invalid_factor() {
        let mut v = vp(1000.0, 0.05, 700.0);
        let before = v;
        for f in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            v.zoom_at(f, 100.0);
        }
        v.zoom_at(2.0, f64::NAN);
        assert_eq!(v, before);
    }

    #[test]
    fn zoom_out_at_start_stays_at_zero() {
        let mut v = vp(1000.0, 0.05, 0.0);
        v.zoom_at(0.5, 500.0);
        assert_eq!(v.scroll_ticks(), 0.0);
    }

    #[test]
    fn limits_allow_one_bar_to_hundreds_of_bars() {
        let bar = M44.ticks_per_bar() as f64;
        // Ein Takt füllt mindestens eine Breite von 1000 px.
        const { assert!(MAX_PX_PER_TICK * 3840.0 >= 1000.0) };
        // Mehrere hundert Takte passen auf 1000 px.
        assert!(1000.0 / (MIN_PX_PER_TICK * bar) >= 300.0);
    }

    #[test]
    fn zoom_to_fit_fills_width() {
        let mut v = vp(1000.0, 0.05, 0.0);
        v.zoom_to_fit(t(7680)..t(7680 + 3840 * 10));
        assert!(near(v.px_per_tick(), 1000.0 / 38400.0));
        assert_eq!(v.scroll_ticks(), 7680.0);
        assert_eq!(v.visible_range(), t(7680)..t(46080));
    }

    #[test]
    fn zoom_to_fit_clamps_and_survives_degenerate_input() {
        let mut v = vp(1000.0, 0.05, 0.0);
        v.zoom_to_fit(t(500)..t(500));
        assert_eq!(v.px_per_tick(), MAX_PX_PER_TICK);
        v.zoom_to_fit(t(0)..t(u64::MAX));
        assert_eq!(v.px_per_tick(), MIN_PX_PER_TICK);
        v.zoom_to_fit(Range {
            start: t(9),
            end: t(3),
        });
        assert_eq!(v.scroll_ticks(), 9.0);
        let mut zero = vp(0.0, 0.05, 0.0);
        let before = zero;
        zero.zoom_to_fit(t(0)..t(100));
        assert_eq!(zero, before);
    }

    #[test]
    fn snap_off_is_identity() {
        assert_eq!(snapped(Snap::Off, 1234), 1234);
        assert_eq!(snapped(Snap::Div(0), 1234), 1234);
        assert_eq!(snapped(Snap::Div(7), 1234), 1234);
    }

    #[test]
    fn snap_step_sizes() {
        let steps = |s: Snap| s.step_ticks(M44);
        assert_eq!(steps(Snap::Bar), Some(3840));
        assert_eq!(steps(Snap::Beat), Some(960));
        assert_eq!(steps(Snap::Div(2)), Some(1920));
        assert_eq!(steps(Snap::Div(4)), Some(960));
        assert_eq!(steps(Snap::Div(8)), Some(480));
        assert_eq!(steps(Snap::Div(16)), Some(240));
        assert_eq!(steps(Snap::Div(32)), Some(120));
        assert_eq!(steps(Snap::Triplet(4)), Some(640));
        assert_eq!(steps(Snap::Triplet(8)), Some(320));
        assert_eq!(steps(Snap::Triplet(16)), Some(160));
        assert_eq!(steps(Snap::Triplet(32)), Some(80));
        assert_eq!(Snap::Beat.step_ticks(sig(6, 8)), Some(480));
        assert_eq!(Snap::Bar.step_ticks(sig(3, 4)), Some(2880));
    }

    #[test]
    fn snap_every_step_rounds_to_nearest_and_up_in_the_middle() {
        for snap in Snap::ALL.into_iter().filter(|s| *s != Snap::Off) {
            let step = snap.step_ticks(M44).unwrap_or(1);
            let base = 7 * step;
            assert_eq!(snapped(snap, base), base, "{snap:?} exakt");
            assert_eq!(snapped(snap, base + 1), base, "{snap:?} knapp darüber");
            assert_eq!(
                snapped(snap, base + step - 1),
                base + step,
                "{snap:?} knapp darunter"
            );
            // Mitte, nur bei geradem step exakt vorhanden.
            if step % 2 == 0 {
                assert_eq!(
                    snapped(snap, base + step / 2 - 1),
                    base,
                    "{snap:?} unter der Mitte"
                );
                assert_eq!(
                    snapped(snap, base + step / 2),
                    base + step,
                    "{snap:?} Mitte"
                );
            }
        }
    }

    #[test]
    fn snap_does_not_overflow() {
        for snap in Snap::ALL {
            let step = snap.step_ticks(M44).unwrap_or(0);
            assert!(snapped(snap, u64::MAX).abs_diff(u64::MAX) <= step);
            assert!(snapped(snap, u64::MAX - 1) >= u64::MAX - 1 - step);
        }
        assert_eq!(snapped(Snap::Beat, 0), 0);
    }

    #[test]
    fn snap_labels_and_list() {
        assert_eq!(Snap::Div(4).label(), "1/4");
        assert_eq!(Snap::Div(32).label(), "1/32");
        assert_eq!(Snap::Triplet(8).label(), "1/8T");
        assert_eq!(Snap::Off.label(), "Aus");
        assert_eq!(Snap::ALL[0], Snap::Off);
        assert!(Snap::ALL.contains(&Snap::Div(4)));
        let labels: Vec<String> = Snap::ALL.iter().map(Snap::label).collect();
        for (i, l) in labels.iter().enumerate() {
            assert!(!labels[..i].contains(l), "doppelter Name {l}");
        }
    }

    #[test]
    fn grid_bar_numbers_4_4() {
        let v = vp(1000.0, 0.0135, 0.0);
        let bars: Vec<_> = lines(&v, M44, Snap::Beat)
            .into_iter()
            .filter(|l| l.kind == GridKind::Bar)
            .collect();
        assert_eq!(bars[0].tick, t(0));
        assert_eq!(bars[0].bar, 1);
        assert_eq!(bars[1].tick, t(3840));
        assert_eq!(bars[1].bar, 2);
        assert!(bars.iter().all(|l| l.labeled));
        // x passt zum Viewport.
        assert!(near(bars[1].x, v.tick_to_x(t(3840))));
        // Taktnummern laufen lückenlos aufwärts.
        for (i, l) in bars.iter().enumerate() {
            assert_eq!(l.bar as usize, i + 1);
        }
    }

    #[test]
    fn grid_bar_numbers_3_4() {
        let m = sig(3, 4);
        let v = vp(1000.0, 0.02, 0.0);
        let all = lines(&v, m, Snap::Beat);
        let bars: Vec<_> = all.iter().filter(|l| l.kind == GridKind::Bar).collect();
        assert_eq!(bars[1].tick, t(2880));
        assert_eq!(bars[2].tick, t(5760));
        assert_eq!(bars[2].bar, 3);
        // Beat Linien gehören zum Takt, in dem sie liegen: 960 ist Takt 1, 2880 ist Takt 2.
        let beat = all.iter().find(|l| l.tick == t(1920));
        assert_eq!(beat.map(|l| (l.kind, l.bar)), Some((GridKind::Beat, 1)));
        let next = all.iter().find(|l| l.tick == t(3840));
        assert_eq!(next.map(|l| (l.kind, l.bar)), Some((GridKind::Beat, 2)));
    }

    #[test]
    fn grid_shows_subdivisions_when_zoomed_in() {
        let v = vp(1000.0, 0.1, 0.0);
        let all = lines(&v, M44, Snap::Div(16));
        assert_eq!(all[0].kind, GridKind::Bar);
        assert_eq!(all[1].tick, t(240));
        assert_eq!(all[1].kind, GridKind::Subdivision);
        assert_eq!(all[4].tick, t(960));
        assert_eq!(all[4].kind, GridKind::Beat);
        // Ohne feines Snap nur Schläge und Takte.
        assert!(
            lines(&v, M44, Snap::Beat)
                .iter()
                .all(|l| l.kind != GridKind::Subdivision)
        );
        // Triolen werden nicht eigens gezeichnet.
        assert!(
            lines(&v, M44, Snap::Triplet(8))
                .iter()
                .all(|l| l.kind != GridKind::Subdivision)
        );
    }

    #[test]
    fn grid_thins_subdivisions_then_beats() {
        // 1/16 = 240 Ticks bei 0,02 px = 4,8 px, zu eng: nur Schläge (19,2 px).
        let v = vp(1000.0, 0.02, 0.0);
        let a = lines(&v, M44, Snap::Div(16));
        assert!(a.iter().all(|l| l.kind != GridKind::Subdivision));
        assert_eq!(a[1].tick, t(960));
        // Schlag 960 * 0,005 = 4,8 px, zu eng: nur Takte (19,2 px).
        let v = vp(1000.0, 0.005, 0.0);
        let b = lines(&v, M44, Snap::Beat);
        assert!(b.iter().all(|l| l.kind == GridKind::Bar));
        assert_eq!(b[1].tick, t(3840));
    }

    #[test]
    fn grid_thins_bars_and_labels_by_powers_of_two() {
        // Takt 12 px: alle Takte gezeichnet, Zahlen nur jeder 4. (48 px).
        let v = vp(300.0, 12.0 / 3840.0, 0.0);
        let all = lines(&v, M44, Snap::Beat);
        assert!(all.iter().all(|l| l.kind == GridKind::Bar));
        let labeled: Vec<u32> = all.iter().filter(|l| l.labeled).map(|l| l.bar).collect();
        assert_eq!(labeled[..4], [1, 5, 9, 13]);
        // Takt 5 px: nur jeder 2. Takt gezeichnet, Zahlen nur jeder 8.
        let v = vp(300.0, 5.0 / 3840.0, 0.0);
        let all = lines(&v, M44, Snap::Beat);
        let bars: Vec<u32> = all.iter().map(|l| l.bar).collect();
        assert_eq!(bars[..4], [1, 3, 5, 7]);
        let labeled: Vec<u32> = all.iter().filter(|l| l.labeled).map(|l| l.bar).collect();
        assert_eq!(labeled[..3], [1, 9, 17]);
    }

    #[test]
    fn grid_labels_never_closer_than_minimum() {
        for ppt in [MIN_PX_PER_TICK, 0.001, 0.003, 0.0135, 0.05, MAX_PX_PER_TICK] {
            for meter in [M44, sig(3, 4), sig(6, 8)] {
                let v = vp(1500.0, ppt, 0.0);
                let xs: Vec<f64> = v
                    .grid_lines(meter, Snap::Div(16))
                    .filter(|l| l.labeled)
                    .map(|l| l.x)
                    .collect();
                for w in xs.windows(2) {
                    assert!(
                        w[1] - w[0] >= MIN_LABEL_SPACING_PX - 1e-9,
                        "ppt {ppt} {meter:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn grid_covers_only_visible_range_when_scrolled() {
        let v = vp(500.0, 0.1, 5000.0);
        let all = lines(&v, M44, Snap::Beat);
        assert_eq!(all[0].tick, t(5760));
        assert!(near(all[0].x, v.tick_to_x(t(5760))));
        let last = all[all.len() - 1];
        assert!(last.tick <= v.visible_range().end);
        assert!(last.x <= 500.0);
        assert!(all.iter().all(|l| l.x >= 0.0));
        assert_eq!(all[0].bar, 2);
    }

    #[test]
    fn grid_empty_for_zero_width_and_terminates_at_max() {
        assert_eq!(vp(0.0, 0.1, 100.0).grid_lines(M44, Snap::Beat).count(), 0);
        let mut v = vp(1000.0, 0.5, 0.0);
        v.set_scroll_ticks(u64::MAX as f64);
        assert!(v.grid_lines(M44, Snap::Beat).count() < 10);
    }

    #[test]
    fn alt_switches_the_drag_snap_off() {
        for snap in Snap::ALL {
            assert_eq!(drag_snap(snap, true), Snap::Off, "{snap:?}");
            assert_eq!(drag_snap(snap, false), snap, "{snap:?}");
        }
    }
}
