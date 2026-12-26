//! Ansicht der Spurliste ohne gpui: welche Spaltengruppen sichtbar sind, Spalten oder
//! Seitenleiste, und welche Spur die Seitenleiste zeigt.
//!
//! Die Wahl ([`TrackView`]) ist eine Einstellung der Oberfläche und wird über
//! [`crate::prefs::Preferences`] gemerkt. Die offene Seitenleiste ([`Sidebar`]) ist Zustand der
//! Sitzung, wie eingeklappte Spuren und Spaltenbreiten.

use rustdaw_model::{Project, Slot, Track, TrackId};

use super::sends::can_have_sends;
use super::track_layout::Shown;
use super::track_list::{SendChip, send_chip_at};

/// Breite der Seitenleiste mit Inserts und Sends der gewählten Spur.
pub const SIDEBAR_W: f32 = 280.0;

/// Anzahl der Plätze je Spur, Inserts wie Sends (A bis J).
pub const SLOT_COUNT: usize = 10;

/// Wie die Spurliste Inserts und Sends zeigt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrackViewMode {
    /// Als Spalten INSERTS und SENDS neben TRACK, die Voreinstellung.
    #[default]
    Columns,
    /// Ohne Spalten, ein Klick auf eine Spur öffnet links die Seitenleiste.
    Sidebar,
}

impl TrackViewMode {
    /// Beide Arten in der Reihenfolge des Umschalters.
    pub const ALL: [TrackViewMode; 2] = [TrackViewMode::Columns, TrackViewMode::Sidebar];

    /// Beschriftung im Umschalter.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Columns => "Spalten",
            Self::Sidebar => "Seitenleiste",
        }
    }
}

/// Die gemerkte Ansicht der Spurliste: Schalter für die Spalten INSERTS und SENDS und die Art.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackView {
    /// Spalte INSERTS sichtbar (nur in [`TrackViewMode::Columns`]).
    pub inserts: bool,
    /// Spalte SENDS sichtbar (nur in [`TrackViewMode::Columns`]).
    pub sends: bool,
    /// Spalten oder Seitenleiste.
    pub mode: TrackViewMode,
}

impl Default for TrackView {
    fn default() -> Self {
        Self {
            inserts: true,
            sends: true,
            mode: TrackViewMode::Columns,
        }
    }
}

impl TrackView {
    /// Nur die Spalte TRACK, so steht die Spurliste auf der Beat Seite.
    pub const FOLDED: Self = Self {
        inserts: false,
        sends: false,
        mode: TrackViewMode::Columns,
    };

    /// Die Spalten, die neben TRACK gezeichnet werden. In der Seitenleiste keine.
    pub fn shown(&self) -> Shown {
        match self.mode {
            TrackViewMode::Columns => Shown {
                inserts: self.inserts,
                sends: self.sends,
            },
            TrackViewMode::Sidebar => Shown {
                inserts: false,
                sends: false,
            },
        }
    }

    /// Ob die Schalter Inserts und Sends gerade wirken. In der Seitenleiste nicht, dort stehen
    /// sie gedämpft.
    pub fn toggles_active(&self) -> bool {
        self.mode == TrackViewMode::Columns
    }
}

/// Breite, die der Spurliste und der Zeitleiste neben einer offenen Seitenleiste bleibt.
/// Eine unbekannte Seitenbreite (nicht positiv oder ungültig) bleibt unbekannt.
pub fn list_avail(page_w: f32, sidebar_open: bool) -> f32 {
    if sidebar_open && page_w.is_finite() {
        (page_w - SIDEBAR_W).max(0.0)
    } else {
        page_w
    }
}

/// Die Seitenleiste: welche Spur sie zeigt, `None` heißt geschlossen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sidebar {
    track: Option<TrackId>,
}

impl Sidebar {
    /// Die Spur der offenen Seitenleiste.
    pub fn track(&self) -> Option<TrackId> {
        self.track
    }

