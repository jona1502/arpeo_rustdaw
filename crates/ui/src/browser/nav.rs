//! Tastaturführung im Browser ohne gpui: markierte Zeile bewegen, auf und zuklappen.
//!
//! Die Funktionen arbeiten auf der flachen Zeilenliste, so wie die Ansicht sie zeichnet,
//! und liefern nur, was passieren soll. Ordner lesen und neu zeichnen bleibt Sache der Ansicht.

use std::path::PathBuf;

use super::tree::Row;

/// Eine Zeile der Ansicht: aus „Abgelegt“ (`placed`) oder aus dem Baum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Ob die Zeile im Abschnitt „Abgelegt“ steht. Derselbe Pfad kann in beiden Abschnitten stehen.
    pub placed: bool,
    /// Die Zeile selbst.
    pub row: Row,
}

/// Die markierte Zeile, über Abschnitt und Pfad benannt, damit sie Auf und Zuklappen überlebt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    /// Abschnitt „Abgelegt“ oder Baum.
    pub placed: bool,
    /// Pfad der Zeile.
    pub path: PathBuf,
}

/// Was eine Taste auslöst.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nichts.
    Stay,
    /// Markierung auf diese Zeile setzen.
    Select(Selection),
    /// Diesen Ordner auf oder zuklappen.
    Toggle(PathBuf),
}

/// Baut die Zeilenliste: erst die abgelegten Dateien, dann der Baum.
pub fn items(placed: &[PathBuf], tree_rows: Vec<Row>) -> Vec<Item> {
    let _ = (placed, tree_rows);
    todo!("implemented in next commit")
}

/// Index der markierten Zeile in `items`, falls sie sichtbar ist.
pub fn position(items: &[Item], sel: Option<&Selection>) -> Option<usize> {
    let _ = (items, sel);
    todo!("implemented in next commit")
}

/// Bewegt die Markierung um `delta` wählbare Zeilen, ohne Umlauf. Ohne Markierung führt
/// Pfeil runter zur ersten und Pfeil hoch zur letzten Zeile.
pub fn move_selection(items: &[Item], sel: Option<&Selection>, delta: isize) -> Option<Selection> {
    let _ = (items, sel, delta);
    todo!("implemented in next commit")
}

/// Pfeil rechts: zugeklappten Ordner aufklappen, bei aufgeklapptem in den ersten Eintrag gehen.
pub fn key_right(items: &[Item], sel: Option<&Selection>) -> Step {
    let _ = (items, sel);
    todo!("implemented in next commit")
}

/// Pfeil links: aufgeklappten Ordner zuklappen, sonst zum übergeordneten Ordner gehen.
pub fn key_left(items: &[Item], sel: Option<&Selection>) -> Step {
    let _ = (items, sel);
    todo!("implemented in next commit")
}

