//! Werkzeugleiste der Song Seite: Werkzeug, Snap und Zoom.
//!
//! Dieser Teil ist der Zustand ohne gpui. Die Ansicht [`Toolstrip`] zeichnet ihn und meldet
//! Änderungen als [`ToolstripEvent`]. Werkzeuglogik (was Schere oder Rahmenauswahl tun) gibt es
//! hier nicht, nur die Wahl.

use super::viewport::{Snap, Viewport};
use crate::assets::Icon;

/// Zoomfaktor eines Klicks auf Zoom ein, Zoom aus teilt durch denselben Wert.
pub const ZOOM_STEP: f64 = 1.25;

/// Werkzeug der Zeitleiste.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Auswahl, der Standard.
    #[default]
    Select,
    /// Rahmenauswahl.
    Marquee,
    /// Schere.
    Scissors,
}

impl Tool {
    /// Alle Werkzeuge in der Reihenfolge der Leiste.
    pub const ALL: [Tool; 3] = [Tool::Select, Tool::Marquee, Tool::Scissors];

    /// Icon des Werkzeugs.
    pub fn icon(self) -> Icon {
        match self {
            Tool::Select => Icon::Pointer,
            Tool::Marquee => Icon::BoxSelect,
            Tool::Scissors => Icon::Scissors,
        }
    }

    /// Name für Hinweise.
    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Auswahl",
            Tool::Marquee => "Rahmenauswahl",
            Tool::Scissors => "Schere",
        }
    }
}

/// Richtung eines Zoom Schritts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomDir {
    /// Vergrößern.
    In,
    /// Verkleinern.
    Out,
}

/// Ändert den Maßstab um [`ZOOM_STEP`] und hält den Tick in der Mitte des Ausschnitts fest.
pub fn zoom_step(viewport: &mut Viewport, dir: ZoomDir) {
    let factor = match dir {
        ZoomDir::In => ZOOM_STEP,
        ZoomDir::Out => 1.0 / ZOOM_STEP,
    };
    viewport.zoom_at(factor, viewport.width_px() / 2.0);
}

/// Ereignis der Werkzeugleiste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolstripEvent {
    /// Ein anderes Werkzeug ist gewählt.
    Tool(Tool),
    /// Ein anderes Snap Raster ist gewählt.
    Snap(Snap),
    /// Zoom ein oder aus wurde geklickt.
    Zoom(ZoomDir),
}

/// Zustand der Werkzeugleiste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolstripState {
    tool: Tool,
    snap: Snap,
    menu_open: bool,
}

impl Default for ToolstripState {
    fn default() -> Self {
        Self {
            tool: Tool::Select,
            snap: Snap::Div(4),
            menu_open: false,
        }
    }
}

impl ToolstripState {
    /// Aktives Werkzeug.
    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// Aktives Snap Raster.
    pub fn snap(&self) -> Snap {
        self.snap
    }

    /// Ob die Snap Auswahlliste offen ist.
    pub fn menu_open(&self) -> bool {
        self.menu_open
    }

    /// Wählt ein Werkzeug. Das Ereignis kommt nur, wenn sich etwas ändert. Schließt die Liste.
    pub fn select_tool(&mut self, tool: Tool) -> Option<ToolstripEvent> {
        self.menu_open = false;
        if self.tool == tool {
            return None;
        }
        self.tool = tool;
        Some(ToolstripEvent::Tool(tool))
    }

    /// Wählt ein Snap Raster und schließt die Liste. Das Ereignis kommt nur bei einer Änderung.
    pub fn select_snap(&mut self, snap: Snap) -> Option<ToolstripEvent> {
        self.menu_open = false;
        if self.snap == snap {
            return None;
        }
        self.snap = snap;
        Some(ToolstripEvent::Snap(snap))
    }

    /// Öffnet oder schließt die Snap Liste.
    pub fn toggle_menu(&mut self) {
        self.menu_open = !self.menu_open;
    }

    /// Schließt die Snap Liste.
    pub fn close_menu(&mut self) {
        self.menu_open = false;
    }

