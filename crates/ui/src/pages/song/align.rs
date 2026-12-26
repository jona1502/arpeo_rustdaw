//! Auf den Takt ausrichten auf der Song Seite: die Shell fragt die Schläge im Hintergrund, die
//! Seite rechnet die Edits ([`crate::song::align`]) und wendet sie an.

use std::path::Path;

use rustdaw_model::ClipContent;

use super::*;
use crate::history::Edit;
use crate::song::align::{align_edit, beats_per_bar, is_reliable, tempo_map_at};
use crate::song::import::clip_audio_path;
use crate::tempo_detect::ClipBeats;
use crate::timeline::edit::ClipEditKind;
use crate::timeline::group::GroupClipEdit;

/// Ergebnis von [`SongPage::apply_alignment`].
#[derive(Clone, Debug, PartialEq)]
pub struct AlignOutcome {
    /// Der angewendete Edit, `None` wenn sich nichts ändert.
    pub edit: Option<GroupClipEdit>,
    /// Zahl der verschobenen Clips.
    pub aligned: usize,
    /// Zahl der Clips ohne sichere Schläge (sie bleiben).
    pub unsure: usize,
}

/// Wo ein Clip lag, als eine Auswertung im Hintergrund begann.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipPlace {
    clip: ClipId,
    track: TrackId,
    start: Tick,
    offset: Tick,
    length: Tick,
}

impl SongPage {
    /// Wo die Clips `clips` jetzt liegen, für [`SongPage::moved_since`].
    pub fn clip_places(&self, clips: &[ClipId]) -> Vec<ClipPlace> {
        let all = self.project.tracks.iter();
        all.flat_map(|t| t.clips.iter().map(|c| (t.id, c)))
            .filter(|(_, c)| clips.contains(&c.id))
            .map(|(track, c)| ClipPlace {
                clip: c.id,
                track,
                start: c.start,
                offset: c.offset,
                length: c.length,
            })
            .collect()
    }

    /// Welche der Clips in `places` seitdem anders liegen, gekürzt oder geteilt sind (oder fehlen). Ihre Lage hat der Nutzer
    /// bestimmt, ein spätes Ergebnis verschiebt sie nicht mehr.
    pub fn moved_since(&self, places: &[ClipPlace]) -> Vec<ClipId> {
        let clips: Vec<ClipId> = places.iter().map(|p| p.clip).collect();
        let now = self.clip_places(&clips);
        let moved = places.iter().filter(|p| !now.contains(p));
        moved.map(|p| p.clip).collect()
    }

    /// Die Clips des letzten Imports, die es noch gibt.
    pub fn imported_clips(&self) -> Vec<ClipId> {
        let assets = self.assets.borrow();
        self.imported
            .iter()
            .copied()
            .filter(|c| clip_audio_path(&self.project, &assets, *c).is_some())
            .collect()
    }

    /// Die Clips, die die Tempo Erkennung der Datei `path` ausrichtet: der gewählte Clip, wenn er
    /// diese Datei hat, sonst der erste Clip mit ihr.
    pub fn tempo_target_clips(&self, path: &Path) -> Vec<ClipId> {
        let assets = self.assets.borrow();
        let has = |c: ClipId| clip_audio_path(&self.project, &assets, c).as_deref() == Some(path);
        if let Some((_, clip)) = self.selected
            && has(clip)
        {
            return vec![clip];
        }
        self.project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| c.id)
            .find(|c| has(*c))
            .into_iter()
            .collect()
    }

    /// Von den Clips `clips` die Audio Clips mit Datei, mit ihrem Pfad.
    pub fn align_targets(&self, clips: &[ClipId]) -> Vec<(ClipId, PathBuf)> {
        let assets = self.assets.borrow();
        clips
            .iter()
            .filter_map(|c| Some((*c, clip_audio_path(&self.project, &assets, *c)?)))
            .collect()
    }

    /// Von den Clips `clips` die Audio Clips mit Datei und Dauer, für das Anpassen beim Import.
    pub fn warp_targets(&self, clips: &[ClipId]) -> Vec<crate::song::warp::WarpTarget> {
        let assets = self.assets.borrow();
        clips
            .iter()
            .filter_map(|c| {
                let clip = self
                    .project
                    .tracks
                    .iter()
                    .flat_map(|t| &t.clips)
                    .find(|x| x.id == *c)?;
                let ClipContent::Audio { asset, .. } = clip.content else {
                    return None;
                };
                let info = assets.get(asset)?;
                Some(crate::song::warp::WarpTarget {
                    clip: *c,
                    path: info.path.clone(),
                    duration_seconds: info.duration_seconds,
                })
            })
            .collect()
    }

    /// Ob das Projekt außer den Clips `clips` noch Audio Clips hat (dann ist es nicht leer und
    /// sein Tempo gilt).
    pub fn has_audio_besides(&self, clips: &[ClipId]) -> bool {
        self.project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .any(|c| matches!(c.content, ClipContent::Audio { .. }) && !clips.contains(&c.id))
    }

    /// Schläge je Takt der Taktart in Takt 1.
    pub fn bar_beats(&self) -> u32 {
        beats_per_bar(self.project.tempo_map.time_sig_at_bar(1))
    }

    /// Befehl "Auf Takt ausrichten": meldet die gewählten Clips der Shell.
    pub fn align_to_beat(&mut self, cx: &mut Context<Self>) {
        let mut clips = self.timeline.read(cx).selected_ids().to_vec();
        if clips.is_empty() {
            clips.extend(self.selected.map(|(_, clip)| clip));
        }
        if !self.refuse_comp_clips(&clips, cx) {
            cx.emit(SongEvent::AlignRequest(clips));
        }
    }

    /// Richtet die Clips nach ihren Schlägen aus (Tempo `bpm`) und wendet den Edit an, ohne ihn
    /// zu melden: die Shell zeichnet ihn auf, zusammen mit einer Tempo Änderung oder allein.
    pub fn apply_alignment(
        &mut self,
        bpm: f64,
        found: &[ClipBeats],
        cx: &mut Context<Self>,
    ) -> AlignOutcome {
        let map = tempo_map_at(&self.project, bpm);
        let mut edits = Vec::new();
        let mut unsure = 0;
        {
            let assets = self.assets.borrow();
            for item in found {
                let beats = item.beats.filter(is_reliable);
                let asset = self
                    .project
                    .tracks
                    .iter()
                    .flat_map(|t| &t.clips)
                    .find(|c| c.id == item.clip)
                    .and_then(|c| match c.content {
                        ClipContent::Audio { asset, .. } => assets.get(asset),
                        ClipContent::Midi { .. } => None,
                    });
                let (Some(beats), Some(asset)) = (beats, asset) else {
                    unsure += 1;
                    continue;
                };
                edits.extend(align_edit(&self.project, &map, asset, item.clip, &beats));
            }
        }
        let aligned = edits.len();
        let edit = (!edits.is_empty()).then_some(GroupClipEdit {
            kind: ClipEditKind::Align,
            edits,
        });
        if let Some(edit) = &edit {
            edit.apply_project(&mut self.project);
            self.project_edited(cx);
        }
        AlignOutcome {
            edit,
            aligned,
            unsure,
        }
    }
}