/// Enter: Ordner auf oder zuklappen, bei Dateien nichts.
pub fn key_enter(items: &[Item], sel: Option<&Selection>) -> Step {
    let _ = (items, sel);
    todo!("implemented in next commit")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::tree::RowKind;

    fn row(path: &str, depth: usize, kind: RowKind, expanded: bool) -> Row {
        Row {
            path: PathBuf::from(path),
            name: path.rsplit('/').next().unwrap_or(path).to_string(),
            depth,
            kind,
            expanded,
        }
    }

    fn sel(placed: bool, path: &str) -> Selection {
        Selection {
            placed,
            path: PathBuf::from(path),
        }
    }

    /// Abgelegt: /x/a.wav. Baum: /m (offen) mit /m/d (zu), /m/k.wav, Hinweis „weitere“.
    fn sample() -> Vec<Item> {
        items(
            &[PathBuf::from("/x/a.wav")],
            vec![
                row("/m", 0, RowKind::Place, true),
                row("/m/d", 1, RowKind::Dir, false),
                row("/m/k.wav", 1, RowKind::File, false),
                row("/m", 1, RowKind::More(3), false),
                row("/n", 0, RowKind::Place, false),
            ],
        )
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn items_put_placed_files_first() {
        let v = sample();
        assert_eq!(v.len(), 6);
        assert!(v[0].placed && v[0].row.kind == RowKind::File);
        assert!(v[1..].iter().all(|i| !i.placed));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn position_finds_section_and_path() {
        let v = sample();
        assert_eq!(position(&v, Some(&sel(true, "/x/a.wav"))), Some(0));
        assert_eq!(position(&v, Some(&sel(false, "/x/a.wav"))), None);
        assert_eq!(position(&v, Some(&sel(false, "/m/k.wav"))), Some(3));
        assert_eq!(position(&v, None), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn down_and_up_start_at_the_ends() {
        let v = sample();
        assert_eq!(move_selection(&v, None, 1), Some(sel(true, "/x/a.wav")));
        assert_eq!(move_selection(&v, None, -1), Some(sel(false, "/n")));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn moving_skips_hints_and_stops_at_the_ends() {
        let v = sample();
        let k = sel(false, "/m/k.wav");
        assert_eq!(move_selection(&v, Some(&k), 1), Some(sel(false, "/n")));
        let last = sel(false, "/n");
        assert_eq!(move_selection(&v, Some(&last), 1), Some(last.clone()));
        let first = sel(true, "/x/a.wav");
        assert_eq!(move_selection(&v, Some(&first), -1), Some(first.clone()));
        assert_eq!(move_selection(&v, Some(&last), -1), Some(k));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn moving_from_a_vanished_row_restarts_at_the_end() {
        let v = sample();
        let gone = sel(false, "/weg");
        assert_eq!(
            move_selection(&v, Some(&gone), 1),
            Some(sel(true, "/x/a.wav"))
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn moving_in_an_empty_list_selects_nothing() {
        assert_eq!(move_selection(&[], None, 1), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn right_expands_a_closed_folder_and_enters_an_open_one() {
        let v = sample();
        assert_eq!(
            key_right(&v, Some(&sel(false, "/m/d"))),
            Step::Toggle(PathBuf::from("/m/d"))
        );
        assert_eq!(
            key_right(&v, Some(&sel(false, "/m"))),
            Step::Select(sel(false, "/m/d"))
        );
        assert_eq!(key_right(&v, Some(&sel(false, "/m/k.wav"))), Step::Stay);
        assert_eq!(key_right(&v, None), Step::Stay);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn right_on_an_open_empty_folder_stays() {
        let v = items(
            &[],
            vec![
                row("/e", 0, RowKind::Place, true),
                row("/n", 0, RowKind::Place, false),
            ],
        );
        assert_eq!(key_right(&v, Some(&sel(false, "/e"))), Step::Stay);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn left_collapses_an_open_folder_else_goes_to_the_parent() {
        let v = sample();
        assert_eq!(
            key_left(&v, Some(&sel(false, "/m"))),
            Step::Toggle(PathBuf::from("/m"))
        );
        assert_eq!(
            key_left(&v, Some(&sel(false, "/m/d"))),
            Step::Select(sel(false, "/m"))
        );
        assert_eq!(
            key_left(&v, Some(&sel(false, "/m/k.wav"))),
            Step::Select(sel(false, "/m"))
        );
        assert_eq!(key_left(&v, Some(&sel(false, "/n"))), Step::Stay);
        assert_eq!(key_left(&v, Some(&sel(true, "/x/a.wav"))), Step::Stay);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn enter_toggles_folders_only() {
        let v = sample();
        assert_eq!(
            key_enter(&v, Some(&sel(false, "/m"))),
            Step::Toggle(PathBuf::from("/m"))
        );
        assert_eq!(
            key_enter(&v, Some(&sel(false, "/m/d"))),
            Step::Toggle(PathBuf::from("/m/d"))
        );
        assert_eq!(key_enter(&v, Some(&sel(false, "/m/k.wav"))), Step::Stay);
        assert_eq!(key_enter(&v, None), Step::Stay);
    }
}
