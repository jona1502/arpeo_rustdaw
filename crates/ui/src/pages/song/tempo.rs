//! Tempo Spur auf der Song Seite (ADR 0041): ein und ausblenden und der Abgleich zwischen dem
//! Tempo der Transportleiste und dem Punkt bei Tick 0 der Tempo Karte des Projekts.

use super::*;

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
        self.project.tempo_map.set_tempo(Tick::ZERO, f64::from(bpm));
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
