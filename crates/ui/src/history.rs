//! Undo und Redo nach dem Command Muster, ohne gpui.
//!
//! Jede Änderung des Nutzers ist ein [`Edit`]: Er weiß, welche [`Command`] ihn anwenden und
//! welche ihn zurücknehmen. [`History`] hält die Edits auf zwei Stapeln. Sie führt nichts
//! selbst aus, sondern liefert die Befehle, und der Aufrufer schickt sie an die Engine und
//! gleicht seine lokalen Spiegelzustände damit ab.

use crate::i18n::{SongKey, SongMsg};
use std::any::Any;
use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rustdaw_model::{AssetId, Project, Rgb, Track, TrackId, TrackKind};
use rustdaw_protocol::Command;

use crate::fx_params::FxKind;
use crate::history_size as size;
use crate::mixer::full::insert_move::SlotOrder;
use crate::param_undo::Outside;
use crate::popup::effect_logic::Key;
use crate::song::families::reseat;
use crate::transport::bpm_label;

/// Die Befehle, die ein Undo oder Redo erzeugt, in der Reihenfolge, in der sie gelten.
pub type Commands = Vec<Command>;

/// Größte Zahl an Schritten, die die Historie behält. Ältere fallen heraus.
pub const DEFAULT_CAPACITY: usize = 500;

/// Größe, bis zu der die Historie Speicher für ihre Schritte belegen darf, geschätzt über
/// [`Edit::approx_bytes`]. Ältere Schritte fallen heraus, wenn die Summe darüber liegt.
pub const DEFAULT_BYTE_BUDGET: usize = 256 * 1024 * 1024;

/// Zeitspanne, in der aufeinanderfolgende gleichartige Edits zu einem Schritt werden.
pub const DEFAULT_MERGE_WINDOW: Duration = Duration::from_millis(500);

/// Beschriftung des Ausgangszustands in der Verlaufsliste.
pub const INITIAL_LABEL: SongKey = SongKey::ProjectOpened;

/// Die Schritte der Historie für die Verlaufsanzeige: der Ausgangszustand, dann jeder Edit in
/// der Reihenfolge, in der er angewendet wurde. Redo fähige Schritte stehen hinter `current`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryList {
    /// Beschriftungen, Index 0 ist [`INITIAL_LABEL`].
    pub labels: Vec<String>,
    /// Index des aktuellen Zustands in `labels`.
    pub current: usize,
    /// Ob wegen der Obergrenze schon ältere Schritte verworfen wurden.
    pub truncated: bool,
}

/// Was nötig ist, um einen Zustand der Verlaufsliste zu erreichen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryJump {
    /// So viele Schritte zurücknehmen.
    Undo(usize),
    /// So viele Schritte wiederholen.
    Redo(usize),
}

/// Tastenbewegung in der Verlaufsliste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryNav {
    /// Ein Schritt zurück.
    Up,
    /// Ein Schritt vor.
    Down,
    /// Zum Ausgangszustand.
    Home,
    /// Zum letzten Schritt.
    End,
}

impl HistoryList {
    /// Zielindex nach einer Tastenbewegung, immer innerhalb der Liste.
    pub fn target(&self, nav: HistoryNav) -> usize {
        let last = self.labels.len().saturating_sub(1);
        match nav {
            HistoryNav::Up => self.current.saturating_sub(1),
            HistoryNav::Down => (self.current + 1).min(last),
            HistoryNav::Home => 0,
            HistoryNav::End => last,
        }
    }
}

/// Merkt sich die Verlaufsliste für den Stand ([`History::revision`]), für den sie gebaut wurde,
/// damit die Oberfläche sie nicht in jedem Bild aus allen Edits neu baut (Issue #306).
///
/// Gehört zu genau einer [`History`]: Der Zwischenspeicher vergleicht nur die Revision, nicht
/// die Historie.
#[derive(Debug, Default)]
pub struct HistoryListCache {
    cached: Option<(u64, Rc<HistoryList>)>,
}

impl HistoryListCache {
    /// Die Liste für den jetzigen Stand von `history`, neu gebaut nur bei geänderter Revision.
    pub fn get(&mut self, history: &History) -> Rc<HistoryList> {
        let revision = history.revision();
        match &self.cached {
            Some((cached, list)) if *cached == revision => Rc::clone(list),
            _ => {
                let list = Rc::new(history.list());
                self.cached = Some((revision, Rc::clone(&list)));
                list
            }
        }
    }
}

/// Alle Reglerwerte eines Insert Platzes (siehe [`Edit::insert_values`]).
#[derive(Clone, Debug, PartialEq)]
pub struct InsertState {
    /// Der Platz.
    pub key: Key,
    /// Art des Effekts. Liegt dort inzwischen eine andere, gelten die Werte nicht.
    pub kind: FxKind,
    /// Werte in der Reihenfolge der Engine. NaN lässt den Regler, wie er ist.
    pub values: Vec<f32>,
}

/// Was ein Undo oder Redo an den Insert Effekten außerhalb des Projekts nachzieht.
#[derive(Debug, Default)]
pub struct InsertChanges {
    /// Der Umzug von Plätzen (siehe [`Edit::slot_order`]), er gilt zuerst.
    pub order: Option<SlotOrder>,
    /// Werte, die der Schritt beim letzten Überqueren verlor, etwa mit einem entfernten Effekt.
    pub lost: Vec<InsertState>,
    /// Werte, die der Edit selbst nennt (siehe [`Edit::insert_values`]).
    pub values: Vec<InsertState>,
    /// Master und Plugins (siehe [`Edit::outside`]).
    pub outside: Outside,
}

/// Eine rückgängig zu machende Änderung des Nutzers.
pub trait Edit: fmt::Debug {
    /// Hängt die Befehle an `out`, die die Änderung (erneut) anwenden.
    fn apply(&self, out: &mut Commands);

    /// Hängt die Befehle an `out`, die die Änderung zurücknehmen.
    fn revert(&self, out: &mut Commands);

    /// Wendet die Änderung (erneut) auf das Projekt an. Standard: ändert nichts, so wie die
    /// Edits der Beat Seite, die nur Befehle an die Engine erzeugen.
    fn apply_project(&self, _project: &mut Project) {}

    /// Nimmt die Änderung am Projekt zurück. Standard: ändert nichts.
    fn revert_project(&self, _project: &mut Project) {}

    /// Reglerwerte der Effekte, die nach dem Wiederholen (`redo`) oder Zurücknehmen gelten. Sie
    /// liegen außerhalb des Projekts (ADR 0017), die Shell setzt sie. Standard: keine.
    fn insert_values(&self, _redo: bool) -> Vec<InsertState> {
        Vec::new()
    }

    /// Master Lautstärke und Parameter von Plugins, die nach dem Wiederholen (`redo`) oder
    /// Zurücknehmen gelten. Standard: keine.
    fn outside(&self, _redo: bool) -> Outside {
        Outside::default()
    }

    /// Wie der Edit Insert Plätze umsortiert, beim (erneuten) Anwenden (`redo`) oder Zurücknehmen.
    /// Reglerwerte und Fenster liegen außerhalb des Projekts, die Shell zieht sie nach. Standard:
    /// gar nicht.
    fn slot_order(&self, _redo: bool) -> Option<SlotOrder> {
        None
    }

    /// Trägt die Audio Dateien ein, auf die der Edit beim Undo oder Redo zugreift: Clips, die er
    /// entfernt, anlegt oder ersetzt, samt Spuren und ganzen Projekten. Die `AssetTable` räumt
    /// nur Einträge auf, die weder das Projekt noch ein Edit hier nennt. Standard: keine. Wer
    /// Clips, Spuren oder Projekte hält, muss das überschreiben, sonst verliert Undo die Datei.
    fn assets(&self, _out: &mut BTreeSet<AssetId>) {}

    /// Geschätzte Größe des Edits im Speicher in Bytes, samt dem, was er auf dem Heap hält. Die
    /// Historie begrenzt damit ihren Speicher (siehe [`DEFAULT_BYTE_BUDGET`]). Standard: die
    /// Größe der Struktur selbst, das reicht für Edits aus Zahlen. Wer Texte, ganze Lanes,
    /// Spuren, Clips oder Projekte hält, überschreibt das (Hilfen in [`crate::history_size`]).
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
    }

    /// Beschreibung für Statusleiste und späteren Verlauf, auf Deutsch.
    fn label(&self) -> String;

    /// Versucht, `next` in diesen Edit aufzunehmen. Gelingt das, ersetzt dieser Edit beide
    /// und `next` wird verworfen. Standard: nie zusammenfassen.
    fn merge(&mut self, _next: &dyn Edit) -> bool {
        false
    }

    /// Macht den Edit für [`Edit::merge`] zu einem konkreten Typ zugänglich. Nur Edits, die
    /// zusammenfassen, brauchen das.
    fn as_any(&self) -> Option<&dyn Any> {
        None
    }
}

/// Schaltet einen Step um. Anwenden und Zurücknehmen sind derselbe Befehl.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleStepEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Index des Steps, von 0 an.
    pub step: u16,
}

impl ToggleStepEdit {
    /// Der Befehl, der den Step umschaltet. Hin und zurück ist derselbe.
    fn command(&self) -> Command {
        Command::ToggleStep {
            track: self.track,
            step: self.step,
        }
    }
}

impl Edit for ToggleStepEdit {
    fn apply(&self, out: &mut Commands) {
        out.push(self.command());
    }

    fn revert(&self, out: &mut Commands) {
        out.push(self.command());
    }

    fn label(&self) -> String {
        // Die Anzeige zählt Steps ab 1, der Index ab 0.
        SongMsg::UndoToggleStep {
            a0: &(u32::from(self.step) + 1).to_string(),
            a1: &self.track.0.to_string(),
        }
        .text()
    }
}

/// Ändert das Tempo von `from` auf `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SetTempoEdit {
    /// Tempo vor der Änderung in BPM.
    pub from: f32,
    /// Tempo nach der Änderung in BPM.
    pub to: f32,
}

impl Edit for SetTempoEdit {
    fn apply(&self, out: &mut Commands) {
        out.push(Command::SetTempo { bpm: self.to });
    }

    fn revert(&self, out: &mut Commands) {
        out.push(Command::SetTempo { bpm: self.from });
    }

    fn label(&self) -> String {
        SongMsg::UndoTempo {
            a0: &(bpm_label(self.to)).to_string(),
        }
        .text()
    }

