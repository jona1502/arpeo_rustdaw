//! Akkord Spur auf der Song Seite: die Erkennung läuft in einem Hintergrund Task je Clip der
//! Bezugsspur, die Ergebnisse liegen im Zwischenspeicher, die Zeitleiste bekommt die Blöcke
//! (siehe [`crate::song::chord_feed`]). Nichts davon kommt ins Projekt.

use super::*;
use crate::chords::{AnalysisKey, ChordAnalyzer, ChordReport};
use crate::song::chord_feed::{build_blocks, lane_requests};
use crate::timeline::chordlane::reference_track;

impl SongPage {
    /// Setzt die Akkord Erkennung (siehe [`ChordAnalyzer`]), dieselbe wie im Akkord Panel. Ohne
    /// sie bleibt die Spur leer.
    pub fn set_chord_analyzer(&mut self, analyzer: Arc<dyn ChordAnalyzer>) {
        self.chord_analyzer = analyzer;
    }

    /// Ob die Akkord Spur an ist.
    pub fn chord_lane_on(&self, cx: &App) -> bool {
        self.timeline.read(cx).chord_lane_on()
    }

    /// Befehl "Akkord Spur anzeigen": schaltet die Spur um.
    pub fn toggle_chord_lane(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.toggle_chord_lane(cx));
    }

    /// Die Spur oder ihre Bezugsspur hat sich geändert: fehlende Analysen starten, die Blöcke der
    /// Zeitleiste neu bauen.
    pub(super) fn request_chord_lane(
        &mut self,
        on: bool,
        choice: Option<TrackId>,
        cx: &mut Context<Self>,
    ) {
        self.chord_on = on;
        self.chord_choice = choice;
        self.start_chord_jobs(cx);
        self.refresh_chord_lane(cx);
    }

    /// Die Bezugsspur: die gewählte, sonst oder nach dem Löschen die erste Audio Spur.
    fn chord_reference(&self) -> Option<TrackId> {
        reference_track(&self.project, self.chord_choice)
    }

    /// Startet die Analyse jedes Clips der Bezugsspur, den der Zwischenspeicher noch nicht kennt.
    pub(super) fn start_chord_jobs(&mut self, cx: &mut Context<Self>) {
        if !self.chord_on {
            return;
        }
        let requests = lane_requests(&self.project, &self.assets.borrow(), self.chord_reference());
        let started = self.chord_jobs.borrow_mut().start(&requests);
        for (key, request) in started {
            let analyzer = self.chord_analyzer.clone();
            let work = cx.background_spawn(async move {
                analyzer
                    .analyze(&request.path, request.src_start_sec, request.len_sec)
                    .map(Arc::new)
            });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                // Schlägt das fehl, ist die Seite weg und das Ergebnis wird nicht mehr gebraucht.
                this.update(cx, |page, cx| page.finish_chords(key, result, cx))
                    .ok();
            })
            .detach();
        }
    }

    fn finish_chords(
        &mut self,
        key: AnalysisKey,
        result: Result<Arc<ChordReport>, String>,
        cx: &mut Context<Self>,
    ) {
        self.chord_jobs.borrow_mut().finish(key, result);
        self.refresh_chord_lane(cx);
    }

    /// Baut die Blöcke der Spur aus Projekt, Dateitabelle und Zwischenspeicher neu.
    pub(super) fn refresh_chord_lane(&mut self, cx: &mut Context<Self>) {
        let reference = self.chord_reference();
        let (name, blocks) = if self.chord_on {
            (
                reference
                    .and_then(|id| self.project.track(id))
                    .map(|t| t.name.clone()),
                build_blocks(
                    &self.project,
                    &self.assets.borrow(),
                    reference,
                    &self.chord_jobs.borrow(),
                ),
            )
        } else {
            (None, Vec::new())
        };
        self.timeline.update(cx, |timeline, cx| {
            timeline.set_chord_blocks(name, Arc::new(blocks), cx)
        });
    }
}
