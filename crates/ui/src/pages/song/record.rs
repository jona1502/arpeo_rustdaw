//! Fertige Aufnahmen auf der Song Seite (ADR 0027): die Dateien werden zu Clips oder Takes auf
//! ihren Spuren, eine einseitige Stereo Aufnahme auf Wunsch zu Mono.

use std::path::PathBuf;

use gpui::Context;
use rustdaw_model::{Tick, TrackId};

use super::{SongEvent, SongPage};
use crate::history::Edit;
use crate::link::{Heard, TrackFile};
use crate::song::as_mono::{AsMonoEdit, MonoSwap};
use crate::song::import::{
    AssetInfo, AudioInfo, Probed, RecordedFile, plan_recordings, probe_files,
};
use crate::song::loop_takes::LoopTiming;
use crate::song::page_logic::recording_status;
use crate::song::record_place::{TakeTiming, place};
use crate::song::record_status::{Landed, OneSided, landed_status, one_sided, uses};

/// Welche Dateien eine Aufnahme brachte.
#[derive(Clone, Debug, PartialEq)]
pub enum TakeFiles {
    /// Eine für alle scharfen Audio Spuren.
    Armed(PathBuf),
    /// Je Spur ihre eigene.
    Tracks(Vec<TrackFile>),
}

/// Eine beendete Aufnahme und wo sie hingehört.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeJob {
    /// Die Dateien.
    pub files: TakeFiles,
    /// Wie sie zeitlich zur Wiedergabe lagen.
    pub timing: TakeTiming,
    /// Punch Bereich beim Start der Aufnahme.
    pub punch: Option<(Tick, Tick)>,
    /// Schleifenbereich beim Start der Aufnahme.
    pub looped: Option<(Tick, Tick)>,
    /// Hinweis zu den Dateien (verlorene Samples, Fehler des Eingangs).
    pub note: Option<String>,
}

impl SongPage {
    /// Legt eine fertige Aufnahme (ADR 0027) als Clips auf ihre Spuren, ab ihrem Start. Wie bei
    /// einer Ablage ist das ein Undo Schritt, aber ohne Tempo Frage.
    pub fn import_recording(&mut self, job: TakeJob, cx: &mut Context<Self>) {
        let probe = self.probe.clone();
        let paths: Vec<PathBuf> = match &job.files {
            TakeFiles::Armed(path) => vec![path.clone()],
            TakeFiles::Tracks(files) => files.iter().map(|f| f.path.clone()).collect(),
        };
        self.background_job(
            async move { probe_files(probe.as_ref(), &paths) },
            move |page, probed, cx| page.finish_recording(probed, job, cx),
            cx,
        );
    }

    /// Zweiter Teil von [`SongPage::import_recording`] im UI Thread.
    pub(super) fn finish_recording(
        &mut self,
        probed: Vec<Probed>,
        job: TakeJob,
        cx: &mut Context<Self>,
    ) {
        let (files, heard): (Vec<RecordedFile>, Vec<Heard>) = match &job.files {
            TakeFiles::Armed(_) => probed
                .into_iter()
                .map(|p| (RecordedFile::for_armed(&self.project, p), Heard::Signal))
                .unzip(),
            TakeFiles::Tracks(tracks) => probed
                .into_iter()
                .zip(tracks)
                .map(|(probed, file)| {
                    let recorded = RecordedFile {
                        probed,
                        tracks: vec![file.track],
                        name: Some(file.name.clone()),
                    };
                    (recorded, file.heard)
                })
                .unzip(),
        };
        let landed: Vec<(Landed, PathBuf)> = files
            .iter()
            .zip(heard)
            .filter(|(f, _)| f.probed.result.is_ok())
            .flat_map(|(f, heard)| {
                f.tracks.iter().map(move |&track| {
                    let name = f.clip_name();
                    (Landed { track, name, heard }, f.probed.path.clone())
                })
            })
            .filter(|(l, _)| self.project.track(l.track).is_some())
            .collect();
        let extra = match self.take_recording(files, &job, cx) {
            Ok(extra) => extra,
            Err(why) => {
                self.clear_live_take(cx);
                let text = [Some(why), job.note].into_iter().flatten();
                let text = text.collect::<Vec<_>>().join(". ");
                cx.emit(SongEvent::Status(text));
                self.project_edited(cx);
                return;
            }
        };
        // Der echte Clip steht jetzt am selben Platz: die wachsende Anzeige geht.
        self.clear_live_take(cx);
        let sided = {
            let assets = self.assets.borrow();
            let list: Vec<Landed> = landed.iter().map(|(l, _)| l.clone()).collect();
            one_sided(&self.project, &list, |l| {
                let (_, path) = landed.iter().find(|(x, _)| x == l)?;
                assets.id_of(path)
            })
        };
        let list: Vec<Landed> = landed.into_iter().map(|(l, _)| l).collect();
        let text = landed_status(&list, extra.as_deref(), job.note.as_deref());
        cx.emit(SongEvent::Status(text));
        if !sided.is_empty() {
            cx.emit(SongEvent::OneSided(sided));
        }
        self.project_edited(cx);
    }

