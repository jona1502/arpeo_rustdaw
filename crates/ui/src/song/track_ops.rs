//! Spuren verwalten: umbenennen, löschen, duplizieren und umsortieren, ohne gpui.
//!
//! Die Ansicht (`SongPage`) ruft diese Funktionen auf, wendet den Edit sofort an und meldet
//! ihn der Shell. Alles hier ist reine Logik und einzeln testbar.
//!
//! Sends anderer Spuren auf eine gelöschte Send Spur bleiben stehen: ihr Ziel zeigt dann auf
//! eine Kennung, die es nicht mehr gibt, und die Spurliste zeigt "?" als Namen. Nichts wird
//! still mitgelöscht. Wer die Spur per Undo zurückholt, bekommt die Sends damit unverändert
//! wieder verbunden.
//!
//! Anders der Ausgang: Spuren, die in eine gelöschte Bus Spur ausgeben, gehen mit demselben
//! Undo Schritt auf den Master, denn ein Ausgang ins Leere wäre stumm. Undo hängt sie wieder an.

use crate::i18n::{Lang, SongKey, SongMsg};
use std::any::Any;
use std::collections::BTreeSet;
use std::ops::Range;

use rustdaw_model::{AssetId, AutoTarget, Project, Rgb, RowChange, Track, TrackId, TrackKind};

use crate::history::{Commands, Edit};
use crate::song::families::{family_end, lighter};
use crate::song::import::TrackRename;
use crate::song::plugin_choice::copy_slot;
use crate::song::record_layers::{free_layer_name, layer_name, layer_number};
use crate::song::track_list::list_tracks;
use crate::timeline::rows::RowHeights;

/// Wie weit die Maus bei gedrückter Taste wandern muss, bis aus einem Klick ein Ziehen wird.
pub const DRAG_THRESHOLD: f32 = 4.0;

/// Suffix für den Namen einer Kopie in der gewählten Sprache.
pub fn copy_suffix() -> &'static str {
    SongKey::CopySuffix.t()
}

/// `name` ohne den Zusatz `suffix`, in welcher Sprache er auch angehängt wurde.
pub fn strip_any(name: &str, suffix: SongKey) -> &str {
    Lang::ALL
        .into_iter()
        .find_map(|lang| name.strip_suffix(suffix.text(lang)))
        .unwrap_or(name)
}

/// Der Name nach dem Eingeben: ohne Leerraum an den Enden. Ein leerer Name ist abgelehnt.
pub fn normalize_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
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
        Self {
            text: initial.to_string(),
        }
    }

    /// Der Text, so wie er jetzt im Feld steht.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Hängt Text an. Steuerzeichen (Zeilenumbruch, Tabulator) werden ignoriert.
    pub fn push_text(&mut self, text: &str) {
        self.text.extend(text.chars().filter(|c| !c.is_control()));
    }

    /// Löscht das letzte Zeichen, bei leerem Feld passiert nichts.
    pub fn backspace(&mut self) {
        self.text.pop();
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
    /// Unterspuren, deren Name aus dem der Hauptspur gebildet ist und mitzieht (ADR 0096).
    pub layers: Vec<(TrackId, TrackRename)>,
}

/// Entfernt eine Spur samt Clips. Zurücknehmen stellt sie an derselben Stelle der Liste wieder
/// her. Ihre Zeile bleibt leer.
#[derive(Clone, Debug, PartialEq)]
pub struct DeleteTrackEdit {
    /// Position in `Project::tracks`, an der die Spur stand.
    pub index: usize,
    /// Die Spur, vollständig, mit Clips.
    pub track: Track,
    /// Spuren, deren Ausgang auf die gelöschte Spur zeigte. Sie gehen auf den Master und mit
    /// Undo wieder zurück.
    pub rerouted: Vec<TrackId>,
    /// Die Unterspuren einer gelöschten Hauptspur, sie gehen mit (ADR 0096).
    pub layers: Vec<Track>,
    /// Gemerkte Zeilen, mit denen die übrigen Spuren stehen bleiben.
    pub rows: Vec<RowChange>,
}

/// Legt die Kopie einer Spur an einer Stelle der Liste an. Zurücknehmen entfernt genau diese
/// Kennung wieder.
#[derive(Clone, Debug, PartialEq)]
pub struct DuplicateTrackEdit {
    /// Position in `Project::tracks`, an der die Kopie steht.
    pub index: usize,
    /// Die Kopie mit neuer Kennung, neuen Clip Kennungen, Namen und Farbe.
    pub track: Track,
    /// Die kopierte Spur.
    pub source: TrackId,
    /// Kopien der Unterspuren einer Hauptspur, sie stehen hinter `track`.
    pub layers: Vec<Track>,
}

/// Verschiebt eine Spur in `Project::tracks` von `from` nach `to`, eine Hauptspur samt ihren
/// Unterspuren dahinter als Block. Die belegten Zeilen bleiben dieselben.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveTrackEdit {
    /// Position vorher.
    pub from: usize,
    /// Position nachher.
    pub to: usize,
    /// Gemerkte Zeilen, mit denen sich die Spuren in neuer Reihenfolge auf die Zeilen verteilen.
    pub rows: Vec<RowChange>,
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
    /// Eine Unterspur eigenständig machen.
    Detach(DetachTrackEdit),
}

/// Macht aus einer Unterspur eine normale Spur hinter ihrer bisherigen Familie (ADR 0096).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetachTrackEdit {
    /// Die Unterspur.
    pub track: TrackId,
    /// Name, nur für das Label.
    pub name: String,
    /// Ihre Hauptspur.
    pub parent: TrackId,
    /// Position vorher.
    pub from: usize,
    /// Position nachher.
    pub to: usize,
}

impl DetachTrackEdit {
    fn put(&self, project: &mut Project, at: usize, parent: Option<TrackId>) {
        let Some(from) = project.tracks.iter().position(|t| t.id == self.track) else {
            return;
        };
        let mut track = project.tracks.remove(from);
        track.parent = parent;
        project.tracks.insert(at.min(project.tracks.len()), track);
    }
}

impl Edit for DetachTrackEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.put(project, self.to, None);
    }

    fn revert_project(&self, project: &mut Project) {
        self.put(project, self.from, Some(self.parent));
    }

    fn label(&self) -> String {
        SongMsg::UndoDetach {
            a0: &self.name.to_string(),
        }
        .text()
    }
}

/// Der Edit "Zur eigenen Spur machen", `None`, wenn `track` keine Unterspur ist.
pub fn detach_edit(project: &Project, track: TrackId) -> Option<DetachTrackEdit> {
    let from = project.tracks.iter().position(|t| t.id == track)?;
    let found = project.tracks.get(from)?;
    let parent = found.parent?;
    // Hinter der Familie, sie selbst ist dann schon herausgenommen.
    let to = family_end(project, track)?.saturating_sub(1);
    Some(DetachTrackEdit {
        track,
        name: found.name.clone(),
        parent,
        from,
        to,
    })
}

/// Setzt die Spur an die Stelle `index` (hinter das Ende geklemmt), falls es ihre Kennung noch
/// nicht gibt.
fn insert_track(project: &mut Project, index: usize, track: &Track) {
    if project.track(track.id).is_none() {
        let at = index.min(project.tracks.len());
        project.tracks.insert(at, track.clone());
    }
}

