//! Kleine Popups der Transportleiste (Auto BPM, Raster) ohne gpui: welche es gibt, die Werte
//! des Rasters und das Ein und Ausschalten des Einrastens mit gemerktem Wert.

use rustdaw_model::TimeSig;

use super::time_display::sig_text;
use crate::timeline::viewport::Snap;

/// Welches Popup der Transportleiste offen ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportPopup {
    /// Rechtsklick auf das Tempo: Auto BPM.
    AutoBpm,
    /// Rechtsklick auf die Taktart: Raster und Einrasten.
    Grid,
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

/// Kurzer Text neben der Taktart, zum Beispiel `4/4 · 1/16`, bei freiem Raster `4/4 · frei`.
pub fn grid_summary(sig: TimeSig, snap: Snap) -> String {
    let grid = match snap {
        Snap::Off => "frei".to_owned(),
        other => other.label(),
    };
    format!("{} · {grid}", sig_text(sig))
}

/// Kopfzeile des Raster Popups, zum Beispiel `Taktart 4/4`.
pub fn signature_header(sig: TimeSig) -> String {
    format!("Taktart {}", sig_text(sig))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn summary_and_header_name_the_signature_and_grid() {
        assert_eq!(grid_summary(TimeSig::COMMON, Snap::Div(16)), "4/4 · 1/16");
        assert_eq!(
            grid_summary(TimeSig::COMMON, Snap::Triplet(8)),
            "4/4 · 1/8T"
        );
        assert_eq!(grid_summary(TimeSig::COMMON, Snap::Bar), "4/4 · Takt");
        assert_eq!(grid_summary(TimeSig::COMMON, Snap::Off), "4/4 · frei");
        assert_eq!(signature_header(TimeSig::COMMON), "Taktart 4/4");
        assert_eq!(sig_text(TimeSig::COMMON), "4/4");
    }
}
