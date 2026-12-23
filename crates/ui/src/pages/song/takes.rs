//! Takes und Comp auf der Song Seite (ADR 0038): die Loop Aufnahme legt Gruppen an, die Take
//! Zeilen und die Menüs ändern sie. Die Regeln stehen ohne gpui in [`crate::song::comp_actions`].

use gpui::Context;
use rustdaw_model::{ClipId, TakeGroup, TakeGroupId, TakeId, Tick, TrackId};

use super::{SongEvent, SongPage};
use crate::history::Edit;
use crate::song::colors::next_free_color;
use crate::song::comp_actions::{change_comp, dissolve, remove_take, take_to_track};
use crate::song::comp_edit::{CompEdit, CompKind};
use crate::song::comp_guard::BLOCKED;
use crate::song::import::Probed;
use crate::song::loop_takes::LoopTiming;
use crate::song::record_takes::{LoopRecording, plan_loop_recording};

impl SongPage {
    /// Legt die Takes einer Loop Aufnahme an. `false`, wenn alles wie ohne Schleife bleibt:
    /// dann ist nichts geschehen.
    pub(super) fn finish_loop_recording(
        &mut self,
        file: &Probed,
        timing: LoopTiming,
        punch: Option<(Tick, Tick)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let plan = plan_loop_recording(
            &mut self.project,
            &mut self.assets.borrow_mut(),
            file,
            timing,
            punch,
        );
        let text = match plan {
            Some(LoopRecording::Takes(edit)) => {
                edit.apply_project(&mut self.project);
                let takes = edit
                    .changes
                    .first()
                    .and_then(|c| c.after.group.as_ref())
                    .map_or(0, |(_, g)| g.takes.len());
                let text = format!("Aufnahme: {takes} Takes, im Comp liegt der letzte");
                // Die neuen Takes liegen aufgeklappt unter ihrer Spur.
                for change in &edit.changes {
                    self.lanes_shown.show_takes(change.track);
                }
                cx.emit(SongEvent::CompEdit(edit));
                text
            }
            Some(LoopRecording::Clip(edit)) => {
                edit.apply_project(&mut self.project);
                cx.emit(SongEvent::ImportAudio(Box::new(edit)));
                "Aufnahme: nur ein ganzer Durchgang, ein Clip ohne Takes".to_owned()
            }
            None => return false,
        };
        // Der echte Clip steht jetzt, die wachsende Anzeige geht.
        self.clear_live_take(cx);
        cx.emit(SongEvent::Status(text));
        self.project_edited(cx);
        true
    }
}

impl SongPage {
    /// Der Stand für den Eintrag im Spur Menü: `None` ohne Takes, sonst ob die Zeilen offen sind.
    pub(super) fn takes_menu_state(&self, track: TrackId) -> Option<bool> {
        let has = self
            .project
            .track(track)
            .is_some_and(|t| !t.take_groups.is_empty());
        has.then(|| self.lanes_shown.takes_shown(track))
    }

    /// Klappt die Take Zeilen der Spur auf oder zu. Nur die Ansicht ändert sich.
    pub fn toggle_takes(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if self.project.track(track).is_none() {
            return;
        }
        self.lanes_shown.toggle_takes(track);
        self.refresh_lane_rows(cx);
        cx.notify();
    }

    /// Wendet einen Comp Schritt an und meldet ihn.
    fn apply_comp(&mut self, edit: CompEdit, cx: &mut Context<Self>) {
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::CompEdit(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Die Take Zeilen haben das Comp geändert.
    pub(super) fn on_comp(
        &mut self,
        track: TrackId,
        group: &TakeGroup,
        kind: CompKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(edit) = change_comp(&mut self.project, track, group.clone(), kind) {
            self.apply_comp(edit, cx);
        }
    }

    /// "Comp auflösen": die Clips bleiben als normale Clips.
    pub fn dissolve_comp(&mut self, track: TrackId, group: TakeGroupId, cx: &mut Context<Self>) {
        if let Some(edit) = dissolve(&self.project, track, group) {
            self.apply_comp(edit, cx);
        }
    }

    /// "Take löschen".
    pub fn delete_take(
        &mut self,
        track: TrackId,
        group: TakeGroupId,
        take: TakeId,
        cx: &mut Context<Self>,
    ) {
        if let Some(edit) = remove_take(&mut self.project, track, group, take) {
            self.apply_comp(edit, cx);
        }
    }

    /// "Take als eigene Spur", die neue Spur ist danach gewählt.
    pub fn take_as_track(
        &mut self,
        track: TrackId,
        group: TakeGroupId,
        take: TakeId,
        cx: &mut Context<Self>,
    ) {
        let color = next_free_color(&self.project, &self.theme.track_palette);
        if let Some(edit) = take_to_track(&mut self.project, track, group, take, color) {
            self.track_sel = edit.new_track.as_ref().map(|(_, t)| t.id);
            self.apply_comp(edit, cx);
        }
    }

    /// Ein Edit an einem Clip eines Comps gilt nicht: die Zeitleiste hat ihn in ihrer Kopie
    /// schon gemacht und bekommt den Stand der Seite zurück, dazu der Hinweis.
    pub(super) fn refuse_comp_edit(&mut self, cx: &mut Context<Self>) {
        cx.emit(SongEvent::Status(BLOCKED.to_owned()));
        self.refresh_lane_rows(cx);
        cx.notify();
    }

    /// `true`, mit Hinweis, wenn einer der Clips zu einem Comp gehört: Ausrichten und Dehnen
    /// ändern ihn und gehen dort nicht.
    pub(super) fn refuse_comp_clips(&mut self, clips: &[ClipId], cx: &mut Context<Self>) -> bool {
        let derived = self
            .project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .any(|c| c.comp_of.is_some() && clips.contains(&c.id));
        if derived {
            cx.emit(SongEvent::Status(BLOCKED.to_owned()));
        }
        derived
    }
}

#[cfg(test)]
#[path = "takes_tests.rs"]
mod tests;
