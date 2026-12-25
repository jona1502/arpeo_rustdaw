//! Tempo Spur auf der Song Seite (ADR 0041): ein und ausblenden und der Abgleich zwischen dem
//! Tempo der Transportleiste und dem Punkt bei Tick 0 der Tempo Karte des Projekts.

use rustdaw_model::TempoMap;

use super::*;
use crate::song::align::tempo_map_at;
use crate::song::retime::{Retime, Retimed};
use crate::timeline::tempolane::set_point_bpm;

impl SongPage {
    /// Ob die Tempo Spur an ist.
    pub fn tempo_lane_on(&self, cx: &App) -> bool {
        self.timeline.read(cx).tempo_lane_on()
    }

    /// Befehl "Tempo Spur anzeigen": schaltet die Spur um. Die Spurliste rückt mit.
    pub fn toggle_tempo_lane(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.toggle_tempo_lane(cx));
        cx.notify();
    }

    /// Das Tempo an der Stelle `tick` laut Tempo Karte, für die Anzeige der Transportleiste.
    pub fn tempo_at(&self, tick: Tick) -> f32 {
        self.project.tempo_map.tempo_at(tick) as f32
    }

    /// Das Tempo am Anfang des Songs laut Karte, so wie die Transportleiste es zeigen muss.
    pub fn start_tempo(&self) -> f32 {
        self.tempo_at(Tick::ZERO)
    }

    /// Die Transportleiste hat ein neues Tempo (Rad, Erkennung, Undo): der Punkt bei Tick 0 der
    /// Karte folgt, die übrigen Punkte bleiben. Gleiche Werte ändern nichts.
    pub(super) fn sync_tempo_map(&mut self, bpm: f32, cx: &mut Context<Self>) {
        if !bpm.is_finite() || self.start_tempo() == bpm {
            return;
        }
        self.change_tempo(bpm, cx);
    }

    /// Setzt das Tempo am Anfang des Songs. Audio bleibt dabei gleich lang in Sekunden. Gibt
    /// zurück, was sich geändert hat, für die Historie der Shell, `None` ohne Änderung.
    pub fn change_tempo(&mut self, bpm: f32, cx: &mut Context<Self>) -> Option<Retime> {
        let after = tempo_map_at(&self.project, f64::from(bpm));
        if !bpm.is_finite() || self.start_tempo() == bpm {
            return None;
        }
        let audio = self.retime(after)?;
        self.project_edited(cx);
        Some(audio)
    }

    /// Der Punkt der Karte, dessen Tempo bei `at` gilt.
    pub fn tempo_point(&self, at: Tick) -> Tick {
        let points = self.project.tempo_map.tempo_points();
        let point = points.iter().rev().find(|p| p.tick <= at);
        point.map_or(Tick::ZERO, |p| p.tick)
    }

    /// Setzt das Tempo des Wechsels, der bei `at` gilt. `None` ohne Änderung und vor dem ersten
    /// Wechsel, dort gilt [`SongPage::change_tempo`].
    pub fn change_tempo_point(
        &mut self,
        at: Tick,
        bpm: f32,
        cx: &mut Context<Self>,
    ) -> Option<Retimed<TempoEdit>> {
        let point = self.tempo_point(at);
        if point == Tick::ZERO {
            return None;
        }
        let before = self.project.tempo_map.clone();
        let after = set_point_bpm(&before, point, f64::from(bpm))?;
        let audio = self.retime(after.clone());
        self.project_edited(cx);
        let edit = TempoEdit { before, after };
        Some(Retimed { audio, edit })
    }

    /// Wechselt auf die Karte `after` und führt das Audio nach.
    fn retime(&mut self, after: TempoMap) -> Option<Retime> {
        let assets = &mut self.assets.borrow_mut();
        let audio = self.retimer.plan(&mut self.project, assets, after)?;
        audio.apply(&mut self.project);
        assets.follow_tempo(audio.after());
        Some(audio)
    }

    /// Eine Änderung der Tempo Spur: wendet sie samt Audio an und meldet sie der Shell.
    pub(super) fn apply_tempo_edit(&mut self, edit: TempoEdit, cx: &mut Context<Self>) {
        let audio = self.retime(edit.after.clone());
        cx.emit(SongEvent::TempoEdit(Box::new(Retimed { audio, edit })));
        self.project_edited(cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use rustdaw_model::PPQ;

    use super::*;
    use crate::song::demo::demo_project;
    use crate::timeline::tempolane::TempoEdit;

    #[gpui::test]
    fn a_tempo_point_inside_an_audio_clip_moves_its_end(cx: &mut TestAppContext) {
        let mut project = demo_project();
        project.tempo_map = rustdaw_model::TempoMap::new(120.0, rustdaw_model::TimeSig::COMMON);
        let clip = &mut project.tracks[0].clips[0];
        assert!(matches!(
            clip.content,
            rustdaw_model::ClipContent::Audio { .. }
        ));
        (clip.start, clip.length) = (Tick(8 * PPQ), Tick(40 * PPQ));
        project.tracks[0].clips.truncate(1);
        let before = project.tempo_map.clone();
        let mut after = before.clone();
        after.set_tempo(Tick(18 * PPQ), 60.0);
        let (page, cx) =
            cx.add_window_view(|_, cx| SongPage::with_project(project, Theme::dark(), cx));
        page.update(cx, |page, cx| {
            let edit = Box::new(TempoEdit { before, after });
            page.on_timeline(&TimelineEvent::TempoEdit(edit), cx);
            let clip = &page.project().tracks[0].clips[0];
            // 5 s bei 120 BPM (10 Schläge), dann 15 s bei 60 (15 Schläge).
            assert_eq!((clip.start, clip.length), (Tick(8 * PPQ), Tick(25 * PPQ)));
        });
    }
}
