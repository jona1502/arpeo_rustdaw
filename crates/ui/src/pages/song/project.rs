//! Neu, Öffnen und Speichern auf der Song Seite (ADR 0051): was in die Projektdatei geht, wie
//! ein anderes Projekt die Seite übernimmt, und die Aufträge im Hintergrund, die dabei nie in
//! das falsche Projekt laufen dürfen.

use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{App, Context};
use rustdaw_model::ProjectDocument;

use super::*;
use crate::fx_values::FxValues;
use crate::persist::Moved;
use crate::persist::document::{Parts, build};
use crate::song::freeze::FrozenTracks;
use crate::tune_melody::Leads;

impl SongPage {
    /// Zählt die Projektwechsel. Ein Auftrag im Hintergrund merkt sich den Wert beim Start,
    /// seine Ergebnisse gelten nur, solange er gleich ist.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Ob ein Import, ein Dehnen oder ein Einfrieren läuft.
    pub fn is_busy(&self) -> bool {
        self.jobs > 0
    }

    /// Lässt `work` im Hintergrund laufen und gibt das Ergebnis an `done`, außer die Seite hat
    /// inzwischen ein anderes Projekt.
    pub(super) fn background_job<T: Send + 'static>(
        &mut self,
        work: impl Future<Output = T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.jobs += 1;
        let epoch = self.epoch;
        let work = cx.background_spawn(work);
        cx.spawn(async move |this, cx| {
            let result = work.await;
            // Schlägt das fehl, ist die Seite weg und es gibt nichts anzuwenden.
            this.update(cx, |page, cx| {
                page.jobs = page.jobs.saturating_sub(1);
                if page.epoch == epoch {
                    done(page, result, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Die Leseschicht für Audio Dateien.
    pub(crate) fn audio_probe(&self) -> Arc<dyn AudioProbe> {
        self.probe.clone()
    }

    /// Der Stand für die Projektdatei. Reglerwerte, Master und Tempo gehören der Shell.
    pub fn project_document(
        &self,
        values: &FxValues,
        plugins: Vec<rustdaw_model::PluginState>,
        master_volume_db: f32,
        bpm: f32,
        cx: &App,
    ) -> ProjectDocument {
        build(&Parts {
            project: &self.project,
            assets: &self.assets.borrow(),
            values,
            plugins,
            frozen: &self.frozen,
            master_volume_db,
            bpm,
            loop_range: self.loop_range(cx),
        })
    }

    /// Alle Audiodateien, die die Sitzung noch kennt, auch die, die nur Undo oder eine
    /// eingefrorene Spur braucht.
    pub fn known_files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = self.assets.borrow().paths().into_iter().collect();
        files.extend(self.frozen.paths());
        files.sort();
        files.dedup();
        files
    }

    /// Setzt den Namen des Projekts (er folgt der Projektdatei, ohne Undo).
    pub fn set_project_name(&mut self, name: &str) {
        name.clone_into(&mut self.project.name);
    }

    /// Stellt die Tabellen nach dem Speichern auf die neuen Orte der Dateien um. Die app bekommt
    /// mit dem nächsten Stand die neuen Pfade.
    pub fn relocate_files(&mut self, moved: &[Moved], cx: &mut Context<Self>) {
        if moved.is_empty() {
            return;
        }
        self.assets.borrow_mut().relocate(moved);
        self.frozen.relocate(moved);
        self.project_edited(cx);
    }

    /// Beginnt mit einem anderen Projekt: `document` mit den Dateien `assets`. Kein Edit, alles,
    /// was an Kennungen oder Dateien des alten hängt, geht.
    pub fn replace_document(
        &mut self,
        document: &ProjectDocument,
        assets: AssetTable,
        cx: &mut Context<Self>,
    ) {
        self.cancel_rename(cx);
        self.epoch += 1;
        // Gedehnte Dateien des alten Projekts darf kein Aufräumen mehr anfassen.
        self.stretcher.forget_all();
        self.menu.take_color();
        self.drop_picker();
        self.menu.close();
        self.lane_menu = None;
        self.selected = None;
        self.track_sel = None;
        self.drag = None;
        self.col_drag = None;
        self.volume_drag = None;
        self.volume_hover = None;
        self.row_press = None;
        self.imported.clear();
        self.monitored.clear();
        self.freezing.clear();
        self.frozen_ids.clear();
        self.collapsed = Collapsed::default();
        self.lanes_shown = LanesShown::default();
        self.sidebar = Sidebar::default();
        self.sends = SendsView::default();
        self.insert_window = SlotWindow::default();
        self.send_window = SlotWindow::default();
        self.chord_choice = None;
        self.pad_panel = pads::PadPanel::default();
        *self.assets.borrow_mut() = assets;
        self.retimer = Retimer::default();
        self.project = loaded(document.project.clone());
        self.frozen = FrozenTracks::take_from(&mut self.project);
        let values = crate::persist::document::fx_values(&self.project, &document.inserts);
        self.frozen.set_leads(Leads::read(&self.project, &values));
        // Eingefroren gilt nur beim Tempo der Datei, das alte Projekt hatte ein anderes.
        self.tempo_bpm = self.project.tempo_map.tempo_at(Tick::ZERO) as f32;
        let range = self.project.loop_range;
        self.timeline.update(cx, |timeline, cx| {
            timeline.reset_for_project(range, cx);
            timeline.set_frozen(Arc::new(HashSet::new()), cx);
        });
        self.scroll.from_timeline(0.0);
        self.project_edited(cx);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gpui::TestAppContext;
    use rustdaw_model::{ClipContent, ProjectDocument, TrackKind};

    use super::*;
    use crate::song::demo::{demo_project, empty_project};
    use crate::song::freeze::{FrozenTrack, track_hash};
    use crate::song::import::{Anchor, AssetTable};
    use crate::theme::Theme;

    fn empty_document() -> ProjectDocument {
        ProjectDocument {
            project: empty_project(),
            assets: Vec::new(),
            inserts: Vec::new(),
            beat: Vec::new(),
            plugins: Vec::new(),
            master_volume_db: 0.0,
        }
    }

    #[gpui::test]
    fn another_project_takes_no_clipboard_along(cx: &mut TestAppContext) {
        let (page, cx) =
            cx.add_window_view(|_, cx| SongPage::with_project(demo_project(), Theme::dark(), cx));
        page.update(cx, |page, cx| {
            let track = page.project().tracks[0].id;
            let clip = page.project().tracks[0].clips[0].id;
            page.select_clip(track, clip, cx);
            page.copy_clips(cx);
            assert!(page.timeline.read(cx).has_clipboard());

            page.replace_document(&empty_document(), AssetTable::new(), cx);
            assert!(!page.timeline.read(cx).has_clipboard());
            assert_eq!(page.selected(), None);
            assert!(page.project().tracks.is_empty());
        });
    }

    /// Ein Clip, den ein früherer Tempo Wechsel gekürzt hat, sieht aus wie einer, den der Nutzer
    /// gekürzt hat. Beim Öffnen bleibt er, wie er gespeichert ist.
    #[gpui::test]
    fn opening_never_changes_the_length_of_a_clip(cx: &mut TestAppContext) {
        let mut document = empty_document();
        document.project = demo_project();
        document.project.tempo_map.set_tempo(Tick::ZERO, 150.25);
        let tracks = document.project.tracks.clone();
        let (page, cx) =
            cx.add_window_view(|_, cx| SongPage::with_project(empty_project(), Theme::dark(), cx));
        page.update(cx, |page, cx| {
            let assets = AssetTable::seeded_from(&document.project);
            page.replace_document(&document, assets, cx);
            page.set_tempo(150.25, cx);
            for (new, old) in page.project().tracks.iter().zip(&tracks) {
                assert_eq!(new.clips, old.clips);
            }
        });
    }

    /// Eingefroren gespeichert, eingefroren geöffnet: das Modell der Seite bleibt sauber, der
    /// Stand lebt in ihrer Tabelle.
    #[gpui::test]
    fn frozen_tracks_survive_saving_and_opening(cx: &mut TestAppContext) {
        let (page, cx) =
            cx.add_window_view(|_, cx| SongPage::with_project(demo_project(), Theme::dark(), cx));
        page.update(cx, |page, cx| {
            let bpm = page.project().tempo_map.tempo_at(Tick::ZERO) as f32;
            let ids: Vec<TrackId> = page.project().tracks.iter().map(|t| t.id).collect();
            let (kept, stale) = (ids[0], ids[1]);
            for (id, hash) in [
                (
                    kept,
                    track_hash(page.project(), kept, &Leads::default()).unwrap(),
                ),
                (stale, 7),
            ] {
                page.frozen.insert(
                    id,
                    FrozenTrack {
                        path: "/x/render.wav".into(),
                        hash,
                        bpm,
                        frames: 48_000,
                        sample_rate: 48_000,
                    },
                );
            }
            page.set_tempo(bpm, cx);
            page.refresh_frozen(cx);
            assert!(page.is_frozen(kept) && !page.is_frozen(stale));

            let save = |page: &SongPage, cx: &App| {
                page.project_document(&FxValues::default(), Vec::new(), 0.0, bpm, cx)
            };
            let document = save(page, cx);
            let frozen: Vec<TrackId> = document
                .project
                .tracks
                .iter()
                .filter(|t| t.frozen.is_some())
                .map(|t| t.id)
                .collect();
            assert_eq!(frozen, [kept], "Veraltetes steht nicht in der Datei");

            page.replace_document(&empty_document(), AssetTable::new(), cx);
            assert!(page.frozen_ids().is_empty());
            page.replace_document(&document, AssetTable::new(), cx);
            assert!(page.is_frozen(kept) && !page.is_frozen(stale));
            assert!(page.project().tracks.iter().all(|t| t.frozen.is_none()));
            assert_eq!(save(page, cx), document);
            page.unfreeze(kept, cx);
            assert!(!page.is_frozen(kept));
        });
    }

    /// Länge und Offset folgen dem Tempo und stehen im Hash der eingefrorenen Datei: weg und
    /// zurück, Speichern und Öffnen treffen jeden Tick wieder.
    #[gpui::test]
    fn retimed_clips_keep_their_track_frozen(cx: &mut TestAppContext) {
        let mut project = demo_project();
        project.tempo_map.set_tempo(Tick::ZERO, 121.300_000_1);
        let (page, cx) =
            cx.add_window_view(|_, cx| SongPage::with_project(project, Theme::dark(), cx));
        page.update(cx, |page, cx| {
            let track = page.project().tracks[0].id;
            let audio = page.project().tracks[0].clips[0].clone();
            assert!(matches!(audio.content, ClipContent::Audio { .. }));
            let bpm = 133.7;
            page.set_tempo(bpm, cx);
            assert_ne!(page.project().tracks[0].clips[0].length, audio.length);
            let frozen = FrozenTrack {
                path: "/x/render.wav".into(),
                hash: track_hash(page.project(), track, &Leads::default()).unwrap(),
                bpm,
                frames: 48_000,
                sample_rate: 48_000,
            };
            page.frozen.insert(track, frozen);
            page.refresh_frozen(cx);
            for away in [90.1, 133.8, 249.9] {
                page.set_tempo(away, cx);
                assert!(!page.is_frozen(track));
                page.set_tempo(bpm, cx);
                assert!(page.is_frozen(track), "zurück von {away}");
            }
            let document = page.project_document(&FxValues::default(), Vec::new(), 0.0, bpm, cx);
            page.replace_document(&document, AssetTable::new(), cx);
            page.set_tempo(bpm, cx);
            assert!(page.is_frozen(track), "nach dem Öffnen");
        });
    }

    #[gpui::test]
    fn a_job_of_the_old_project_changes_nothing(cx: &mut TestAppContext) {
        let (page, cx) = cx.add_window_view(|_, cx| SongPage::new(Theme::dark(), cx));
        page.update(cx, |page, cx| {
            page.add_track(TrackKind::Audio, cx);
            page.import_on_new_track(
                PathBuf::from("/x/take.wav"),
                Anchor::Starts(Tick::ZERO),
                "Take".to_owned(),
                cx,
            );
            assert!(page.is_busy());
            page.replace_document(&empty_document(), AssetTable::new(), cx);
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(!page.is_busy());
            assert!(page.project().tracks.is_empty());
        });
    }
}
