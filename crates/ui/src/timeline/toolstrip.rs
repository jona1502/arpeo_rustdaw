//! Werkzeugleiste der Song Seite: Werkzeug, Snap, Edit Modus und Zoom.
//!
//! Dieser Teil ist der Zustand ohne gpui. Die Ansicht [`Toolstrip`] zeichnet ihn und meldet
//! Änderungen als [`ToolstripEvent`]. Werkzeuglogik (was Schere oder Rahmenauswahl tun) gibt es
//! hier nicht, nur die Wahl.

use gpui::{
    AppContext as _, Context, EventEmitter, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, deferred, div,
    px,
};

use super::editmode::EditMode;
use super::viewport::{Snap, Viewport};
use crate::assets::{Icon, icon};
use crate::design::{
    FONT_CHIP, FONT_TRACK, ICON_L, SNAP_FIELD_H, SNAP_FIELD_W, TOOL_BUTTON_H, TOOL_BUTTON_W,
    TOOL_GAP, TOOL_RADIUS, TOOLSTRIP_H, TOOLSTRIP_PAD_X, TOOLSTRIP_SEP_H,
};
use crate::layer::{ROOT, dropdown_layer};
use crate::theme::{CLIP_TINT_PERCENT, Theme};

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
    /// Radierer.
    Eraser,
}

impl Tool {
    /// Alle Werkzeuge in der Reihenfolge der Leiste.
    pub const ALL: [Tool; 4] = [Tool::Select, Tool::Marquee, Tool::Scissors, Tool::Eraser];

    /// Icon des Werkzeugs.
    pub fn icon(self) -> Icon {
        match self {
            Tool::Select => Icon::Pointer,
            Tool::Marquee => Icon::BoxSelect,
            Tool::Scissors => Icon::Scissors,
            Tool::Eraser => Icon::Eraser,
        }
    }

    /// Name für Hinweise.
    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Auswahl",
            Tool::Marquee => "Rahmenauswahl",
            Tool::Scissors => "Schere",
            Tool::Eraser => "Radierer",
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

/// Was "Zoom anpassen" zeigen soll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitKind {
    /// Den ganzen Song.
    All,
    /// Die gewählten Clips.
    Selection,
}

/// Ereignis der Werkzeugleiste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolstripEvent {
    /// Mitlaufen mit dem Abspielkopf wurde ein oder aus geschaltet.
    Follow(bool),
    /// "Alles zeigen" oder "Auswahl zeigen" wurde geklickt.
    Fit(FitKind),
    /// Ein anderes Werkzeug ist gewählt.
    Tool(Tool),
    /// Ein anderes Snap Raster ist gewählt.
    Snap(Snap),
    /// Zoom ein oder aus wurde geklickt.
    Zoom(ZoomDir),
    /// Ein anderer Edit Modus ist gewählt.
    EditMode(EditMode),
}

/// Zustand der Werkzeugleiste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolstripState {
    tool: Tool,
    snap: Snap,
    menu_open: bool,
    follow: bool,
    edit_mode: EditMode,
}

impl Default for ToolstripState {
    fn default() -> Self {
        Self {
            tool: Tool::Select,
            snap: Snap::DEFAULT,
            menu_open: false,
            follow: true,
            edit_mode: EditMode::Grid,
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

    /// Aktiver Edit Modus.
    pub fn edit_mode(&self) -> EditMode {
        self.edit_mode
    }

    /// Wählt einen Edit Modus und schließt die Liste. Das Ereignis kommt nur bei einer Änderung.
    pub fn select_edit_mode(&mut self, mode: EditMode) -> Option<ToolstripEvent> {
        self.menu_open = false;
        if self.edit_mode == mode {
            return None;
        }
        self.edit_mode = mode;
        Some(ToolstripEvent::EditMode(mode))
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

    /// Ob Mitlaufen eingeschaltet ist.
    pub fn follow(&self) -> bool {
        self.follow
    }

    /// Schaltet Mitlaufen um und meldet den neuen Zustand. Schließt die Liste.
    pub fn toggle_follow(&mut self) -> ToolstripEvent {
        self.menu_open = false;
        self.follow = !self.follow;
        ToolstripEvent::Follow(self.follow)
    }

    /// Ereignis für einen Klick auf "Alles zeigen" oder "Auswahl zeigen". Schließt die Liste.
    pub fn fit(&mut self, kind: FitKind) -> ToolstripEvent {
        self.menu_open = false;
        ToolstripEvent::Fit(kind)
    }

    /// Ereignis für einen Klick auf Zoom ein oder aus. Schließt die Liste.
    pub fn zoom(&mut self, dir: ZoomDir) -> ToolstripEvent {
        self.menu_open = false;
        ToolstripEvent::Zoom(dir)
    }
}

/// Hinweis über einem Edit Modus Knopf: Erklärung und Taste.
struct ModeTip(SharedString, Theme);

impl Render for ModeTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.1;
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(TOOL_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border))
            .bg(Hsla::from(t.surface))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(self.0.clone())
    }
}