    /// Ob die Seitenleiste offen ist.
    pub fn is_open(&self) -> bool {
        self.track.is_some()
    }

    /// Ein Mausdruck auf die Zeile der Spur `track`. Nur in [`TrackViewMode::Sidebar`]: eine
    /// geschlossene Leiste öffnet sich, ein Klick auf die gezeigte Spur schließt sie, eine andere
    /// Spur wechselt den Inhalt. Ein Druck auf einen Knopf der Zeile (`on_control`: M, S, Rec,
    /// Pfeil, Regler) öffnet und schließt nichts, und ein Doppelklick (`click_count` ab 2) gehört
    /// dem Einstellungsfenster. Gibt zurück, ob sich etwas geändert hat.
    pub fn click(
        &mut self,
        mode: TrackViewMode,
        track: TrackId,
        on_control: bool,
        click_count: usize,
    ) -> bool {
        if mode != TrackViewMode::Sidebar || on_control || click_count >= 2 {
            return false;
        }
        self.track = if self.track == Some(track) {
            None
        } else {
            Some(track)
        };
        true
    }

    /// Die Auswahl der Spurliste hat sich geändert (Pfeiltasten, Klick auf einen Knopf): eine
    /// offene Leiste zeigt die neue Spur. Ohne Auswahl bleibt sie, wie sie ist.
    pub fn follow_selection(&mut self, selected: Option<TrackId>) -> bool {
        match (self.track, selected) {
            (Some(open), Some(sel)) if open != sel => {
                self.track = Some(sel);
                true
            }
            _ => false,
        }
    }

    /// Escape: schließt die offene Leiste, wenn die Spurliste selbst den Fokus hat
    /// (`list_focused`) und kein Menü der Seite offen ist (`menu_open`, das schließt zuerst).
    /// Gibt zurück, ob die Taste verbraucht ist.
    pub fn escape(&mut self, menu_open: bool, list_focused: bool) -> bool {
        if menu_open || !list_focused {
            return false;
        }
        self.track.take().is_some()
    }

    /// Die Art hat gewechselt: außerhalb von [`TrackViewMode::Sidebar`] schließt die Leiste.
    pub fn set_mode(&mut self, mode: TrackViewMode) -> bool {
        mode != TrackViewMode::Sidebar && self.track.take().is_some()
    }

    /// Schließt die Leiste, wenn ihre Spur nicht mehr im Projekt ist (Löschen, Undo).
    pub fn retain_existing(&mut self, project: &Project) -> bool {
        let gone = self.track.is_some_and(|id| project.track(id).is_none());
        if gone {
            self.track = None;
        }
        gone
    }
}

/// Ein Insert Platz in der Seitenleiste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsertRow<'a> {
    /// Platz in der Spur, 0 bis 9.
    pub slot: usize,
    /// Name des Plugins, `None` für einen freien Platz.
    pub name: Option<&'a str>,
    /// Ob das Plugin umgangen ist.
    pub bypassed: bool,
}

/// Alle [`SLOT_COUNT`] Insert Plätze der Spur in Platz Reihenfolge, auch fehlende als frei.
pub fn insert_rows(track: &Track) -> Vec<InsertRow<'_>> {
    (0..SLOT_COUNT)
        .map(|slot| match track.inserts.get(slot) {
            Some(Slot::Plugin { name, bypass, .. }) => InsertRow {
                slot,
                name: Some(name.as_str()),
                bypassed: *bypass,
            },
            _ => InsertRow {
                slot,
                name: None,
                bypassed: false,
            },
        })
        .collect()
}