/// So viele Spuren wandern mit der an Stelle `from`: sie selbst und ihre Unterspuren dahinter.
fn block_len(project: &Project, from: usize) -> usize {
    let mut tracks = project.tracks.iter().skip(from);
    let Some(head) = tracks.next() else {
        return 0;
    };
    1 + tracks.take_while(|t| t.parent == Some(head.id)).count()
}

/// Nimmt den Block an Stelle `from` heraus und setzt ihn an Stelle `to`. Liegt eine der Stellen
/// außerhalb der Liste, passiert nichts.
fn move_track(project: &mut Project, from: usize, to: usize) {
    let block = block_len(project, from);
    move_block(&mut project.tracks, block, from, to);
}

/// [`move_track`] für eine Liste, die wie die Spuren geordnet ist.
fn move_block<T>(list: &mut Vec<T>, block: usize, from: usize, to: usize) {
    let len = list.len();
    if block == 0 || from + block > len || to + block > len {
        return;
    }
    let moved: Vec<T> = list.drain(from..from + block).collect();
    list.splice(to..to, moved);
}

/// Die gemerkten Zeilen zum Verschieben: die belegten Zeilen bleiben, die Spuren verteilen sich
/// in der neuen Reihenfolge darauf.
fn rows_after_move(project: &Project, from: usize, to: usize) -> Vec<RowChange> {
    let mut order: Vec<&Track> = project.tracks.iter().collect();
    move_block(&mut order, block_len(project, from), from, to);
    let wanted: Vec<(TrackId, u32)> = order
        .iter()
        .filter(|t| t.takes_row())
        .zip(project.track_rows())
        .map(|(t, (_, row))| (t.id, row))
        .collect();
    project.pin_rows(&wanted)
}

/// Die gemerkten Zeilen zum Löschen der Spur `gone`: alle anderen bleiben, wo sie sind. Ein
/// Projekt ohne gemerkte Zeilen bekommt keine.
fn rows_after_delete(project: &Project, gone: TrackId) -> Vec<RowChange> {
    if !project.has_stored_rows() {
        return Vec::new();
    }
    let mut wanted = project.track_rows();
    wanted.retain(|&(id, _)| id != gone);
    project.pin_rows(&wanted)
}

impl Edit for RenameTrackEdit {
    fn approx_bytes(&self) -> usize {
        let layers = self.layers.iter().map(|(_, name)| {
            std::mem::size_of::<(TrackId, TrackRename)>() + name.from.len() + name.to.len()
        });
        std::mem::size_of_val(self) + self.from.len() + self.to.len() + layers.sum::<usize>()
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        if let Some(t) = project.track_mut(self.track) {
            t.name.clone_from(&self.to);
        }
        for (layer, name) in &self.layers {
            if let Some(t) = project.track_mut(*layer) {
                t.name.clone_from(&name.to);
            }
        }
    }

    fn revert_project(&self, project: &mut Project) {
        if let Some(t) = project.track_mut(self.track) {
            t.name.clone_from(&self.from);
        }
        for (layer, name) in &self.layers {
            if let Some(t) = project.track_mut(*layer) {
                t.name.clone_from(&name.from);
            }
        }
    }

    fn label(&self) -> String {
        SongMsg::UndoRenameTrack {
            a0: &self.from.to_string(),
        }
        .text()
    }
}

impl Edit for DeleteTrackEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + crate::history_size::track_heap(&self.track)
            + std::mem::size_of_val(self.rerouted.as_slice())
            + std::mem::size_of_val(self.rows.as_slice())
            + family_heap(&self.layers)
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        for track in std::iter::once(&self.track).chain(&self.layers) {
            crate::song::import::track_assets(track, out);
        }
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        project.tracks.retain(|t| t.id != self.track.id);
        remove_all(project, &self.layers);
        for id in &self.rerouted {
            if let Some(t) = project.track_mut(*id) {
                t.output = None;
            }
        }
        project.set_rows(&self.rows, true);
    }

    fn revert_project(&self, project: &mut Project) {
        project.set_rows(&self.rows, false);
        insert_family(project, self.index, &self.track, &self.layers);
        for id in &self.rerouted {
            if let Some(t) = project.track_mut(*id) {
                t.output = Some(self.track.id);
            }
        }
    }

    fn label(&self) -> String {
        SongMsg::UndoDeleteTrack {
            a0: &self.track.name.to_string(),
        }
        .text()
    }
}

impl Edit for DuplicateTrackEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + crate::history_size::track_heap(&self.track)
            + family_heap(&self.layers)
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        for track in std::iter::once(&self.track).chain(&self.layers) {
            crate::song::import::track_assets(track, out);
        }
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        insert_family(project, self.index, &self.track, &self.layers);
    }

    fn revert_project(&self, project: &mut Project) {
        project.tracks.retain(|t| t.id != self.track.id);
        remove_all(project, &self.layers);
    }

    fn label(&self) -> String {
        let name = &self.track.name;
        let original = strip_any(name, SongKey::CopySuffix);
        SongMsg::UndoDuplicateTrack { original }.text()
    }
}

impl Edit for MoveTrackEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self) + std::mem::size_of_val(self.rows.as_slice())
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        move_track(project, self.from, self.to);
        project.set_rows(&self.rows, true);
    }

    fn revert_project(&self, project: &mut Project) {
        project.set_rows(&self.rows, false);
        move_track(project, self.to, self.from);
    }

    fn label(&self) -> String {
        SongKey::UndoMoveTrack.t().to_string()
    }
}

impl Edit for TrackManageEdit {
    fn approx_bytes(&self) -> usize {
        match self {
            Self::Rename(e) => e.approx_bytes(),
            Self::Delete(e) => e.approx_bytes(),
            Self::Duplicate(e) => e.approx_bytes(),
            Self::Move(e) => e.approx_bytes(),
            Self::Detach(e) => e.approx_bytes(),
        }
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        match self {
            Self::Rename(e) => e.assets(out),
            Self::Delete(e) => e.assets(out),
            Self::Duplicate(e) => e.assets(out),
            Self::Move(e) => e.assets(out),
            Self::Detach(e) => e.assets(out),
        }
    }

    fn apply(&self, out: &mut Commands) {
        match self {
            Self::Rename(e) => e.apply(out),
            Self::Delete(e) => e.apply(out),
            Self::Duplicate(e) => e.apply(out),
            Self::Move(e) => e.apply(out),
            Self::Detach(e) => e.apply(out),
        }
    }

    fn revert(&self, out: &mut Commands) {
        match self {
            Self::Rename(e) => e.revert(out),
            Self::Delete(e) => e.revert(out),
            Self::Duplicate(e) => e.revert(out),
            Self::Move(e) => e.revert(out),
            Self::Detach(e) => e.revert(out),
        }
    }

    fn apply_project(&self, project: &mut Project) {
        match self {
            Self::Rename(e) => e.apply_project(project),
            Self::Delete(e) => e.apply_project(project),
            Self::Duplicate(e) => e.apply_project(project),
            Self::Move(e) => e.apply_project(project),
            Self::Detach(e) => e.apply_project(project),
        }
    }

