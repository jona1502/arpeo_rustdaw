//! Die Frage "BPM automatisch erkennen?" nach dem Import von Audio Dateien, ohne gpui.
//!
//! Ist Auto BPM an, fragt die Shell nach einem Import, ob das Tempo erkannt werden soll. Die
//! Antwort lässt sich merken. Wo sie gespeichert wird, weiß `ui` nicht (kein Dateizugriff, siehe
//! TECHSTACK): das Trait [`Preferences`] setzt die app um, so wie `AudioProbe` beim Audio Import.
//! Eine Tempo Erkennung selbst gibt es noch nicht (TECHSTACK, offene Frage 6), die Shell meldet
//! nur [`DETECT_PENDING_MESSAGE`].

use std::cell::Cell;

/// Die Antwort auf "BPM automatisch erkennen?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BpmAnswer {
    /// Tempo erkennen.
    Detect,
    /// Tempo nicht erkennen.
    Skip,
}

/// Was nach einem Import mit der Frage geschieht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Das Fenster zeigen und fragen.
    Ask,
    /// Ohne Fenster erkennen (gemerkte Antwort).
    Detect,
    /// Weder fragen noch erkennen.
    Skip,
}

/// Meldung der Titelleiste, solange es keine Tempo Erkennung gibt.
pub const DETECT_PENDING_MESSAGE: &str = "Tempo Erkennung folgt noch";

/// Entscheidet nach einem Import: bei ausgeschaltetem Auto BPM nie fragen und nie erkennen, sonst
/// gilt die gemerkte Antwort, und ohne sie wird gefragt.
pub fn decide(auto_bpm: bool, remembered: Option<BpmAnswer>) -> Decision {
    match (auto_bpm, remembered) {
        (false, _) | (true, Some(BpmAnswer::Skip)) => Decision::Skip,
        (true, Some(BpmAnswer::Detect)) => Decision::Detect,
        (true, None) => Decision::Ask,
    }
}

/// Text des Fensters: der Dateiname in Anführungszeichen bei einer Datei, sonst die Anzahl.
pub fn question_text(names: &[String]) -> String {
    let what = match names {
        [one] => format!("„{one}“"),
        many => format!("{} Dateien", many.len()),
    };
    format!("Für {what} das Tempo erkennen und den Song daran anpassen?")
}

/// Was beim Antworten gemerkt wird: die Antwort bei gesetztem Haken "Antwort merken", sonst nichts.
pub fn answer_to_store(answer: BpmAnswer, remember: bool) -> Option<BpmAnswer> {
    remember.then_some(answer)
}

/// Zeile im Auto BPM Popup, `None` ohne gemerkte Antwort.
pub fn remembered_label(remembered: Option<BpmAnswer>) -> Option<&'static str> {
    match remembered? {
        BpmAnswer::Detect => Some("Gemerkt: immer erkennen"),
        BpmAnswer::Skip => Some("Gemerkt: nie erkennen"),
    }
}

/// Speicher für Einstellungen der Oberfläche. Die app setzt ihn mit einer Datei um. Der Aufruf
/// läuft im Oberflächen Thread und darf kurz blockieren, nie im Audio Thread.
pub trait Preferences {
    /// Die gemerkte Antwort, `None` heißt: immer fragen.
    fn bpm_answer(&self) -> Option<BpmAnswer>;
    /// Merkt die Antwort oder vergisst sie mit `None`.
    fn set_bpm_answer(&self, answer: Option<BpmAnswer>);
}

/// Speicher nur im Arbeitsspeicher: Vorgabe ohne app, Mock Engine und Tests.
#[derive(Debug, Default)]
pub struct MemoryPreferences {
    bpm: Cell<Option<BpmAnswer>>,
}

impl Preferences for MemoryPreferences {
    fn bpm_answer(&self) -> Option<BpmAnswer> {
        self.bpm.get()
    }

    fn set_bpm_answer(&self, answer: Option<BpmAnswer>) {
        self.bpm.set(answer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_bpm_off_never_asks_and_never_detects() {
        for remembered in [None, Some(BpmAnswer::Detect), Some(BpmAnswer::Skip)] {
            assert_eq!(decide(false, remembered), Decision::Skip);
        }
    }

    #[test]
    fn auto_bpm_on_asks_until_an_answer_is_remembered() {
        assert_eq!(decide(true, None), Decision::Ask);
        assert_eq!(decide(true, Some(BpmAnswer::Detect)), Decision::Detect);
        assert_eq!(decide(true, Some(BpmAnswer::Skip)), Decision::Skip);
    }

    #[test]
    fn the_question_names_one_file_or_counts_several() {
        let one = vec!["kick.mp3".to_owned()];
        assert_eq!(
            question_text(&one),
            "Für „kick.mp3“ das Tempo erkennen und den Song daran anpassen?"
        );
        let three = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(
            question_text(&three),
            "Für 3 Dateien das Tempo erkennen und den Song daran anpassen?"
        );
    }

    #[test]
    fn only_a_ticked_box_stores_the_answer() {
        assert_eq!(
            answer_to_store(BpmAnswer::Detect, true),
            Some(BpmAnswer::Detect)
        );
        assert_eq!(
            answer_to_store(BpmAnswer::Skip, true),
            Some(BpmAnswer::Skip)
        );
        assert_eq!(answer_to_store(BpmAnswer::Detect, false), None);
        assert_eq!(answer_to_store(BpmAnswer::Skip, false), None);
    }

    #[test]
    fn the_popup_line_names_the_remembered_answer() {
        assert_eq!(
            remembered_label(Some(BpmAnswer::Detect)),
            Some("Gemerkt: immer erkennen")
        );
        assert_eq!(
            remembered_label(Some(BpmAnswer::Skip)),
            Some("Gemerkt: nie erkennen")
        );
        assert_eq!(remembered_label(None), None);
    }

    #[test]
    fn memory_preferences_store_and_forget() {
        let prefs = MemoryPreferences::default();
        assert_eq!(prefs.bpm_answer(), None);
        prefs.set_bpm_answer(Some(BpmAnswer::Skip));
        assert_eq!(prefs.bpm_answer(), Some(BpmAnswer::Skip));
        prefs.set_bpm_answer(None);
        assert_eq!(prefs.bpm_answer(), None);
    }
}
