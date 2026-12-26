//! Kleine Popups der Transportleiste (Auto BPM, Raster) ohne gpui: welche es gibt, die Werte
//! des Rasters und das Ein und Ausschalten des Einrastens mit gemerktem Wert.

use rustdaw_model::TimeSig;

use super::time_display::sig_text;
use crate::song::publish::CountIn;
use crate::timeline::viewport::Snap;

/// Welches Popup der Transportleiste offen ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportPopup {
    /// Rechtsklick auf das Tempo: Auto BPM.
    AutoBpm,
    /// Rechtsklick auf die Taktart: Raster und Einrasten.
    Grid,
    /// Rechtsklick auf das Metronom: Lautstärke und Akzent.
    Click,
    /// Rechtsklick auf den Aufnahme Knopf: Vorzählen.
    CountIn,
}

/// Beschriftung einer Lautstärke Stufe des Metronoms, zum Beispiel `+6 dB` oder `0 dB`.
pub fn click_volume_label(db: i8) -> String {
    format!("{db:+} dB").replace("+0", "0")
}

/// Beschriftung einer Stufe des Vorzählers.
pub fn count_in_label(count_in: CountIn) -> &'static str {
    match count_in {
        CountIn::Off => "Aus",
        CountIn::ThreeBeats => "3 2 1",
        CountIn::OneBar => "1 Takt",
        CountIn::TwoBars => "2 Takte",
    }
}

/// Rasterwerte zur Auswahl, vom Gröbsten zum Feinsten, ohne `Snap::Off` (das ist der Schalter
/// "Einrasten").
pub fn grid_choices() -> Vec<Snap> {
    Snap::ALL.into_iter().filter(|s| *s != Snap::Off).collect()
}

/// Schaltet das Einrasten um. Gibt das neue Snap und das zu merkende Raster zurück: Beim
/// Ausschalten wird `current` gemerkt, beim Einschalten kommt `last` zurück (ist das `Off`,
/// gilt [`Snap::DEFAULT`]).
pub fn toggle_snap(current: Snap, last: Snap) -> (Snap, Snap) {
    if current == Snap::Off {
        let on = if last == Snap::Off {
            Snap::DEFAULT
        } else {
            last
        };
        (on, on)
    } else {
        (Snap::Off, current)
    }
}

/// Kurzname des Rasters für die Leiste: `1/16`, `Takt`, bei ausgeschaltetem Einrasten `frei`.
pub fn grid_label(snap: Snap) -> String {
    match snap {
        Snap::Off => "frei".to_owned(),
        other => other.label(),
    }
}

/// Kopfzeile des Raster Popups, zum Beispiel `Taktart 4/4`.
pub fn signature_header(sig: TimeSig) -> String {
    format!("Taktart {}", sig_text(sig))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_volume_labels_carry_a_sign_except_zero() {
        assert_eq!(click_volume_label(-12), "-12 dB");
        assert_eq!(click_volume_label(0), "0 dB");
        assert_eq!(click_volume_label(6), "+6 dB");
    }

    #[test]
    fn count_in_labels_name_the_beats_and_bars() {
        assert_eq!(
            CountIn::ALL.map(count_in_label),
            ["Aus", "3 2 1", "1 Takt", "2 Takte"]
        );
    }

    #[test]
    fn the_grid_list_has_every_snap_except_off() {
        let choices = grid_choices();
        assert_eq!(choices.len(), Snap::ALL.len() - 1);
        assert!(!choices.contains(&Snap::Off));
        assert_eq!(choices.first(), Some(&Snap::Bar));
        assert!(choices.contains(&Snap::Div(16)));
        assert!(choices.contains(&Snap::Triplet(8)));
    }

    #[test]
    fn switching_snap_off_remembers_the_grid_and_on_restores_it() {
        let (off, last) = toggle_snap(Snap::Div(8), Snap::Div(16));
        assert_eq!(off, Snap::Off);
        assert_eq!(last, Snap::Div(8));
        let (on, last) = toggle_snap(off, last);
        assert_eq!(on, Snap::Div(8));
        assert_eq!(last, Snap::Div(8));
    }

    #[test]
    fn switching_on_without_a_remembered_grid_uses_the_default() {
        let (on, _) = toggle_snap(Snap::Off, Snap::Off);
        assert_eq!(on, Snap::DEFAULT);
    }

    #[test]
    fn labels_and_header_name_the_signature_and_grid() {
        assert_eq!(grid_label(Snap::Triplet(8)), "1/8T");
        assert_eq!(grid_label(Snap::Off), "frei");
        assert_eq!(grid_label(Snap::Div(4)), "1/4");
        assert_eq!(signature_header(TimeSig::COMMON), "Taktart 4/4");
    }
}
