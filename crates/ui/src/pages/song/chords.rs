//! Akkord Spur auf der Song Seite: die Erkennung läuft in einem Hintergrund Task je Clip der
//! Bezugsspur, die Ergebnisse liegen im Zwischenspeicher, die Zeitleiste bekommt die Blöcke
//! (siehe [`crate::song::chord_feed`]). Ins Projekt kommt davon nur, was übernommen wird.

use super::*;
use crate::chords::{AnalysisKey, ChordAnalyzer, ChordReport, ChordRequest};
use crate::song::chord_edit::{ChordEdit, KeyEdit};
use crate::song::chord_feed::{build_blocks, lane_requests};
use crate::song::chord_import::{ImportGrid, ImportOpts, import_edit};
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

    /// Wendet eine Änderung an den Akkorden an und meldet sie zum Aufzeichnen.
    pub(super) fn apply_chord_edit(&mut self, edit: ChordEdit, cx: &mut Context<Self>) {
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::ChordEdit(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Wie [`SongPage::apply_chord_edit`] für die Tonarten.
    pub(super) fn apply_key_edit(&mut self, edit: KeyEdit, cx: &mut Context<Self>) {
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::KeyEdit(Box::new(edit)));
        self.project_edited(cx);
    }

    /// "Als Akkord Spur übernehmen": ersetzt den Bereich des Clips durch die erkannten Akkorde
    /// als einen Schritt und zeigt die Spur. `false`, wenn es nichts zu übernehmen gab.
    pub fn import_chords(
        &mut self,
        report: &ChordReport,
        request: &ChordRequest,
        grid: ImportGrid,
        cx: &mut Context<Self>,
    ) -> bool {
        let opts = ImportOpts {
            grid: Some(grid),
            ..ImportOpts::default()
        };
        let Some(edit) = import_edit(report, request, &self.project, opts) else {
            return false;
        };
        self.apply_chord_edit(edit, cx);
        self.timeline
            .update(cx, |timeline, cx| timeline.set_chord_lane_on(true, cx));
        true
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chords::ChordSpan;
    use crate::history::History;
    use crate::song::demo::demo_project;
    use gpui::TestAppContext;
    use rustdaw_model::{ChordSym, Tick};

    fn page(cx: &mut TestAppContext) -> (Entity<SongPage>, Rc<RefCell<Vec<SongEvent>>>) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let page = cx.new(|cx| SongPage::with_project(demo_project(), Theme::dark(), cx));
        let sink = events.clone();
        cx.update(|cx| {
            cx.subscribe(&page, move |_, event: &SongEvent, _| {
                sink.borrow_mut().push(event.clone())
            })
            .detach();
        });
        (page, events)
    }

    fn found() -> (ChordReport, ChordRequest) {
        let report = ChordReport {
            key: None,
            key_sym: None,
            spans: vec![ChordSpan {
                start_sec: 0.0,
                end_sec: 2.0,
                label: Some("D".to_string()),
                sym: Some(ChordSym {
                    root: 2,
                    kind: 0,
                    bass: None,
                }),
                confidence: 0.9,
            }],
        };
        let request = ChordRequest {
            path: "/m/a.wav".into(),
            src_start_sec: 0.0,
            len_sec: 2.0,
            clip_start: Tick::ZERO,
            clip_end: Tick(3840),
        };
        (report, request)
    }

    #[gpui::test]
    fn taking_over_is_one_step_shows_the_lane_and_can_be_undone(cx: &mut TestAppContext) {
        let (page, events) = page(cx);
        let (report, request) = found();
        let done = page.update(cx, |p, cx| {
            p.import_chords(&report, &request, ImportGrid::Beat, cx)
        });
        assert!(done);
        let edits: Vec<ChordEdit> = events
            .borrow()
            .iter()
            .filter_map(|e| match e {
                SongEvent::ChordEdit(edit) => Some((**edit).clone()),
                _ => None,
            })
            .collect();
        assert_eq!(edits.len(), 1);
        page.read_with(cx, |p, cx| {
            assert_eq!(p.project().chords.len(), 1);
            assert!(p.chord_lane_on(cx));
        });
        let mut history = History::default();
        history.push(edits[0].clone());
        page.update(cx, |p, cx| p.edit_project(cx, |p| history.undo_in(p)));
        page.read_with(cx, |p, _| assert!(p.project().chords.is_empty()));
        page.update(cx, |p, cx| p.edit_project(cx, |p| history.redo_in(p)));
        page.read_with(cx, |p, _| assert_eq!(p.project().chords.len(), 1));
    }

    #[gpui::test]
    fn taking_over_nothing_records_nothing(cx: &mut TestAppContext) {
        let (page, events) = page(cx);
        let (mut report, request) = found();
        report.spans[0].confidence = 0.1;
        let done = page.update(cx, |p, cx| {
            p.import_chords(&report, &request, ImportGrid::Bar, cx)
        });
        assert!(!done);
        assert!(events.borrow().is_empty());
    }
}