    fn revert_project(&self, project: &mut Project) {
        match self {
            Self::Rename(e) => e.revert_project(project),
            Self::Delete(e) => e.revert_project(project),
            Self::Duplicate(e) => e.revert_project(project),
            Self::Move(e) => e.revert_project(project),
            Self::Detach(e) => e.revert_project(project),
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Rename(e) => e.label(),
            Self::Delete(e) => e.label(),
            Self::Duplicate(e) => e.label(),
            Self::Move(e) => e.label(),
            Self::Detach(e) => e.label(),
        }
    }

    fn merge(&mut self, _next: &dyn Edit) -> bool {
        false
    }

    fn as_any(&self) -> Option<&dyn Any> {
        None
    }
}

/// Geschätzter Speicher mehrerer Spuren.
fn family_heap(tracks: &[Track]) -> usize {
    tracks.iter().map(crate::history_size::track_heap).sum()
}

/// Entfernt die Spuren mit den Kennungen aus `gone`.
fn remove_all(project: &mut Project, gone: &[Track]) {
    project
        .tracks
        .retain(|t| gone.iter().all(|other| other.id != t.id));
}

/// Setzt `head` an die Stelle `index` und `layers` dahinter.
fn insert_family(project: &mut Project, index: usize, head: &Track, layers: &[Track]) {
    for (offset, track) in std::iter::once(head).chain(layers).enumerate() {
        insert_track(project, index.saturating_add(offset), track);
    }
}

/// Der Edit zum Umbenennen, jeder Weg geht über ihn. Automatisch benannte Unterspuren der Spur
/// ziehen mit (`layer_renames`). `None`, wenn es die Spur nicht gibt, der neue Name leer ist
/// oder nach dem Kürzen dem alten gleicht.
pub fn rename_edit(project: &Project, track: TrackId, raw: &str) -> Option<RenameTrackEdit> {
    let current = project.track(track)?;
    let to = normalize_name(raw)?;
    (to != current.name).then(|| RenameTrackEdit {
        track,
        from: current.name.clone(),
        layers: layer_renames(project, current, &to),
        to,
    })
}

/// Die Unterspuren von `main`, deren Name beim Anlegen aus dem der Hauptspur entstand, mit dem
/// Namen zu `to`. Jede behält ihre Nummer, ist der Name vergeben, nimmt sie wie beim Anlegen die
/// erste freie.
fn layer_renames(project: &Project, main: &Track, to: &str) -> Vec<(TrackId, TrackRename)> {
    let follow: Vec<(&Track, u32)> = project
        .layers(main.id)
        .filter_map(|t| Some((t, layer_number(&t.name, &main.name)?)))
        .collect();
    let mut taken: Vec<String> = project
        .tracks
        .iter()
        .filter(|t| t.id != main.id && follow.iter().all(|(layer, _)| layer.id != t.id))
        .map(|t| t.name.clone())
        .collect();
    // Erst behält jede ihre freie Nummer, dann weichen die übrigen aus.
    let kept: Vec<Option<String>> = follow
        .iter()
        .map(|&(_, number)| {
            let name = layer_name(to, number);
            (!taken.contains(&name)).then(|| {
                taken.push(name.clone());
                name
            })
        })
        .collect();
    follow
        .iter()
        .zip(kept)
        .map(|(&(layer, _), name)| {
            let name = name.unwrap_or_else(|| {
                let name = free_layer_name(to, |name| taken.iter().any(|t| t == name));
                taken.push(name.clone());
                name
            });
            let rename = TrackRename {
                from: layer.name.clone(),
                to: name,
            };
            (layer.id, rename)
        })
        .collect()
}

/// Der Edit zum Löschen, `None` ohne die Spur.
pub fn delete_edit(project: &Project, track: TrackId) -> Option<DeleteTrackEdit> {
    let index = project.tracks.iter().position(|t| t.id == track)?;
    let track = project.tracks.get(index)?.clone();
    let rerouted = project.routed_to(track.id);
    let layers = project.layers(track.id).cloned().collect();
    let rows = rows_after_delete(project, track.id);
    Some(DeleteTrackEdit {
        index,
        track,
        rerouted,
        layers,
        rows,
    })
}

/// Der Edit zum Duplizieren: die Kopie steht hinter der Familie des Originals, heißt
/// "`<Name>` Kopie", trägt `color` und bekommt eine neue Spur Kennung und neue Clip Kennungen aus
/// dem Projekt. Die Aufnahme Bereitschaft der Kopie ist aus. Eine Hauptspur nimmt Kopien ihrer
/// Unterspuren mit, die Kopie einer Unterspur ist eine weitere Lage. `None` ohne die Spur. Der
/// Edit ist noch nicht angewendet, die Zähler des Projekts laufen aber weiter.
pub fn duplicate_edit(
    project: &mut Project,
    track: TrackId,
    color: Rgb,
) -> Option<DuplicateTrackEdit> {
    let index = family_end(project, track)?;
    let original = project.track(track)?.clone();
    let layers: Vec<Track> = project.layers(track).cloned().collect();
    let color = match original.parent {
        Some(_) => original.color,
        None => color,
    };
    let copy = copy_track(project, original, color);
    let layers = layers
        .into_iter()
        .map(|layer| {
            let mut layer = copy_track(project, layer, lighter(color));
            layer.parent = Some(copy.id);
            layer
        })
        .collect();
    Some(DuplicateTrackEdit {
        index,
        track: copy,
        source: track,
        layers,
    })
}

/// Die Kopie einer Spur mit neuen Kennungen.
fn copy_track(project: &mut Project, mut copy: Track, color: Rgb) -> Track {
    copy.id = project.next_track_id();
    copy.name.push_str(copy_suffix());
    copy.color = color;
    copy.rec_arm = false;
    // Ohne gemerkte Zeile steht die Kopie in der nächsten.
    copy.row = None;
    for slot in &mut copy.inserts {
        *slot = copy_slot(slot);
    }
    for clip in &mut copy.clips {
        clip.id = project.next_clip_id();
    }
    project.renumber_takes(&mut copy);
    // Die Automation der Kopie gehört der Kopie: neue Kennungen, Ziele auf die neue Spur.
    for lane in &mut copy.lanes {
        lane.id = project.next_lane_id();
        lane.target = retarget(lane.target, copy.id);
    }
    copy
}

/// Das Ziel einer Lane auf eine andere Spur gelegt (beim Duplizieren). Ziele des Masters bleiben.
fn retarget(target: AutoTarget, track: TrackId) -> AutoTarget {
    match target {
        AutoTarget::TrackVolume(_) => AutoTarget::TrackVolume(track),
        AutoTarget::TrackPan(_) => AutoTarget::TrackPan(track),
        AutoTarget::TrackMute(_) => AutoTarget::TrackMute(track),
        AutoTarget::Send { slot, .. } => AutoTarget::Send { track, slot },
        AutoTarget::Insert { slot, param, .. } => AutoTarget::Insert { track, slot, param },
        master @ (AutoTarget::MasterVolume | AutoTarget::MasterInsert { .. }) => master,
    }
}

/// Die Kennungen in der Reihenfolge der Spurliste (erst normale Spuren, dann Send Spuren).
pub fn display_order(project: &Project) -> Vec<TrackId> {
    list_tracks(project).map(|t| t.id).collect()
}