/// Alle [`SLOT_COUNT`] Send Plätze der Spur in Platz Reihenfolge: der Chip eines belegten
/// Platzes oder `None` für einen freien. Send Spuren haben keine Sends, dann ist die Liste leer.
pub fn send_rows(project: &Project, track: &Track) -> Vec<(usize, Option<SendChip>)> {
    if !can_have_sends(track) {
        return Vec::new();
    }
    (0..SLOT_COUNT)
        .map(|slot| (slot, send_chip_at(project, track, slot)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, Send, TrackKind};

    fn project() -> Project {
        let mut p = Project::new("t");
        for (name, kind) in [
            ("Drums", TrackKind::Audio),
            ("Bass", TrackKind::Midi),
            ("Room", TrackKind::Bus),
        ] {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
        }
        p
    }

    const A: TrackId = TrackId(0);
    const B: TrackId = TrackId(1);

    fn open_on(track: TrackId) -> Sidebar {
        let mut s = Sidebar::default();
        s.click(TrackViewMode::Sidebar, track, false, 1);
        s
    }

    // ---- Ansicht ----

    #[test]
    fn default_view_shows_both_columns() {
        let v = TrackView::default();
        assert!(v.inserts && v.sends);
        assert_eq!(v.mode, TrackViewMode::Columns);
        assert_eq!(v.shown(), Shown::ALL);
        assert!(v.toggles_active());
    }

    #[test]
    fn mode_labels_are_german_and_in_toggle_order() {
        let labels: Vec<_> = TrackViewMode::ALL.iter().map(|m| m.label()).collect();
        assert_eq!(labels, ["Spalten", "Seitenleiste"]);
        assert_eq!(TrackViewMode::default(), TrackViewMode::Columns);
    }

    #[test]
    fn toggles_pick_the_columns_in_column_mode() {
        for (inserts, sends) in [(true, true), (true, false), (false, true), (false, false)] {
            let v = TrackView {
                inserts,
                sends,
                mode: TrackViewMode::Columns,
            };
            assert_eq!(v.shown(), Shown { inserts, sends });
        }
    }

    #[test]
    fn sidebar_mode_hides_both_columns_and_dims_the_toggles() {
        for (inserts, sends) in [(true, true), (false, true), (false, false)] {
            let v = TrackView {
                inserts,
                sends,
                mode: TrackViewMode::Sidebar,
            };
            assert_eq!(
                v.shown(),
                Shown {
                    inserts: false,
                    sends: false
                }
            );
            assert!(!v.toggles_active());
        }
    }

    #[test]
    fn an_open_sidebar_takes_its_width_from_the_list() {
        assert_eq!(list_avail(1200.0, false), 1200.0);
        assert_eq!(list_avail(1200.0, true), 1200.0 - SIDEBAR_W);
        // Nie negativ, eine unbekannte Breite bleibt unbekannt.
        assert_eq!(list_avail(100.0, true), 0.0);
        assert_eq!(list_avail(0.0, true), 0.0);
        assert!(list_avail(f32::NAN, true).is_nan());
    }

    // ---- Seitenleiste ----

    #[test]
    fn a_click_opens_the_same_track_closes_another_switches() {
        let mut s = Sidebar::default();
        assert!(!s.is_open());
        assert!(s.click(TrackViewMode::Sidebar, A, false, 1));
        assert_eq!(s.track(), Some(A));
        assert!(s.click(TrackViewMode::Sidebar, B, false, 1));
        assert_eq!(s.track(), Some(B));
        assert!(s.click(TrackViewMode::Sidebar, B, false, 1));
        assert!(!s.is_open());
    }

    #[test]
    fn clicks_in_column_mode_never_open_the_sidebar() {
        let mut s = Sidebar::default();
        assert!(!s.click(TrackViewMode::Columns, A, false, 1));
        assert!(!s.is_open());
    }

    #[test]
    fn buttons_and_double_clicks_neither_open_nor_close() {
        let mut s = Sidebar::default();
        assert!(!s.click(TrackViewMode::Sidebar, A, true, 1));
        assert!(!s.is_open());
        let mut s = open_on(A);
        // M auf der offenen Spur schließt nicht.
        assert!(!s.click(TrackViewMode::Sidebar, A, true, 1));
        assert_eq!(s.track(), Some(A));
        // Der zweite Druck eines Doppelklicks (Einstellungen) schließt nicht wieder.
        assert!(!s.click(TrackViewMode::Sidebar, A, false, 2));
        assert_eq!(s.track(), Some(A));
    }

    #[test]
    fn an_open_sidebar_follows_the_selection() {
        let mut s = open_on(A);
        assert!(s.follow_selection(Some(B)));
        assert_eq!(s.track(), Some(B));
        assert!(!s.follow_selection(Some(B)));
        // Ohne Auswahl bleibt die Leiste, eine geschlossene öffnet die Auswahl nicht.
        assert!(!s.follow_selection(None));
        assert_eq!(s.track(), Some(B));
        let mut closed = Sidebar::default();
        assert!(!closed.follow_selection(Some(A)));
        assert!(!closed.is_open());
    }

    #[test]
    fn escape_closes_only_with_list_focus_and_no_menu() {
        let mut s = open_on(A);
        assert!(!s.escape(true, true), "erst das Menü");
        assert!(!s.escape(false, false), "Fokus woanders");
        assert!(s.is_open());
        assert!(s.escape(false, true));
        assert!(!s.is_open());
        // Geschlossen verbraucht Escape nichts.
        assert!(!s.escape(false, true));
    }

    #[test]
    fn leaving_sidebar_mode_closes_it() {
        let mut s = open_on(A);
        assert!(!s.set_mode(TrackViewMode::Sidebar));
        assert!(s.is_open());
        assert!(s.set_mode(TrackViewMode::Columns));
        assert!(!s.is_open());
        assert!(!s.set_mode(TrackViewMode::Columns));
    }

    #[test]
    fn a_deleted_track_closes_the_sidebar() {
        let mut p = project();
        let mut s = open_on(B);
        assert!(!s.retain_existing(&p));
        assert!(s.is_open());
        p.tracks.retain(|t| t.id != B);
        assert!(s.retain_existing(&p));
        assert!(!s.is_open());
    }

    // ---- Plätze ----

    #[test]
    fn insert_rows_list_all_ten_slots_with_bypass() {
        let mut p = project();
        p.tracks[0].inserts[0] = Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
        };
        p.tracks[0].inserts[7] = Slot::Plugin {
            name: "Comp".into(),
            bypass: true,
            external: None,
        };
        let rows = insert_rows(&p.tracks[0]);
        assert_eq!(rows.len(), SLOT_COUNT);
        assert_eq!(
            rows.iter().map(|r| r.slot).collect::<Vec<_>>(),
            (0..SLOT_COUNT).collect::<Vec<_>>()
        );
        assert_eq!(rows[0].name, Some("EQ"));
        assert!(!rows[0].bypassed);
        assert_eq!(rows[7].name, Some("Comp"));
        assert!(rows[7].bypassed);
        assert!(rows[1].name.is_none() && !rows[1].bypassed);
    }

    #[test]
    fn send_rows_list_all_ten_slots_and_none_on_send_tracks() {
        let mut p = project();
        let room = p.tracks[2].id;
        p.tracks[0].sends[6] = Send {
            target: Some(room),
            level_db: -6.0,
            ..Send::default()
        };
        let rows = send_rows(&p, &p.tracks[0]);
        assert_eq!(rows.len(), SLOT_COUNT);
        assert_eq!(rows[6].0, 6);
        let Some(chip) = &rows[6].1 else {
            panic!("Send auf G fehlt")
        };
        assert_eq!(chip.name, "Room");
        assert_eq!(chip.level, "-6.0 dB");
        assert!(rows.iter().filter(|(_, c)| c.is_some()).count() == 1);
        assert!(send_rows(&p, &p.tracks[2]).is_empty());
    }
}