    /// Ereignis für einen Klick auf Zoom ein oder aus. Schließt die Liste.
    pub fn zoom(&mut self, dir: ZoomDir) -> ToolstripEvent {
        self.menu_open = false;
        ToolstripEvent::Zoom(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::{MAX_PX_PER_TICK, MIN_PX_PER_TICK};

    #[test]
    fn defaults_are_select_and_quarter_note_snap() {
        let s = ToolstripState::default();
        assert_eq!(s.tool(), Tool::Select);
        assert_eq!(s.snap(), Snap::Div(4));
        assert_eq!(s.snap().label(), "1/4");
        assert!(!s.menu_open());
        assert!(Snap::ALL.contains(&s.snap()));
    }

    #[test]
    fn tools_have_distinct_icons_and_labels() {
        let icons: Vec<Icon> = Tool::ALL.iter().map(|t| t.icon()).collect();
        assert_eq!(icons, vec![Icon::Pointer, Icon::BoxSelect, Icon::Scissors]);
        for t in Tool::ALL {
            assert!(!t.label().is_empty());
        }
        assert_eq!(Tool::default(), Tool::ALL[0]);
    }

    #[test]
    fn selecting_a_tool_reports_only_changes() {
        let mut s = ToolstripState::default();
        assert_eq!(s.select_tool(Tool::Select), None);
        assert_eq!(
            s.select_tool(Tool::Scissors),
            Some(ToolstripEvent::Tool(Tool::Scissors))
        );
        assert_eq!(s.tool(), Tool::Scissors);
        assert_eq!(s.select_tool(Tool::Scissors), None);
    }

    #[test]
    fn selecting_a_snap_closes_the_menu_and_reports_changes() {
        let mut s = ToolstripState::default();
        s.toggle_menu();
        assert!(s.menu_open());
        assert_eq!(
            s.select_snap(Snap::Div(8)),
            Some(ToolstripEvent::Snap(Snap::Div(8)))
        );
        assert_eq!(s.snap(), Snap::Div(8));
        assert!(!s.menu_open());
        // Dasselbe nochmal: keine Meldung, Liste trotzdem zu.
        s.toggle_menu();
        assert_eq!(s.select_snap(Snap::Div(8)), None);
        assert!(!s.menu_open());
    }

    #[test]
    fn menu_toggles_and_closes() {
        let mut s = ToolstripState::default();
        s.toggle_menu();
        s.toggle_menu();
        assert!(!s.menu_open());
        s.toggle_menu();
        s.close_menu();
        assert!(!s.menu_open());
    }

    #[test]
    fn picking_a_tool_or_zooming_closes_the_menu() {
        let mut s = ToolstripState::default();
        s.toggle_menu();
        s.select_tool(Tool::Marquee);
        assert!(!s.menu_open());
        s.toggle_menu();
        assert_eq!(s.zoom(ZoomDir::In), ToolstripEvent::Zoom(ZoomDir::In));
        assert!(!s.menu_open());
    }

    #[test]
    fn zoom_steps_scale_by_the_step_and_keep_the_centre() {
        let mut vp = Viewport::new(1000.0, 0.0135);
        vp.set_scroll_ticks(20_000.0);
        let centre = vp.x_to_tick_f64(500.0);
        zoom_step(&mut vp, ZoomDir::In);
        assert!((vp.px_per_tick() - 0.0135 * ZOOM_STEP).abs() < 1e-12);
        assert!((vp.x_to_tick_f64(500.0) - centre).abs() < 1e-6);
        zoom_step(&mut vp, ZoomDir::Out);
        assert!((vp.px_per_tick() - 0.0135).abs() < 1e-12);
        assert!((vp.x_to_tick_f64(500.0) - centre).abs() < 1e-6);
    }

    #[test]
    fn zoom_steps_stop_at_the_limits() {
        let mut vp = Viewport::new(1000.0, MAX_PX_PER_TICK);
        zoom_step(&mut vp, ZoomDir::In);
        assert_eq!(vp.px_per_tick(), MAX_PX_PER_TICK);
        let mut vp = Viewport::new(1000.0, MIN_PX_PER_TICK);
        zoom_step(&mut vp, ZoomDir::Out);
        assert_eq!(vp.px_per_tick(), MIN_PX_PER_TICK);
        // Breite 0: kein Panic.
        let mut vp = Viewport::new(0.0, 0.0135);
        zoom_step(&mut vp, ZoomDir::In);
    }
}
