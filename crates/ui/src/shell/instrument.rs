//! Fenster des eingebauten Instruments in der Shell (ADR 0077): öffnen, drehen, Presets laden,
//! Dateien für den Sampler.
//!
//! Der Klang steht im Projekt, jede Änderung ist ein [`InstrumentEdit`]. Zur Engine kommt er mit
//! dem Stand des Songs, wie Lautstärke und Pan.

use std::path::PathBuf;

use gpui::PathPromptOptions;
use rustdaw_model::AssetId;

use super::*;
use crate::dnd::is_audio_path;
use crate::instrument::{self, InstrumentEdit};
use crate::pages::song::SampleRead;
use crate::piano_roll::notes::pitch_name;
use crate::popup::sample_view::SampleFile;
use crate::song::import::Skip;
use crate::tempo_detect::file_names;

/// So viel einer Datei spielt der Sampler, wie `MAX_SAMPLE_SECONDS` in `app`.
pub const MAX_SAMPLE_SECONDS: f64 = 60.0;

impl Shell {
    /// Öffnet das Fenster des Instruments, das die Spur spielt, auch das eines Plugins.
    pub(crate) fn open_instrument(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let project = self.song_page.read(cx).project();
        if let Some(key) = project.track(track).and_then(instrument::window_key) {
            self.effects.request(key);
            cx.notify();
        }
    }

    /// Ein Regler im Fenster des Instruments hat einen neuen Wert.
    pub(super) fn turn_instrument(
        &mut self,
        key: Key,
        kind: FxKind,
        index: usize,
        value: f32,
        cx: &mut Context<Self>,
    ) {
        if self
            .effects
            .set_param_from_inspector(key, kind, index, value, cx)
            .is_some()
        {
            let values = self.effects.values().values(key, kind);
            self.set_instrument(key, SoundChange::Knob(index), &values, cx);
        }
    }

    /// Gibt der Spur einen neuen Klang, ein Undo Schritt. Das Fenster zieht nach.
    pub(super) fn set_instrument(
        &mut self,
        key: Key,
        change: SoundChange,
        values: &[f32],
        cx: &mut Context<Self>,
    ) {
        let project = self.song_page.read(cx).project();
        let track = key.0.track();
        let edit = track.and_then(|track| InstrumentEdit::new(project, track, change, values));
        self.apply_instrument(edit, cx);
    }

    fn apply_instrument(&mut self, edit: Option<InstrumentEdit>, cx: &mut Context<Self>) {
        if let Some(edit) = edit {
            self.song_page.update(cx, |page, cx| {
                page.edit_project(cx, |p| edit.apply_project(p));
            });
            self.state.record(edit);
            cx.notify();
        }
    }

    /// Wechselt zwischen Synth und Sampler. Der neue beginnt mit seiner Vorgabe, den alten Klang
    /// bringt Undo zurück.
    pub(crate) fn switch_instrument(&mut self, key: Key, kind: FxKind, cx: &mut Context<Self>) {
        if self.effect_at(key, cx).is_none_or(|(_, now)| now == kind) {
            return;
        }
        let project = self.song_page.read(cx).project();
        let to = instrument::sound(kind, &fx_values::defaults(kind), None);
        let edit = key
            .0
            .track()
            .and_then(|track| InstrumentEdit::with(project, track, SoundChange::Kind, to));
        self.apply_instrument(edit, cx);
    }

