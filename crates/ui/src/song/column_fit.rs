//! Wie die Spalten I/O, SENDS und INSERTS nachgeben, wenn die Zeitleiste sonst zu schmal wird
//! (reine Logik ohne gpui).
//!
//! Die Zeitleiste behält mindestens die Hälfte der Fensterbreite. Reicht der Platz nicht, geben
//! die Spalten in dieser Folge nach: I/O, SENDS, INSERTS. Erst werden sie schmaler, dann
//! schließen sie. Die Inserts bleiben so am längsten, damit Effekte ablegbar bleiben. Das ist
//! nur Darstellung: die Wahl des Nutzers und die gemerkten Breiten bleiben.

use super::track_layout::{
    ColumnWidths, MIN_INSERTS_W, MIN_SENDS_W, MIN_TIMELINE_W, MIN_TRACK_W, Shown,
};

/// So schmal wird INSERTS höchstens, bevor die Spalte schließt.
pub const NARROW_INSERTS_W: f32 = 90.0;
/// So schmal wird SENDS höchstens: Ziel, dB und Pegel brauchen etwas mehr.
pub const NARROW_SENDS_W: f32 = 96.0;
/// So schmal wird I/O höchstens.
pub const NARROW_IO_W: f32 = 96.0;
/// So viel Platz muss zusätzlich frei sein, bevor eine Spalte zurückkommt. Verhindert Flackern
/// an der Grenze.
pub const HYSTERESIS: f32 = 24.0;
/// Anteil der Fensterbreite, den die Zeitleiste behält.
const TIMELINE_SHARE: f32 = 0.5;

/// Breite, die die Spurliste höchstens bekommt: `avail` ist der Platz für Liste und Zeitleiste,
/// `window_w` die Fensterbreite. `None`, solange eins von beiden unbekannt ist.
pub fn list_budget(avail: f32, window_w: f32) -> Option<f32> {
    let known = |w: f32| w.is_finite() && w > 0.0;
    (known(avail) && known(window_w))
        .then(|| avail - (window_w * TIMELINE_SHARE).max(MIN_TIMELINE_W))
}

/// Ab dieser Stufe ist die Spalte zu.
const IO_CLOSED: usize = 1;
const SENDS_CLOSED: usize = 2;
const INSERTS_CLOSED: usize = 3;

/// Ergebnis von [`fit`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// Stufe des Nachgebens, 0 heißt alle Spalten offen. Geht als `prev` in den nächsten Aufruf.
    pub step: usize,
    /// Die Breiten zum Zeichnen, geschlossene Spalten 0.
    pub widths: ColumnWidths,
}

