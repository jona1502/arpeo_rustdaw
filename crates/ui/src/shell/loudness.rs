//! Das Fenster "Loudness" in der Shell (ADR 0076): Messwerte verteilen, zurücksetzen, springen und
//! den ganzen Song im Hintergrund messen.

use super::*;
use crate::loudness::{SongLoudness, is_loudness};
use crate::popup::effect_logic;
#[cfg(test)]
use crate::popup::loudness_view::LoudnessView;
use crate::popup::loudness_view::{SongInfo, SongState};
use crate::song::export::{ExportProgress, ExportSettings};
use crate::song::playhead::song_length;

/// Abstand zweier Abfragen der Messwerte in Sekunden.
const POLL_SECS: f32 = 1.0 / 15.0;

/// Woran sich zeigt, dass der Song nach einer Messung anders klingt.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SoundKey {
    /// Stand des Projekts.
    revision: u64,
    /// Stand der Regler aller Effekte ohne die der Lautheitsmesser.
    knobs: u64,
    master_db: f32,
}

/// Was die Shell zum Lautheitsmesser hält.
#[derive(Default)]
pub(super) struct LoudnessHost {
    since: f32,
    /// Wie oft ein Regler eines Lautheitsmessers gedreht wurde, am Klang ändert das nichts.
    own: u64,
    /// Die laufende Messung des ganzen Songs.
    job: Option<ExportProgress>,
    /// Die letzte mit dem Stand, für den sie gilt.
    whole: Option<(Result<SongLoudness, String>, SoundKey)>,
}

impl LoudnessHost {
    /// Ein Regler der Art `kind` hat einen neuen Wert.
    pub(super) fn note_knob(&mut self, kind: FxKind) {
        if is_loudness(kind) {
            self.own = self.own.wrapping_add(1);
        }
    }

    fn state(&self, now: SoundKey) -> SongState {
        match (&self.job, &self.whole) {
            (Some(job), _) => SongState::Running(job.get()),
            (None, None) => SongState::Idle,
            (None, Some((Ok(result), key))) => SongState::Done {
                result: *result,
                stale: *key != now,
            },
            (None, Some((Err(why), _))) => SongState::Failed(why.clone()),
        }
    }
}

impl Shell {
    fn sound_key(&self, cx: &App) -> SoundKey {
        SoundKey {
            revision: self.song_page.read(cx).revision(),
            knobs: self
                .effects
                .values()
                .revision()
                .wrapping_sub(self.meters.own),
            master_db: self.chrome.master_db,
        }
    }

    /// Gibt den offenen Fenstern ihre Messwerte. Ohne offenes Fenster wird nichts gelesen, im
    /// Bypass bleiben die letzten Werte stehen.
    pub(super) fn sync_loudness(&mut self, now: Instant, dt: f32, cx: &mut Context<Self>) {
        self.meters.since += dt.max(0.0);
        if self.meters.since < POLL_SECS || self.effects.open_loudness().next().is_none() {
            return;
        }
        self.meters.since = 0.0;
        let page = self.song_page.read(cx);
        let project = page.project();
        let song = SongInfo {
            map: project.tempo_map.clone(),
            end: song_length(project),
            playhead: page.playhead_at(now, cx),
        };
        let windows: Vec<_> = self
            .effects
            .open_loudness()
            .map(|(key, view)| {
                let bypass = effect_logic::info(project, key).is_some_and(|i| i.bypass);
                let frame = (!bypass).then(|| self.state.insert_loudness(key)).flatten();
                (view.clone(), frame)
            })
            .collect();
        let whole = self.meters.state(self.sound_key(cx));
        for (view, frame) in windows {
            view.update(cx, |v, cx| {
                v.set_frame(frame, song.clone(), cx);
                v.set_whole(whole.clone(), cx);
            });
        }
    }

    /// Verwirft die Messwerte im Platz `key`.
    pub(crate) fn reset_loudness_of(&mut self, key: Key) {
        self.state.reset_insert_loudness(key);
    }

    /// Springt an `tick`, ohne dass dabei eine neue Messung beginnt.
    pub(crate) fn jump_keeping_loudness(&mut self, tick: Tick, cx: &mut Context<Self>) {
        self.state.hold_loudness(true);
        self.song_page
            .update(cx, |page, cx| page.set_playhead(tick, cx));
        self.seek(tick, cx);
        self.state.hold_loudness(false);
    }

    /// Rendert den ganzen Song wie der Export mit seinen Vorgaben und misst ihn.
    pub(crate) fn measure_song(&mut self, cx: &mut Context<Self>) {
        if self.meters.job.is_some() {
            return;
        }
        let port = self.export.port.clone();
        let settings = ExportSettings::new(PathBuf::new(), String::new(), port.default_rate());
        let request = self.export_request(settings, cx);
        let key = self.sound_key(cx);
        let progress = ExportProgress::new();
        self.meters.job = Some(progress.clone());
        let job = progress.clone();
        let work = cx.background_spawn(async move { port.measure(&request, &job) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |shell, cx| {
                shell.meters.job = None;
                // Nach einem Abbruch gilt die Messung davor weiter.
                if !progress.is_cancelled() {
                    shell.meters.whole = Some((result, key));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Bricht die Messung des ganzen Songs ab.
    pub(crate) fn abort_measuring(&mut self) {
        if let Some(job) = &self.meters.job {
            job.cancel();
        }
    }
}

#[cfg(test)]
#[path = "loudness_tests.rs"]
mod tests;
