//! Auswahlfeld: Zustand von Liste, Auswahl und Offen/Zu.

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
