//! Takes und Comp auf der Song Seite (ADR 0038): die Loop Aufnahme legt Gruppen an.

use gpui::Context;
use rustdaw_model::Tick;

use super::{SongEvent, SongPage};
use crate::history::Edit;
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
                cx.emit(SongEvent::CompEdit(Box::new(edit)));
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
