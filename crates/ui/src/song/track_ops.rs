//! Spuren verwalten: umbenennen, löschen, duplizieren und umsortieren, ohne gpui.
//!
//! Die Ansicht (`SongPage`) ruft diese Funktionen auf, wendet den Edit sofort an und meldet
//! ihn der Shell. Alles hier ist reine Logik und einzeln testbar.
//!
//! Sends anderer Spuren auf eine gelöschte Send Spur bleiben stehen: ihr Ziel zeigt dann auf
//! eine Kennung, die es nicht mehr gibt, und die Spurliste zeigt "?" als Namen. Nichts wird
//! still mitgelöscht. Wer die Spur per Undo zurückholt, bekommt die Sends damit unverändert
//! wieder verbunden.

use std::any::Any;
use std::ops::Range;

use rustdaw_model::{Project, Rgb, Track, TrackId};

use crate::history::{Commands, Edit};
use crate::theme::Theme;

/// Wie weit die Maus bei gedrückter Taste wandern muss, bis aus einem Klick ein Ziehen wird.
pub const DRAG_THRESHOLD: f32 = 4.0;

/// Suffix für den Namen einer Kopie.
pub const COPY_SUFFIX: &str = " Kopie";

/// Der Name nach dem Eingeben: ohne Leerraum an den Enden. Ein leerer Name ist abgelehnt.
pub fn normalize_name(raw: &str) -> Option<String> {
    let _ = raw;
    unimplemented!()
}

/// Texteingabe für den Namen: wie die Anfrage der Befehlspalette ein Text, an den Zeichen
/// hängen und von dem die Rücktaste das letzte nimmt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameInput {
    text: String,
}

impl NameInput {
    /// Eingabe mit dem bisherigen Namen als Anfangswert.
    pub fn new(initial: &str) -> Self {
        let _ = initial;
        unimplemented!()
    }

    /// Der Text, so wie er jetzt im Feld steht.
    pub fn text(&self) -> &str {
        unimplemented!()
    }

    /// Hängt Text an. Steuerzeichen (Zeilenumbruch, Tabulator) werden ignoriert.
    pub fn push_text(&mut self, text: &str) {
        let _ = text;
        unimplemented!()
    }

    /// Löscht das letzte Zeichen, bei leerem Feld passiert nichts.
    pub fn backspace(&mut self) {
        unimplemented!()
    }
}

/// Benennt eine Spur um.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameTrackEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Name vorher.
    pub from: String,
    /// Name nachher.
    pub to: String,
}

/// Entfernt eine Spur samt Clips. Zurücknehmen stellt sie an derselben Stelle der Liste wieder
/// her.
#[derive(Clone, Debug, PartialEq)]
pub struct DeleteTrackEdit {
    /// Position in `Project::tracks`, an der die Spur stand.
    pub index: usize,
    /// Die Spur, vollständig, mit Clips.
    pub track: Track,
}

/// Legt die Kopie einer Spur an einer Stelle der Liste an. Zurücknehmen entfernt genau diese
/// Kennung wieder.
#[derive(Clone, Debug, PartialEq)]
pub struct DuplicateTrackEdit {
    /// Position in `Project::tracks`, an der die Kopie steht.
    pub index: usize,
    /// Die Kopie mit neuer Kennung, neuen Clip Kennungen, Namen und Farbe.
    pub track: Track,
}

/// Verschiebt eine Spur in `Project::tracks` von `from` nach `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveTrackEdit {
    /// Position vorher.
    pub from: usize,
    /// Position nachher.
    pub to: usize,
}

/// Ein Edit der Spurverwaltung, damit die Seite der Shell nur einen Ereignistyp meldet.
#[derive(Clone, Debug, PartialEq)]
pub enum TrackManageEdit {
    /// Umbenennen.
    Rename(RenameTrackEdit),
    /// Löschen.
    Delete(DeleteTrackEdit),
    /// Duplizieren.
    Duplicate(DuplicateTrackEdit),
    /// Umsortieren.
    Move(MoveTrackEdit),
}

