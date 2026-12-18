//! Spur einfrieren auf der Song Seite (ADR 0043): Auftrag an die app im Hintergrund, Fortschritt
//! in der Statuszeile, Zustand je Spur und Auftauen. Die Rechnung steht in
//! [`crate::song::freeze`].
//!
//! Gilt eine Bearbeitung der Spur, passt der Hash der Datei nicht mehr: die Spur läuft wieder
//! live, die Seite meldet es einmal in der Statuszeile (siehe [`SongPage::refresh_frozen`]). Ein
//! Undo, das den Inhalt zurückbringt, friert sie wieder ein, die Datei ist ja noch da.

use std::collections::HashSet;
use std::time::Duration;

use super::*;
use crate::song::freeze::{
    FreezeProgress, FreezeRequest, FrozenFile, FrozenTrack, SlotValues, TrackFreezer,
    freeze_blocker, frozen_file_name, progress_text, track_hash,
};

/// Wie oft der Hintergrund Task den Fortschritt in die Statuszeile schreibt.
const PROGRESS_POLL: Duration = Duration::from_millis(250);

impl SongPage {
    /// Setzt das Einfrieren (siehe [`TrackFreezer`]). Vorgabe: friert nichts ein.
    pub fn set_track_freezer(&mut self, freezer: Arc<dyn TrackFreezer>) {
        self.freezer = freezer;
    }

    /// Die Spuren, die gerade eingefroren sind (Datei passt zu Inhalt und Tempo).
    pub fn frozen_ids(&self) -> &HashSet<TrackId> {
        &self.frozen_ids
    }

    /// Ob die Spur eingefroren ist.
    pub fn is_frozen(&self, track: TrackId) -> bool {
        self.frozen_ids.contains(&track)
    }

    /// Warum die Spur sich nicht einfrieren lässt, `None` wenn es geht.
    pub fn freeze_blocker(&self, track: TrackId) -> Option<String> {
        if self.freezing.contains(&track) {
            return Some("Die Spur wird gerade eingefroren".to_owned());
        }
        let assets = self.assets.borrow();
        freeze_blocker(&self.project, track, |a| assets.get(a).is_some())
    }

    /// Das Tempo der Transportleiste. Die Datei einer eingefrorenen Spur gilt nur bei dem Tempo,
    /// bei dem sie entstand. Die Shell meldet es vor jedem Takt, ein gleiches Tempo kostet nichts.
    pub fn set_tempo(&mut self, bpm: f32, cx: &mut Context<Self>) {
        if self.tempo_bpm.to_bits() != bpm.to_bits() {
            self.tempo_bpm = bpm;
            self.sync_tempo_map(bpm, cx);
            self.refresh_frozen(cx);
        }
    }

    /// Menüeintrag oder Befehl "Spur einfrieren": prüft, ob es geht, und fragt die Shell nach den
    /// Reglerwerten der Inserts (`SongEvent::FreezeRequest`), die das Modell nicht kennt.
    pub fn request_freeze(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if let Some(reason) = self.freeze_blocker(track) {
            cx.emit(SongEvent::Status(format!(
                "Einfrieren nicht möglich: {reason}"
            )));
        } else {
            cx.emit(SongEvent::FreezeRequest(track));
        }
    }

