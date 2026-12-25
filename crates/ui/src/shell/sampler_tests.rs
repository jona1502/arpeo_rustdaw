use std::path::{Path, PathBuf};

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use rustdaw_model::{InstrumentKind, TrackKind};

use super::*;
use crate::instrument::INSTRUMENT_SLOT;
use crate::link::RecordingLink;
use crate::mock::demo_rows;
use crate::song::import::{AudioInfo, ProbeError};

const SAMPLER: FxKind = FxKind::Sampler;

/// Jede Datei dauert eine Sekunde, "kaputt" lässt sich nicht lesen.
struct Files;

impl AudioProbe for Files {
    fn probe(&self, path: &Path) -> Result<AudioInfo, ProbeError> {
        if path.to_string_lossy().contains("kaputt") {
            return Err(ProbeError::Unreadable("Müll".into()));
        }
        Ok(AudioInfo {
            duration_seconds: 1.0,
            peaks: vec![0.5; 400],
            detail: None,
        })
    }
}

/// "808" hat den Grundton F1 mit 20 Cent zu viel, alles andere keinen.
struct Ear;

impl TempoDetector for Ear {
    fn detect(&self, _path: &Path) -> Result<f64, String> {
        Err("nichts".into())
    }

    fn root_note(&self, path: &Path) -> Result<f32, String> {
        let bass = path.to_string_lossy().contains("808");
        bass.then_some(29.2).ok_or_else(|| "nichts".into())
    }
}

struct Setup<'a> {
    shell: Entity<Shell>,
    track: TrackId,
    key: Key,
    cx: &'a mut VisualTestContext,
}

fn setup(cx: &mut TestAppContext) -> Setup<'_> {
    cx.update(|cx| cx.bind_keys(crate::global_key_bindings()));
    let link = Box::new(RecordingLink::new());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    let track = shell.update(cx, |shell, cx| {
        shell.set_tempo_detector(Arc::new(Ear));
        shell.set_audio_probe(Arc::new(Files), cx);
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                let midi = project
                    .tracks
                    .iter()
                    .position(|t| t.kind == TrackKind::Midi);
                let midi = project.tracks.remove(midi.expect("MIDI Spur"));
                project.tracks.insert(0, midi);
                project.tracks[0].id
            })
        })
    });
    Setup {
        shell,
        track,
        key: (InsertOwner::Track(track), INSTRUMENT_SLOT),
        cx,
    }
}

impl Setup<'_> {
    fn load(&mut self, file: &str) {
        let (key, paths) = (self.key, [PathBuf::from(file)]);
        self.shell
            .update(self.cx, |s, cx| s.drop_samples(key, &paths, cx));
        self.cx.run_until_parked();
    }

    fn stored(&mut self) -> Option<rustdaw_model::Instrument> {
        let track = self.track;
        self.shell.read_with(self.cx, |s, cx| {
            let project = s.song_page.read(cx).project();
            project.track(track).and_then(|t| t.instrument.clone())
        })
    }

    fn status(&mut self) -> String {
        self.shell.read_with(self.cx, |s, _| {
            s.status
                .as_ref()
                .map(|(t, _)| t.to_string())
                .unwrap_or_default()
        })
    }

    fn undo(&mut self) {
        self.shell.update(self.cx, |s, cx| s.undo(cx));
        self.cx.run_until_parked();
    }
}

#[gpui::test]
fn a_dropped_file_becomes_the_sampler_of_the_track(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.load("/a/808.wav");
    let sound = t.stored().expect("Sampler");
    assert_eq!(sound.kind, InstrumentKind::Sampler);
    assert_eq!(sound.values[1..3], [29.0, -20.0], "Grundton samt Rest");
    assert!(t.status().contains("Grundton F1"), "{}", t.status());
    let first = sound.sample.expect("Datei");
    // Das Fenster ist offen und zeigt die Datei.
    let key = t.key;
    let file = t.shell.read_with(t.cx, |s, cx| {
        let view = s.effects.sample_view(key).expect("Fenster");
        view.read(cx).file().clone()
    });
    assert_eq!((file.name.as_str(), file.found), ("808.wav", true));

    // Eine zweite Datei behält die Regler, Undo bringt die erste zurück, auch nach dem Aufräumen.
    t.shell
        .update(t.cx, |s, cx| s.set_effect_param(key, SAMPLER, 8, 90.0, cx));
    t.load("/a/klick.wav");
    let second = t.stored().expect("Sampler");
    assert_ne!(second.sample, Some(first));
    assert_eq!((second.values[8], second.values[1]), (90.0, 60.0));
    t.shell.update(t.cx, |s, cx| {
        let used = s.state.history().referenced_assets();
        s.song_page.update(cx, |page, _| page.sweep_assets(&used));
    });
    t.undo();
    assert_eq!(t.stored().and_then(|i| i.sample), Some(first));
    t.shell.read_with(t.cx, |s, cx| {
        let path = s.song_page.read(cx).asset_path(first);
        assert_eq!(path, Some(PathBuf::from("/a/808.wav")));
    });
    t.undo();
    t.undo();
    assert_eq!(t.stored(), None);
}

#[gpui::test]
fn what_cannot_play_is_reported_and_changes_nothing(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    for (file, why) in [("/a/kaputt.wav", "Müll"), ("/a/bild.png", "nur Audio")] {
        t.load(file);
        assert_eq!(t.stored(), None);
        assert!(t.status().contains(why), "{}", t.status());
    }
}

#[gpui::test]
fn dragging_the_end_in_the_wave_turns_the_knob(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.load("/a/808.wav");
    t.cx.run_until_parked();
    let wave = t.cx.debug_bounds("sample-wave").expect("Wellenform");
    let at = |share: f32| {
        gpui::point(
            wave.origin.x + wave.size.width * share,
            wave.origin.y + wave.size.height * 0.5,
        )
    };
    let none = Modifiers::default();
    t.cx.simulate_mouse_down(at(0.998), MouseButton::Left, none);
    t.cx.run_until_parked();
    t.cx.simulate_mouse_move(at(0.8), MouseButton::Left, none);
    t.cx.run_until_parked();
    t.cx.simulate_mouse_move(at(0.5), MouseButton::Left, none);
    t.cx.simulate_mouse_up(at(0.5), MouseButton::Left, none);
    t.cx.run_until_parked();
    let end = t.stored().expect("Sampler").values[4];
    assert!((end - 0.5).abs() < 0.02, "{end}");
    t.undo();
    assert_eq!(t.stored().expect("Sampler").values[4], 1.0, "ein Schritt");
}

#[gpui::test]
fn switching_the_instrument_is_undoable_and_starts_fresh(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.load("/a/808.wav");
    let sampler = t.stored();
    let key = t.key;
    t.shell
        .update(t.cx, |s, cx| s.switch_instrument(key, FxKind::Synth, cx));
    t.cx.run_until_parked();
    assert_eq!(t.stored(), None);
    t.undo();
    assert_eq!(t.stored(), sampler);
    // Ein Preset lässt Grundton und Datei stehen.
    let before = sampler.expect("Sampler");
    t.shell.update(t.cx, |s, cx| {
        let values = crate::fx_presets::factory(SAMPLER)[0].resolve(SAMPLER, &before.values);
        s.set_instrument(key, SoundChange::Preset("x".into()), &values, cx);
    });
    let after = t.stored().expect("Sampler");
    assert_eq!(after.sample, before.sample);
    assert_eq!(after.values[1..6], before.values[1..6]);
    assert_ne!(after.values, before.values);
}