impl Edit for RenameTrackEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        let _ = project;
        unimplemented!()
    }

    fn revert_project(&self, project: &mut Project) {
        let _ = project;
        unimplemented!()
    }

    fn label(&self) -> String {
        unimplemented!()
    }
}

impl Edit for DeleteTrackEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        let _ = project;
        unimplemented!()
    }

    fn revert_project(&self, project: &mut Project) {
        let _ = project;
        unimplemented!()
    }

    fn label(&self) -> String {
        unimplemented!()
    }
}

impl Edit for DuplicateTrackEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        let _ = project;
        unimplemented!()
    }

    fn revert_project(&self, project: &mut Project) {
        let _ = project;
        unimplemented!()
    }

    fn label(&self) -> String {
        unimplemented!()
    }
}

impl Edit for MoveTrackEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        let _ = project;
        unimplemented!()
    }

    fn revert_project(&self, project: &mut Project) {
        let _ = project;
        unimplemented!()
    }

    fn label(&self) -> String {
        unimplemented!()
    }
}

impl Edit for TrackManageEdit {
    fn apply(&self, out: &mut Commands) {
        match self {
            Self::Rename(e) => e.apply(out),
            Self::Delete(e) => e.apply(out),
            Self::Duplicate(e) => e.apply(out),
            Self::Move(e) => e.apply(out),
        }
    }

    fn revert(&self, out: &mut Commands) {
        match self {
            Self::Rename(e) => e.revert(out),
            Self::Delete(e) => e.revert(out),
            Self::Duplicate(e) => e.revert(out),
            Self::Move(e) => e.revert(out),
        }
    }

    fn apply_project(&self, project: &mut Project) {
        match self {
            Self::Rename(e) => e.apply_project(project),
            Self::Delete(e) => e.apply_project(project),
            Self::Duplicate(e) => e.apply_project(project),
            Self::Move(e) => e.apply_project(project),
        }
    }

    fn revert_project(&self, project: &mut Project) {
        match self {
            Self::Rename(e) => e.revert_project(project),
            Self::Delete(e) => e.revert_project(project),
            Self::Duplicate(e) => e.revert_project(project),
            Self::Move(e) => e.revert_project(project),
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Rename(e) => e.label(),
            Self::Delete(e) => e.label(),
            Self::Duplicate(e) => e.label(),
            Self::Move(e) => e.label(),
        }
    }

    fn merge(&mut self, _next: &dyn Edit) -> bool {
        false
    }

    fn as_any(&self) -> Option<&dyn Any> {
        None
    }
}

/// Der Edit zum Umbenennen. `None`, wenn es die Spur nicht gibt, der neue Name leer ist oder
/// nach dem Kürzen dem alten gleicht.
pub fn rename_edit(project: &Project, track: TrackId, raw: &str) -> Option<RenameTrackEdit> {
    let _ = (project, track, raw);
    unimplemented!()
}

/// Der Edit zum Löschen, `None` ohne die Spur.
pub fn delete_edit(project: &Project, track: TrackId) -> Option<DeleteTrackEdit> {
    let _ = (project, track);
    unimplemented!()
}

/// Die erste Farbe der Palette, die keine Spur trägt. Sind alle vergeben, geht es reihum nach
/// der Zahl der Spuren weiter. Eine leere Palette liefert Grau.
///
/// VORLÄUFIG: die Aufgabe "track-colors" baut `next_free_color`. Beim Zusammenführen ersetzt
/// deren Funktion diese hier.
pub fn first_unused_color(project: &Project, palette: &[Rgb]) -> Rgb {
    let _ = (project, palette);
    unimplemented!()
}

/// Die Palette des Themes als Modellfarben.
pub fn theme_palette(theme: &Theme) -> Vec<Rgb> {
    let _ = theme;
    unimplemented!()
}

/// Der Edit zum Duplizieren: die Kopie steht direkt hinter dem Original, heißt
/// "<Name> Kopie", trägt `color` und bekommt eine neue Spur Kennung und neue Clip Kennungen aus
/// dem Projekt. Die Aufnahme Bereitschaft der Kopie ist aus. `None` ohne die Spur. Der Edit ist
/// noch nicht angewendet, die Zähler des Projekts laufen aber weiter.
pub fn duplicate_edit(
    project: &mut Project,
    track: TrackId,
    color: Rgb,
) -> Option<DuplicateTrackEdit> {
    let _ = (project, track, color);
    unimplemented!()
}