    /// "Datei wählen" im Fenster des Samplers.
    pub(crate) fn pick_sample(&mut self, key: Key, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Sample wählen".into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            // Schlägt das fehl, ist das Fenster zu.
            this.update(cx, |shell, cx| match chosen {
                Ok(Ok(Some(paths))) => shell.drop_samples(key, &paths, cx),
                Ok(Err(e)) => shell.say_sample(format!("Keine Dateiauswahl: {e}"), cx),
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    /// Lädt die erste Audio Datei aus `paths` in den Sampler der Spur, im Hintergrund.
    pub(crate) fn drop_samples(&mut self, key: Key, paths: &[PathBuf], cx: &mut Context<Self>) {
        let Some(track) = key.0.track() else {
            return;
        };
        if !self.takes_sample(track, cx) {
            return;
        }
        let Some(path) = paths.iter().find(|p| is_audio_path(p)) else {
            self.say_sample("Der Sampler spielt nur Audio Dateien".to_owned(), cx);
            return;
        };
        let (path, detector) = (path.clone(), self.detector.clone());
        self.song_page
            .update(cx, |page, cx| page.read_sample(track, path, detector, cx));
    }

    /// Ob die Spur einen Sampler spielen kann, sonst sagt die Statusleiste warum nicht.
    fn takes_sample(&mut self, track: TrackId, cx: &mut Context<Self>) -> bool {
        let project = self.song_page.read(cx).project();
        let Some(t) = project.track(track) else {
            return false;
        };
        let plugin = instrument::builtin(t).is_none();
        if plugin {
            let name = instrument::name(t).unwrap_or("ein Plugin").to_owned();
            self.say_sample(format!("Auf der Spur spielt schon {name}"), cx);
        }
        !plugin
    }

    /// Die Datei ist gelesen: sie wird der Klang der Spur, samt Grundton. Ein Undo Schritt.
    pub(super) fn use_sample(&mut self, read: &SampleRead, cx: &mut Context<Self>) {
        let SampleRead {
            track,
            probed,
            root,
        } = read;
        let (track, root) = (*track, *root);
        let file = file_names(std::slice::from_ref(&probed.path));
        let file = file.into_iter().next().unwrap_or_default();
        let info = match &probed.result {
            Ok(info) => info.clone(),
            Err(why) => {
                let why = match why {
                    Skip::NotAudio => "keine Audio Datei".to_owned(),
                    Skip::Unsupported => "Format nicht unterstützt".to_owned(),
                    Skip::Empty => "leer".to_owned(),
                    Skip::Unreadable(e) => format!("nicht lesbar, {e}"),
                };
                self.say_sample(format!("\u{201e}{file}\u{201c} nicht geladen: {why}"), cx);
                return;
            }
        };
        if !self.takes_sample(track, cx) {
            return;
        }
        let long = info.duration_seconds > MAX_SAMPLE_SECONDS;
        let path = probed.path.clone();
        let asset = self
            .song_page
            .update(cx, |page, _| page.add_asset(path, info));
        let project = self.song_page.read(cx).project();
        let edit = project.track(track).and_then(|t| {
            // Spielte die Spur schon einen Sampler, bleiben seine Regler.
            let values = match instrument::builtin(t) {
                Some(FxKind::Sampler) => instrument::values(t, FxKind::Sampler),
                _ => fx_values::defaults(FxKind::Sampler),
            };
            let values = instrument::for_new_file(&values, root);
            let to = instrument::sound(FxKind::Sampler, &values, Some(asset));
            InstrumentEdit::with(project, track, SoundChange::Sample(file.clone()), to)
        });
        self.apply_instrument(edit, cx);
        let root = match root {
            Some(root) => format!("Grundton {}", pitch_name(root.round() as u8)),
            None => "kein Grundton erkannt, er steht auf C4".to_owned(),
        };
        let cut = if long {
            ", gespielt wird nur die erste Minute"
        } else {
            ""
        };
        self.say_sample(format!("\u{201e}{file}\u{201c} geladen, {root}{cut}"), cx);
        self.open_instrument(track, cx);
    }

    /// "Grundton erkennen": fragt die Erkennung noch einmal, etwa nach dem Verstellen.
    pub(crate) fn detect_root(&mut self, key: Key, cx: &mut Context<Self>) {
        let Some((asset, path)) = self.sample_of(key, cx) else {
            return;
        };
        let detector = self.detector.clone();
        let work = cx.background_spawn(async move { detector.root_note(&path) });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            this.update(cx, |shell, cx| {
                // Inzwischen kann eine andere Datei geladen sein.
                if shell.sample_of(key, cx).map(|(a, _)| a) != Some(asset) {
                    return;
                }
                match found {
                    Ok(root) => {
                        let project = shell.song_page.read(cx).project();
                        let track = key.0.track().and_then(|t| project.track(t));
                        let Some(track) = track else {
                            return;
                        };
                        let values = instrument::values(track, FxKind::Sampler);
                        let values = instrument::with_root(&values, root);
                        shell.set_instrument(key, SoundChange::Root, &values, cx);
                        let note = pitch_name(root.round() as u8);
                        shell.say_sample(format!("Grundton {note}"), cx);
                    }
                    Err(why) => shell.say_sample(format!("Kein Grundton erkannt: {why}"), cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Kennung und Pfad der Datei, die der Sampler von `key` spielt.
    fn sample_of(&self, key: Key, cx: &App) -> Option<(AssetId, PathBuf)> {
        let page = self.song_page.read(cx);
        let asset = page.project().track(key.0.track()?)?.sample()?;
        Some((asset, page.asset_path(asset)?))
    }

    fn say_sample(&mut self, text: String, cx: &mut Context<Self>) {
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }

    /// Gibt den offenen Fenstern der Sampler ihre Datei.
    pub(super) fn sync_samples(&mut self, cx: &mut Context<Self>) {
        for key in self.effects.keys().to_vec() {
            let Some(view) = self.effects.sample_view(key).cloned() else {
                continue;
            };
            let page = self.song_page.read(cx);
            let track = key.0.track().and_then(|t| page.project().track(t));
            let asset = track.and_then(rustdaw_model::Track::sample);
            if asset.is_some() && view.read(cx).file().asset == asset {
                continue;
            }
            let peaks = asset.map_or_else(Vec::new, |a| page.asset_peaks(a));
            let path = asset.and_then(|a| page.asset_path(a));
            let file = SampleFile {
                asset,
                name: file_names(path.as_slice()).pop().unwrap_or_default(),
                found: !peaks.is_empty(),
            };
            if *view.read(cx).file() != file {
                view.update(cx, |view, cx| view.set_file(file, peaks, cx));
            }
        }
    }

    /// Gibt den offenen Fenstern der Instrumente die Werte des Projekts.
    pub(super) fn sync_instruments(&mut self, cx: &mut Context<Self>) {
        let project = self.song_page.read(cx).project();
        let keys = self.effects.keys().iter().filter(|k| is_instrument(**k));
        let shown: Vec<_> = keys
            .filter_map(|&key| {
                let track = project.track(key.0.track()?)?;
                let kind = instrument::builtin(track)?;
                Some((key, kind, instrument::values(track, kind)))
            })
            .collect();
        for (key, kind, values) in shown {
            self.effects.show_instrument(key, kind, &values, cx);
        }
    }
}

#[cfg(test)]
#[path = "instrument_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sampler_tests.rs"]
mod sampler_tests;