    /// Macht aus den Dateien Takes (Loop Aufnahme, ADR 0038) oder Clips. `Ok` mit dem, was die
    /// Meldung noch sagen soll, `Err` mit dem Grund, wenn nichts entstand.
    fn take_recording(
        &mut self,
        files: Vec<RecordedFile>,
        job: &TakeJob,
        cx: &mut Context<Self>,
    ) -> Result<Option<String>, String> {
        let timing = job.timing;
        if let Some(range) = job.looped {
            let looped = LoopTiming {
                range,
                start: timing.start,
                lead_seconds: timing.lead_micros as f64 / 1e6,
                wait_seconds: timing.wait_micros as f64 / 1e6,
            };
            if let Some(text) = self.finish_loop_recording(&files, looped, job.punch, cx) {
                return Ok(Some(text));
            }
        }
        // Latenzausgleich: der Clip beginnt um Ein plus Ausgabe Latenz früher.
        let at = place(&self.project, timing);
        let mut assets = self.assets.borrow_mut();
        let plan = plan_recordings(&mut self.project, &mut assets, files, at, job.punch);
        drop(assets);
        let edit = plan
            .edit
            .ok_or_else(|| recording_status(job.punch.is_some()))?;
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::ImportAudio(Box::new(edit)));
        Ok(None)
    }

    /// "Als Mono" für einseitige Stereo Aufnahmen: schreibt die belegte Seite als eigene Datei
    /// und tauscht sie ein, ein Undo Schritt. Die Stereo Datei bleibt.
    pub fn record_as_mono(&mut self, found: Vec<OneSided>, cx: &mut Context<Self>) {
        let assets = self.assets.borrow();
        let jobs: Vec<(OneSided, PathBuf)> = found
            .into_iter()
            .filter(|f| uses(&self.project, f.track, f.asset))
            .filter_map(|f| {
                let path = assets.get(f.asset)?.path.clone();
                Some((f, path))
            })
            .collect();
        drop(assets);
        if jobs.is_empty() {
            cx.emit(SongEvent::Status("Die Aufnahme gibt es nicht mehr".into()));
            return;
        }
        let probe = self.probe.clone();
        self.background_job(
            async move {
                jobs.into_iter()
                    .map(|(found, path)| {
                        let made = probe.mono_copy(&path, found.side).and_then(|mono| {
                            let info = probe.probe(&mono).map_err(|e| format!("{e:?}"))?;
                            Ok((mono, info))
                        });
                        (found, made)
                    })
                    .collect::<Vec<_>>()
            },
            |page, made, cx| page.finish_as_mono(made, cx),
            cx,
        );
    }

    /// Zweiter Teil von [`SongPage::record_as_mono`] im UI Thread.
    fn finish_as_mono(
        &mut self,
        made: Vec<(OneSided, Result<(PathBuf, AudioInfo), String>)>,
        cx: &mut Context<Self>,
    ) {
        let mut swaps = Vec::new();
        let mut failed = None;
        for (found, result) in made {
            let (path, info) = match result {
                Ok(made) => made,
                Err(why) => {
                    failed = Some(format!("{} nicht als Mono: {why}", found.name));
                    continue;
                }
            };
            // Inzwischen kann ein Undo die Aufnahme genommen haben.
            let Some(track) = self.project.track(found.track) else {
                continue;
            };
            let from = track.input;
            let mut assets = self.assets.borrow_mut();
            let nominal = assets.get(found.asset).map(|a| a.nominal_ticks);
            let (Some(nominal_ticks), true) =
                (nominal, uses(&self.project, found.track, found.asset))
            else {
                continue;
            };
            let mono = assets.register(AssetInfo {
                path,
                duration_seconds: info.duration_seconds,
                nominal_ticks,
                peaks: info.peaks,
                detail: info.detail,
            });
            swaps.push(MonoSwap {
                track: found.track,
                name: found.name,
                stereo: found.asset,
                mono,
                from,
                to: Some(found.input),
            });
        }
        let text = match (failed, swaps.as_slice()) {
            (Some(why), _) => why,
            (None, []) => "Die Aufnahme gibt es nicht mehr".to_owned(),
            (None, [one]) => format!(
                "{} liegt jetzt mittig, die Spur nimmt ab jetzt {} auf",
                one.name,
                one.to.map_or_else(String::new, |i| i.label())
            ),
            (None, many) => format!("{} Aufnahmen liegen jetzt mittig", many.len()),
        };
        if !swaps.is_empty() {
            let edit = AsMonoEdit { swaps };
            edit.apply_project(&mut self.project);
            cx.emit(SongEvent::AsMono(Box::new(edit)));
        }
        cx.emit(SongEvent::Status(text));
        self.project_edited(cx);
    }

    /// Öffnet die Wahl des Eingangs der Spur bei `at`, die Liste zeigt die Shell.
    pub(crate) fn choose_input(
        &mut self,
        track: TrackId,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        cx.emit(SongEvent::InputMenu { track, at });
    }
}

#[cfg(test)]
#[path = "record_tests.rs"]
mod tests;