/// Die Kennungen in der Reihenfolge der Spurliste (erst normale Spuren, dann Send Spuren).
pub fn display_order(project: &Project) -> Vec<TrackId> {
    let _ = project;
    unimplemented!()
}

/// Der Bereich der Spurliste, in dem die Spur stehen darf: alle normalen Spuren oder alle Send
/// Spuren. `None` ohne die Spur.
pub fn group_range(project: &Project, track: TrackId) -> Option<Range<usize>> {
    let _ = (project, track);
    unimplemented!()
}

/// Die Lücke der Spurliste (0 vor der ersten Zeile bis `rows` hinter der letzten), die der
/// Höhe `y` über dem Listenanfang am nächsten liegt. `y` und `row_h` dürfen beliebig sein.
pub fn nearest_gap(y: f32, row_h: f32, rows: usize) -> usize {
    let _ = (y, row_h, rows);
    unimplemented!()
}

/// Klemmt eine Lücke auf die Gruppe der Spur, damit normale Spuren nie zwischen Send Spuren
/// landen und umgekehrt. `None` ohne die Spur.
pub fn clamp_gap(project: &Project, track: TrackId, gap: usize) -> Option<usize> {
    let _ = (project, track, gap);
    unimplemented!()
}

/// Der Edit, der die Spur in die Lücke `gap` der Spurliste setzt. `None`, wenn es die Spur nicht
/// gibt oder sie dadurch an ihrem Platz bliebe. Die Lücke wird auf die Gruppe der Spur geklemmt.
pub fn move_edit(project: &Project, track: TrackId, gap: usize) -> Option<MoveTrackEdit> {
    let _ = (project, track, gap);
    unimplemented!()
}

/// Wen die Auswahl nach dem Löschen trifft: die nächste Spur der Spurliste, sonst die davor,
/// sonst keine. Gelöscht wird nichts, die Funktion liest nur.
pub fn selection_after_delete(project: &Project, deleted: TrackId) -> Option<TrackId> {
    let _ = (project, deleted);
    unimplemented!()
}

/// Ein Eintrag des Kontextmenüs eines Spurkopfs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackMenuItem {
    /// Namen am Ort ändern.
    Rename,
    /// Kopie darunter anlegen.
    Duplicate,
    /// Spur samt Clips entfernen.
    Delete,
}

impl TrackMenuItem {
    /// Alle Einträge von oben nach unten.
    pub const ALL: [TrackMenuItem; 3] = [Self::Rename, Self::Duplicate, Self::Delete];

    /// Beschriftung im Menü.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rename => "Umbenennen",
            Self::Duplicate => "Duplizieren",
            Self::Delete => "Löschen",
        }
    }
}

/// Zustand eines laufenden Ziehens am Spurkopf.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackDrag {
    /// Die gezogene Spur.
    pub track: TrackId,
    start_y: f32,
    active: bool,
    gap: usize,
}

impl TrackDrag {
    /// Beginnt ein Ziehen mit der Maus bei `y` (Fensterkoordinate). Es ist erst ein Klick.
    pub fn new(track: TrackId, y: f32) -> Self {
        let _ = (track, y);
        unimplemented!()
    }

    /// Ob die Maus weit genug gewandert ist: ab da gilt es als Ziehen.
    pub fn is_active(&self) -> bool {
        unimplemented!()
    }

    /// Die Lücke, in die die Spur beim Loslassen fiele. Nur sinnvoll, wenn das Ziehen aktiv ist.
    pub fn gap(&self) -> usize {
        unimplemented!()
    }

    /// Die Maus hat sich nach `window_y` bewegt, `content_y` ist die Höhe über dem Anfang der
    /// Zeilen. Aktiviert das Ziehen ab [`DRAG_THRESHOLD`] und führt die Lücke nach.
    pub fn update(&mut self, project: &Project, window_y: f32, content_y: f32, row_h: f32) {
        let _ = (project, window_y, content_y, row_h);
        unimplemented!()
    }

