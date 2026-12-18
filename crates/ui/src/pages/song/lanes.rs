//! Automation Zeilen auf der Song Seite (ADR 0040): Zeilen unter einer Spur zeigen und
//! verbergen, Lanes anlegen, entfernen und schalten, Edits anwenden und melden. Die Regeln
//! stehen in [`crate::song::lane_rows`] und [`crate::timeline::autolane`] ohne gpui.
//!
//! Jede Änderung geht über [`SongPage::project_edited`]: die Revision steigt, damit der neue
//! Stand des Songs mit den Lanes an die app geht (ADR 0019), und die Zeitleiste bekommt ihre
//! Kopie neu.

use super::*;
use crate::history::Edit;
use crate::timeline::autolane::{LaneKind, toggle_mode};
use crate::timeline::autolane_edit::{add_lane_edit, remove_lane_edit};
use rustdaw_model::LaneId;

impl SongPage {
    /// Ob die Automation Zeilen der Spur gezeigt werden.
    pub fn lanes_shown(&self, track: TrackId) -> bool {
        self.lanes_shown.contains(track)
    }

    /// Zeigt oder verbirgt die Automation Zeilen unter der Spur. Nur die Ansicht ändert sich,
    /// das Projekt und die Historie nicht.
    pub fn toggle_lanes(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if self.project.track(track).is_none() {
            return;
        }
        self.lanes_shown.toggle(track);
        self.refresh_lane_rows(cx);
        cx.notify();
    }

    /// Gibt der Zeitleiste die Zeilen, die zu den gezeigten Lanes passen. Das Projekt bleibt
    /// unberührt, die Revision auch.
    fn refresh_lane_rows(&mut self, cx: &mut Context<Self>) {
        let snapshot = Arc::new(ordered_project(&self.project, &self.lanes_shown));
        self.timeline
            .update(cx, |timeline, cx| timeline.set_project(snapshot, cx));
        self.sync_rows(cx);
    }

    /// Wendet den Edit der Zeitleiste an, meldet ihn der Shell für die Historie und gibt der
    /// Zeitleiste den neuen Stand.
    pub(super) fn apply_lane_edit(&mut self, edit: LaneEdit, cx: &mut Context<Self>) {
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::LaneEdit(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Legt eine leere Lane für die Art `kind` an der Spur an und zeigt die Zeilen. Höchstens
    /// eine Lane je Ziel: gibt es sie schon, ändert sich nichts.
    pub fn add_lane(&mut self, track: TrackId, kind: LaneKind, cx: &mut Context<Self>) {
        let Some(edit) = add_lane_edit(&mut self.project, track, kind.target(track)) else {
            return;
        };
        edit.apply_project(&mut self.project);
        self.lanes_shown.show(track);
        cx.emit(SongEvent::AddLane(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Entfernt die Lane samt Punkten, ein Undo bringt sie zurück.
    pub fn remove_lane(&mut self, track: TrackId, lane: LaneId, cx: &mut Context<Self>) {
        let Some(edit) = remove_lane_edit(&self.project, track, lane) else {
            return;
        };
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::RemoveLane(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Schaltet den Modus der Lane zwischen Aus und Lesen um.
    pub fn toggle_lane_mode(&mut self, track: TrackId, lane: LaneId, cx: &mut Context<Self>) {
        let Some(before) = self
            .project
            .track(track)
            .and_then(|t| t.lanes.iter().find(|l| l.id == lane))
            .cloned()
        else {
            return;
        };
        let after = toggle_mode(&before);
        self.apply_lane_edit(
            LaneEdit {
                track,
                before,
                after,
            },
            cx,
        );
    }
}