/// Der Bereich der Spurliste, in dem die Spur stehen darf: alle normalen Spuren oder alle Send
/// Spuren. `None` ohne die Spur.
pub fn group_range(project: &Project, track: TrackId) -> Option<Range<usize>> {
    let kind = project.track(track)?.kind;
    let normal = project
        .tracks
        .iter()
        .filter(|t| t.kind != TrackKind::Bus)
        .count();
    Some(if kind == TrackKind::Bus {
        normal..project.tracks.len()
    } else {
        0..normal
    })
}

/// Die Höhe der Maus über dem Anfang der Zeilen: Mausposition im Fenster, abzüglich der oberen
/// Kante des Zeilenbereichs, plus die senkrechte Scroll Position (die Zeilen sind um sie nach
/// oben geschoben).
pub fn content_y(window_y: f32, rows_top: f32, scroll_y: f32) -> f32 {
    window_y - rows_top + scroll_y
}

/// Die Lücke der Spurliste (0 vor der ersten Zeile bis `rows` hinter der letzten), die der
/// Höhe `y` über dem Listenanfang am nächsten liegt. `y` und `row_h` dürfen beliebig sein.
pub fn nearest_gap(y: f32, row_h: impl RowHeights, rows: usize) -> usize {
    if !y.is_finite() || row_h.height(0) <= 0.0 {
        return 0;
    }
    // Die Zeile unter `y` und ihre untere Kante: liegt `y` in der unteren Hälfte, ist die
    // Lücke darunter näher. Negative Werte landen vor der ersten Zeile.
    let index = row_h.index_at(y).min(rows);
    let (above, below) = (row_h.top(index), row_h.top(index + 1));
    let gap = if y - above >= below - y {
        index + 1
    } else {
        index
    };
    gap.min(rows)
}

/// Die Lücke der Spuren (Reihenfolge von [`display_order`]), die zur Linie `line` der Spurliste
/// gehört. Die Liste hat zwischen den normalen Spuren und den Send Spuren die Zeile "+ Spur",
/// die keine Spur ist: `normal` ist die Zahl der normalen Spuren, die Linien hinter der
/// Zeile "+ Spur" zählen eine Zeile mehr als die Lücken.
pub fn gap_for_line(normal: usize, line: usize) -> usize {
    if line <= normal { line } else { line - 1 }
}

/// Die Linie der Spurliste, an der die Einfügemarke für die Lücke `gap` der Spur `track`
/// steht. Für normale Spuren ist es die Lücke selbst, für Send Spuren eine Linie mehr
/// (unter der Zeile "+ Spur"). Eine unbekannte Spur ergibt die Lücke selbst.
pub fn line_for_gap(project: &Project, track: TrackId, gap: usize) -> usize {
    match project.track(track) {
        Some(t) if t.kind == TrackKind::Bus => gap + 1,
        _ => gap,
    }
}

/// Klemmt eine Lücke auf die Gruppe der Spur, damit normale Spuren nie zwischen Send Spuren
/// landen und umgekehrt. Eine Unterspur bleibt in ihrer Familie, jede andere Spur landet vor
/// oder hinter einer Familie, nie darin. `None` ohne die Spur.
pub fn clamp_gap(project: &Project, track: TrackId, gap: usize) -> Option<usize> {
    let range = group_range(project, track)?;
    let gap = gap.clamp(range.start, range.end);
    let order = display_order(project);
    let pos = order.iter().position(|id| *id == track)?;
    let place = |id: TrackId| order.iter().position(|other| *other == id);
    // Vom Platz der Hauptspur bis hinter ihre letzte Unterspur.
    let family = |root: TrackId| {
        let start = place(root)?;
        Some((start, start + 1 + project.layers(root).count()))
    };
    if let Some(root) = project.track(track)?.parent {
        let (start, end) = family(root)?;
        return Some(gap.clamp(start + 1, end));
    }
    let inside = order.get(gap).and_then(|&id| project.track(id)?.parent);
    Some(match inside.and_then(family) {
        Some((start, end)) if gap > start => {
            if gap > pos {
                end
            } else {
                start
            }
        }
        _ => gap,
    })
}

/// Der Edit, der die Spur in die Lücke `gap` der Spurliste setzt. `None`, wenn es die Spur nicht
/// gibt oder sie dadurch an ihrem Platz bliebe. Die Lücke wird auf die Gruppe der Spur geklemmt.
pub fn move_edit(project: &Project, track: TrackId, gap: usize) -> Option<MoveTrackEdit> {
    let order = display_order(project);
    let pos = order.iter().position(|id| *id == track)?;
    let range = group_range(project, track)?;
    let gap = clamp_gap(project, track, gap)?;
    let block = 1 + project.layers(track).count();
    if (pos..=pos + block).contains(&gap) {
        return None;
    }
    // Die Plätze der Gruppe in `Project::tracks`, damit auch eine gemischte Liste stimmt.
    let is_bus = |t: &Track| t.kind == TrackKind::Bus;
    let own_bus = project.track(track).map(is_bus)?;
    let slots: Vec<usize> = project
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| is_bus(t) == own_bus)
        .map(|(i, _)| i)
        .collect();
    let slot = |at: usize| slots.get(at - range.start).copied();
    let from = slot(pos)?;
    // Die Lücke zählt die Zeilen vor dem Einfügen: nach unten rückt das Ziel um den
    // herausgenommenen Block nach vorn.
    let to = if gap > pos {
        (slot(gap - 1)? + 1).checked_sub(block)?
    } else {
        slot(gap)?
    };
    let rows = rows_after_move(project, from, to);
    Some(MoveTrackEdit { from, to, rows })
}

/// Wen die Auswahl nach dem Löschen trifft: die nächste Spur der Spurliste, sonst die davor,
/// sonst keine. Gelöscht wird nichts, die Funktion liest nur.
pub fn selection_after_delete(project: &Project, deleted: TrackId) -> Option<TrackId> {
    let mut order = display_order(project);
    // Die Unterspuren gehen mit, sie kommen nicht in Frage.
    order
        .retain(|&id| id == deleted || project.track(id).is_none_or(|t| t.parent != Some(deleted)));
    let pos = order.iter().position(|id| *id == deleted)?;
    order
        .get(pos + 1)
        .or_else(|| pos.checked_sub(1).and_then(|p| order.get(p)))
        .copied()
}

/// Ein Eintrag des Kontextmenüs eines Spurkopfs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackMenuItem {
    /// Namen am Ort ändern.
    Rename,
    /// Die Farbauswahl öffnen (Menü einer Unterspur, sonst über das Farbfeld).
    Color,
    /// Die Unterspur von ihrer Hauptspur lösen (ADR 0096).
    Detach,
    /// Kopie darunter anlegen.
    Duplicate,
    /// Spur samt Clips entfernen.
    Delete,
    /// Das schwebende Fenster mit allen Einstellungen der Spur öffnen.
    Settings,
    /// Den Eingang der Audio Spur wählen (ADR 0027).
    Input,
    /// Spur offline rendern und die Datei statt Clips und Inserts spielen (ADR 0043).
    Freeze,
    /// Die eingefrorene Spur wieder live spielen.
    Unfreeze,
    /// Die Clips mit den Effekten auf eine neue Spur rendern (ADR 0085).
    Bounce,
    /// Die Automation Zeilen unter der Spur zeigen (ADR 0040).
    ShowAutomation,
    /// Die Automation Zeilen unter der Spur verbergen.
    HideAutomation,
    /// Die Take Zeilen unter der Spur aufklappen (ADR 0038).
    ShowTakes,
    /// Die Take Zeilen zuklappen.
    HideTakes,
    /// Die gezogene Höhe der Zeile wieder auf die übliche setzen (ADR 0094).
    ResetHeight,
}

