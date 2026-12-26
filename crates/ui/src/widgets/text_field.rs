//! Einzeiliges Textfeld ohne gpui Zustand: der Text, ob er ganz markiert ist, und die Tasten.
//!
//! Alle Namen, die man am Ort ändert (Spuren, Sektionen, Clips, Pads, Kanalzüge), laufen darüber.
//! Der alte Name ist beim Öffnen markiert, die erste Taste ersetzt ihn.

use gpui::{Div, Hsla, InteractiveElement, Keystroke, ParentElement, Styled, div, px};

use super::caret::typed;
use crate::theme::Theme;

/// Was eine Taste im Feld bewirkt hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKey {
    /// Enter: die Eingabe übernehmen.
    Commit,
    /// Escape: abbrechen, der alte Text bleibt.
    Cancel,
    /// Text oder Markierung sind anders.
    Changed,
    /// Die Taste tut hier nichts.
    Ignored,
}

/// Der Text des Felds. Getippt wird am Ende, Steuerzeichen fallen weg.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextField {
    text: String,
    /// Der ganze Text ist markiert: die nächste Eingabe ersetzt ihn.
    all: bool,
}

impl TextField {
    /// Feld mit dem bisherigen Text, ganz markiert.
    pub fn new(text: impl Into<String>) -> Self {
        let mut field = Self {
            text: text.into(),
            all: false,
        };
        field.select_all();
        field
    }

    /// Der Text, so wie er jetzt im Feld steht.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Ob der ganze Text markiert ist.
    pub fn all_selected(&self) -> bool {
        self.all
    }

    /// Markiert den ganzen Text. Ein leeres Feld hat nichts zu markieren.
    pub fn select_all(&mut self) {
        self.all = !self.text.is_empty();
    }

    /// Hängt Text an oder ersetzt den markierten. Steuerzeichen werden ignoriert.
    pub fn push_text(&mut self, text: &str) {
        let mut typed = text.chars().filter(|c| !c.is_control()).peekable();
        if typed.peek().is_none() {
            return;
        }
        if std::mem::take(&mut self.all) {
            self.text.clear();
        }
        self.text.extend(typed);
    }

    /// Löscht den markierten Text, sonst das letzte Zeichen.
    pub fn backspace(&mut self) {
        if std::mem::take(&mut self.all) {
            self.text.clear();
        } else {
            self.text.pop();
        }
    }

    /// Eine Taste im Feld. Übernehmen und Abbrechen macht der Besitzer.
    pub fn key(&mut self, k: &Keystroke) -> FieldKey {
        let m = &k.modifiers;
        match k.key.as_str() {
            "enter" => return FieldKey::Commit,
            "escape" => return FieldKey::Cancel,
            "backspace" => self.backspace(),
            "delete" if self.all => self.backspace(),
            "a" if m.control && !(m.alt || m.platform || m.shift) => self.select_all(),
            // Die Marke steht immer am Ende, die Pfeile heben nur die Markierung auf.
            "left" | "right" | "home" | "end" => self.all = false,
            _ => match &k.key_char {
                Some(text) if !(m.control || m.alt || m.platform) => self.push_text(text),
                _ => return FieldKey::Ignored,
            },
        }
        FieldKey::Changed
    }

    /// Der Text in einer Zeile: markiert in der Akzentfarbe, sonst mit der Schreibmarke dahinter.
    ///
    /// Er steht links, solange er passt. In einem Feld mit `justify_end` ragt zu langer Text links
    /// hinaus, die Schreibmarke bleibt also sichtbar.
    pub fn view(&self, t: &Theme) -> Div {
        if !self.all {
            return typed(self.text.clone()).mr_auto();
        }
        div()
            .debug_selector(|| "text-selected".into())
            .mr_auto()
            .flex_none()
            .whitespace_nowrap()
            .rounded(px(2.0))
            .bg(Hsla::from(t.accent))
            .text_color(Hsla::from(t.on_accent))
            .child(self.text.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drückt die Tasten nacheinander und gibt den Text danach zurück.
    fn after(field: &mut TextField, keys: &'static str) -> String {
        for key in keys.split(' ') {
            let mut stroke = Keystroke::parse(key).expect("Taste");
            if stroke.key_char.is_none() && key.chars().count() == 1 {
                stroke.key_char = Some(key.to_owned());
            }
            field.key(&stroke);
        }
        field.text().to_owned()
    }

    #[test]
    fn the_first_key_replaces_the_old_text() {
        assert_eq!(after(&mut TextField::new("MIDI 1"), "b a s s"), "bass");
        assert_eq!(after(&mut TextField::new("MIDI 1"), "backspace"), "");
        assert_eq!(after(&mut TextField::new("MIDI 1"), "delete"), "");
        // Ein leeres Feld hat nichts zu markieren.
        assert!(!TextField::new("").all_selected());
    }

    #[test]
    fn arrows_keep_the_text_and_ctrl_a_marks_it_again() {
        let mut field = TextField::new("Bass");
        assert_eq!(after(&mut field, "right 2 delete"), "Bass2");
        assert_eq!(after(&mut field, "backspace"), "Bass");
        assert_eq!(after(&mut field, "ctrl-a"), "Bass");
        assert!(field.all_selected());
        assert_eq!(after(&mut field, "x"), "x");
    }

    #[test]
    fn control_characters_and_shortcuts_change_nothing() {
        let mut field = TextField::new("Bass");
        field.push_text("\n\t");
        assert!(field.all_selected(), "nichts getippt, nichts ersetzt");
        let ignored = |field: &mut TextField, key| field.key(&Keystroke::parse(key).unwrap());
        for key in ["ctrl-c", "alt-x", "tab", "f2"] {
            assert_eq!(ignored(&mut field, key), FieldKey::Ignored, "{key}");
        }
        assert_eq!(field.text(), "Bass");
        assert_eq!(ignored(&mut field, "enter"), FieldKey::Commit);
        assert_eq!(ignored(&mut field, "escape"), FieldKey::Cancel);
    }

    #[test]
    fn an_umlaut_is_one_character() {
        let mut field = TextField::default();
        field.push_text("Bö");
        field.backspace();
        assert_eq!(field.text(), "B");
        field.backspace();
        field.backspace();
        assert_eq!(field.text(), "");
    }
}