    /// Der Edit beim Loslassen, `None` bei einem bloßen Klick oder wenn nichts wandert.
    pub fn finish(&self, project: &Project) -> Option<MoveTrackEdit> {
        let _ = project;
        unimplemented!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::track_list::list_tracks;
    use rustdaw_model::{Clip, ClipContent, ClipId, Send, Tick, TrackKind};

    fn project(spec: &[(&str, TrackKind)]) -> Project {
        let mut p = Project::new("t");
        for (i, (name, kind)) in spec.iter().enumerate() {
            let id = p.next_track_id();
            let shade = u8::try_from(i * 10).unwrap_or(0);
            p.tracks
                .push(Track::new(id, *name, Rgb(shade, 0, 0), *kind));
        }
        p
    }

    /// Drei normale Spuren (Drums, Bass, Piano) und zwei Send Spuren (Room, Delay).
    fn mixed() -> Project {
        project(&[
            ("Drums", TrackKind::Audio),
            ("Bass", TrackKind::Audio),
            ("Piano", TrackKind::Midi),
            ("Room", TrackKind::Bus),
            ("Delay", TrackKind::Bus),
        ])
    }

    fn id(p: &Project, name: &str) -> TrackId {
        match p.tracks.iter().find(|t| t.name == name) {
            Some(t) => t.id,
            None => panic!("{name} fehlt"),
        }
    }

    fn names(p: &Project) -> Vec<&str> {
        p.tracks.iter().map(|t| t.name.as_str()).collect()
    }

    fn display_names(p: &Project) -> Vec<&str> {
        list_tracks(p).map(|t| t.name.as_str()).collect()
    }

    fn add_clip(p: &mut Project, track: TrackId, start: u64) -> ClipId {
        let clip_id = p.next_clip_id();
        if let Some(t) = p.track_mut(track) {
            t.clips.push(Clip {
                id: clip_id,
                start: Tick(start),
                length: Tick(960),
                offset: Tick::ZERO,
                name: "Take".into(),
                color: None,
                content: ClipContent::Midi { notes: Vec::new() },
            });
        }
        clip_id
    }

    // ---- Namen ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn names_are_trimmed_and_empty_ones_rejected() {
        assert_eq!(normalize_name("  Gitarre  ").as_deref(), Some("Gitarre"));
        assert_eq!(normalize_name("Ein  Name").as_deref(), Some("Ein  Name"));
        assert_eq!(normalize_name(""), None);
        assert_eq!(normalize_name("   \t "), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn name_input_appends_filters_controls_and_backspaces() {
        let mut input = NameInput::new("Bass");
        assert_eq!(input.text(), "Bass");
        input.push_text(" 2");
        input.push_text("\n\t");
        assert_eq!(input.text(), "Bass 2");
        input.backspace();
        input.backspace();
        assert_eq!(input.text(), "Bass");
        // Umlaute sind ein Zeichen, kein Byte.
        input.push_text("ö");
        input.backspace();
        assert_eq!(input.text(), "Bass");
        let mut empty = NameInput::default();
        empty.backspace();
        assert_eq!(empty.text(), "");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rename_changes_the_name_and_reverts() {
        let mut p = mixed();
        let before = p.clone();
        let bass = id(&p, "Bass");
        let Some(edit) = rename_edit(&p, bass, "  Bass DI ") else {
            panic!("kein Edit")
        };
        assert_eq!((edit.from.as_str(), edit.to.as_str()), ("Bass", "Bass DI"));
        edit.apply_project(&mut p);
        assert_eq!(names(&p), ["Drums", "Bass DI", "Piano", "Room", "Delay"]);
        edit.revert_project(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rename_rejects_empty_unchanged_and_missing() {
        let p = mixed();
        let bass = id(&p, "Bass");
        assert_eq!(rename_edit(&p, bass, ""), None);
        assert_eq!(rename_edit(&p, bass, "   "), None);
        assert_eq!(rename_edit(&p, bass, "Bass"), None);
        assert_eq!(rename_edit(&p, bass, " Bass "), None);
        assert_eq!(rename_edit(&p, TrackId(999), "X"), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rename_edit_label_and_missing_track() {
        let mut p = mixed();
        let Some(edit) = rename_edit(&p, id(&p, "Bass"), "Sub") else {
            panic!("kein Edit")
        };
        assert_eq!(edit.label(), "Spur Bass umbenennen");
        let before = p.clone();
        let ghost = RenameTrackEdit {
            track: TrackId(999),
            from: "a".into(),
            to: "b".into(),
        };
        ghost.apply_project(&mut p);
        ghost.revert_project(&mut p);
        assert_eq!(p, before);
    }

    // ---- Löschen ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn delete_removes_the_track_with_clips_and_restores_it_in_place() {
        let mut p = mixed();
        let bass = id(&p, "Bass");
        add_clip(&mut p, bass, 0);
        add_clip(&mut p, bass, 1920);
        if let Some(t) = p.track_mut(bass) {
            t.mute = true;
            t.volume_db = -6.5;
            t.sends[2] = Send {
                target: Some(TrackId(3)),
                level_db: -9.0,
                ..Send::default()
            };
        }
        let before = p.clone();
        let Some(edit) = delete_edit(&p, bass) else {
            panic!("kein Edit")
        };
        assert_eq!(edit.index, 1);
        edit.apply_project(&mut p);
        assert_eq!(names(&p), ["Drums", "Piano", "Room", "Delay"]);
        assert!(p.track(bass).is_none());
        edit.revert_project(&mut p);
        // Gleiche Stelle, gleiche Daten, gleiche Clips.
        assert_eq!(p.tracks, before.tracks);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn delete_restores_first_and_last_positions() {
        for name in ["Drums", "Delay"] {
            let mut p = mixed();
            let before = p.clone();
            let Some(edit) = delete_edit(&p, id(&p, name)) else {
                panic!("kein Edit")
            };
            edit.apply_project(&mut p);
            edit.revert_project(&mut p);
            assert_eq!(p.tracks, before.tracks, "{name}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn delete_keeps_sends_that_pointed_at_the_track() {
        let mut p = mixed();
        let room = id(&p, "Room");
        let drums = id(&p, "Drums");
        if let Some(t) = p.track_mut(drums) {
            t.sends[0].target = Some(room);
        }
        let Some(edit) = delete_edit(&p, room) else {
            panic!("kein Edit")
        };
        edit.apply_project(&mut p);
        // Der Send bleibt stehen, sein Ziel gibt es nicht mehr (die Liste zeigt "?").
        assert_eq!(p.track(drums).and_then(|t| t.sends[0].target), Some(room));
        assert!(p.track(room).is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn delete_edit_is_idempotent_and_label_names_the_track() {
        let mut p = mixed();
        let Some(edit) = delete_edit(&p, id(&p, "Piano")) else {
            panic!("kein Edit")
        };
        assert_eq!(edit.label(), "Spur Piano löschen");
        edit.apply_project(&mut p);
        edit.apply_project(&mut p);
        assert_eq!(p.tracks.len(), 4);
        edit.revert_project(&mut p);
        edit.revert_project(&mut p);
        assert_eq!(p.tracks.len(), 5);
        assert_eq!(delete_edit(&p, TrackId(999)), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn restoring_with_a_too_large_index_appends() {
        let mut p = mixed();
        let Some(mut edit) = delete_edit(&p, id(&p, "Delay")) else {
            panic!("kein Edit")
        };
        edit.apply_project(&mut p);
        edit.index = 99;
        edit.revert_project(&mut p);
        assert_eq!(names(&p).last().copied(), Some("Delay"));
    }

    // ---- Duplizieren ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn duplicate_sits_below_with_new_ids_name_and_color() {
        let mut p = mixed();
        let bass = id(&p, "Bass");
        let c0 = add_clip(&mut p, bass, 0);
        let c1 = add_clip(&mut p, bass, 1920);
        if let Some(t) = p.track_mut(bass) {
            t.rec_arm = true;
            t.volume_db = -3.0;
        }
        let Some(edit) = duplicate_edit(&mut p, bass, Rgb(1, 2, 3)) else {
            panic!("kein Edit")
        };
        edit.apply_project(&mut p);
        assert_eq!(
            names(&p),
            ["Drums", "Bass", "Bass Kopie", "Piano", "Room", "Delay"]
        );
        let Some(copy) = p.track(edit.track.id) else {
            panic!("Kopie fehlt")
        };
        assert_ne!(copy.id, bass);
        assert_eq!(copy.color, Rgb(1, 2, 3));
        assert_eq!(copy.kind, TrackKind::Audio);
        assert_eq!(copy.volume_db, -3.0);
        assert!(!copy.rec_arm);
        let copy_ids: Vec<ClipId> = copy.clips.iter().map(|c| c.id).collect();
        assert_eq!(copy_ids.len(), 2);
        assert!(!copy_ids.contains(&c0) && !copy_ids.contains(&c1));
        // Clip Kennungen sind im ganzen Projekt eindeutig.
        let mut all: Vec<ClipId> = p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| c.id))
            .collect();
        all.sort_by_key(|c| c.0);
        all.dedup();
        assert_eq!(all.len(), 4);
        // Inhalt der Clips bleibt gleich.
        assert_eq!(copy.clips[1].start, Tick(1920));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn duplicate_reverts_exactly_and_redo_keeps_the_ids() {
        let mut p = mixed();
        let drums = id(&p, "Drums");
        add_clip(&mut p, drums, 0);
        let Some(edit) = duplicate_edit(&mut p, drums, Rgb(9, 9, 9)) else {
            panic!("kein Edit")
        };
        let before = p.clone();
        edit.apply_project(&mut p);
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        edit.apply_project(&mut p);
        edit.apply_project(&mut p);
        assert_eq!(p.tracks.len(), 6);
        assert_eq!(edit.label(), "Spur Drums duplizieren");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn duplicate_of_a_bus_stays_in_the_bus_group() {
        let mut p = mixed();
        let room = id(&p, "Room");
        let Some(edit) = duplicate_edit(&mut p, room, Rgb(1, 1, 1)) else {
            panic!("kein Edit")
        };
        edit.apply_project(&mut p);
        assert_eq!(
            display_names(&p),
            ["Drums", "Bass", "Piano", "Room", "Room Kopie", "Delay"]
        );
        assert_eq!(duplicate_edit(&mut p, TrackId(999), Rgb(0, 0, 0)), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn first_unused_color_skips_taken_ones_and_cycles_when_full() {
        let palette = [Rgb(1, 0, 0), Rgb(2, 0, 0), Rgb(3, 0, 0)];
        let mut p = Project::new("t");
        assert_eq!(first_unused_color(&p, &palette), Rgb(1, 0, 0));
        for (i, c) in [Rgb(1, 0, 0), Rgb(3, 0, 0)].into_iter().enumerate() {
            let tid = p.next_track_id();
            p.tracks
                .push(Track::new(tid, format!("T{i}"), c, TrackKind::Audio));
        }
        assert_eq!(first_unused_color(&p, &palette), Rgb(2, 0, 0));
        let tid = p.next_track_id();
        p.tracks
            .push(Track::new(tid, "T2", Rgb(2, 0, 0), TrackKind::Audio));
        // Alle vergeben: drei Spuren, also die vierte Farbe, reihum wieder die erste.
        assert_eq!(first_unused_color(&p, &palette), Rgb(1, 0, 0));
        assert_eq!(first_unused_color(&p, &[]), Rgb(0x8e, 0x94, 0x9a));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn theme_palette_has_one_entry_per_theme_color() {
        let theme = Theme::dark();
        let palette = theme_palette(&theme);
        assert_eq!(palette.len(), theme.track_palette.len());
        let first = theme.track_palette[0];
        assert_eq!(palette[0], Rgb(first.r, first.g, first.b));
    }

    // ---- Verschieben ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn display_order_and_group_ranges() {
        let p = mixed();
        assert_eq!(display_order(&p).len(), 5);
        assert_eq!(group_range(&p, id(&p, "Bass")), Some(0..3));
        assert_eq!(group_range(&p, id(&p, "Delay")), Some(3..5));
        assert_eq!(group_range(&p, TrackId(999)), None);
        let only_normal = project(&[("A", TrackKind::Audio)]);
        assert_eq!(group_range(&only_normal, id(&only_normal, "A")), Some(0..1));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nearest_gap_rounds_and_clamps() {
        assert_eq!(nearest_gap(0.0, 54.0, 5), 0);
        assert_eq!(nearest_gap(26.0, 54.0, 5), 0);
        assert_eq!(nearest_gap(28.0, 54.0, 5), 1);
        assert_eq!(nearest_gap(54.0 * 2.0, 54.0, 5), 2);
        assert_eq!(nearest_gap(-100.0, 54.0, 5), 0);
        assert_eq!(nearest_gap(9999.0, 54.0, 5), 5);
        assert_eq!(nearest_gap(f32::NAN, 54.0, 5), 0);
        assert_eq!(nearest_gap(10.0, 0.0, 5), 0);
        assert_eq!(nearest_gap(10.0, 54.0, 0), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn clamp_gap_keeps_the_gap_inside_the_group() {
        let p = mixed();
        let bass = id(&p, "Bass");
        let delay = id(&p, "Delay");
        assert_eq!(clamp_gap(&p, bass, 0), Some(0));
        assert_eq!(clamp_gap(&p, bass, 3), Some(3));
        assert_eq!(clamp_gap(&p, bass, 5), Some(3));
        assert_eq!(clamp_gap(&p, delay, 0), Some(3));
        assert_eq!(clamp_gap(&p, delay, 4), Some(4));
        assert_eq!(clamp_gap(&p, TrackId(999), 1), None);
    }

    fn moved(p: &Project, name: &str, gap: usize) -> Vec<String> {
        let mut q = p.clone();
        if let Some(edit) = move_edit(p, id(p, name), gap) {
            edit.apply_project(&mut q);
        }
        display_names(&q).into_iter().map(String::from).collect()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn move_down_and_up_inside_the_group() {
        let p = mixed();
        assert_eq!(
            moved(&p, "Drums", 3),
            ["Bass", "Piano", "Drums", "Room", "Delay"]
        );
        assert_eq!(
            moved(&p, "Drums", 2),
            ["Bass", "Drums", "Piano", "Room", "Delay"]
        );
        assert_eq!(
            moved(&p, "Piano", 0),
            ["Piano", "Drums", "Bass", "Room", "Delay"]
        );
        assert_eq!(
            moved(&p, "Delay", 3),
            ["Drums", "Bass", "Piano", "Delay", "Room"]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn moving_into_the_same_place_makes_no_edit() {
        let p = mixed();
        let bass = id(&p, "Bass");
        // Die Lücken direkt davor und direkt dahinter lassen die Spur, wo sie ist.
        assert_eq!(move_edit(&p, bass, 1), None);
        assert_eq!(move_edit(&p, bass, 2), None);
        assert_eq!(move_edit(&p, TrackId(999), 0), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn groups_never_mix() {
        let p = mixed();
        // Eine normale Spur lässt sich nicht hinter die Send Spuren ziehen, sie bleibt am Ende
        // ihrer Gruppe.
        assert_eq!(
            moved(&p, "Drums", 5),
            ["Bass", "Piano", "Drums", "Room", "Delay"]
        );
        // Eine Send Spur lässt sich nicht vor die normalen Spuren ziehen.
        assert_eq!(
            moved(&p, "Delay", 0),
            ["Drums", "Bass", "Piano", "Delay", "Room"]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn move_works_when_kinds_are_interleaved_in_the_project_list() {
        let mut p = project(&[
            ("A", TrackKind::Audio),
            ("Bus1", TrackKind::Bus),
            ("B", TrackKind::Audio),
            ("Bus2", TrackKind::Bus),
            ("C", TrackKind::Audio),
        ]);
        assert_eq!(display_names(&p), ["A", "B", "C", "Bus1", "Bus2"]);
        let before = p.clone();
        let Some(edit) = move_edit(&p, id(&p, "A"), 3) else {
            panic!("kein Edit")
        };
        edit.apply_project(&mut p);
        assert_eq!(display_names(&p), ["B", "C", "A", "Bus1", "Bus2"]);
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        let Some(edit) = move_edit(&p, id(&p, "Bus2"), 3) else {
            panic!("kein Edit")
        };
        edit.apply_project(&mut p);
        assert_eq!(display_names(&p), ["A", "B", "C", "Bus2", "Bus1"]);
        edit.revert_project(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn move_edit_reverts_and_ignores_out_of_range_positions() {
        let mut p = mixed();
        let before = p.clone();
        let edit = MoveTrackEdit { from: 0, to: 2 };
        edit.apply_project(&mut p);
        assert_eq!(names(&p), ["Bass", "Piano", "Drums", "Room", "Delay"]);
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        MoveTrackEdit { from: 9, to: 0 }.apply_project(&mut p);
        MoveTrackEdit { from: 0, to: 9 }.apply_project(&mut p);
        assert_eq!(p, before);
        assert_eq!(edit.label(), "Spur verschieben");
    }

    // ---- Auswahl ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn selection_after_delete_is_the_next_track_else_the_previous_else_none() {
        let p = mixed();
        assert_eq!(
            selection_after_delete(&p, id(&p, "Drums")),
            Some(id(&p, "Bass"))
        );
        assert_eq!(
            selection_after_delete(&p, id(&p, "Bass")),
            Some(id(&p, "Piano"))
        );
        // Piano ist die letzte normale Spur, die nächste Zeile der Liste ist "Room".
        assert_eq!(
            selection_after_delete(&p, id(&p, "Piano")),
            Some(id(&p, "Room"))
        );
        // Die letzte Zeile: die davor.
        assert_eq!(
            selection_after_delete(&p, id(&p, "Delay")),
            Some(id(&p, "Room"))
        );
        let single = project(&[("A", TrackKind::Audio)]);
        assert_eq!(selection_after_delete(&single, id(&single, "A")), None);
        assert_eq!(selection_after_delete(&p, TrackId(999)), None);
    }

    // ---- Menü und Ziehen ----

    #[test]
    fn menu_items_in_order_with_labels() {
        let labels: Vec<&str> = TrackMenuItem::ALL.iter().map(|i| i.label()).collect();
        assert_eq!(labels, ["Umbenennen", "Duplizieren", "Löschen"]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_drag_starts_only_after_the_threshold() {
        let p = mixed();
        let mut drag = TrackDrag::new(id(&p, "Drums"), 100.0);
        assert!(!drag.is_active());
        drag.update(&p, 102.0, 10.0, 54.0);
        assert!(!drag.is_active());
        assert_eq!(drag.finish(&p), None);
        drag.update(&p, 100.0 + DRAG_THRESHOLD + 1.0, 10.0, 54.0);
        assert!(drag.is_active());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_drag_tracks_the_gap_and_finishes_with_a_move() {
        let p = mixed();
        let mut drag = TrackDrag::new(id(&p, "Drums"), 20.0);
        drag.update(&p, 150.0, 150.0, 54.0);
        // 150 / 54 = 2,8, also Lücke 3 (hinter der dritten Zeile).
        assert_eq!(drag.gap(), 3);
        assert_eq!(drag.finish(&p), Some(MoveTrackEdit { from: 0, to: 2 }));
        // Weit nach unten: die Lücke bleibt in der Gruppe.
        drag.update(&p, 900.0, 900.0, 54.0);
        assert_eq!(drag.gap(), 3);
        // Zurück an den Anfang: Spur bleibt, kein Edit.
        drag.update(&p, 0.0, 0.0, 54.0);
        assert_eq!(drag.gap(), 0);
        assert_eq!(drag.finish(&p), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_drag_of_a_deleted_track_does_nothing() {
        let p = mixed();
        let mut drag = TrackDrag::new(TrackId(999), 0.0);
        drag.update(&p, 100.0, 100.0, 54.0);
        assert_eq!(drag.finish(&p), None);
    }
}
