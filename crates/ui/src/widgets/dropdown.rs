//! Auswahlfeld: Zustand von Liste, Auswahl und Offen/Zu, dazu die gpui Ansicht.

use gpui::{
    Context, EventEmitter, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, Styled, Window, deferred, div, prelude::FluentBuilder, px,
};

use super::field_bg;
use crate::assets::{Icon, icon};
use crate::design::{DROPDOWN_H, DROPDOWN_W, FIELD_RADIUS, FONT_LABEL};
use crate::layer::{self, ROOT};
use crate::theme::Theme;

/// Zustand eines Auswahlfelds ohne gpui.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropdownState {
    items: Vec<String>,
    selected: Option<usize>,
    open: bool,
}

impl DropdownState {
    /// Neuer Zustand. Eine ungültige Auswahl wird zu `None`.
    pub fn new(items: Vec<String>, selected: Option<usize>) -> Self {
        let selected = selected.filter(|&i| i < items.len());
        Self {
            items,
            selected,
            open: false,
        }
    }

    /// Die Einträge.
    pub fn items(&self) -> &[String] {
        &self.items
    }

    /// Index des gewählten Eintrags.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Text des gewählten Eintrags, leer ohne Auswahl.
    pub fn label(&self) -> &str {
        self.selected
            .and_then(|i| self.items.get(i))
            .map_or("", String::as_str)
    }

    /// Ist die Liste offen.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Öffnet oder schließt die Liste. Ohne Einträge bleibt sie zu.
    pub fn toggle(&mut self) {
        self.open = !self.open && !self.items.is_empty();
    }

    /// Schließt die Liste. Liefert `true`, wenn sie offen war.
    pub fn close(&mut self) -> bool {
        std::mem::replace(&mut self.open, false)
    }

    /// Wählt den Eintrag `index` und schließt die Liste. Liefert den Index, wenn sich die
    /// Auswahl ändert, `None` bei gleicher oder ungültiger Wahl (die Liste schließt trotzdem,
    /// außer der Index ist ungültig).
    pub fn choose(&mut self, index: usize) -> Option<usize> {
        if index >= self.items.len() {
            return None;
        }
        self.open = false;
        if self.selected == Some(index) {
            return None;
        }
        self.selected = Some(index);
        Some(index)
    }

    /// Tauscht die Einträge. Die Auswahl bleibt, wenn der Index noch gültig ist, sonst
    /// `None`. Die Liste schließt.
    pub fn set_items(&mut self, items: Vec<String>) {
        self.items = items;
        self.selected = self.selected.filter(|&i| i < self.items.len());
        self.open = false;
    }

    /// Setzt die Auswahl von außen, ohne die Liste zu ändern. Ungültig ergibt `None`.
    pub fn set_selected(&mut self, selected: Option<usize>) {
        self.selected = selected.filter(|&i| i < self.items.len());
    }
}

/// Höhe einer Zeile in der aufgeklappten Liste.
const ROW_H: f32 = 26.0;

/// Ereignis eines [`Dropdown`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropdownEvent {
    /// Ein anderer Eintrag wurde gewählt, mit seinem Index.
    Selected(usize),
}

/// Auswahlfeld als gpui Ansicht: Feld mit Text und Chevron, Klick öffnet die Liste, die Wahl
/// kommt als [`DropdownEvent`]. Ein Klick außerhalb schließt die Liste.
pub struct Dropdown {
    state: DropdownState,
    theme: Theme,
    width: f32,
    /// Ebene, auf der das Feld liegt, siehe [`layer::dropdown_layer`].
    host: usize,
}

impl Dropdown {
    /// Neues Feld mit Standardbreite [`DROPDOWN_W`].
    pub fn new(items: Vec<String>, selected: Option<usize>, theme: Theme) -> Self {
        Self {
            state: DropdownState::new(items, selected),
            theme,
            width: DROPDOWN_W,
            host: ROOT,
        }
    }

    /// Setzt die Ebene, auf der das Feld liegt, etwa [`layer::MODAL`] in einem modalen Fenster.
    /// Die Liste malt sonst unter ihrem Fenster.
    pub fn on_layer(mut self, host: usize) -> Self {
        self.host = host;
        self
    }

    /// Setzt die Breite in Pixeln.
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Der Zustand, etwa zum Lesen der Auswahl.
    pub fn state(&self) -> &DropdownState {
        &self.state
    }

    /// Tauscht die Einträge und zeichnet neu.
    pub fn set_items(&mut self, items: Vec<String>, cx: &mut Context<Self>) {
        self.state.set_items(items);
        cx.notify();
    }

    /// Setzt die Auswahl von außen, ohne Ereignis.
    pub fn set_selected(&mut self, selected: Option<usize>, cx: &mut Context<Self>) {
        self.state.set_selected(selected);
        cx.notify();
    }