/// Passt die Spalten in `budget`. `wanted` ist die Wahl des Nutzers, `forced` sind Spalten, die
/// ein ausdrücklicher Klick trotz Platzmangel zeigt, `prev` die bisherige Stufe. `cols.io` ist 0,
/// wenn es die Spalte I/O hier nicht gibt.
pub fn fit(
    cols: ColumnWidths,
    wanted: Shown,
    forced: Shown,
    budget: f32,
    prev: Option<usize>,
) -> Fit {
    let at_least = |w: f32, min: f32| if w.is_finite() { w.max(min) } else { min };
    let stored = ColumnWidths {
        track: at_least(cols.track, MIN_TRACK_W),
        inserts: at_least(cols.inserts, MIN_INSERTS_W),
        sends: at_least(cols.sends, MIN_SENDS_W),
        io: at_least(cols.io, 0.0),
    };
    let narrow_io = NARROW_IO_W.min(stored.io);
    // Die Breiten einer Stufe, offene Spalten mit den angegebenen Werten.
    let at = |step: usize, full: ColumnWidths| {
        let open = |wanted: bool, forced: bool, closed: usize| wanted && (forced || step < closed);
        ColumnWidths {
            track: full.track,
            inserts: if open(wanted.inserts, forced.inserts, INSERTS_CLOSED) {
                full.inserts
            } else {
                0.0
            },
            sends: if open(wanted.sends, forced.sends, SENDS_CLOSED) {
                full.sends
            } else {
                0.0
            },
            io: if step < IO_CLOSED { full.io } else { 0.0 },
        }
    };
    let narrowest = ColumnWidths {
        track: stored.track,
        inserts: NARROW_INSERTS_W,
        sends: NARROW_SENDS_W,
        io: narrow_io,
    };
    let step = (0..INSERTS_CLOSED)
        .find(|&step| {
            let margin = match prev {
                Some(prev) if step < prev => HYSTERESIS,
                _ => 0.0,
            };
            at(step, narrowest).total() + margin <= budget
        })
        .unwrap_or(INSERTS_CLOSED);
    let mut widths = at(step, stored);
    let mut excess = widths.total() - budget;
    for (col, min) in [
        (&mut widths.io, narrow_io),
        (&mut widths.sends, NARROW_SENDS_W),
        (&mut widths.inserts, NARROW_INSERTS_W),
    ] {
        if *col > 0.0 && excess > 0.0 {
            let cut = excess.min(*col - min);
            *col -= cut;
            excess -= cut;
        }
    }
    // TRACK gibt erst nach, wenn die anderen Spalten schon alles gegeben haben.
    if step == INSERTS_CLOSED && excess > 0.0 {
        widths.track = (widths.track - excess).max(MIN_TRACK_W);
    }
    Fit { step, widths }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{INSERTS_W, IO_W, SENDS_W, TRACK_NAME_W};

    const NONE: Shown = Shown {
        inserts: false,
        sends: false,
    };

    /// Die Wahl der großen Zeile: alle Spalten in ihrer Standardbreite.
    fn big() -> ColumnWidths {
        ColumnWidths {
            io: IO_W,
            ..ColumnWidths::default()
        }
    }

    fn auto(budget: f32, prev: Option<usize>) -> Fit {
        fit(big(), Shown::ALL, NONE, budget, prev)
    }

    /// TRACK, INSERTS, SENDS, I/O.
    fn widths(f: Fit) -> (f32, f32, f32, f32) {
        let w = f.widths;
        (w.track, w.inserts, w.sends, w.io)
    }

    const ALL_W: f32 = TRACK_NAME_W + INSERTS_W + SENDS_W + IO_W;

    #[test]
    fn the_budget_leaves_half_the_window_to_the_timeline() {
        assert_eq!(list_budget(1036.0, 1280.0), Some(396.0));
        assert_eq!(list_budget(0.0, 1280.0), None);
        assert_eq!(list_budget(1036.0, f32::NAN), None);
        // Winzige Fenster: die Zeitleiste behält ihre Mindestbreite.
        assert_eq!(list_budget(500.0, 300.0), Some(300.0));
    }

    #[test]
    fn enough_room_keeps_the_chosen_widths() {
        assert_eq!(
            widths(auto(716.0, None)),
            (TRACK_NAME_W, INSERTS_W, SENDS_W, IO_W)
        );
    }

    #[test]
    fn io_gets_narrower_first_then_sends_then_inserts() {
        let w = |budget| widths(auto(budget, None));
        let io = IO_W - 10.0;
        assert_eq!(w(ALL_W - 10.0), (TRACK_NAME_W, INSERTS_W, SENDS_W, io));
        let sends = SENDS_W - (38.0 - (IO_W - NARROW_IO_W));
        assert_eq!(
            w(ALL_W - 38.0),
            (TRACK_NAME_W, INSERTS_W, sends, NARROW_IO_W)
        );
        let narrow = TRACK_NAME_W + NARROW_INSERTS_W + NARROW_SENDS_W + NARROW_IO_W;
        assert_eq!(
            w(narrow),
            (TRACK_NAME_W, NARROW_INSERTS_W, NARROW_SENDS_W, NARROW_IO_W)
        );
    }

    #[test]
    fn then_io_closes_then_sends_then_inserts() {
        let w = |budget| widths(auto(budget, None));
        // Ohne I/O haben die anderen wieder ihre volle Breite.
        assert_eq!(w(515.0), (TRACK_NAME_W, INSERTS_W, SENDS_W, 0.0));
        // 1280 px mit offenem Browser: die Inserts bleiben.
        assert_eq!(w(396.0), (TRACK_NAME_W, INSERTS_W, 0.0, 0.0));
        assert_eq!(w(340.0), (TRACK_NAME_W, 101.0, 0.0, 0.0));
        assert_eq!(w(300.0), (TRACK_NAME_W, 0.0, 0.0, 0.0));
        assert_eq!(w(100.0), (MIN_TRACK_W, 0.0, 0.0, 0.0));
    }

    #[test]
    fn a_column_comes_back_only_with_some_spare_room() {
        let need = TRACK_NAME_W + NARROW_INSERTS_W + NARROW_SENDS_W;
        let hidden = auto(need - 1.0, None);
        assert_eq!(hidden.widths.sends, 0.0);
        let still = auto(need + 1.0, Some(hidden.step));
        assert_eq!(still.widths.sends, 0.0);
        let back = auto(need + HYSTERESIS, Some(still.step));
        assert!(back.widths.sends >= NARROW_SENDS_W);
        // Und geht erst wieder, wenn es wirklich nicht mehr passt.
        assert_eq!(auto(need, Some(back.step)).step, back.step);
        // Dieselbe Eingabe mit der eigenen Stufe ändert nichts.
        assert_eq!(auto(need + 1.0, Some(still.step)), still);
    }

    #[test]
    fn an_explicit_click_beats_the_automatic() {
        let forced = Shown {
            inserts: false,
            sends: true,
        };
        let f = fit(big(), Shown::ALL, forced, 300.0, None);
        assert_eq!(
            widths(f),
            (300.0 - NARROW_SENDS_W, 0.0, NARROW_SENDS_W, 0.0)
        );
    }

    #[test]
    fn unwanted_columns_stay_hidden() {
        let wanted = Shown {
            inserts: false,
            sends: true,
        };
        let f = fit(big(), wanted, NONE, 2000.0, None);
        assert_eq!(widths(f), (TRACK_NAME_W, 0.0, SENDS_W, IO_W));
        // Ohne I/O (Seitenleiste) bleibt es auch mit viel Platz weg.
        let f = fit(ColumnWidths::default(), Shown::ALL, NONE, 2000.0, None);
        assert_eq!(f.widths.io, 0.0);
    }
}
