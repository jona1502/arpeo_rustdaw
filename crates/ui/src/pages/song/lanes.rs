//! Automation Zeilen auf der Song Seite (ADR 0040): Zeilen unter einer Spur zeigen und
//! verbergen, Lanes anlegen, entfernen und schalten, Edits anwenden und melden. Die Regeln
//! stehen in [`crate::song::lane_rows`] und [`crate::timeline::autolane`] ohne gpui.
//!
//! Jede Änderung geht über [`SongPage::project_edited`]: die Revision steigt, damit der neue
//! Stand des Songs mit den Lanes an die app geht (ADR 0019), und die Zeitleiste bekommt ihre
//! Kopie neu.

use super::*;
use crate::history::Edit;
use crate::song::lane_rows::{LaneMenu, LaneMenuPick};
use crate::timeline::autolane::cycle_mode;
use crate::timeline::autolane_edit::{RecordLaneEdit, add_lane_edit, remove_lane_edit};
use crate::timeline::lane_target::{LaneOwner, lanes_of, owner_of};
use crate::timeline::plugin_params::PluginParams;
use rustdaw_model::{AutoLane, AutoTarget, LaneId};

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
    pub(super) fn refresh_lane_rows(&mut self, cx: &mut Context<Self>) {
        let snapshot = Arc::new(ordered_project(&self.project, &self.lanes_shown));
        self.timeline
            .update(cx, |timeline, cx| timeline.set_project(snapshot, cx));
        self.sync_rows(cx);
    }

    /// Wendet eine fertige Strecke der Aufnahme von Automation an und meldet sie der Shell: ein
    /// Durchlauf ist ein Undo Schritt ([`RecordLaneEdit`]). Die Zeitleiste bekommt den neuen
    /// Stand, die Revision steigt, damit der Song mit der neuen Lane als Plan an die app geht.
    pub fn apply_recorded_lane(&mut self, edit: LaneEdit, cx: &mut Context<Self>) {
        let edit = RecordLaneEdit(edit);
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::RecordLane(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Wendet den Edit der Zeitleiste an, meldet ihn der Shell für die Historie und gibt der
    /// Zeitleiste den neuen Stand.
    pub(super) fn apply_lane_edit(&mut self, edit: LaneEdit, cx: &mut Context<Self>) {
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::LaneEdit(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Gibt der Zeitleiste die Vorschau der laufenden Aufnahme von Automation: die Lanes mit der
    /// neuen Strecke darin. Das Projekt, die Revision und die Historie bleiben unberührt, es
    /// entsteht auch kein Plan. Eine leere Liste beendet die Vorschau.
    pub fn set_lane_recording(&mut self, lanes: Vec<AutoLane>, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.set_lane_recording(lanes, cx));
    }

    /// Setzt die Parameter der Plugins für Menü, Zeilen und Zeitleiste.
    pub fn set_plugin_params(&mut self, params: Arc<PluginParams>, cx: &mut Context<Self>) {
        self.plugin_params = params.clone();
        self.timeline
            .update(cx, |timeline, cx| timeline.set_plugin_params(params, cx));
        cx.notify();
    }

    /// Zeigt oder verbirgt die Automation Zeilen des Masters (Ansicht, ohne Undo).
    pub fn toggle_master_lanes(&mut self, cx: &mut Context<Self>) {
        self.lanes_shown.toggle_master();
        self.refresh_lane_rows(cx);
        cx.notify();
    }

    /// Legt eine leere Lane für `target` an und zeigt die Zeilen des Besitzers (die Spur im
    /// Ziel, bei Master Zielen der Master). Höchstens eine Lane je Ziel: gibt es sie schon,
    /// ändert sich nichts.
    pub fn add_lane(&mut self, target: AutoTarget, cx: &mut Context<Self>) {
        let owner = owner_of(target);
        let Some(edit) = add_lane_edit(&mut self.project, owner, target) else {
            return;
        };
        edit.apply_project(&mut self.project);
        self.lanes_shown.show_owner(owner);
        cx.emit(SongEvent::AddLane(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Entfernt die Lane samt Punkten, ein Undo bringt sie zurück.
    pub fn remove_lane(&mut self, owner: LaneOwner, lane: LaneId, cx: &mut Context<Self>) {
        let Some(edit) = remove_lane_edit(&self.project, owner, lane) else {
            return;
        };
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::RemoveLane(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Schaltet den Modus der Lane weiter: Lesen, Touch, Latch, Write, Aus (siehe
    /// [`cycle_mode`]).
    pub fn cycle_lane_mode(&mut self, owner: LaneOwner, lane: LaneId, cx: &mut Context<Self>) {
        let Some(before) = lanes_of(&self.project, owner)
            .iter()
            .find(|l| l.id == lane)
            .cloned()
        else {
            return;
        };
        let after = cycle_mode(&before);
        self.apply_lane_edit(
            LaneEdit {
                owner,
                before,
                after,
            },
            cx,
        );
    }

    /// Öffnet das Menü "+ Lane" des Besitzers an der Stelle `at`.
    pub(crate) fn open_lane_menu(
        &mut self,
        owner: LaneOwner,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.menu = OpenMenu::None;
        self.master.menu = None;
        self.lane_menu = Some(LaneMenu {
            owner,
            at,
            path: Vec::new(),
        });
        cx.notify();
    }

    /// Schließt das Menü "+ Lane".
    pub(crate) fn close_lane_menu(&mut self, cx: &mut Context<Self>) {
        if self.lane_menu.take().is_some() {
            cx.notify();
        }
    }

    /// Geht im Menü "+ Lane" ein Untermenü zurück.
    pub(crate) fn lane_menu_back(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = self.lane_menu.as_mut()
            && menu.back()
        {
            cx.notify();
        }
    }

    /// Wählt den Eintrag `index` der offenen Liste des Menüs "+ Lane": ein Untermenü öffnet sich,
    /// ein freies Ziel legt die Lane an und schließt das Menü, ein belegtes tut nichts.
    pub(crate) fn pick_lane_menu_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.lane_menu.as_mut() else {
            return;
        };
        match menu.pick(&self.project, &self.plugin_params, index) {
            LaneMenuPick::Entered => cx.notify(),
            LaneMenuPick::Target(target) => {
                self.lane_menu = None;
                self.add_lane(target, cx);
                cx.notify();
            }
            LaneMenuPick::Ignored => {}
        }
    }
}