    /// Nimmt einen Tempo Edit auf, der dort weitermacht, wo dieser aufhört: der gemeinsame
    /// Schritt geht von meinem `from` zu seinem `to`. Passt `next` nicht, bleibt alles wie es ist.
    fn merge(&mut self, next: &dyn Edit) -> bool {
        let Some(next) = next
            .as_any()
            .and_then(|any| any.downcast_ref::<SetTempoEdit>())
        else {
            return false;
        };
        if next.from != self.to {
            return false;
        }
        self.to = next.to;
        true
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// Ein Schalter einer Spur, den M, S und Aufnahme umlegen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackFlag {
    /// Stumm.
    Mute,
    /// Solo.
    Solo,
    /// Aufnahme scharf.
    RecArm,
}

/// Setzt einen Schalter einer Spur auf `value`. Zurücknehmen setzt ihn auf das Gegenteil.
///
/// Der Edit ändert nur das Projekt. Die Engine bekommt noch keine Spuren (Schnappschüsse
/// kommen später, siehe ADR 0010), also erzeugt er keine Befehle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackFlagEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Spur zum Zeitpunkt der Änderung, nur für das Label.
    pub name: String,
    /// Welcher Schalter.
    pub flag: TrackFlag,
    /// Der Wert nach dem Anwenden.
    pub value: bool,
}

impl Edit for TrackFlagEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.set(project, self.value);
    }

    fn revert_project(&self, project: &mut Project) {
        self.set(project, !self.value);
    }

    fn label(&self) -> String {
        let name = &self.name;
        match (self.flag, self.value) {
            (TrackFlag::Mute, true) => SongMsg::UndoMute { name }.text(),
            (TrackFlag::Mute, false) => SongMsg::UndoUnmute {
                name: &name.to_string(),
            }
            .text(),
            (TrackFlag::Solo, true) => SongMsg::UndoSolo {
                name: &name.to_string(),
            }
            .text(),
            (TrackFlag::Solo, false) => SongMsg::UndoUnsolo {
                name: &name.to_string(),
            }
            .text(),
            (TrackFlag::RecArm, true) => SongMsg::UndoArm { name }.text(),
            (TrackFlag::RecArm, false) => SongMsg::UndoDisarm {
                name: &name.to_string(),
            }
            .text(),
        }
    }
}

impl TrackFlagEdit {
    /// Setzt den Schalter, eine fehlende Spur bleibt unberührt.
    fn set(&self, project: &mut Project, value: bool) {
        let Some(track) = project.track_mut(self.track) else {
            return;
        };
        match self.flag {
            TrackFlag::Mute => track.mute = value,
            TrackFlag::Solo => track.solo = value,
            TrackFlag::RecArm => track.rec_arm = value,
        }
    }
}

/// Legt eine Spur an. Anwenden fügt sie in die Liste ein, Zurücknehmen entfernt genau diese
/// Kennung wieder. Die Kennung vergibt der Aufrufer vor dem Aufzeichnen.
///
/// Eine Bus Spur (Send) kommt ans Ende der Liste, jede andere Spur hinter die letzte normale
/// Spur, also vor alle Bus Spuren. So stehen die normalen Spuren immer vor den Send Spuren,
/// auch in der Liste des Projekts und nicht erst in der Ansicht.
#[derive(Clone, Debug, PartialEq)]
pub struct AddTrackEdit {
    /// Die neue Spur, fertig mit Kennung, Name und Farbe.
    pub track: Track,
}

/// Legt die Spur nach der Regel der Spurliste ein: Send Spuren (Bus) ans Ende, alle anderen
/// hinter die letzte Spur, die kein Bus ist. So stehen die normalen Spuren immer vor den
/// Send Spuren, auch wenn ein Import oder "Spur hinzufügen" später dazukommt. Bringt die Spur
/// eine freie Zeile mit ([`Track::row`]), kommt sie an die Stelle, die zu ihr gehört.
pub fn insert_track_in_order(project: &mut Project, track: Track) {
    let at = if track.kind == TrackKind::Bus {
        project.tracks.len()
    } else {
        let wanted = track.row.filter(|_| track.takes_row());
        let in_row = wanted.and_then(|row| project.row_insert_index(row));
        in_row.unwrap_or_else(|| {
            project
                .tracks
                .iter()
                .rposition(|t| t.kind != TrackKind::Bus)
                .map_or(0, |last| last + 1)
        })
    };
    project.tracks.insert(at, track);
}

impl Edit for AddTrackEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        if project.track(self.track.id).is_some() {
            return;
        }
        insert_track_in_order(project, self.track.clone());
    }

    fn revert_project(&self, project: &mut Project) {
        project.tracks.retain(|t| t.id != self.track.id);
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        crate::song::import::track_assets(&self.track, out);
    }

    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self) + size::track_heap(&self.track)
    }

    fn label(&self) -> String {
        SongMsg::UndoAddTrack {
            a0: &self.track.name.to_string(),
        }
        .text()
    }
}

/// Setzt die Farbe einer Spur von `old` auf `new`. Trägt schon eine andere Spur `new`, tauschen
/// beide: die andere bekommt `old`, so bleiben alle Farben eindeutig.
///
/// Der Edit ändert nur das Projekt und erzeugt keine Befehle für die Engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetTrackColorEdit {
    /// Die Spur, deren Farbe der Nutzer ändert.
    pub track: TrackId,
    /// Name der Spur zum Zeitpunkt der Änderung, nur für das Label.
    pub name: String,
    /// Farbe vor der Änderung.
    pub old: Rgb,
    /// Farbe nach der Änderung.
    pub new: Rgb,
    /// Die andere Spur, die `new` vorher trug, mit ihrer Farbe vor dem Tausch. `None`, wenn
    /// `new` frei war.
    pub swapped_with: Option<(TrackId, Rgb)>,
}

impl Edit for SetTrackColorEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        // Ohne die Spur ändert sich nichts, auch der Tausch Partner bleibt unberührt.
        if project.track(self.track).is_none() {
            return;
        }
        self.set(
            project,
            self.new,
            self.swapped_with.map(|(id, _)| (id, self.old)),
        );
    }

    fn revert_project(&self, project: &mut Project) {
        if project.track(self.track).is_none() {
            return;
        }
        self.set(project, self.old, self.swapped_with);
    }

    fn label(&self) -> String {
        SongMsg::UndoTrackColor {
            a0: &self.name.to_string(),
        }
        .text()
    }
}

impl SetTrackColorEdit {
    /// Setzt die Farbe der Spur und, falls angegeben, die der anderen Spur. Eine fehlende
    /// andere Spur bleibt unberührt.
    fn set(&self, project: &mut Project, color: Rgb, other: Option<(TrackId, Rgb)>) {
        if let Some(track) = project.track_mut(self.track) {
            track.color = color;
        }
        if let Some((id, other_color)) = other
            && let Some(track) = project.track_mut(id)
        {
            track.color = other_color;
        }
    }
}

/// Ersetzt das ganze Projekt durch ein anderes, etwa beim Laden des Demo Projekts. Zurücknehmen
/// stellt das vorherige Projekt wieder her.
///
/// Das passt zur gemeinsamen Historie, weil sie ein Stapel ist: Edits vor dem Ersetzen werden
/// erst zurückgenommen, wenn das alte Projekt wieder da ist, Edits danach schon vorher. Jeder
/// Edit sieht also immer das Projekt, für das er aufgezeichnet wurde.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplaceProjectEdit {
    /// Beschreibung für die Statusleiste, etwa "Demo Projekt laden".
    pub label: String,
    /// Das Projekt vor dem Ersetzen.
    pub old: Box<Project>,
    /// Das Projekt danach.
    pub new: Box<Project>,
}

