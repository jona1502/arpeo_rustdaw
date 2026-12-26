//! Stems auf der Song Seite (ADR 0048, Nachtrag): die Shell entscheidet im Hintergrund
//! ([`crate::song::stems`]), die Seite verschiebt oder dehnt alle Clips gemeinsam.

use rustdaw_model::ClipContent;

use super::*;
use crate::history::Edit;
use crate::song::align::tempo_map_at;
use crate::song::import::Probed;
use crate::song::stems::{
    StemAction, StemPlan, StemShift, place_stems, placed, shared_audible, stretched_place,
    untouched,
};
use crate::tempo_detect::BeatInfo;
use crate::timeline::edit::ClipEditKind;
use crate::timeline::group::GroupClipEdit;
use crate::transport::bpm_label;

/// Eine gemeinsame Dehnung, die im Hintergrund läuft.
struct StemStretch {
    clips: Vec<ClipId>,
    sources: Vec<PathBuf>,
    ratio: f64,
    bpm: f64,
    beats: Option<BeatInfo>,
    /// Wo sie lagen, als die Dehnung begann.
    places: Vec<ClipPlace>,
}

impl SongPage {
    /// Legt die Stems beim Tempo `bpm` gemeinsam auf den Takt und wendet das an, ohne es zu
    /// melden: die Shell zeichnet es zusammen mit dem Tempo auf. `None`, wenn sie nach `plan`
    /// bleiben sollen.
    pub fn apply_stems(
        &mut self,
        bpm: f64,
        plan: &StemPlan,
        cx: &mut Context<Self>,
    ) -> Option<StemShift> {
        let StemAction::Align(Some(beats)) = &plan.action else {
            return None;
        };
        let map = tempo_map_at(&self.project, bpm);
        let shift = place_stems(
            &self.project,
            &map,
            &self.assets.borrow(),
            &plan.clips,
            beats,
        );
        if let StemShift::Moved(edits) = &shift {
            for edit in edits {
                edit.apply_project(&mut self.project);
            }
            self.project_edited(cx);
        }
        Some(shift)
    }

    /// Dehnt alle Stems im selben Verhältnis und legt sie danach gemeinsam auf den Takt, als ein
    /// Undo Schritt. Misslingt eine Datei, bleiben alle, wie sie sind.
    pub fn start_stem_stretch(
        &mut self,
        clips: &[ClipId],
        source_bpm: f64,
        project_bpm: f64,
        beats: Option<BeatInfo>,
        cx: &mut Context<Self>,
    ) {
        let targets = self.align_targets(clips);
        let Some(ratio) = stretch_ratio(source_bpm, project_bpm) else {
            return;
        };
        if targets.len() != clips.len() {
            return;
        }
        let algo = StretchAlgo::Beats;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let mut files = Vec::new();
        for (_, source) in &targets {
            self.stretch_serial += 1;
            let unique = unique.wrapping_add(self.stretch_serial);
            let stem = crate::song::import::name_from_path(source);
            let name = stretched_file_name(&stem, source_bpm, project_bpm, algo, unique);
            files.push((source.clone(), name));
        }
        let (stretcher, probe) = (self.stretcher.clone(), self.probe.clone());
        let work = async move {
            let mut paths = Vec::new();
            for (source, name) in &files {
                paths.push(stretcher.stretch(source, ratio, algo, name)?);
            }
            Ok::<_, String>(probe_files(probe.as_ref(), &paths))
        };
        let job = StemStretch {
            clips: clips.to_vec(),
            sources: targets.into_iter().map(|(_, path)| path).collect(),
            ratio,
            bpm: project_bpm,
            beats,
            places: self.clip_places(clips),
        };
        self.background_job(
            work,
            move |page, result, cx| {
                let done = result.and_then(|probed| page.finish_stem_stretch(&job, probed, cx));
                cx.emit(SongEvent::Status(done.unwrap_or_else(|e| {
                    format!("Stems nicht gedehnt, alle bleiben unverändert: {e}")
                })));
            },
            cx,
        );
    }

    /// Zweiter Teil von [`SongPage::start_stem_stretch`] im UI Thread.
    fn finish_stem_stretch(
        &mut self,
        job: &StemStretch,
        probed: Vec<Probed>,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        const CHANGED: &str = "inzwischen bearbeitet";
        // Bei einem anderen Tempo passt weder die Dehnung noch der Platz.
        if self.start_tempo() != job.bpm as f32 {
            return Err("Tempo inzwischen geändert".to_owned());
        }
        if !self.moved_since(&job.places).is_empty() {
            return Err(CHANGED.to_owned());
        }
        let mut infos = Vec::new();
        for file in probed {
            let info = file
                .result
                .map_err(|_| "gedehnte Datei nicht lesbar".to_owned())?;
            infos.push((file.path, info));
        }
        let place = {
            let assets = self.assets.borrow();
            let stems = untouched(&self.project, &assets, &job.clips).ok_or(CHANGED)?;
            let same = stems.iter().zip(&job.sources).all(|(s, p)| s.1.path == *p);
            let start = stems.first().filter(|_| same).ok_or(CHANGED)?.0.clip.start;
            let map = tempo_map_at(&self.project, job.bpm);
            let audible = shared_audible(&stems);
            stretched_place(&map, start, audible, job.beats.as_ref(), job.ratio)
        };
        let map = tempo_map_at(&self.project, job.bpm);
        let mut edits = Vec::new();
        for (clip, (path, info)) in job.clips.iter().zip(infos) {
            let mut assets = self.assets.borrow_mut();
            let mut edit = plan_stretch(&self.project, &mut assets, *clip, path, info, job.ratio)
                .ok_or(CHANGED)?;
            let after = edit.after.take().ok_or(CHANGED)?;
            let ClipContent::Audio { asset, .. } = after.clip.content else {
                return Err(CHANGED.to_owned());
            };
            let asset = assets.get(asset).ok_or(CHANGED)?;
            edit.after = Some(placed(&map, asset, place, after));
            edits.push(edit);
        }
        let edit = GroupClipEdit {
            kind: ClipEditKind::Stretch,
            edits,
        };
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::ClipGroupEdit(Box::new(edit)));
        self.project_edited(cx);
        Ok(format!(
            "{} Stems gemeinsam auf {} BPM gedehnt",
            job.clips.len(),
            bpm_label(job.bpm as f32)
        ))
    }
}
