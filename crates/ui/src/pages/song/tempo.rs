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