    /// Wechselt das Theme.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }
}

impl EventEmitter<DropdownEvent> for Dropdown {}

impl Render for Dropdown {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let field = div()
            .id("dropdown-field")
            .flex()
            .items_center()
            .justify_between()
            .size_full()
            .pl(px(8.0))
            .pr(px(2.0))
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(field_bg(&t))
            .text_size(px(FONT_LABEL))
            .text_color(Hsla::from(t.text))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.state.toggle();
                    cx.notify();
                }),
            )
            .child(self.state.label().to_string())
            .child(
                icon(Icon::ChevronDown)
                    .w(px(24.0))
                    .h(px(24.0))
                    .flex_none()
                    .text_color(Hsla::from(t.text)),
            );
        let list = self.state.is_open().then(|| {
            let mut list = div()
                .id("dropdown-list")
                .occlude()
                .absolute()
                .top(px(DROPDOWN_H + 4.0))
                .left_0()
                .w(px(self.width))
                .py(px(4.0))
                .rounded(px(FIELD_RADIUS))
                .border_1()
                .border_color(Hsla::from(t.border_strong))
                .bg(Hsla::from(t.panel))
                .shadow_lg()
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(t.text));
            for (ix, item) in self.state.items().iter().enumerate() {
                let selected = self.state.selected() == Some(ix);
                let control = Hsla::from(t.control);
                list = list.child(
                    div()
                        .id(("dropdown-item", ix))
                        .flex()
                        .items_center()
                        .h(px(ROW_H))
                        .px(px(8.0))
                        .cursor_pointer()
                        .hover(move |style| style.bg(control))
                        .when(selected, |d| {
                            d.text_color(Hsla::from(t.accent))
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if let Some(ix) = this.state.choose(ix) {
                                    cx.emit(DropdownEvent::Selected(ix));
                                }
                                cx.notify();
                            }),
                        )
                        .child(item.clone()),
                );
            }
            deferred(list).with_priority(layer::dropdown_layer(self.host))
        });
        div()
            .relative()
            .flex_none()
            .w(px(self.width))
            .h(px(DROPDOWN_H))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.state.close() {
                    cx.notify();
                }
            }))
            .child(field)
            .children(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<String> {
        ["Room Reverb", "Plate", "Delay"].map(String::from).to_vec()
    }

    #[test]
    fn label_shows_selection() {
        assert_eq!(DropdownState::new(items(), Some(0)).label(), "Room Reverb");
        assert_eq!(DropdownState::new(items(), None).label(), "");
        assert_eq!(DropdownState::new(items(), Some(9)).selected(), None);
    }

    #[test]
    fn toggle_opens_and_closes() {
        let mut d = DropdownState::new(items(), Some(0));
        assert!(!d.is_open());
        d.toggle();
        assert!(d.is_open());
        d.toggle();
        assert!(!d.is_open());
    }

    #[test]
    fn empty_list_stays_closed() {
        let mut d = DropdownState::new(Vec::new(), None);
        d.toggle();
        assert!(!d.is_open());
    }

    #[test]
    fn choose_reports_change_and_closes() {
        let mut d = DropdownState::new(items(), Some(0));
        d.toggle();
        assert_eq!(d.choose(2), Some(2));
        assert_eq!(d.selected(), Some(2));
        assert!(!d.is_open());
    }

    #[test]
    fn choosing_same_item_closes_without_event() {
        let mut d = DropdownState::new(items(), Some(1));
        d.toggle();
        assert_eq!(d.choose(1), None);
        assert!(!d.is_open());
    }

    #[test]
    fn invalid_choice_changes_nothing() {
        let mut d = DropdownState::new(items(), Some(1));
        d.toggle();
        assert_eq!(d.choose(7), None);
        assert_eq!(d.selected(), Some(1));
        assert!(d.is_open());
    }

    #[test]
    fn close_reports_whether_it_was_open() {
        let mut d = DropdownState::new(items(), None);
        assert!(!d.close());
        d.toggle();
        assert!(d.close());
        assert!(!d.is_open());
    }

    #[test]
    fn set_items_keeps_valid_selection_only() {
        let mut d = DropdownState::new(items(), Some(2));
        d.toggle();
        d.set_items(items());
        assert_eq!(d.selected(), Some(2));
        assert!(!d.is_open());
        d.set_items(vec!["Only".into()]);
        assert_eq!(d.selected(), None);
    }

    #[test]
    fn set_selected_validates() {
        let mut d = DropdownState::new(items(), None);
        d.set_selected(Some(1));
        assert_eq!(d.selected(), Some(1));
        d.set_selected(Some(5));
        assert_eq!(d.selected(), None);
    }
}
