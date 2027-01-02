//! Zeilen der Spuren: die Beat Seite zeigt nummerierte Zeilen, eine Spur bleibt in ihrer, auch
//! mit leeren Zeilen davor.
//!
//! Gemerkt wird je Spur nur ein Wunsch ([`Track::row`]), die Belegung rechnet
//! [`Project::track_rows`] daraus: in Listenreihenfolge ist die Zeile das Größere aus gemerkter
//! Zeile und Zeile der Vorgängerin plus eins. So stimmen Liste und Zeilen immer überein, und eine
//! eingefügte Spur schiebt nur so viele nach, wie nötig ist, ohne deren Werte zu ändern. Busse
//! haben keine Zeile, Unterspuren stehen bei ihrer Hauptspur.

use crate::id::TrackId;
use crate::project::Project;
use crate::track::{Track, TrackKind};

/// Größte gemerkte Zeile, die zählt. Höhere Werte aus einer Datei werden so gelesen, damit keine
/// Ansicht Millionen leerer Zeilen anlegt.
pub const MAX_ROW: u32 = 9_999;

/// Eine Änderung der gemerkten Zeile einer Spur, mit dem Wert davor für Undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowChange {
    /// Die Spur.
    pub track: TrackId,
    /// Gemerkte Zeile vorher.
    pub old: Option<u32>,
    /// Gemerkte Zeile nachher.
    pub new: Option<u32>,
}

impl Track {
    /// Ob die Spur eine eigene Zeile belegt: weder Bus noch Unterspur.
    #[must_use]
    pub fn takes_row(&self) -> bool {
        self.kind != TrackKind::Bus && self.parent.is_none()
    }
}

/// Die Zeile einer Spur mit dem Wunsch `stored` hinter der Vorgängerin in Zeile `above`.
fn row_below(above: Option<u32>, stored: Option<u32>) -> u32 {
    let next = above.map_or(0, |row| row.saturating_add(1));
    stored.map_or(next, |row| row.min(MAX_ROW).max(next))
}

impl Project {
    /// Welche Spur in welcher Zeile steht, von oben nach unten und ab 0 gezählt. Nur Spuren, für
    /// die [`Track::takes_row`] gilt, die Zeilen steigen streng.
    #[must_use]
    pub fn track_rows(&self) -> Vec<(TrackId, u32)> {
        let mut above = None;
        self.tracks
            .iter()
            .filter(|t| t.takes_row())
            .map(|t| {
                let row = row_below(above, t.row);
                above = Some(row);
                (t.id, row)
            })
            .collect()
    }

    /// Ob eine Spur mit eigener Zeile sich eine gemerkt hat. Ohne das verhält sich das Projekt
    /// wie eine Liste ohne Lücken.
    #[must_use]
    pub fn has_stored_rows(&self) -> bool {
        self.tracks.iter().any(|t| t.takes_row() && t.row.is_some())
    }

    /// Die Stelle in [`Project::tracks`], an der eine neue Spur mit `row` als gemerkter Zeile
    /// einzufügen ist, damit sie genau dort landet und keine andere rückt. `None`, wenn die Zeile
    /// belegt ist oder über [`MAX_ROW`] liegt.
    #[must_use]
    pub fn row_insert_index(&self, row: u32) -> Option<usize> {
        if row > MAX_ROW {
            return None;
        }
        let below = self
            .track_rows()
            .into_iter()
            .find(|&(_, taken)| taken >= row);
        match below {
            Some((_, taken)) if taken == row => None,
            // Vor der Hauptspur darunter, also hinter der Familie darüber.
            Some((id, _)) => self.tracks.iter().position(|t| t.id == id),
            None => Some(
                self.tracks
                    .iter()
                    .rposition(|t| t.kind != TrackKind::Bus)
                    .map_or(0, |last| last + 1),
            ),
        }
    }

    /// Die Änderungen, mit denen die Spuren aus `wanted` in den genannten Zeilen stehen.
    /// `wanted` nennt die Spuren mit eigener Zeile in ihrer künftigen Reihenfolge mit streng
    /// steigenden Zeilen. Geschrieben wird nur, wo die Zeile nicht schon von selbst stimmt.
    /// Ändert nichts, das tut [`Project::set_rows`].
    #[must_use]
    pub fn pin_rows(&self, wanted: &[(TrackId, u32)]) -> Vec<RowChange> {
        let mut above = None;
        let mut changes = Vec::new();
        for &(id, row) in wanted {
            let Some(track) = self.track(id) else {
                continue;
            };
            if row_below(above, track.row) != row {
                changes.push(RowChange {
                    track: id,
                    old: track.row,
                    new: Some(row),
                });
            }
            above = Some(row);
        }
        changes
    }

    /// Setzt die Werte aus `changes`: die neuen mit `forward`, sonst die alten.
    pub fn set_rows(&mut self, changes: &[RowChange], forward: bool) {
        for change in changes {
            if let Some(track) = self.track_mut(change.track) {
                track.row = if forward { change.new } else { change.old };
            }
        }
    }
}

#[cfg(test)]
mod tests;