impl TrackMenuItem {
    /// Alle Einträge von oben nach unten.
    pub const ALL: [TrackMenuItem; 3] = [Self::Rename, Self::Duplicate, Self::Delete];

    /// Beschriftung im Menü.
    pub fn label(self) -> &'static str {
        match self {
            Self::Rename => SongKey::Rename.t(),
            Self::Color => SongKey::Color.t(),
            Self::Detach => SongKey::MakeOwnTrack.t(),
            Self::Duplicate => SongKey::Duplicate.t(),
            Self::Delete => SongKey::Delete.t(),
            Self::Settings => SongKey::TrackSettingsDots.t(),
            Self::Input => SongKey::ChooseInputDots.t(),
            Self::Freeze => SongKey::FreezeTrack.t(),
            Self::Unfreeze => SongKey::Unfreeze.t(),
            Self::Bounce => SongKey::BounceTrack.t(),
            Self::ShowAutomation => SongKey::ShowAutomation.t(),
            Self::HideAutomation => SongKey::HideAutomation.t(),
            Self::ShowTakes => SongKey::ShowTakes.t(),
            Self::HideTakes => SongKey::HideTakes.t(),
            Self::ResetHeight => SongKey::ResetHeight.t(),
        }
    }

    /// Die Beschriftung bei einer Spur mit `layers` Unterspuren: "Löschen" nennt sie mit.
    pub fn text(self, layers: usize) -> String {
        match (self, layers) {
            (Self::Delete, 1) => SongMsg::WithOneSubTrack { a0: self.label() }.text(),
            (Self::Delete, 2..) => SongMsg::WithSubTracks {
                a0: self.label(),
                layers: &layers.to_string(),
            }
            .text(),
            _ => self.label().to_owned(),
        }
    }

    /// Die Einträge des Menüs einer Unterspur: ohne Einfrieren, dafür Farbe und "Zur eigenen
    /// Spur machen".
    pub fn for_layer(automation_shown: bool) -> Vec<TrackMenuItem> {
        vec![
            Self::Detach,
            Self::Rename,
            Self::Color,
            Self::Duplicate,
            Self::Delete,
            Self::Settings,
            if automation_shown {
                Self::HideAutomation
            } else {
                Self::ShowAutomation
            },
        ]
    }

    /// Setzt bei einer Audio Spur "Eingang wählen" hinter die Einstellungen.
    pub fn with_input(mut items: Vec<TrackMenuItem>, audio: bool) -> Vec<TrackMenuItem> {
        if let (true, Some(at)) = (audio, items.iter().position(|i| *i == Self::Settings)) {
            items.insert(at + 1, Self::Input);
        }
        items
    }

    /// Hängt für eine Spur mit Takes den Eintrag zum Auf- oder Zuklappen an. `shown`: `None`
    /// ohne Takes, sonst ob die Zeilen gerade offen sind.
    pub fn with_takes(mut items: Vec<TrackMenuItem>, shown: Option<bool>) -> Vec<TrackMenuItem> {
        if let Some(shown) = shown {
            items.push(if shown {
                Self::HideTakes
            } else {
                Self::ShowTakes
            });
        }
        items
    }

    /// Hängt für eine Zeile mit gezogener Höhe "Höhe zurücksetzen" an.
    pub fn with_reset_height(mut items: Vec<TrackMenuItem>, custom: bool) -> Vec<TrackMenuItem> {
        if custom {
            items.push(Self::ResetHeight);
        }
        items
    }

    /// Hängt für eine Spur mit Clips "In neue Spur rendern" hinter "Spur einfrieren" oder
    /// "Auftauen".
    pub fn with_bounce(mut items: Vec<TrackMenuItem>, clips: bool) -> Vec<TrackMenuItem> {
        let freeze = |i: &TrackMenuItem| matches!(i, Self::Freeze | Self::Unfreeze);
        if clips && let Some(at) = items.iter().position(freeze) {
            items.insert(at + 1, Self::Bounce);
        }
        items
    }

    /// Die Einträge des Menüs einer Spur: die drei festen, die Einstellungen und je nach Zustand
    /// "Spur einfrieren" oder "Auftauen" und "Automation zeigen" oder "Automation verbergen".
    pub fn for_track(frozen: bool, automation_shown: bool) -> Vec<TrackMenuItem> {
        let mut items = Self::ALL.to_vec();
        items.push(Self::Settings);
        items.push(if frozen { Self::Unfreeze } else { Self::Freeze });
        items.push(if automation_shown {
            Self::HideAutomation
        } else {
            Self::ShowAutomation
        });
        items
    }
}

/// Das offene Menü der Song Seite. Es ist immer höchstens eines offen: das Kontextmenü eines
/// Spurkopfs, das Menü eines Insert Platzes oder die Farbauswahl einer Spur. Wer eines öffnet,
/// schließt das andere.
///
/// `P` ist die Stelle im Fenster, `I` das Insert Menü, beide gehören der Ansicht.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum OpenMenu<P, I> {
    /// Nichts offen.
    #[default]
    None,
    /// Kontextmenü einer Spur an der Stelle `P`.
    Track(TrackId, P),
    /// Menü eines Insert Platzes.
    Insert(I),
    /// Farbauswahl der Spur.
    Color(TrackId),
}

impl<P, I> OpenMenu<P, I> {
    /// Öffnet das Spur Menü, ein offenes Insert Menü geht zu.
    pub fn open_track(&mut self, track: TrackId, at: P) {
        *self = Self::Track(track, at);
    }

    /// Öffnet das Insert Menü, ein offenes Spur Menü geht zu.
    pub fn open_insert(&mut self, menu: I) {
        *self = Self::Insert(menu);
    }

    /// Nimmt das Spur Menü heraus und schließt es. Ist ein anderes offen, bleibt es.
    pub fn take_track(&mut self) -> Option<(TrackId, P)> {
        match std::mem::take(self) {
            Self::Track(track, at) => Some((track, at)),
            other => {
                *self = other;
                None
            }
        }
    }

    /// Nimmt das Insert Menü heraus und schließt es. Ist ein anderes offen, bleibt es.
    pub fn take_insert(&mut self) -> Option<I> {
        match std::mem::take(self) {
            Self::Insert(menu) => Some(menu),
            other => {
                *self = other;
                None
            }
        }
    }

    /// Öffnet die Farbauswahl der Spur, jedes andere offene Menü geht zu.
    pub fn open_color(&mut self, track: TrackId) {
        *self = Self::Color(track);
    }

    /// Die Spur, deren Farbauswahl offen ist.
    pub fn color(&self) -> Option<TrackId> {
        match self {
            Self::Color(track) => Some(*track),
            _ => None,
        }
    }

    /// Nimmt die Farbauswahl heraus und schließt sie. Ist ein anderes Menü offen, bleibt es.
    pub fn take_color(&mut self) -> Option<TrackId> {
        match std::mem::take(self) {
            Self::Color(track) => Some(track),
            other => {
                *self = other;
                None
            }
        }
    }