impl Edit for ReplaceProjectEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        project.clone_from(&self.new);
    }

    fn revert_project(&self, project: &mut Project) {
        project.clone_from(&self.old);
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        crate::song::import::project_assets(&self.old, out);
        crate::song::import::project_assets(&self.new, out);
    }

    fn approx_bytes(&self) -> usize {
        let project = |p: &Project| std::mem::size_of::<Project>() + size::project_heap(p);
        std::mem::size_of_val(self) + self.label.len() + project(&self.old) + project(&self.new)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Zwei Edits als ein Schritt, der zweite nach dem ersten. Für Edits ohne Insert Effekte: die
/// Zugriffe auf Reglerwerte reicht er nicht durch.
#[derive(Debug)]
struct JoinedEdit {
    label: String,
    parts: [Box<dyn Edit>; 2],
}

impl Edit for JoinedEdit {
    fn apply(&self, out: &mut Commands) {
        self.parts.iter().for_each(|p| p.apply(out));
    }

    fn revert(&self, out: &mut Commands) {
        self.parts.iter().rev().for_each(|p| p.revert(out));
    }

    fn apply_project(&self, project: &mut Project) {
        self.parts.iter().for_each(|p| p.apply_project(project));
    }

    fn revert_project(&self, project: &mut Project) {
        self.parts
            .iter()
            .rev()
            .for_each(|p| p.revert_project(project));
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        self.parts.iter().for_each(|p| p.assets(out));
    }

    fn approx_bytes(&self) -> usize {
        self.parts.iter().map(|p| p.approx_bytes()).sum()
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Ein Schritt der Historie: der Edit und seine geschätzte Größe, einmal beim Aufzeichnen
/// gemessen, damit das Kappen nicht jedes Mal alle Projekte durchläuft.
struct Step {
    edit: Box<dyn Edit>,
    bytes: usize,
    /// Reglerwerte, die beim letzten Überqueren des Schritts mit ihrem Effekt verschwanden. In
    /// der Gegenrichtung kommen sie zurück.
    lost: Vec<InsertState>,
    /// Kennung eines offenen Schritts (siehe [`History::push_open`]), sonst 0.
    open: u64,
}

impl Step {
    fn new(edit: Box<dyn Edit>) -> Self {
        let bytes = edit.approx_bytes();
        Self {
            edit,
            bytes,
            lost: Vec::new(),
            open: 0,
        }
    }
}

impl Step {
    fn inserts(&mut self, redo: bool) -> InsertChanges {
        InsertChanges {
            order: self.edit.slot_order(redo),
            lost: std::mem::take(&mut self.lost),
            values: self.edit.insert_values(redo),
            outside: self.edit.outside(redo),
        }
    }
}

/// Zwei Stapel mit Edits: was sich rückgängig machen lässt und was sich wiederholen lässt.
pub struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    capacity: usize,
    byte_budget: usize,
    /// Summe der geschätzten Größen aller Schritte, Undo und Redo.
    bytes: usize,
    merge_window: Duration,
    last_push: Option<Instant>,
    /// Zahl der wegen der Obergrenze verworfenen Schritte.
    dropped: usize,
    /// Steigt bei jeder Änderung der Schritte, siehe [`History::revision`].
    revision: u64,
    /// Letzte vergebene Kennung eines offenen Schritts.
    opened: u64,
    /// Der Redo Stapel von vor dem jüngsten offenen Schritt, falls er wieder wegfällt.
    held: Option<(u64, Vec<Step>)>,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    /// Leere Historie mit [`DEFAULT_CAPACITY`] und [`DEFAULT_MERGE_WINDOW`].
    pub fn new() -> Self {
        Self::with_limits(DEFAULT_CAPACITY, DEFAULT_MERGE_WINDOW)
    }

    /// Leere Historie mit eigener Obergrenze und Zusammenfassungs Zeitspanne.
    pub fn with_limits(capacity: usize, merge_window: Duration) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            capacity,
            byte_budget: DEFAULT_BYTE_BUDGET,
            bytes: 0,
            merge_window,
            last_push: None,
            dropped: 0,
            revision: 0,
            opened: 0,
            held: None,
        }
    }

    /// Zeichnet einen Edit zum jetzigen Zeitpunkt auf.
    pub fn push(&mut self, edit: impl Edit + 'static) {
        self.push_at(edit, Instant::now());
    }

    /// Zeichnet einen Edit zum Zeitpunkt `now` auf, leert den Redo Stapel und fasst ihn
    /// wenn möglich mit dem letzten Edit zusammen.
    ///
    /// Die Zeitspanne läuft vom letzten Aufzeichnen an, nicht vom ersten. Wer das Tempo
    /// fortlaufend ändert, bekommt so einen einzigen Schritt. Nach einem Undo oder Redo
    /// fasst nichts mehr zusammen: der nächste Edit ist immer ein eigener Schritt.
    pub fn push_at(&mut self, edit: impl Edit + 'static, now: Instant) {
        self.revision += 1;
        self.held = None;
        self.clear_redo();
        let close = self
            .last_push
            .is_some_and(|last| now.saturating_duration_since(last) <= self.merge_window);
        self.last_push = Some(now);
        if close
            && let Some(last) = self.undo.back_mut()
            && last.edit.merge(&edit)
        {
            // Der zusammengefasste Edit kann größer geworden sein.
            let bytes = last.edit.approx_bytes();
            self.bytes = self.bytes - last.bytes + bytes;
            last.bytes = bytes;
            self.trim();
            return;
        }
        let step = Step::new(Box::new(edit));
        self.bytes += step.bytes;
        self.undo.push_back(step);
        self.trim();
    }

    fn clear_redo(&mut self) {
        self.bytes -= self.redo.iter().map(|s| s.bytes).sum::<usize>();
        self.redo.clear();
    }

    /// Zeichnet einen Schritt auf, der noch nicht fertig ist (eine laufende Aufnahme): nichts
    /// verschmilzt mit ihm, und unter der gelieferten Kennung lässt er sich später mit
    /// [`History::amend`] ergänzen oder mit [`History::cancel`] wieder entfernen. Was danach
    /// aufgezeichnet wird, liegt darüber und rechnet mit ihm.
    pub fn push_open(&mut self, edit: impl Edit + 'static) -> u64 {
        let held = std::mem::take(&mut self.redo);
        self.bytes -= held.iter().map(|s| s.bytes).sum::<usize>();
        self.push(edit);
        self.last_push = None;
        self.opened += 1;
        if let Some(step) = self.undo.back_mut() {
            step.open = self.opened;
        }
        self.held = Some((self.opened, held));
        self.opened
    }

    /// Ersetzt den offenen Schritt `open` durch `edit`, an seinem Platz. `false`, wenn er nicht
    /// (mehr) zum Zurücknehmen bereit liegt.
    pub fn amend(&mut self, open: u64, edit: impl Edit + 'static) -> bool {
        let Some(at) = self.undo.iter().position(|s| s.open == open) else {
            return false;
        };
        self.clear_redo();
        self.held = None;
        if let Some(step) = self.undo.get_mut(at) {
            self.bytes -= step.bytes;
            step.bytes = edit.approx_bytes();
            step.edit = Box::new(edit);
            self.bytes += step.bytes;
        }
        self.revision += 1;
        self.last_push = None;
        self.trim();
        true
    }

    /// Ob der offene Schritt `open` noch zum Zurücknehmen bereit liegt, sich also ergänzen lässt.
    pub fn can_amend(&self, open: u64) -> bool {
        self.undo.iter().any(|s| s.open == open)
    }

    /// Entfernt den offenen Schritt `open`, als hätte es ihn nie gegeben: war seither nichts, gilt
    /// auch wieder, was vorher zu wiederholen war.
    pub fn cancel(&mut self, open: u64) {
        let top = self.undo.back().is_some_and(|s| s.open == open) && self.redo.is_empty();
        if let Some(at) = self.undo.iter().position(|s| s.open == open) {
            if let Some(step) = self.undo.remove(at) {
                self.bytes -= step.bytes;
            }
        } else if let Some(at) = self.redo.iter().position(|s| s.open == open) {
            self.bytes -= self.redo.remove(at).bytes;
        } else {
            return;
        }
        if let Some((_, held)) = self.held.take_if(|(of, _)| *of == open && top) {
            self.bytes += held.iter().map(|s| s.bytes).sum::<usize>();
            self.redo = held;
        }
        self.revision += 1;
        self.last_push = None;
    }

    /// Ob der offene Schritt `open` direkt unter dem neuesten liegt, siehe
    /// [`History::join_last`].
    pub fn open_is_below_top(&self, open: u64) -> bool {
        let below = self.undo.len().checked_sub(2);
        below
            .and_then(|i| self.undo.get(i))
            .is_some_and(|s| s.open == open)
    }

    /// Fasst die zwei neuesten Schritte zu einem mit dem Namen `label` zusammen, etwa die MIDI
    /// und die Audio Clips einer Aufnahme (ADR 0081). Mit weniger als zwei Schritten geschieht
    /// nichts.
    pub fn join_last(&mut self, label: &str) {
        if self.undo.len() < 2 {
            return;
        }
        let (Some(second), Some(first)) = (self.undo.pop_back(), self.undo.pop_back()) else {
            return;
        };
        self.bytes -= first.bytes + second.bytes;
        let mut lost = first.lost;
        lost.extend(second.lost);
        let mut step = Step::new(Box::new(JoinedEdit {
            label: label.to_owned(),
            parts: [first.edit, second.edit],
        }));
        step.lost = lost;
        self.bytes += step.bytes;
        self.undo.push_back(step);
        // Nichts Späteres verschmilzt mit dem zusammengefassten Schritt.
        self.last_push = None;
        self.revision += 1;
    }

    /// Lässt die ältesten Schritte fallen, solange es mehr als `capacity` sind oder ihre
    /// geschätzte Größe über dem Budget liegt. Der neueste Schritt bleibt immer, auch wenn er
    /// allein über dem Budget liegt: Er ist schon im Speicher, und ohne ihn ließe sich die letzte
    /// Änderung nicht zurücknehmen. Fallende Schritte geben ihre Dateien frei, siehe
    /// [`History::referenced_assets`].
    fn trim(&mut self) {
        while self.undo.len() > self.capacity
            || (self.undo.len() > 1 && self.bytes > self.byte_budget)
        {
            let Some(step) = self.undo.pop_front() else {
                break;
            };
            self.bytes -= step.bytes;
            self.dropped += 1;
        }
    }

    /// Nimmt den letzten Edit zurück und liefert seine Befehle, `None` bei leerem Stapel.
    ///
    /// Für Aufrufer ohne Projekt: Änderungen eines Edits am Projekt (siehe
    /// [`Edit::revert_project`]) gehen dabei verloren. Wer Projekt Edits aufzeichnet, nimmt
    /// [`History::undo_in`].
    pub fn undo(&mut self) -> Option<Commands> {
        self.undo_in(&mut Project::default())
    }

    /// Wendet den zuletzt zurückgenommenen Edit erneut an, `None` bei leerem Stapel. Wie
    /// [`History::undo`] ohne Projekt, siehe [`History::redo_in`].
    pub fn redo(&mut self) -> Option<Commands> {
        self.redo_in(&mut Project::default())
    }

    /// Wie [`History::undo`], nimmt aber auch die Änderung am Projekt zurück.
    pub fn undo_in(&mut self, project: &mut Project) -> Option<Commands> {
        let step = self.undo.pop_back()?;
        let mut out = Commands::new();
        step.edit.revert(&mut out);
        step.edit.revert_project(project);
        reseat(project);
        self.redo.push(step);
        self.revision += 1;
        self.last_push = None;
        Some(out)
    }

    /// Wie [`History::redo`], wendet aber auch die Änderung am Projekt erneut an.
    pub fn redo_in(&mut self, project: &mut Project) -> Option<Commands> {
        let step = self.redo.pop()?;
        let mut out = Commands::new();
        step.edit.apply(&mut out);
        step.edit.apply_project(project);
        reseat(project);
        self.undo.push_back(step);
        self.revision += 1;
        self.last_push = None;
        Some(out)
    }

    /// Was das nächste Undo an den Insert Effekten nachzieht. Vor dem Undo aufzurufen, die
    /// verlorenen Werte gibt es nur einmal.
    pub fn undo_inserts(&mut self) -> InsertChanges {
        let step = self.undo.back_mut();
        step.map_or_else(InsertChanges::default, |s| s.inserts(false))
    }

    /// Wie [`History::undo_inserts`] für das nächste Redo.
    pub fn redo_inserts(&mut self) -> InsertChanges {
        let step = self.redo.last_mut();
        step.map_or_else(InsertChanges::default, |s| s.inserts(true))
    }

    /// Reglerwerte, deren Effekt mit dem letzten Schritt verschwand. Sein Undo liefert sie wieder.
    pub fn keep_for_undo(&mut self, lost: Vec<InsertState>) {
        if let Some(step) = self.undo.back_mut() {
            step.lost.extend(lost);
        }
    }

    /// Reglerwerte, deren Effekt mit dem letzten Undo verschwand. Das Redo liefert sie wieder.
    pub fn keep_for_redo(&mut self, lost: Vec<InsertState>) {
        if let Some(step) = self.redo.last_mut() {
            step.lost.extend(lost);
        }
    }

    /// Ob es etwas rückgängig zu machen gibt.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Ob es etwas zu wiederholen gibt.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Beschreibung des Edits, den [`History::undo`] als Nächstes zurücknimmt.
    pub fn undo_label(&self) -> Option<String> {
        self.undo.back().map(|step| step.edit.label())
    }

    /// Beschreibung des Edits, den [`History::redo`] als Nächstes anwendet.
    pub fn redo_label(&self) -> Option<String> {
        self.redo.last().map(|step| step.edit.label())
    }

    /// Zahl der Schritte, die sich zurücknehmen lassen.
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Zahl der Schritte, die sich wiederholen lassen.
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Setzt das Speicherbudget für die Schritte in Bytes, siehe [`DEFAULT_BYTE_BUDGET`]. Gilt
    /// ab dem nächsten Aufzeichnen.
    #[must_use]
    pub fn with_byte_budget(mut self, bytes: usize) -> Self {
        self.byte_budget = bytes;
        self
    }

    /// Geschätzte Größe aller Schritte in Bytes, Undo und Redo zusammen.
    pub fn approx_bytes(&self) -> usize {
        self.bytes
    }

    /// Zähler, der bei jeder Änderung der Schritte steigt: Aufzeichnen (auch wenn der Edit mit dem
    /// letzten zusammengefasst wird), Undo, Redo, Kappen und Leeren. Abfragen und ein Undo oder
    /// Redo ohne Schritt ändern ihn nicht. Wer die Verlaufsliste zwischenspeichert, baut sie nur
    /// bei einem neuen Stand neu (Issue #306).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Alle Audio Dateien, die ein Undo oder Redo noch braucht (siehe [`Edit::assets`]).
    pub fn referenced_assets(&self) -> BTreeSet<AssetId> {
        let mut out = BTreeSet::new();
        let held = self.held.iter().flat_map(|(_, steps)| steps);
        for step in self.undo.iter().chain(&self.redo).chain(held) {
            step.edit.assets(&mut out);
        }
        out
    }

    /// Die Verlaufsliste: Ausgangszustand, Undo Schritte, dann Redo Schritte.
    pub fn list(&self) -> HistoryList {
        let labels = std::iter::once(INITIAL_LABEL.t().to_string())
            .chain(self.undo.iter().map(|step| step.edit.label()))
            // Der Redo Stapel hat den nächsten Schritt oben, die Liste braucht ihn zuerst.
            .chain(self.redo.iter().rev().map(|step| step.edit.label()))
            .collect();
        HistoryList {
            labels,
            current: self.undo.len(),
            truncated: self.dropped > 0,
        }
    }

    /// Schritte, die von der jetzigen Position zum Zustand `index` der Verlaufsliste führen.
    /// `index` wird auf die Liste begrenzt, `None` wenn man schon dort ist.
    pub fn jump_steps(&self, index: usize) -> Option<HistoryJump> {
        let current = self.undo.len();
        let target = index.min(current + self.redo.len());
        match target.cmp(&current) {
            std::cmp::Ordering::Less => Some(HistoryJump::Undo(current - target)),
            std::cmp::Ordering::Greater => Some(HistoryJump::Redo(target - current)),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// Verwirft beide Stapel.
    pub fn clear(&mut self) {
        if !self.undo.is_empty() || !self.redo.is_empty() || self.dropped > 0 {
            self.revision += 1;
        }
        self.undo.clear();
        self.redo.clear();
        self.held = None;
        self.bytes = 0;
        self.last_push = None;
        self.dropped = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step_grid::{StepGridState, TrackRow};
    use rustdaw_model::Track;

    fn toggle_cmd(track: u32, step: u16) -> Command {
        Command::ToggleStep {
            track: TrackId(track),
            step,
        }
    }

    fn toggle(track: u32, step: u16) -> ToggleStepEdit {
        ToggleStepEdit {
            track: TrackId(track),
            step,
        }
    }

    fn tempo(from: f32, to: f32) -> SetTempoEdit {
        SetTempoEdit { from, to }
    }

    fn set_tempo(bpm: f32) -> Command {
        Command::SetTempo { bpm }
    }

    fn applied(edit: &dyn Edit) -> Commands {
        let mut out = Vec::new();
        edit.apply(&mut out);
        out
    }

    fn reverted(edit: &dyn Edit) -> Commands {
        let mut out = Vec::new();
        edit.revert(&mut out);
        out
    }

    /// Eine Historie mit der Standard Zeitspanne und ein Zeitpunkt, von dem aus gerechnet wird.
    fn history() -> (History, Instant) {
        (History::new(), Instant::now())
    }

    fn ms(base: Instant, millis: u64) -> Instant {
        base + Duration::from_millis(millis)
    }

    #[test]
    fn toggle_edit_applies_and_reverts_with_the_same_command() {
        let e = toggle(3, 5);
        assert_eq!(applied(&e), vec![toggle_cmd(3, 5)]);
        assert_eq!(reverted(&e), vec![toggle_cmd(3, 5)]);
    }

    #[test]
    fn tempo_edit_applies_to_and_reverts_to_from() {
        let e = tempo(120.0, 125.0);
        assert_eq!(applied(&e), vec![set_tempo(125.0)]);
        assert_eq!(reverted(&e), vec![set_tempo(120.0)]);
    }

    #[test]
    fn edits_apply_and_revert_append_to_the_buffer() {
        let mut out = vec![Command::Play];
        toggle(1, 2).apply(&mut out);
        tempo(100.0, 110.0).revert(&mut out);
        assert_eq!(out, vec![Command::Play, toggle_cmd(1, 2), set_tempo(100.0)]);
    }

    #[test]
    fn labels_are_german_and_name_the_change() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        assert_eq!(toggle(3, 0).label(), "Step 1 auf Spur 3 umschalten");
        assert_eq!(toggle(0, 15).label(), "Step 16 auf Spur 0 umschalten");
        assert_eq!(tempo(120.0, 125.0).label(), "Tempo auf 125 BPM");
        assert_eq!(tempo(120.0, 125.5).label(), "Tempo auf 125,5 BPM");
    }

    #[test]
    fn new_history_is_empty() {
        let h = History::new();
        assert!(!h.can_undo());
        assert!(!h.can_redo());
        assert_eq!(h.undo_label(), None);
        assert_eq!(h.redo_label(), None);
        assert_eq!(h.undo_len(), 0);
        assert_eq!(h.redo_len(), 0);
    }

    #[test]
    fn undo_and_redo_on_empty_stacks_are_none() {
        let mut h = History::new();
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo(), None);
    }

    #[test]
    fn push_enables_undo_and_names_the_edit() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let (mut h, t0) = history();
        h.push_at(toggle(1, 4), t0);
        assert!(h.can_undo());
        assert!(!h.can_redo());
        assert_eq!(
            h.undo_label().as_deref(),
            Some("Step 5 auf Spur 1 umschalten")
        );
        assert_eq!(h.redo_label(), None);
    }

    #[test]
    fn undo_runs_newest_first_and_redo_oldest_first() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let (mut h, t0) = history();
        h.push_at(toggle(0, 1), ms(t0, 0));
        h.push_at(toggle(0, 2), ms(t0, 1000));
        h.push_at(toggle(0, 3), ms(t0, 2000));

        assert_eq!(h.undo(), Some(vec![toggle_cmd(0, 3)]));
        assert_eq!(h.undo(), Some(vec![toggle_cmd(0, 2)]));
        assert_eq!(
            h.redo_label().as_deref(),
            Some("Step 3 auf Spur 0 umschalten")
        );
        assert_eq!(h.redo(), Some(vec![toggle_cmd(0, 2)]));
        assert_eq!(h.undo(), Some(vec![toggle_cmd(0, 2)]));
        assert_eq!(h.undo(), Some(vec![toggle_cmd(0, 1)]));
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo(), Some(vec![toggle_cmd(0, 1)]));
        assert_eq!(h.redo(), Some(vec![toggle_cmd(0, 2)]));
        assert_eq!(h.redo(), Some(vec![toggle_cmd(0, 3)]));
        assert_eq!(h.redo(), None);
    }

    #[test]
    fn undo_moves_the_edit_to_redo_and_back() {
        let (mut h, t0) = history();
        h.push_at(toggle(0, 1), t0);
        assert_eq!((h.undo_len(), h.redo_len()), (1, 0));
        h.undo();
        assert_eq!((h.undo_len(), h.redo_len()), (0, 1));
        assert!(!h.can_undo() && h.can_redo());
        h.redo();
        assert_eq!((h.undo_len(), h.redo_len()), (1, 0));
    }

    #[test]
    fn push_clears_the_redo_stack() {
        let (mut h, t0) = history();
        h.push_at(toggle(0, 1), ms(t0, 0));
        h.push_at(toggle(0, 2), ms(t0, 1000));
        h.undo();
        assert!(h.can_redo());
        h.push_at(toggle(0, 9), ms(t0, 2000));
        assert!(!h.can_redo());
        assert_eq!(h.redo(), None);
        assert_eq!(h.undo(), Some(vec![toggle_cmd(0, 9)]));
        assert_eq!(h.undo(), Some(vec![toggle_cmd(0, 1)]));
    }

    #[test]
    fn capacity_drops_the_oldest_edit() {
        let t0 = Instant::now();
        let mut h = History::with_limits(3, DEFAULT_MERGE_WINDOW);
        for step in 0..5 {
            h.push_at(toggle(0, step), ms(t0, u64::from(step) * 1000));
        }
        assert_eq!(h.undo_len(), 3);
        assert_eq!(h.undo(), Some(vec![toggle_cmd(0, 4)]));
        assert_eq!(h.undo(), Some(vec![toggle_cmd(0, 3)]));
        assert_eq!(h.undo(), Some(vec![toggle_cmd(0, 2)]));
        assert_eq!(h.undo(), None);
    }

    #[test]
    fn default_capacity_is_500() {
        let t0 = Instant::now();
        let mut h = History::new();
        for i in 0..600_u64 {
            h.push_at(toggle(0, 0), ms(t0, i * 1000));
        }
        assert_eq!(h.undo_len(), DEFAULT_CAPACITY);
        assert_eq!(DEFAULT_CAPACITY, 500);
    }

    #[test]
    fn tempo_edits_inside_the_window_become_one_step() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let (mut h, t0) = history();
        h.push_at(tempo(120.0, 121.0), ms(t0, 0));
        h.push_at(tempo(121.0, 122.0), ms(t0, 200));
        h.push_at(tempo(122.0, 123.0), ms(t0, 400));
        assert_eq!(h.undo_len(), 1);
        assert_eq!(h.undo_label().as_deref(), Some("Tempo auf 123 BPM"));
        assert_eq!(h.undo(), Some(vec![set_tempo(120.0)]));
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo(), Some(vec![set_tempo(123.0)]));
    }

    #[test]
    fn tempo_edits_outside_the_window_stay_two_steps() {
        let (mut h, t0) = history();
        h.push_at(tempo(120.0, 121.0), ms(t0, 0));
        h.push_at(tempo(121.0, 122.0), ms(t0, 501));
        assert_eq!(h.undo_len(), 2);
        assert_eq!(h.undo(), Some(vec![set_tempo(121.0)]));
        assert_eq!(h.undo(), Some(vec![set_tempo(120.0)]));
    }

    #[test]
    fn window_runs_from_the_last_push_not_the_first() {
        let (mut h, t0) = history();
        h.push_at(tempo(120.0, 121.0), ms(t0, 0));
        h.push_at(tempo(121.0, 122.0), ms(t0, 400));
        h.push_at(tempo(122.0, 123.0), ms(t0, 800));
        assert_eq!(h.undo_len(), 1);
    }

    #[test]
    fn window_is_inclusive_at_its_edge() {
        let (mut h, t0) = history();
        h.push_at(tempo(120.0, 121.0), ms(t0, 0));
        h.push_at(tempo(121.0, 122.0), ms(t0, 500));
        assert_eq!(h.undo_len(), 1);
    }

    #[test]
    fn tempo_edits_that_do_not_continue_each_other_stay_apart() {
        let (mut h, t0) = history();
        h.push_at(tempo(120.0, 121.0), ms(t0, 0));
        h.push_at(tempo(150.0, 151.0), ms(t0, 100));
        assert_eq!(h.undo_len(), 2);
    }

    #[test]
    fn different_kinds_and_toggles_never_merge() {
        let (mut h, t0) = history();
        h.push_at(toggle(0, 1), ms(t0, 0));
        h.push_at(toggle(0, 1), ms(t0, 10));
        h.push_at(tempo(120.0, 121.0), ms(t0, 20));
        h.push_at(toggle(0, 1), ms(t0, 30));
        h.push_at(tempo(121.0, 122.0), ms(t0, 40));
        assert_eq!(h.undo_len(), 5);
    }

    #[test]
    fn a_push_after_undo_does_not_merge_into_older_edits() {
        let (mut h, t0) = history();
        h.push_at(tempo(120.0, 121.0), ms(t0, 0));
        h.push_at(tempo(121.0, 130.0), ms(t0, 1000));
        h.undo();
        h.push_at(tempo(121.0, 125.0), ms(t0, 1010));
        assert_eq!(h.undo_len(), 2);
        assert_eq!(h.undo(), Some(vec![set_tempo(121.0)]));
        assert_eq!(h.undo(), Some(vec![set_tempo(120.0)]));
    }

    #[test]
    fn clear_empties_both_stacks() {
        let (mut h, t0) = history();
        h.push_at(toggle(0, 1), ms(t0, 0));
        h.push_at(toggle(0, 2), ms(t0, 1000));
        h.undo();
        h.clear();
        assert!(!h.can_undo());
        assert!(!h.can_redo());
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo(), None);
    }

    #[test]
    fn zero_capacity_keeps_nothing() {
        let mut h = History::with_limits(0, DEFAULT_MERGE_WINDOW);
        h.push_at(toggle(0, 1), Instant::now());
        assert!(!h.can_undo());
    }

    fn grid() -> StepGridState {
        StepGridState::new(vec![
            TrackRow {
                id: TrackId(7),
                name: "kick".into(),
                steps: vec![false; 16],
            },
            TrackRow {
                id: TrackId(9),
                name: "snare".into(),
                steps: (0..16).map(|i| i % 4 == 0).collect(),
            },
        ])
    }

    /// Der Rundlauf einer Sitzung: mehrere gemischte Edits, alles zurück, alles wieder vor.
    #[test]
    fn round_trip_restores_and_replays_the_grid_state() {
        let t0 = Instant::now();
        let mut h = History::new();
        let mut g = grid();
        let start = g.clone();

        // Klickt einen Step und zeichnet ihn auf, wie es die Shell tut.
        let click = |g: &mut StepGridState, h: &mut History, row: usize, ix: usize, at: u64| {
            let Some(Command::ToggleStep { track, step }) = g.toggle(row, ix) else {
                panic!("step must exist");
            };
            h.push_at(ToggleStepEdit { track, step }, ms(t0, at));
        };

        click(&mut g, &mut h, 0, 3, 1000);
        click(&mut g, &mut h, 1, 4, 2000);
        click(&mut g, &mut h, 0, 3, 3000);
        click(&mut g, &mut h, 1, 0, 4000);
        h.push_at(tempo(120.0, 130.0), ms(t0, 10_000));
        h.push_at(tempo(130.0, 90.0), ms(t0, 20_000));
        click(&mut g, &mut h, 0, 15, 30_000);
        let end = g.clone();
        assert_ne!(start, end);
        assert_eq!(h.undo_len(), 7);

        // Alles zurück: das Grid kehrt zurück, das Tempo geht auf den Ausgangswert.
        let mut last_tempo = None;
        while let Some(cmds) = h.undo() {
            for cmd in &cmds {
                g.apply_command(cmd);
                if let Command::SetTempo { bpm } = *cmd {
                    last_tempo = Some(bpm);
                }
            }
        }
        assert_eq!(g, start);
        assert_eq!(last_tempo, Some(120.0));

        // Alles wieder vor.
        while let Some(cmds) = h.redo() {
            for cmd in &cmds {
                g.apply_command(cmd);
                if let Command::SetTempo { bpm } = *cmd {
                    last_tempo = Some(bpm);
                }
            }
        }
        assert_eq!(g, end);
        assert_eq!(last_tempo, Some(90.0));
    }

    fn project_with_track() -> Project {
        let mut project = Project::new("Test");
        let id = project.next_track_id();
        project
            .tracks
            .push(Track::new(id, "Drums", Rgb(1, 2, 3), TrackKind::Audio));
        project
    }

    fn flag(flag: TrackFlag, value: bool) -> TrackFlagEdit {
        TrackFlagEdit {
            track: TrackId(0),
            name: "Drums".to_string(),
            flag,
            value,
        }
    }

    fn state(project: &Project, flag: TrackFlag) -> Option<bool> {
        project.track(TrackId(0)).map(|t| match flag {
            TrackFlag::Mute => t.mute,
            TrackFlag::Solo => t.solo,
            TrackFlag::RecArm => t.rec_arm,
        })
    }

    #[test]
    fn flag_edit_sets_the_value_and_reverts_to_the_opposite() {
        for f in [TrackFlag::Mute, TrackFlag::Solo, TrackFlag::RecArm] {
            let mut project = project_with_track();
            let edit = flag(f, true);
            edit.apply_project(&mut project);
            assert_eq!(state(&project, f), Some(true), "{f:?}");
            edit.revert_project(&mut project);
            assert_eq!(state(&project, f), Some(false), "{f:?}");
        }
    }

    #[test]
    fn flag_edit_touches_only_its_own_flag() {
        let mut project = project_with_track();
        flag(TrackFlag::Solo, true).apply_project(&mut project);
        assert_eq!(state(&project, TrackFlag::Solo), Some(true));
        assert_eq!(state(&project, TrackFlag::Mute), Some(false));
        assert_eq!(state(&project, TrackFlag::RecArm), Some(false));
    }

    #[test]
    fn flag_edit_creates_no_engine_commands() {
        let edit = flag(TrackFlag::Mute, true);
        assert!(applied(&edit).is_empty());
        assert!(reverted(&edit).is_empty());
    }

    #[test]
    fn flag_edit_on_a_missing_track_changes_nothing() {
        let mut project = project_with_track();
        let before = project.clone();
        let mut edit = flag(TrackFlag::Mute, true);
        edit.track = TrackId(99);
        edit.apply_project(&mut project);
        edit.revert_project(&mut project);
        assert_eq!(project, before);
    }

    #[test]
    fn flag_edit_labels_are_german_and_name_the_track() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        assert_eq!(flag(TrackFlag::Mute, true).label(), "Drums stummschalten");
        assert_eq!(
            flag(TrackFlag::Mute, false).label(),
            "Drums nicht mehr stumm"
        );
        assert_eq!(flag(TrackFlag::Solo, true).label(), "Drums solo schalten");
        assert_eq!(
            flag(TrackFlag::Solo, false).label(),
            "Drums nicht mehr solo"
        );
        assert_eq!(
            flag(TrackFlag::RecArm, true).label(),
            "Drums aufnahmebereit"
        );
        assert_eq!(
            flag(TrackFlag::RecArm, false).label(),
            "Drums nicht mehr aufnahmebereit"
        );
    }

    #[test]
    fn undo_in_and_redo_in_move_the_project_back_and_forth() {
        let (mut h, now) = history();
        let mut project = project_with_track();
        let edit = flag(TrackFlag::Mute, true);
        edit.apply_project(&mut project);
        h.push_at(edit, now);
        assert_eq!(h.undo_in(&mut project), Some(Vec::new()));
        assert_eq!(state(&project, TrackFlag::Mute), Some(false));
        assert!(h.can_redo());
        assert_eq!(h.redo_in(&mut project), Some(Vec::new()));
        assert_eq!(state(&project, TrackFlag::Mute), Some(true));
        assert!(h.can_undo());
    }

    #[test]
    fn project_and_engine_edits_share_one_history_in_order() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let (mut h, now) = history();
        let mut project = project_with_track();
        h.push_at(toggle(0, 3), now);
        let edit = flag(TrackFlag::RecArm, true);
        edit.apply_project(&mut project);
        h.push_at(edit, ms(now, 10));
        assert_eq!(h.undo_label().as_deref(), Some("Drums aufnahmebereit"));
        assert_eq!(h.undo_in(&mut project), Some(Vec::new()));
        assert_eq!(state(&project, TrackFlag::RecArm), Some(false));
        assert_eq!(h.undo_in(&mut project), Some(vec![toggle_cmd(0, 3)]));
        assert_eq!(h.undo_in(&mut project), None);
        assert_eq!(h.redo_in(&mut project), Some(vec![toggle_cmd(0, 3)]));
        assert_eq!(h.redo_in(&mut project), Some(Vec::new()));
        assert_eq!(state(&project, TrackFlag::RecArm), Some(true));
    }

    #[test]
    fn undo_in_and_redo_in_on_empty_stacks_are_none() {
        let mut h = History::new();
        let mut project = project_with_track();
        assert_eq!(h.undo_in(&mut project), None);
        assert_eq!(h.redo_in(&mut project), None);
    }

    #[test]
    fn flag_edits_never_merge() {
        let (mut h, now) = history();
        h.push_at(flag(TrackFlag::Mute, true), now);
        h.push_at(flag(TrackFlag::Mute, false), ms(now, 10));
        assert_eq!(h.undo_len(), 2);
    }

    fn bus_edit(id: u32, name: &str) -> AddTrackEdit {
        AddTrackEdit {
            track: Track::new(TrackId(id), name, Rgb(9, 9, 9), TrackKind::Bus),
        }
    }

    #[test]
    fn add_track_edit_appends_and_reverts_exactly_its_id() {
        let mut project = project_with_track();
        let before = project.clone();
        let a = bus_edit(5, "Send A");
        let b = bus_edit(6, "Send A");
        a.apply_project(&mut project);
        b.apply_project(&mut project);
        let ids: Vec<u32> = project.tracks.iter().map(|t| t.id.0).collect();
        assert_eq!(ids, [0, 5, 6]);
        // Gleicher Name, andere Kennung: nur die eigene Spur geht.
        a.revert_project(&mut project);
        let ids: Vec<u32> = project.tracks.iter().map(|t| t.id.0).collect();
        assert_eq!(ids, [0, 6]);
        b.revert_project(&mut project);
        assert_eq!(project, before);
    }

    fn normal_edit(id: u32, name: &str, kind: TrackKind) -> AddTrackEdit {
        AddTrackEdit {
            track: Track::new(TrackId(id), name, Rgb(9, 9, 9), kind),
        }
    }

    fn ids(project: &Project) -> Vec<u32> {
        project.tracks.iter().map(|t| t.id.0).collect()
    }

    #[test]
    fn a_normal_track_goes_behind_the_last_normal_track() {
        let mut project = project_with_track();
        bus_edit(5, "Send A").apply_project(&mut project);
        bus_edit(6, "Send B").apply_project(&mut project);
        let audio = normal_edit(7, "Spur 1", TrackKind::Audio);
        audio.apply_project(&mut project);
        assert_eq!(ids(&project), [0, 7, 5, 6]);
        let midi = normal_edit(8, "MIDI 1", TrackKind::Midi);
        midi.apply_project(&mut project);
        assert_eq!(ids(&project), [0, 7, 8, 5, 6]);
        // Zurücknehmen und Wiederholen stellen genau dieselbe Reihenfolge her.
        midi.revert_project(&mut project);
        assert_eq!(ids(&project), [0, 7, 5, 6]);
        midi.apply_project(&mut project);
        assert_eq!(ids(&project), [0, 7, 8, 5, 6]);
    }

    #[test]
    fn a_normal_track_in_a_project_with_only_buses_goes_first() {
        let mut project = Project::new("t");
        bus_edit(1, "Send A").apply_project(&mut project);
        normal_edit(2, "Spur 1", TrackKind::Audio).apply_project(&mut project);
        assert_eq!(ids(&project), [2, 1]);
    }

    #[test]
    fn a_bus_track_still_goes_to_the_end() {
        let mut project = project_with_track();
        normal_edit(7, "Spur 1", TrackKind::Audio).apply_project(&mut project);
        bus_edit(5, "Send A").apply_project(&mut project);
        normal_edit(8, "Spur 2", TrackKind::Audio).apply_project(&mut project);
        bus_edit(6, "Send B").apply_project(&mut project);
        assert_eq!(ids(&project), [0, 7, 8, 5, 6]);
    }

    #[test]
    fn add_track_edit_does_not_duplicate_and_ignores_missing_tracks() {
        let mut project = project_with_track();
        let edit = bus_edit(5, "Send A");
        edit.apply_project(&mut project);
        edit.apply_project(&mut project);
        assert_eq!(project.tracks.len(), 2);
        let before = project.clone();
        bus_edit(77, "Send Z").revert_project(&mut project);
        assert_eq!(project, before);
    }

    #[test]
    fn add_track_edit_label_names_the_track_and_makes_no_engine_commands() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let edit = bus_edit(5, "Send B");
        assert_eq!(edit.label(), "Spur Send B anlegen");
        assert!(applied(&edit).is_empty());
        assert!(reverted(&edit).is_empty());
    }

    #[test]
    fn add_track_edit_undoes_and_redoes_through_the_history() {
        let (mut h, now) = history();
        let mut project = project_with_track();
        let edit = bus_edit(5, "Send A");
        edit.apply_project(&mut project);
        h.push_at(edit, now);
        assert_eq!(h.undo_in(&mut project), Some(Vec::new()));
        assert_eq!(project.tracks.len(), 1);
        assert_eq!(h.redo_in(&mut project), Some(Vec::new()));
        assert_eq!(project.tracks.len(), 2);
        assert_eq!(project.tracks[1].id, TrackId(5));
    }

    fn recolor(track: u32, old: Rgb, new: Rgb, swap: Option<(u32, Rgb)>) -> SetTrackColorEdit {
        SetTrackColorEdit {
            track: TrackId(track),
            name: "Drums".into(),
            old,
            new,
            swapped_with: swap.map(|(id, c)| (TrackId(id), c)),
        }
    }

    /// Zwei Spuren mit den Farben A (Spur 0) und B (Spur 1).
    fn two_coloured_tracks() -> Project {
        let mut project = project_with_track();
        project.tracks[0].color = Rgb(10, 10, 10);
        let id = project.next_track_id();
        project
            .tracks
            .push(Track::new(id, "Bass", Rgb(20, 20, 20), TrackKind::Audio));
        project
    }

    fn colours(project: &Project) -> Vec<Rgb> {
        project.tracks.iter().map(|t| t.color).collect()
    }

    #[test]
    fn colour_edit_without_a_swap_sets_and_restores_one_colour() {
        let mut project = two_coloured_tracks();
        let before = project.clone();
        let edit = recolor(0, Rgb(10, 10, 10), Rgb(99, 1, 2), None);
        edit.apply_project(&mut project);
        assert_eq!(colours(&project), [Rgb(99, 1, 2), Rgb(20, 20, 20)]);
        edit.revert_project(&mut project);
        assert_eq!(project, before);
    }

    #[test]
    fn colour_edit_with_a_swap_gives_the_other_track_the_old_colour() {
        let mut project = two_coloured_tracks();
        let before = project.clone();
        let edit = recolor(
            0,
            Rgb(10, 10, 10),
            Rgb(20, 20, 20),
            Some((1, Rgb(20, 20, 20))),
        );
        edit.apply_project(&mut project);
        assert_eq!(colours(&project), [Rgb(20, 20, 20), Rgb(10, 10, 10)]);
        edit.revert_project(&mut project);
        assert_eq!(project, before);
        // Wiederholen ist wieder derselbe Tausch.
        edit.apply_project(&mut project);
        assert_eq!(colours(&project), [Rgb(20, 20, 20), Rgb(10, 10, 10)]);
    }

    #[test]
    fn colour_edit_for_a_missing_track_changes_nothing() {
        let mut project = two_coloured_tracks();
        let before = project.clone();
        let edit = recolor(
            77,
            Rgb(1, 1, 1),
            Rgb(20, 20, 20),
            Some((1, Rgb(20, 20, 20))),
        );
        edit.apply_project(&mut project);
        assert_eq!(project, before);
        edit.revert_project(&mut project);
        assert_eq!(project, before);
    }

    #[test]
    fn colour_edit_survives_a_missing_swap_partner() {
        let mut project = two_coloured_tracks();
        let edit = recolor(0, Rgb(10, 10, 10), Rgb(5, 5, 5), Some((88, Rgb(5, 5, 5))));
        edit.apply_project(&mut project);
        assert_eq!(colours(&project), [Rgb(5, 5, 5), Rgb(20, 20, 20)]);
        edit.revert_project(&mut project);
        assert_eq!(colours(&project), [Rgb(10, 10, 10), Rgb(20, 20, 20)]);
    }

    #[test]
    fn colour_edit_label_names_the_track_and_makes_no_engine_commands() {
        let _lang = crate::i18n::scoped(crate::i18n::Lang::De);
        let edit = recolor(0, Rgb(1, 1, 1), Rgb(2, 2, 2), None);
        assert_eq!(edit.label(), "Farbe von Drums ändern");
        assert!(applied(&edit).is_empty());
        assert!(reverted(&edit).is_empty());
    }

    #[test]
    fn colour_edit_undoes_and_redoes_through_the_history_and_never_merges() {
        let (mut h, now) = history();
        let mut project = two_coloured_tracks();
        let before = project.clone();
        for (i, edit) in [
            recolor(
                0,
                Rgb(10, 10, 10),
                Rgb(20, 20, 20),
                Some((1, Rgb(20, 20, 20))),
            ),
            recolor(0, Rgb(20, 20, 20), Rgb(30, 30, 30), None),
        ]
        .into_iter()
        .enumerate()
        {
            edit.apply_project(&mut project);
            h.push_at(edit, ms(now, i as u64));
        }
        assert_eq!(h.undo_len(), 2);
        assert_eq!(colours(&project), [Rgb(30, 30, 30), Rgb(10, 10, 10)]);
        assert_eq!(h.undo_in(&mut project), Some(Vec::new()));
        assert_eq!(colours(&project), [Rgb(20, 20, 20), Rgb(10, 10, 10)]);
        assert_eq!(h.undo_in(&mut project), Some(Vec::new()));
        assert_eq!(project, before);
        assert_eq!(h.redo_in(&mut project), Some(Vec::new()));
        assert_eq!(h.redo_in(&mut project), Some(Vec::new()));
        assert_eq!(colours(&project), [Rgb(30, 30, 30), Rgb(10, 10, 10)]);
    }

    #[test]
    fn replace_project_swaps_the_whole_project_and_back() {
        let mut project = two_coloured_tracks();
        let old = project.clone();
        let new = Project::new("Anderes");
        let edit = ReplaceProjectEdit {
            label: "Demo Projekt laden".into(),
            old: Box::new(old.clone()),
            new: Box::new(new.clone()),
        };
        edit.apply_project(&mut project);
        assert_eq!(project, new);
        edit.revert_project(&mut project);
        assert_eq!(project, old);
        assert_eq!(edit.label(), "Demo Projekt laden");
        assert!(applied(&edit).is_empty());
        assert!(reverted(&edit).is_empty());
    }

    #[test]
    fn replace_project_sits_in_the_shared_history_between_other_edits() {
        let (mut h, now) = history();
        let mut project = two_coloured_tracks();
        let start = project.clone();
        // Ein Edit vor dem Ersetzen, einer danach (auf dem neuen Projekt, mit gleicher Kennung).
        let before = flag(TrackFlag::Mute, true);
        before.apply_project(&mut project);
        let old = project.clone();
        h.push_at(before, now);
        let mut new = Project::new("Neu");
        new.tracks.push(project.tracks[0].clone());
        let replace = ReplaceProjectEdit {
            label: "Ersetzen".into(),
            old: Box::new(old.clone()),
            new: Box::new(new.clone()),
        };
        replace.apply_project(&mut project);
        h.push_at(replace, ms(now, 10));
        let after = flag(TrackFlag::Solo, true);
        after.apply_project(&mut project);
        h.push_at(after, ms(now, 20));
        assert_eq!(h.undo_in(&mut project), Some(Vec::new()));
        assert_eq!(project, new);
        assert_eq!(h.undo_in(&mut project), Some(Vec::new()));
        assert_eq!(project, old);
        assert_eq!(h.undo_in(&mut project), Some(Vec::new()));
        assert_eq!(project, start);
        for _ in 0..3 {
            assert_eq!(h.redo_in(&mut project), Some(Vec::new()));
        }
        assert!(project.tracks[0].solo && project.name == "Neu");
    }

    /// Eine Historie mit Toggle Edits auf den Spuren 1 bis `n`, ohne Zusammenfassen.
    fn filled(n: u32) -> History {
        let mut h = History::new();
        for i in 1..=n {
            h.push(toggle(i, 0));
        }
        h
    }

    fn labels_of(h: &History) -> Vec<String> {
        h.list().labels
    }

    #[test]
    fn empty_history_lists_only_the_initial_state() {
        let list = History::new().list();
        assert_eq!(list.labels, [INITIAL_LABEL.t()]);
        assert_eq!(list.current, 0);
        assert!(!list.truncated);
    }

    #[test]
    fn list_has_initial_state_then_edits_in_order() {
        let h = filled(2);
        assert_eq!(
            labels_of(&h),
            [
                INITIAL_LABEL.t().to_string(),
                toggle(1, 0).label(),
                toggle(2, 0).label()
            ]
        );
        assert_eq!(h.list().current, 2);
    }

    #[test]
    fn undone_edits_stay_in_the_list_behind_the_current_position() {
        let mut h = filled(3);
        let before = labels_of(&h);
        h.undo();
        h.undo();
        assert_eq!(labels_of(&h), before);
        assert_eq!(h.list().current, 1);
        h.redo();
        assert_eq!(h.list().current, 2);
    }

    #[test]
    fn a_new_edit_after_undo_drops_the_redo_steps_from_the_list() {
        let mut h = filled(3);
        h.undo();
        h.undo();
        h.push(toggle(9, 0));
        let list = h.list();
        assert_eq!(
            list.labels,
            [
                INITIAL_LABEL.t().to_string(),
                toggle(1, 0).label(),
                toggle(9, 0).label()
            ]
        );
        assert_eq!(list.current, 2);
    }

    #[test]
    fn merged_edits_are_one_list_entry() {
        let (mut h, now) = history();
        h.push_at(tempo(120.0, 121.0), now);
        h.push_at(tempo(121.0, 122.0), ms(now, 10));
        assert_eq!(h.list().labels.len(), 2);
    }

    #[test]
    fn capacity_marks_the_list_as_truncated() {
        let mut h = History::with_limits(2, DEFAULT_MERGE_WINDOW);
        h.push(toggle(1, 0));
        h.push(toggle(2, 0));
        assert!(!h.list().truncated);
        h.push(toggle(3, 0));
        let list = h.list();
        assert!(list.truncated);
        assert_eq!(list.labels.len(), 3);
        assert_eq!(list.labels[1], toggle(2, 0).label());
        h.clear();
        assert!(!h.list().truncated);
    }

    #[test]
    fn jump_steps_count_undo_and_redo() {
        let mut h = filled(4);
        assert_eq!(h.jump_steps(1), Some(HistoryJump::Undo(3)));
        assert_eq!(h.jump_steps(0), Some(HistoryJump::Undo(4)));
        assert_eq!(h.jump_steps(4), None);
        h.undo();
        h.undo();
        assert_eq!(h.jump_steps(4), Some(HistoryJump::Redo(2)));
        assert_eq!(h.jump_steps(3), Some(HistoryJump::Redo(1)));
        assert_eq!(h.jump_steps(2), None);
    }

    #[test]
    fn jump_steps_clamp_the_index_to_the_list() {
        let mut h = filled(2);
        assert_eq!(h.jump_steps(99), None);
        h.undo();
        assert_eq!(h.jump_steps(99), Some(HistoryJump::Redo(1)));
    }

    #[test]
    fn jump_steps_on_an_empty_history_is_none() {
        assert_eq!(History::new().jump_steps(0), None);
        assert_eq!(History::new().jump_steps(5), None);
    }

    #[test]
    fn following_jump_steps_reaches_the_target() {
        let mut h = filled(5);
        for target in [0, 3, 5, 1, 1, 4] {
            match h.jump_steps(target) {
                Some(HistoryJump::Undo(n)) => (0..n).for_each(|_| drop(h.undo())),
                Some(HistoryJump::Redo(n)) => (0..n).for_each(|_| drop(h.redo())),
                None => {}
            }
            assert_eq!(h.list().current, target);
        }
    }

    #[test]
    fn navigation_moves_by_one_and_jumps_to_the_ends() {
        let list = filled(3).list();
        assert_eq!(list.current, 3);
        assert_eq!(list.target(HistoryNav::Up), 2);
        assert_eq!(list.target(HistoryNav::Down), 3);
        assert_eq!(list.target(HistoryNav::Home), 0);
        assert_eq!(list.target(HistoryNav::End), 3);
        let mut h = filled(3);
        h.undo();
        h.undo();
        let list = h.list();
        assert_eq!(list.target(HistoryNav::Down), 2);
        assert_eq!(list.target(HistoryNav::Up), 0);
        assert_eq!(list.target(HistoryNav::End), 3);
    }

    #[test]
    fn navigation_stays_put_on_an_empty_history() {
        let list = History::new().list();
        for nav in [
            HistoryNav::Up,
            HistoryNav::Down,
            HistoryNav::Home,
            HistoryNav::End,
        ] {
            assert_eq!(list.target(nav), 0);
        }
    }

    // --- Dateien, die Undo und Redo noch brauchen (Issue #303) ---

    fn audio_clip(id: u32, asset: u32) -> rustdaw_model::Clip {
        rustdaw_model::Clip {
            comp_of: None,
            id: rustdaw_model::ClipId(id),
            start: rustdaw_model::Tick::ZERO,
            length: rustdaw_model::Tick(960),
            offset: rustdaw_model::Tick::ZERO,
            name: String::new(),
            color: None,
            content: rustdaw_model::ClipContent::Audio {
                warp: None,
                asset: AssetId(asset),
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
                reversed: false,
                transpose_cents: 0,
                markers: Vec::new(),
            },
            muted: false,
            loop_len: None,
            loop_phase: rustdaw_model::Tick::ZERO,
            lanes: Vec::new(),
        }
    }

    fn delete_clip_edit(clip: u32, asset: u32) -> crate::timeline::edit::ReplaceClipEdit {
        use crate::timeline::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit};
        ReplaceClipEdit {
            kind: ClipEditKind::Delete,
            before: Some(ClipPlacement {
                track: TrackId(1),
                index: 0,
                clip: audio_clip(clip, asset),
            }),
            after: None,
            also: None,
        }
    }

    fn asset_ids(set: &BTreeSet<AssetId>) -> Vec<u32> {
        set.iter().map(|a| a.0).collect()
    }

    #[test]
    fn a_deleted_clip_keeps_its_file_for_undo_until_the_step_is_gone() {
        let mut h = History::new();
        assert!(h.referenced_assets().is_empty());
        h.push(delete_clip_edit(1, 7));
        h.push(ToggleStepEdit {
            track: TrackId(1),
            step: 0,
        });
        assert_eq!(asset_ids(&h.referenced_assets()), vec![7]);
        // Zurückgenommen liegt der Edit auf dem Redo Stapel und braucht die Datei weiter.
        h.undo();
        h.undo();
        assert_eq!(asset_ids(&h.referenced_assets()), vec![7]);
        // Ein neuer Edit leert den Redo Stapel: nichts nennt die Datei mehr.
        h.push(ToggleStepEdit {
            track: TrackId(1),
            step: 1,
        });
        assert!(h.referenced_assets().is_empty());
    }

    #[test]
    fn steps_falling_out_of_the_capacity_release_their_files() {
        let mut h = History::with_limits(2, Duration::ZERO);
        let now = Instant::now();
        h.push_at(delete_clip_edit(1, 7), now);
        h.push_at(delete_clip_edit(2, 8), now + Duration::from_secs(1));
        assert_eq!(asset_ids(&h.referenced_assets()), vec![7, 8]);
        h.push_at(delete_clip_edit(3, 9), now + Duration::from_secs(2));
        assert_eq!(asset_ids(&h.referenced_assets()), vec![8, 9]);
    }

    #[test]
    fn tracks_and_whole_projects_in_edits_name_their_files() {
        let mut with_clips = Track::new(
            TrackId(2),
            "Spur",
            Rgb(1, 2, 3),
            rustdaw_model::TrackKind::Audio,
        );
        with_clips.clips.push(audio_clip(1, 3));
        with_clips.clips.push(audio_clip(2, 4));
        let mut h = History::new();
        h.push(crate::song::track_ops::DeleteTrackEdit {
            index: 0,
            track: with_clips.clone(),
            layers: Vec::new(),
            rows: Vec::new(),
            rerouted: Vec::new(),
        });
        assert_eq!(asset_ids(&h.referenced_assets()), vec![3, 4]);

        let mut old = Project::new("alt");
        old.tracks.push(with_clips.clone());
        let mut new = Project::new("neu");
        let mut other = with_clips;
        other.id = TrackId(3);
        other.clips.truncate(1);
        other.clips[0] = audio_clip(9, 10);
        new.tracks.push(other);
        let mut h = History::new();
        h.push(ReplaceProjectEdit {
            label: "Ersetzen".to_string(),
            old: Box::new(old),
            new: Box::new(new),
        });
        assert_eq!(asset_ids(&h.referenced_assets()), vec![3, 4, 10]);
    }

    // --- Speicherbudget und Revision (Issues #309, #306) ---

    /// Ein Edit mit frei gewählter geschätzter Größe, ohne Wirkung.
    #[derive(Debug)]
    struct Weighted {
        bytes: usize,
        id: u32,
    }

    impl Edit for Weighted {
        fn apply(&self, _out: &mut Commands) {}

        fn revert(&self, _out: &mut Commands) {}

        fn approx_bytes(&self) -> usize {
            self.bytes
        }

        fn label(&self) -> String {
            format!("Schritt {}", self.id)
        }
    }

    fn sized(id: u32, bytes: usize) -> Weighted {
        Weighted { bytes, id }
    }

    /// Historie ohne Zusammenfassen, mit dem Budget `budget`.
    fn budgeted(budget: usize) -> History {
        History::with_limits(DEFAULT_CAPACITY, Duration::ZERO).with_byte_budget(budget)
    }

    fn push_all(h: &mut History, edits: impl IntoIterator<Item = Weighted>) {
        let t0 = Instant::now();
        for (i, edit) in edits.into_iter().enumerate() {
            h.push_at(edit, ms(t0, i as u64 * 1000));
        }
    }

    #[test]
    fn default_byte_budget_is_256_mib() {
        assert_eq!(DEFAULT_BYTE_BUDGET, 256 * 1024 * 1024);
    }

    #[test]
    fn edits_below_the_budget_all_stay() {
        let mut h = budgeted(1000);
        push_all(&mut h, (0..4).map(|i| sized(i, 250)));
        assert_eq!(h.undo_len(), 4);
        assert_eq!(h.approx_bytes(), 1000);
    }

    #[test]
    fn the_oldest_steps_fall_first_when_the_sum_exceeds_the_budget() {
        let mut h = budgeted(1000);
        push_all(&mut h, (0..5).map(|i| sized(i, 300)));
        // 5 * 300 = 1500 > 1000: die zwei ältesten fallen, 3 * 300 = 900 bleiben.
        assert_eq!(h.undo_len(), 3);
        assert_eq!(h.approx_bytes(), 900);
        let labels: Vec<_> = h.list().labels;
        assert_eq!(
            labels,
            [INITIAL_LABEL.t(), "Schritt 2", "Schritt 3", "Schritt 4"]
        );
        assert!(h.list().truncated);
    }

    #[test]
    fn one_big_step_pushes_out_several_small_ones() {
        let mut h = budgeted(1000);
        push_all(&mut h, (0..4).map(|i| sized(i, 100)));
        push_all(&mut h, [sized(9, 800)]);
        // 400 + 800 > 1000: so lange die ältesten fallen lassen, bis es passt.
        assert_eq!(h.undo_label().as_deref(), Some("Schritt 9"));
        assert_eq!(h.undo_len(), 3);
        assert!(h.approx_bytes() <= 1000);
    }

    #[test]
    fn the_newest_step_stays_even_if_it_alone_exceeds_the_budget() {
        let mut h = budgeted(1000);
        push_all(&mut h, [sized(1, 100), sized(2, 5000)]);
        assert_eq!(h.undo_len(), 1);
        assert_eq!(h.undo_label().as_deref(), Some("Schritt 2"));
        assert!(h.undo().is_some());
        assert!(h.redo().is_some());
    }

    #[test]
    fn a_merged_step_counts_with_its_new_size() {
        let t0 = Instant::now();
        let mut h = History::new().with_byte_budget(10_000);
        h.push_at(tempo(100.0, 110.0), t0);
        let before = h.approx_bytes();
        h.push_at(tempo(110.0, 120.0), ms(t0, 100));
        assert_eq!(h.undo_len(), 1);
        assert_eq!(h.approx_bytes(), before);
    }

    #[test]
    fn undo_and_redo_keep_the_sum_and_work_after_a_cut() {
        let mut h = budgeted(1000);
        push_all(&mut h, (0..5).map(|i| sized(i, 300)));
        assert_eq!(h.undo_len(), 3);
        assert_eq!(h.undo_label().as_deref(), Some("Schritt 4"));
        assert!(h.undo().is_some());
        assert!(h.undo().is_some());
        assert_eq!(h.approx_bytes(), 900);
        assert_eq!(h.undo_label().as_deref(), Some("Schritt 2"));
        assert_eq!(h.redo_label().as_deref(), Some("Schritt 3"));
        assert!(h.redo().is_some());
        assert_eq!(h.undo_label().as_deref(), Some("Schritt 3"));
        // Älter als Schritt 2 gibt es nach der Kappung nichts mehr.
        assert!(h.undo().is_some());
        assert!(h.undo().is_some());
        assert!(h.undo().is_none());
    }

    #[test]
    fn a_new_edit_after_undo_drops_the_redo_bytes() {
        let mut h = budgeted(1000);
        push_all(&mut h, (0..3).map(|i| sized(i, 300)));
        h.undo();
        h.undo();
        assert_eq!(h.approx_bytes(), 900);
        push_all(&mut h, [sized(7, 100)]);
        assert_eq!(h.approx_bytes(), 400);
    }

    #[test]
    fn fallen_steps_release_their_files() {
        let mut h = History::new().with_byte_budget(1000);
        let now = Instant::now();
        h.push_at(delete_clip_edit(1, 7), now);
        assert_eq!(asset_ids(&h.referenced_assets()), vec![7]);
        h.push_at(sized(1, 5000), now + Duration::from_secs(1));
        assert!(h.referenced_assets().is_empty());
    }

    #[test]
    fn clear_resets_the_sum() {
        let mut h = budgeted(1000);
        push_all(&mut h, (0..3).map(|i| sized(i, 300)));
        h.clear();
        assert_eq!(h.approx_bytes(), 0);
    }

    #[test]
    fn the_default_estimate_is_not_zero() {
        assert!(toggle(0, 0).approx_bytes() > 0);
        assert!(tempo(100.0, 120.0).approx_bytes() > 0);
    }

    #[test]
    fn a_whole_project_is_estimated_by_its_content() {
        let small = ReplaceProjectEdit {
            label: "klein".into(),
            old: Box::new(Project::new("a")),
            new: Box::new(Project::new("b")),
        };
        let mut big_project = Project::new("groß");
        for i in 0..20 {
            let mut track = Track::new(
                TrackId(i),
                "Spur",
                Rgb(1, 2, 3),
                rustdaw_model::TrackKind::Audio,
            );
            track.clips.extend((0..100).map(|c| audio_clip(c, c)));
            big_project.tracks.push(track);
        }
        let big = ReplaceProjectEdit {
            label: "groß".into(),
            old: Box::new(big_project.clone()),
            new: Box::new(big_project),
        };
        let clip = std::mem::size_of::<rustdaw_model::Clip>();
        assert!(big.approx_bytes() >= 2 * 20 * 100 * clip);
        assert!(big.approx_bytes() > 100 * small.approx_bytes());
    }

    #[test]
    fn a_whole_track_is_estimated_by_its_clips() {
        let mut track = Track::new(
            TrackId(1),
            "Spur",
            Rgb(1, 2, 3),
            rustdaw_model::TrackKind::Audio,
        );
        let empty = AddTrackEdit {
            track: track.clone(),
        }
        .approx_bytes();
        track.clips.extend((0..100).map(|c| audio_clip(c, c)));
        let full = AddTrackEdit { track }.approx_bytes();
        assert!(full >= empty + 100 * std::mem::size_of::<rustdaw_model::Clip>());
    }

    #[test]
    fn revision_rises_with_every_change_and_only_then() {
        /// Ob die Revision seit dem letzten Aufruf gestiegen ist, und merkt sich den neuen Stand.
        fn rose(h: &History, last: &mut u64) -> bool {
            let now = h.revision();
            let rose = now > *last;
            assert!(now >= *last, "die Revision sinkt nie");
            *last = now;
            rose
        }
        let t0 = Instant::now();
        let mut h = History::with_limits(DEFAULT_CAPACITY, Duration::ZERO);
        let mut last = h.revision();
        // Leere Stapel: nichts ändert sich.
        assert!(h.undo().is_none());
        assert!(h.redo().is_none());
        h.clear();
        assert!(!rose(&h, &mut last), "Undo, Redo, Leeren ohne Schritte");
        // Reine Abfragen ändern nichts.
        let _ = (
            h.list(),
            h.can_undo(),
            h.undo_label(),
            h.referenced_assets(),
        );
        assert!(!rose(&h, &mut last), "Abfragen");

        h.push_at(toggle(0, 1), t0);
        assert!(rose(&h, &mut last), "Aufzeichnen");
        assert!(h.undo().is_some());
        assert!(rose(&h, &mut last), "Undo");
        assert!(h.redo().is_some());
        assert!(rose(&h, &mut last), "Redo");
        h.undo();
        rose(&h, &mut last);
        h.push_at(toggle(0, 2), ms(t0, 1000));
        assert!(rose(&h, &mut last), "Aufzeichnen leert Redo");
        h.clear();
        assert!(rose(&h, &mut last), "Leeren");
    }

    #[test]
    fn a_merge_changes_the_revision() {
        let t0 = Instant::now();
        let mut h = History::new();
        h.push_at(tempo(100.0, 110.0), t0);
        let first = h.revision();
        h.push_at(tempo(110.0, 120.0), ms(t0, 100));
        assert_eq!(h.undo_len(), 1);
        assert!(h.revision() > first);
    }

    #[test]
    fn cutting_by_capacity_or_bytes_changes_the_revision() {
        let mut h = History::with_limits(1, Duration::ZERO);
        push_all(&mut h, [sized(1, 1)]);
        let before = h.revision();
        push_all(&mut h, [sized(2, 1)]);
        assert!(h.revision() > before);

        let mut h = budgeted(10);
        push_all(&mut h, [sized(1, 8)]);
        let before = h.revision();
        push_all(&mut h, [sized(2, 8)]);
        assert_eq!(h.undo_len(), 1);
        assert!(h.revision() > before);
    }

    #[test]
    fn zero_capacity_still_counts_as_a_change() {
        let mut h = History::with_limits(0, Duration::ZERO);
        let before = h.revision();
        h.push(toggle(0, 0));
        assert!(h.revision() > before);
        assert!(h.list().truncated);
    }

    #[test]
    fn the_list_is_the_same_while_the_revision_is_the_same() {
        let mut h = budgeted(1000);
        push_all(&mut h, (0..3).map(|i| sized(i, 100)));
        let (rev, list) = (h.revision(), h.list());
        assert_eq!((h.revision(), h.list()), (rev, list.clone()));
        h.undo();
        assert_ne!(h.revision(), rev);
        assert_ne!(h.list(), list);
    }

    #[test]
    fn the_list_cache_rebuilds_only_for_a_new_revision() {
        let mut h = budgeted(1000);
        push_all(&mut h, (0..3).map(|i| sized(i, 100)));
        let mut cache = HistoryListCache::default();
        let first = cache.get(&h);
        assert_eq!(*first, h.list());
        // Gleicher Stand: dieselbe Liste, nicht neu gebaut.
        assert!(Rc::ptr_eq(&first, &cache.get(&h)));
        let _ = (h.can_undo(), h.undo_label(), h.jump_steps(1));
        assert!(Rc::ptr_eq(&first, &cache.get(&h)));
        // Jede Änderung baut sie neu, und sie stimmt mit der frischen Liste überein.
        h.undo();
        let after_undo = cache.get(&h);
        assert!(!Rc::ptr_eq(&first, &after_undo));
        assert_eq!(*after_undo, h.list());
        h.redo();
        assert_eq!(*cache.get(&h), h.list());
        push_all(&mut h, [sized(9, 100)]);
        assert_eq!(*cache.get(&h), h.list());
        assert_eq!(cache.get(&h).labels.last().unwrap(), "Schritt 9");
    }
}