    /// Rendert die Spur in einem Hintergrund Task. `params` sind die Reglerwerte der Inserts,
    /// `bpm` das Tempo der Transportleiste. Der Fortschritt steht in der Statuszeile, danach
    /// gilt die Spur als eingefroren.
    pub fn start_freeze(
        &mut self,
        track: TrackId,
        params: Vec<SlotValues>,
        bpm: f32,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = self.freeze_blocker(track) {
            cx.emit(SongEvent::Status(format!(
                "Einfrieren nicht möglich: {reason}"
            )));
            return;
        }
        let snapshot = build_snapshot(
            0,
            &self.project,
            &self.assets.borrow(),
            bpm,
            self.loop_range(cx),
        );
        // Der Hash gilt für das Projekt der Seite, wie `refresh_frozen` ihn prüft.
        let Some(hash) = track_hash(&self.project, track) else {
            return;
        };
        let name = self
            .project
            .track(track)
            .map_or_else(String::new, |t| t.name.clone());
        let request = FreezeRequest {
            project: snapshot.project,
            assets: snapshot.assets,
            track,
            params,
            file_name: frozen_file_name(track, hash),
        };
        self.freezing.insert(track);
        let progress = FreezeProgress::new();
        cx.emit(SongEvent::Status(progress_text(&name, 0.0)));
        let freezer = self.freezer.clone();
        let job_progress = progress.clone();
        let work = cx.background_spawn(async move { freezer.freeze(&request, &job_progress) });
        // Zeigt den Fortschritt, bis die Arbeit fertig ist (dann endet die Schleife von selbst).
        let ticker_name = name.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_POLL).await;
                let fraction = progress.get();
                let alive = this
                    .update(cx, |page, cx| {
                        if !page.freezing.contains(&track) {
                            return false;
                        }
                        cx.emit(SongEvent::Status(progress_text(&ticker_name, fraction)));
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |page, cx| {
                page.finish_freeze(track, name, hash, bpm, result, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Zweiter Teil von [`SongPage::start_freeze`] im UI Thread.
    fn finish_freeze(
        &mut self,
        track: TrackId,
        name: String,
        hash: u64,
        bpm: f32,
        result: Result<FrozenFile, String>,
        cx: &mut Context<Self>,
    ) {
        self.freezing.remove(&track);
        let text = match result {
            Err(e) => format!("Einfrieren fehlgeschlagen: {e}"),
            Ok(file) => {
                // Hat sich die Spur während des Renderns geändert, passt die Datei nicht mehr.
                if track_hash(&self.project, track) != Some(hash) {
                    format!("Spur {name} wurde beim Einfrieren bearbeitet, bitte erneut einfrieren")
                } else {
                    self.frozen.insert(
                        track,
                        FrozenTrack {
                            path: file.path,
                            hash,
                            bpm_bits: bpm.to_bits(),
                            frames: file.frames,
                            sample_rate: file.sample_rate,
                        },
                    );
                    self.tempo_bpm = bpm;
                    self.refresh_frozen(cx);
                    format!("Spur {name} eingefroren")
                }
            }
        };
        cx.emit(SongEvent::Status(text));
        cx.notify();
    }

    /// Befehl "Auftauen": die Spur läuft sofort wieder live, die Inserts wirken wieder.
    pub fn unfreeze(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if self.frozen.remove(track).is_none() {
            return;
        }
        let name = self
            .project
            .track(track)
            .map_or_else(String::new, |t| t.name.clone());
        self.refresh_frozen(cx);
        cx.emit(SongEvent::Status(format!("Spur {name} aufgetaut")));
    }

    /// Rechnet neu, welche Spuren eingefroren sind, nach einer Änderung des Projekts, des
    /// Tempos oder des Zustands. Ändert sich etwas, steigt die Revision, damit die app einen
    /// neuen Stand bekommt, und die Zeitleiste tönt die Clips neu. Eine Spur, die eben noch
    /// eingefroren war und es nicht mehr ist, wird einmal gemeldet.
    pub(crate) fn refresh_frozen(&mut self, cx: &mut Context<Self>) {
        self.frozen.retain_existing(&self.project);
        let now = self.frozen.frozen_ids(&self.project, self.tempo_bpm);
        if now == self.frozen_ids {
            return;
        }
        let mut lost: Vec<TrackId> = self
            .frozen_ids
            .difference(&now)
            .copied()
            .filter(|t| self.frozen.get(*t).is_some())
            .collect();
        lost.sort();
        self.frozen_ids = now;
        self.revision = self.revision.wrapping_add(1);
        let ids = Arc::new(self.frozen_ids.clone());
        self.timeline
            .update(cx, |timeline, cx| timeline.set_frozen(ids, cx));
        if !lost.is_empty() {
            let names: Vec<String> = lost
                .iter()
                .filter_map(|id| self.project.track(*id))
                .map(|t| t.name.clone())
                .collect();
            cx.emit(SongEvent::Status(format!(
                "Spur {} bearbeitet: läuft wieder live (zum Einfrieren erneut einfrieren)",
                names.join(", ")
            )));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_freezer_refuses() {
        let req = FreezeRequest {
            project: Arc::new(Project::new("t")),
            assets: Vec::new(),
            track: TrackId(0),
            params: Vec::new(),
            file_name: "x.wav".into(),
        };
        assert!(NoFreezer.freeze(&req, &FreezeProgress::new()).is_err());
    }
}