    /// Ob irgendein Menü offen ist, auch die Farbauswahl. Das Send Overlay macht jedem offenen
    /// Menü der Seite Platz und umgekehrt.
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::None)
    }

    /// Schließt jedes Menü.
    pub fn close(&mut self) {
        *self = Self::None;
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
        Self {
            track,
            start_y: y,
            active: false,
            gap: 0,
        }
    }

    /// Ob die Maus weit genug gewandert ist: ab da gilt es als Ziehen.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Die Lücke, in die die Spur beim Loslassen fiele. Nur sinnvoll, wenn das Ziehen aktiv ist.
    pub fn gap(&self) -> usize {
        self.gap
    }

    /// Die Maus hat sich nach `window_y` bewegt, `content_y` ist die Höhe über dem Anfang der
    /// Zeilen. Aktiviert das Ziehen ab [`DRAG_THRESHOLD`] und führt die Lücke nach.
    pub fn update(
        &mut self,
        project: &Project,
        window_y: f32,
        content_y: f32,
        row_h: impl RowHeights,
    ) {
        let order = display_order(project);
        self.update_in(project, &order, window_y, content_y, row_h);
    }

    /// Wie [`TrackDrag::update`], wenn die Liste nur die Spuren `order` zeigt (eingeklappte
    /// Unterspuren fehlen). Die Lücke zählt trotzdem im ganzen Projekt.
    pub fn update_in(
        &mut self,
        project: &Project,
        order: &[TrackId],
        window_y: f32,
        content_y: f32,
        row_h: impl RowHeights,
    ) {
        if !self.active && (window_y - self.start_y).abs() >= DRAG_THRESHOLD {
            self.active = true;
        }
        if !self.active {
            return;
        }
        // Die Liste hat zwei Zeilen mehr als Spuren: "+ Spur" und "+ Send Spur".
        let line = nearest_gap(content_y, row_h, order.len() + 2);
        let is_bus = |id: &&TrackId| {
            project
                .track(**id)
                .is_some_and(|t| t.kind == TrackKind::Bus)
        };
        let normal = order.iter().filter(|id| !is_bus(id)).count();
        let shown = gap_for_line(normal, line);
        // Die Lücke vor der nächsten gezeigten Spur liegt hinter allem Verdeckten davor.
        let full = display_order(project);
        let gap = order
            .get(shown)
            .and_then(|&next| full.iter().position(|&id| id == next))
            .unwrap_or(full.len());
        if let Some(gap) = clamp_gap(project, self.track, gap) {
            self.gap = gap;
        }
    }

    /// Die Linie der Einfügemarke in einer Liste, die nur die Spuren `order` zeigt.
    pub fn marker_line(&self, project: &Project, order: &[TrackId]) -> usize {
        let full = display_order(project);
        let before = full.iter().take(self.gap);
        let shown = before.filter(|&id| order.contains(id)).count();
        line_for_gap(project, self.track, shown)
    }

    /// Der Edit beim Loslassen, `None` bei einem bloßen Klick oder wenn nichts wandert.
    pub fn finish(&self, project: &Project) -> Option<MoveTrackEdit> {
        if !self.active {
            return None;
        }
        move_edit(project, self.track, self.gap)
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

    /// "Spur 1" mit den Unterspuren `layers`, dazu die normalen Spuren `others`.
    fn family(layers: &[&str], others: &[&str]) -> Project {
        let spec: Vec<(&str, TrackKind)> = std::iter::once("Spur 1")
            .chain(layers.iter().copied())
            .chain(others.iter().copied())
            .map(|name| (name, TrackKind::Audio))
            .collect();
        let mut p = project(&spec);
        let main = p.tracks[0].id;
        for track in p.tracks.iter_mut().skip(1).take(layers.len()) {
            track.parent = Some(main);
        }
        p
    }

    /// Die Namen nach dem Umbenennen der Hauptspur, und dass Zurücknehmen alles herstellt.
    fn renamed(mut p: Project, to: &str) -> Vec<String> {
        let before = p.clone();
        let edit = rename_edit(&p, p.tracks[0].id, to).expect("Änderung");
        edit.apply_project(&mut p);
        let after = names(&p).into_iter().map(str::to_owned).collect();
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        after
    }

    #[test]
    fn only_automatic_layer_names_follow_the_main_track() {
        let layers = [
            "Spur 1 2",
            "Spur 1 7",
            "Doppelung",
            "Spur 1 1",
            "Spur 1 02",
            "Spur 1 +3",
            "Spur 12",
            "Spur 1 2 Kopie",
        ];
        let p = family(&layers, &["Spur 1 3"]);
        assert_eq!(
            renamed(p, "Lead"),
            [
                "Lead",
                "Lead 2",
                "Lead 7",
                "Doppelung",
                "Spur 1 1",
                "Spur 1 02",
                "Spur 1 +3",
                "Spur 12",
                "Spur 1 2 Kopie",
                // Keine Unterspur.
                "Spur 1 3",
            ]
        );
    }

    #[test]
    fn a_taken_layer_name_gets_the_next_free_number() {
        // "Lead 2" gibt es schon: die zweite Lage weicht aus, ohne der dritten ihre Nummer zu
        // nehmen.
        let p = family(&["Spur 1 2", "Spur 1 3"], &["Lead 2"]);
        assert_eq!(renamed(p, "Lead"), ["Lead", "Lead 4", "Lead 3", "Lead 2"]);
    }

    #[test]
    fn renaming_a_layer_changes_only_that_layer() {
        let mut p = family(&["Spur 1 2"], &[]);
        let edit = rename_edit(&p, p.tracks[1].id, "Tief").expect("Änderung");
        edit.apply_project(&mut p);
        assert_eq!(names(&p), ["Spur 1", "Tief"]);
    }

    fn add_clip(p: &mut Project, track: TrackId, start: u64) -> ClipId {
        let clip_id = p.next_clip_id();
        if let Some(t) = p.track_mut(track) {
            t.clips.push(Clip {
                comp_of: None,
                id: clip_id,
                start: Tick(start),
                length: Tick(960),
                offset: Tick::ZERO,
                name: "Take".into(),
                color: None,
                content: ClipContent::Midi { notes: Vec::new() },
                muted: false,
                loop_len: None,
                loop_phase: Tick::ZERO,
                lanes: Vec::new(),
            });
        }
        clip_id
    }

    // ---- Namen ----

    #[test]
    fn names_are_trimmed_and_empty_ones_rejected() {
        assert_eq!(normalize_name("  Gitarre  ").as_deref(), Some("Gitarre"));
        assert_eq!(normalize_name("Ein  Name").as_deref(), Some("Ein  Name"));
        assert_eq!(normalize_name(""), None);
        assert_eq!(normalize_name("   \t "), None);
    }

    #[test]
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
    fn rename_edit_label_and_missing_track() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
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
            layers: Vec::new(),
        };
        ghost.apply_project(&mut p);
        ghost.revert_project(&mut p);
        assert_eq!(p, before);
    }

    // ---- Löschen ----

    #[test]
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
    fn deleting_a_bus_sends_its_tracks_to_the_master_and_undo_reconnects_them() {
        let mut p = mixed();
        let room = id(&p, "Room");
        let delay = id(&p, "Delay");
        let drums = id(&p, "Drums");
        let piano = id(&p, "Piano");
        for (from, to) in [(drums, room), (piano, room), (delay, room)] {
            if let Some(t) = p.track_mut(from) {
                t.output = Some(to);
            }
        }
        let before = p.clone();
        let edit = delete_edit(&p, room).expect("edit");
        assert_eq!(edit.rerouted, vec![drums, piano, delay]);
        edit.apply_project(&mut p);
        assert!(
            p.tracks.iter().all(|t| t.output.is_none()),
            "alle auf Master"
        );
        edit.revert_project(&mut p);
        assert_eq!(p, before, "Undo stellt Spur und Ausgänge wieder her");
        // Über die Historie ist es ein einziger Schritt.
        let mut history = crate::history::History::new();
        edit.apply_project(&mut p);
        history.push(TrackManageEdit::Delete(edit));
        history.undo_in(&mut p);
        assert_eq!(p, before);
        assert_eq!(history.undo_len(), 0);
    }

    #[test]
    fn delete_edit_is_idempotent_and_label_names_the_track() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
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
    fn duplicate_sits_below_with_new_ids_name_and_color() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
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
    fn duplicate_reverts_exactly_and_redo_keeps_the_ids() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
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
    fn duplicate_of_a_bus_stays_in_the_bus_group() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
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

    // ---- Verschieben ----

    #[test]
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
    fn nearest_gap_follows_rows_of_unequal_height() {
        use crate::timeline::rows::RowLayout;
        // Zeile 1 ist eingeklappt: Linien bei 0, 54, 82, 136.
        let l = RowLayout::new(vec![54.0, 28.0, 54.0], 54.0);
        assert_eq!(nearest_gap(0.0, &l, 3), 0);
        assert_eq!(nearest_gap(26.0, &l, 3), 0);
        assert_eq!(nearest_gap(30.0, &l, 3), 1);
        assert_eq!(nearest_gap(60.0, &l, 3), 1);
        assert_eq!(nearest_gap(70.0, &l, 3), 2);
        assert_eq!(nearest_gap(120.0, &l, 3), 3);
        assert_eq!(nearest_gap(-9.0, &l, 3), 0);
        assert_eq!(nearest_gap(9999.0, &l, 3), 3);
        assert_eq!(nearest_gap(f32::NAN, &l, 3), 0);
    }

    #[test]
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
    fn moving_into_the_same_place_makes_no_edit() {
        let p = mixed();
        let bass = id(&p, "Bass");
        // Die Lücken direkt davor und direkt dahinter lassen die Spur, wo sie ist.
        assert_eq!(move_edit(&p, bass, 1), None);
        assert_eq!(move_edit(&p, bass, 2), None);
        assert_eq!(move_edit(&p, TrackId(999), 0), None);
    }

    #[test]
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
    fn move_edit_reverts_and_ignores_out_of_range_positions() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let mut p = mixed();
        let before = p.clone();
        let edit = MoveTrackEdit {
            from: 0,
            to: 2,
            rows: Vec::new(),
        };
        edit.apply_project(&mut p);
        assert_eq!(names(&p), ["Bass", "Piano", "Drums", "Room", "Delay"]);
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        MoveTrackEdit {
            from: 9,
            to: 0,
            rows: Vec::new(),
        }
        .apply_project(&mut p);
        MoveTrackEdit {
            from: 0,
            to: 9,
            rows: Vec::new(),
        }
        .apply_project(&mut p);
        assert_eq!(p, before);
        assert_eq!(edit.label(), "Spur verschieben");
    }

    #[test]
    fn content_y_adds_the_scroll_to_the_distance_from_the_top() {
        assert_eq!(content_y(300.0, 200.0, 0.0), 100.0);
        assert_eq!(content_y(300.0, 200.0, 54.0), 154.0);
        // Drei Zeilen gescrollt, Maus an der Oberkante: Lücke 3 der Liste.
        let y = content_y(200.0, 200.0, 3.0 * 54.0);
        assert_eq!(nearest_gap(y, 54.0, 5), 3);
        // Mit Scroll landet ein Zug auf dem Weg nach unten weiter hinten als ohne.
        let p = mixed();
        let drums = id(&p, "Drums");
        let mut drag = TrackDrag::new(drums, 220.0);
        drag.update(&p, 260.0, content_y(260.0, 200.0, 54.0), 54.0);
        assert_eq!(drag.gap(), 2);
    }

    // ---- Auswahl ----

    #[test]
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
    fn only_one_menu_is_open_at_a_time() {
        let mut menu: OpenMenu<(i32, i32), u8> = OpenMenu::default();
        assert_eq!(menu, OpenMenu::None);
        menu.open_track(TrackId(1), (5, 6));
        menu.open_insert(7);
        // Das Insert Menü hat das Spur Menü geschlossen.
        assert_eq!(menu.take_track(), None);
        assert_eq!(menu, OpenMenu::Insert(7));
        menu.open_track(TrackId(2), (1, 1));
        assert_eq!(menu.take_insert(), None);
        assert_eq!(menu.take_track(), Some((TrackId(2), (1, 1))));
        assert_eq!(menu, OpenMenu::None);
        menu.open_insert(3);
        menu.close();
        assert_eq!(menu, OpenMenu::None);
    }

    #[test]
    fn the_color_picker_is_part_of_the_one_open_menu() {
        let mut menu: OpenMenu<(i32, i32), u8> = OpenMenu::default();
        assert_eq!(menu.color(), None);
        menu.open_track(TrackId(1), (5, 6));
        menu.open_color(TrackId(2));
        // Die Farbauswahl hat das Spur Menü geschlossen.
        assert_eq!(menu.take_track(), None);
        assert_eq!(menu.color(), Some(TrackId(2)));
        menu.open_insert(7);
        assert_eq!(menu.color(), None);
        assert_eq!(menu.take_color(), None);
        assert_eq!(menu, OpenMenu::Insert(7));
        menu.open_color(TrackId(3));
        assert_eq!(menu.take_insert(), None);
        menu.open_track(TrackId(4), (0, 0));
        assert_eq!(menu.color(), None, "ein Spur Menü ersetzt die Farbauswahl");
        menu.open_color(TrackId(5));
        menu.open_color(TrackId(6));
        assert_eq!(menu.take_color(), Some(TrackId(6)));
        assert_eq!(menu, OpenMenu::None);
        menu.open_color(TrackId(1));
        assert!(menu.is_open(), "die Farbauswahl zählt als offenes Menü");
        menu.close();
        assert_eq!(menu.color(), None);
        assert!(!menu.is_open());
    }

    #[test]
    fn menu_items_in_order_with_labels() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let labels: Vec<&str> = TrackMenuItem::ALL.iter().map(|i| i.label()).collect();
        assert_eq!(labels, ["Umbenennen", "Duplizieren", "Löschen"]);
    }

    #[test]
    fn the_freeze_entry_follows_the_state_of_the_track() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let labels = |frozen| -> Vec<&'static str> {
            TrackMenuItem::for_track(frozen, false)
                .iter()
                .map(|i| i.label())
                .collect()
        };
        assert_eq!(
            labels(false),
            [
                "Umbenennen",
                "Duplizieren",
                "Löschen",
                "Spur Einstellungen\u{2026}",
                "Spur einfrieren",
                "Automation zeigen"
            ]
        );
        assert_eq!(
            labels(true),
            [
                "Umbenennen",
                "Duplizieren",
                "Löschen",
                "Spur Einstellungen\u{2026}",
                "Auftauen",
                "Automation zeigen"
            ]
        );
    }

    #[test]
    fn the_automation_entry_follows_the_state_of_the_rows() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let last = |shown| {
            TrackMenuItem::for_track(false, shown)
                .last()
                .map(|i| i.label())
        };
        assert_eq!(last(false), Some("Automation zeigen"));
        assert_eq!(last(true), Some("Automation verbergen"));
    }

    #[test]
    fn a_duplicate_owns_its_automation_with_new_ids_and_targets() {
        use rustdaw_model::{AutoLane, AutoPoint, PointCurve};
        let mut p = mixed();
        let bass = id(&p, "Bass");
        let mut lane_ids = Vec::new();
        for target in [AutoTarget::TrackVolume(bass), AutoTarget::TrackPan(bass)] {
            let lane_id = p.next_lane_id();
            lane_ids.push(lane_id);
            let mut lane = AutoLane::new(lane_id, target);
            lane.insert_point(AutoPoint {
                tick: Tick(480),
                value: 0.4,
                curve: PointCurve::Hold,
            });
            if let Some(t) = p.track_mut(bass) {
                t.lanes.push(lane);
            }
        }
        let Some(edit) = duplicate_edit(&mut p, bass, Rgb(1, 2, 3)) else {
            panic!("kein Edit")
        };
        let copy = &edit.track;
        assert_eq!(copy.lanes.len(), 2);
        assert_eq!(copy.lanes[0].target, AutoTarget::TrackVolume(copy.id));
        assert_eq!(copy.lanes[1].target, AutoTarget::TrackPan(copy.id));
        assert!(copy.lanes.iter().all(|l| !lane_ids.contains(&l.id)));
        assert_ne!(copy.lanes[0].id, copy.lanes[1].id);
        assert_eq!(copy.lanes[0].points, p.track(bass).unwrap().lanes[0].points);
        // Das Original bleibt unberührt.
        assert_eq!(
            p.track(bass).unwrap().lanes[0].target,
            AutoTarget::TrackVolume(bass)
        );
    }

    #[test]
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
    fn a_drag_tracks_the_gap_and_finishes_with_a_move() {
        let p = mixed();
        let mut drag = TrackDrag::new(id(&p, "Drums"), 20.0);
        drag.update(&p, 150.0, 150.0, 54.0);
        // 150 / 54 = 2,8, also Lücke 3 (hinter der dritten Zeile).
        assert_eq!(drag.gap(), 3);
        assert_eq!(
            drag.finish(&p),
            Some(MoveTrackEdit {
                from: 0,
                to: 2,
                rows: Vec::new()
            })
        );
        // Weit nach unten: die Lücke bleibt in der Gruppe.
        drag.update(&p, 900.0, 900.0, 54.0);
        assert_eq!(drag.gap(), 3);
        // Zurück an den Anfang: Spur bleibt, kein Edit.
        drag.update(&p, 0.0, 0.0, 54.0);
        assert_eq!(drag.gap(), 0);
        assert_eq!(drag.finish(&p), None);
    }

    #[test]
    fn gap_and_line_skip_the_plus_track_row() {
        // Drei normale Spuren: Linien 0 bis 3 sind Lücken 0 bis 3, Linie 3 liegt über der
        // Zeile "+ Spur", Linie 4 unter ihr (noch Lücke 3), danach eine Linie mehr als Lücken.
        let lines: Vec<usize> = (0..=7).map(|l| gap_for_line(3, l)).collect();
        assert_eq!(lines, [0, 1, 2, 3, 3, 4, 5, 6]);
        // Ohne normale Spuren liegt die Zeile "+ Spur" ganz oben.
        assert_eq!(gap_for_line(0, 0), 0);
        assert_eq!(gap_for_line(0, 1), 0);
        assert_eq!(gap_for_line(0, 2), 1);

        let p = mixed();
        // Normale Spur: die Marke steht an der Lücke, auch an ihrem Ende über "+ Spur".
        assert_eq!(line_for_gap(&p, id(&p, "Bass"), 0), 0);
        assert_eq!(line_for_gap(&p, id(&p, "Bass"), 3), 3);
        // Send Spur: unter der Zeile "+ Spur", also eine Linie tiefer.
        assert_eq!(line_for_gap(&p, id(&p, "Delay"), 3), 4);
        assert_eq!(line_for_gap(&p, id(&p, "Delay"), 5), 6);
        assert_eq!(line_for_gap(&p, TrackId(999), 2), 2);
    }

    #[test]
    fn a_drag_counts_the_plus_track_row_as_no_track() {
        let p = mixed();
        // Zeilen: 0 Drums, 1 Bass, 2 Piano, 3 "+ Spur", 4 Room, 5 Delay, 6 "+ Send Spur".
        let mut drag = TrackDrag::new(id(&p, "Delay"), 0.0);
        // Knapp über der Zeile Room (Linie 4): die Send Spur rückt vor Room.
        drag.update(&p, 300.0, 4.0 * 54.0, 54.0);
        assert_eq!(drag.gap(), 3);
        assert_eq!(
            drag.finish(&p),
            Some(MoveTrackEdit {
                from: 4,
                to: 3,
                rows: Vec::new()
            })
        );
        // Über der Zeile "+ Spur" oder darüber bleibt sie an der Grenze der Gruppe.
        drag.update(&p, 100.0, 54.0, 54.0);
        assert_eq!(drag.gap(), 3);
        // Eine normale Spur kann nicht hinter "+ Spur" und nicht auf sie fallen: sie bleibt vor ihr.
        let mut drag = TrackDrag::new(id(&p, "Drums"), 0.0);
        drag.update(&p, 300.0, 4.0 * 54.0, 54.0);
        assert_eq!(drag.gap(), 3);
        drag.update(&p, 400.0, 6.0 * 54.0, 54.0);
        assert_eq!(drag.gap(), 3);
        // Ganz unten klemmt eine Send Spur ans Ende der Spuren, nicht dahinter.
        let mut drag = TrackDrag::new(id(&p, "Room"), 0.0);
        drag.update(&p, 900.0, 900.0, 54.0);
        assert_eq!(drag.gap(), 5);
        assert_eq!(
            drag.finish(&p),
            Some(MoveTrackEdit {
                from: 3,
                to: 4,
                rows: Vec::new()
            })
        );
    }

    #[test]
    fn a_drag_of_a_deleted_track_does_nothing() {
        let p = mixed();
        let mut drag = TrackDrag::new(TrackId(999), 0.0);
        drag.update(&p, 100.0, 100.0, 54.0);
        assert_eq!(drag.finish(&p), None);
    }

    #[test]
    fn the_copy_suffix_is_recognized_in_both_languages() {
        for lang in Lang::ALL {
            let _lang = crate::i18n::scoped(lang);
            for name in ["Bass Kopie", "Bass Copy", "Bass"] {
                assert_eq!(strip_any(name, SongKey::CopySuffix), "Bass", "{name}");
            }
        }
    }
}