/// Höhe eines Eintrags der Snap Liste.
const MENU_ITEM_H: f32 = 28.0;

/// Die Werkzeugleiste als Ansicht. Meldet Änderungen als [`ToolstripEvent`].
///
/// Verdrahtung: `cx.subscribe(&strip, ...)` und die Ereignisse an den Besitzer der Zeitleiste
/// weitergeben, siehe `TimelineView::handle_toolstrip`.
pub struct Toolstrip {
    theme: Theme,
    state: ToolstripState,
}

impl Toolstrip {
    /// Leiste mit den Vorgaben des Entwurfs (Auswahl, Snap 1/16).
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            state: ToolstripState::default(),
        }
    }

    /// Der Zustand, zum Lesen.
    pub fn state(&self) -> &ToolstripState {
        &self.state
    }

    /// Wechselt das Theme und zeichnet neu.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Setzt das Snap Raster von außen, etwa aus einem gespeicherten Zustand. Meldet nichts.
    pub fn set_snap(&mut self, snap: Snap, cx: &mut Context<Self>) {
        self.state.snap = snap;
        cx.notify();
    }

    /// Setzt Mitlaufen von außen (Kürzel, Palette). Meldet nichts.
    pub fn set_follow(&mut self, on: bool, cx: &mut Context<Self>) {
        self.state.follow = on;
        cx.notify();
    }

    /// Setzt den Edit Modus von außen (Kürzel, Befehl). Meldet nichts.
    pub fn set_edit_mode(&mut self, mode: EditMode, cx: &mut Context<Self>) {
        self.state.edit_mode = mode;
        cx.notify();
    }

    /// Setzt das Werkzeug von außen, etwa per Kürzel. Meldet nichts.
    pub fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.state.tool = tool;
        cx.notify();
    }
}

impl EventEmitter<ToolstripEvent> for Toolstrip {}

/// Farbe der senkrechten Trenner: Stufe zwischen `border_strong` und `text_dim`. Im Entwurf
/// ist der hellste Pixel `5f6972`, das trifft diese Mischung (`61676f`).
fn separator_color(t: &Theme) -> Hsla {
    Hsla::from(t.border_strong.mix(t.text_dim, 45))
}

impl Render for Toolstrip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let bar_bg = t.toolstrip_bg;
        let state = self.state;

        let button = |id: &'static str, glyph: Icon, active: bool| {
            let base = div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(TOOL_BUTTON_W))
                .h(px(TOOL_BUTTON_H))
                .rounded(px(TOOL_RADIUS))
                .border_1()
                .cursor_pointer();
            let color = if active { t.accent } else { t.text };
            let base = if active {
                base.border_color(Hsla::from(t.accent))
                    .bg(Hsla::from(bar_bg.mix(t.accent, CLIP_TINT_PERCENT)))
            } else {
                base.border_color(gpui::transparent_black())
                    .hover(|s| s.bg(Hsla::from(t.control)))
            };
            base.child(
                icon(glyph)
                    .w(px(ICON_L))
                    .h(px(ICON_L))
                    .text_color(Hsla::from(color)),
            )
        };

        let tools = Tool::ALL.map(|tool| {
            button(tool.label(), tool.icon(), state.tool() == tool).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(event) = this.state.select_tool(tool) {
                        cx.emit(event);
                    }
                    cx.notify();
                },
            ))
        });

        // Edit Modi als Textknöpfe, aktiv wie ein gewähltes Werkzeug.
        let modes = EditMode::ALL.into_iter().enumerate().map(|(i, mode)| {
            let active = state.edit_mode() == mode;
            let base = div()
                .id(("edit-mode", i))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .h(px(TOOL_BUTTON_H))
                .px(px(8.0))
                .rounded(px(TOOL_RADIUS))
                .border_1()
                .cursor_pointer()
                .text_size(px(FONT_CHIP + 1.0))
                .text_color(Hsla::from(if active { t.accent } else { t.text }))
                .child(mode.label());
            let base = if active {
                base.border_color(Hsla::from(t.accent))
                    .bg(Hsla::from(bar_bg.mix(t.accent, CLIP_TINT_PERCENT)))
            } else {
                base.border_color(gpui::transparent_black())
                    .hover(|s| s.bg(Hsla::from(t.control)))
            };
            let tip: SharedString = format!("{} (Taste {})", mode.hint(), i + 1).into();
            base.tooltip(move |_, cx| cx.new(|_| ModeTip(tip.clone(), t)).into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(event) = this.state.select_edit_mode(mode) {
                        cx.emit(event);
                    }
                    cx.notify();
                }))
        });

        let zoom = |id: &'static str, glyph: Icon, dir: ZoomDir, cx: &mut Context<Self>| {
            button(id, glyph, false).on_click(cx.listener(move |this, _, _, cx| {
                cx.emit(this.state.zoom(dir));
                cx.notify();
            }))
        };

        let follow = button("Mitlaufen", Icon::LocateFixed, state.follow()).on_click(cx.listener(
            |this, _, _, cx| {
                cx.emit(this.state.toggle_follow());
                cx.notify();
            },
        ));
        let fit = |id: &'static str, glyph: Icon, kind: FitKind, cx: &mut Context<Self>| {
            button(id, glyph, false).on_click(cx.listener(move |this, _, _, cx| {
                cx.emit(this.state.fit(kind));
                cx.notify();
            }))
        };

        let separator = || {
            div()
                .flex_none()
                .w(px(1.0))
                .h(px(TOOLSTRIP_SEP_H))
                .bg(separator_color(&t))
        };

        let field = div()
            .id("snap-field")
            .flex()
            .items_center()
            .justify_between()
            .w(px(SNAP_FIELD_W))
            .h(px(SNAP_FIELD_H))
            .pl(px(9.0))
            .pr(px(5.0))
            .rounded(px(TOOL_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.control))
            .cursor_pointer()
            .text_size(px(FONT_TRACK))
            .child(state.snap().label())
            .child(
                icon(Icon::ChevronDown)
                    .w(px(ICON_L))
                    .h(px(ICON_L))
                    .text_color(Hsla::from(t.text)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.state.toggle_menu();
                    cx.notify();
                }),
            );

        let menu = state.menu_open().then(|| {
            let items = Snap::ALL.into_iter().enumerate().map(|(i, snap)| {
                let selected = snap == state.snap();
                div()
                    .id(("snap-item", i))
                    .flex()
                    .items_center()
                    .h(px(MENU_ITEM_H))
                    .px_3()
                    .cursor_pointer()
                    .text_size(px(FONT_CHIP + 1.0))
                    .text_color(Hsla::from(if selected { t.accent } else { t.text }))
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .child(snap.label())
                    // Beim Drücken, nicht beim Loslassen: die Liste schließt sich schon beim
                    // Drücken und wäre beim Loslassen weg.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(event) = this.state.select_snap(snap) {
                                cx.emit(event);
                            }
                            cx.notify();
                        }),
                    )
            });
            deferred(
                div()
                    .absolute()
                    .top(px(SNAP_FIELD_H + 4.0))
                    .left_0()
                    .w(px(SNAP_FIELD_W))
                    .py_1()
                    .occlude()
                    .rounded(px(TOOL_RADIUS))
                    .border_1()
                    .border_color(Hsla::from(t.border_strong))
                    .bg(Hsla::from(t.panel))
                    .children(items),
            )
            .with_priority(dropdown_layer(ROOT))
        });

        // Feld und Liste liegen in einem Rahmen: ein Klick auf das Feld zählt nicht als
        // Klick daneben, ein Klick irgendwo sonst schließt die Liste.
        let snap_box = div()
            .relative()
            .flex_none()
            .ml(px(17.0))
            .child(field)
            .children(menu)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.state.menu_open() {
                    this.state.close_menu();
                    cx.notify();
                }
            }));

        div()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(TOOLSTRIP_H))
            .pl(px(TOOLSTRIP_PAD_X))
            .bg(Hsla::from(bar_bg))
            .border_b_1()
            .border_color(Hsla::from(t.border))
            .text_color(Hsla::from(t.text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(TOOL_GAP))
                    .children(tools),
            )
            .child(div().flex_none().ml(px(29.0)).child(separator()))
            .child(
                div()
                    .flex_none()
                    .ml(px(31.0))
                    .text_size(px(FONT_TRACK))
                    .child("Snap"),
            )
            .child(snap_box)
            .child(div().flex_none().ml(px(21.0)).child(separator()))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(2.0))
                    .ml(px(20.0))
                    .children(modes),
            )
            .child(div().flex_none().ml(px(21.0)).child(separator()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .ml(px(20.0))
                    .child(zoom("zoom-out", Icon::ZoomOut, ZoomDir::Out, cx))
                    .child(zoom("zoom-in", Icon::ZoomIn, ZoomDir::In, cx))
                    .child(fit("Alles zeigen", Icon::Maximize, FitKind::All, cx))
                    .child(fit("Auswahl zeigen", Icon::Focus, FitKind::Selection, cx)),
            )
            .child(div().flex_none().ml(px(21.0)).child(separator()))
            .child(div().flex_none().ml(px(20.0)).child(follow))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::{MAX_PX_PER_TICK, MIN_PX_PER_TICK};

    #[test]
    fn defaults_are_select_and_sixteenth_note_snap() {
        let s = ToolstripState::default();
        assert_eq!(s.tool(), Tool::Select);
        assert_eq!(s.snap(), Snap::DEFAULT);
        assert_eq!(s.snap(), Snap::Div(16));
        assert_eq!(s.snap().label(), "1/16");
        assert!(!s.menu_open());
        assert!(Snap::ALL.contains(&s.snap()));
    }

    #[test]
    fn grid_is_the_default_edit_mode() {
        assert_eq!(ToolstripState::default().edit_mode(), EditMode::Grid);
    }

    #[test]
    fn selecting_an_edit_mode_closes_the_menu_and_reports_changes() {
        let mut s = ToolstripState::default();
        s.toggle_menu();
        assert_eq!(
            s.select_edit_mode(EditMode::Shuffle),
            Some(ToolstripEvent::EditMode(EditMode::Shuffle))
        );
        assert_eq!(s.edit_mode(), EditMode::Shuffle);
        assert!(!s.menu_open());
        assert_eq!(s.select_edit_mode(EditMode::Shuffle), None);
        // Werkzeug und Raster bleiben.
        assert_eq!(s.tool(), Tool::Select);
        assert_eq!(s.snap(), Snap::DEFAULT);
    }

    #[test]
    fn follow_is_on_by_default_and_toggles_with_an_event() {
        let mut s = ToolstripState::default();
        assert!(s.follow());
        assert_eq!(s.toggle_follow(), ToolstripEvent::Follow(false));
        assert!(!s.follow());
        assert_eq!(s.toggle_follow(), ToolstripEvent::Follow(true));
        assert!(s.follow());
    }

    #[test]
    fn fit_buttons_emit_their_kind_and_close_the_menu() {
        let mut s = ToolstripState::default();
        s.toggle_menu();
        assert_eq!(s.fit(FitKind::All), ToolstripEvent::Fit(FitKind::All));
        assert!(!s.menu_open());
        assert_eq!(
            s.fit(FitKind::Selection),
            ToolstripEvent::Fit(FitKind::Selection)
        );
    }

    #[test]
    fn tools_have_distinct_icons_and_labels() {
        let icons: Vec<Icon> = Tool::ALL.iter().map(|t| t.icon()).collect();
        assert_eq!(
            icons,
            vec![Icon::Pointer, Icon::BoxSelect, Icon::Scissors, Icon::Eraser]
        );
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

    #[test]
    fn the_eraser_is_a_tool_in_the_strip() {
        assert!(Tool::ALL.contains(&Tool::Eraser));
        assert_eq!(Tool::Eraser.label(), "Radierer");
        let mut s = ToolstripState::default();
        assert_eq!(
            s.select_tool(Tool::Eraser),
            Some(ToolstripEvent::Tool(Tool::Eraser))
        );
        assert_eq!(s.select_tool(Tool::Eraser), None);
        assert_eq!(
            s.select_tool(Tool::Select),
            Some(ToolstripEvent::Tool(Tool::Select))
        );
    }
}
