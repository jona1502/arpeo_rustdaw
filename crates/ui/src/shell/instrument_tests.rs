use gpui::{Modifiers, TestAppContext, VisualTestContext};
use rustdaw_model::{PluginRef, TrackKind};

use super::*;
use crate::fx_values::defaults;
use crate::instrument::INSTRUMENT_SLOT;
use crate::link::RecordingLink;
use crate::mock::demo_rows;

const SYNTH: FxKind = FxKind::Synth;

struct Setup<'a> {
    shell: Entity<Shell>,
    probe: RecordingLink,
    track: TrackId,
    key: Key,
    cx: &'a mut VisualTestContext,
}

/// Ein Projekt mit einer MIDI Spur, das Fenster ihres Instruments ist offen.
fn setup(cx: &mut TestAppContext) -> Setup<'_> {
    cx.update(|cx| cx.bind_keys(crate::global_key_bindings()));
    let probe = RecordingLink::new();
    let link = Box::new(probe.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    let track = shell.update(cx, |shell, cx| {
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
    let mut t = Setup {
        shell,
        probe,
        track,
        key: (InsertOwner::Track(track), INSTRUMENT_SLOT),
        cx,
    };
    t.open();
    t
}

impl Setup<'_> {
    fn open(&mut self) {
        let track = self.track;
        self.shell
            .update(self.cx, |s, cx| s.open_instrument(track, cx));
        self.cx.run_until_parked();
    }

    fn click(&mut self, what: &'static str) {
        self.cx.run_until_parked();
        let at = self.cx.debug_bounds(what).expect(what).center();
        self.cx.simulate_click(at, Modifiers::default());
        self.cx.run_until_parked();
    }

    fn turn(&mut self, index: usize, value: f32) {
        let key = self.key;
        self.shell.update(self.cx, |s, cx| {
            s.set_effect_param(key, SYNTH, index, value, cx);
        });
        self.cx.run_until_parked();
    }

    fn undo(&mut self) {
        self.shell.update(self.cx, |s, cx| s.undo(cx));
        self.cx.run_until_parked();
    }

    /// Die Werte im Fenster.
    fn shown(&mut self) -> Vec<f32> {
        let key = self.key;
        self.shell
            .read_with(self.cx, |s, _| s.effects.values().values(key, SYNTH))
    }

    /// Der Klang im Projekt.
    fn stored(&mut self) -> Option<rustdaw_model::Instrument> {
        let track = self.track;
        self.shell.read_with(self.cx, |s, cx| {
            let project = s.song_page.read(cx).project();
            project.track(track).and_then(|t| t.instrument.clone())
        })
    }
}

#[gpui::test]
fn turning_a_knob_changes_the_project_and_undo_moves_it_back(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let fresh = defaults(SYNTH);
    assert_eq!(t.shown(), fresh);
    let sent = t.probe.insert_params().len();
    t.turn(8, 900.0);
    assert_eq!(t.stored().expect("Klang").values[8], 900.0);
    assert_eq!(t.shown()[8], 900.0);
    assert_eq!(
        t.probe.insert_params().len(),
        sent,
        "zur Engine geht der Klang mit dem Song, nicht als Insert"
    );
    t.undo();
    assert_eq!(t.stored(), None);
    assert_eq!(t.shown(), fresh, "das Fenster folgt");
}

#[gpui::test]
fn a_preset_and_the_reset_are_one_undo_step_each(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.click("effect-presets");
    t.click("preset-factory-0");
    let loaded = t.stored().expect("Preset im Projekt").values;
    assert_eq!(t.shown(), loaded);
    assert_ne!(loaded, defaults(SYNTH));
    t.click("effect-reset");
    assert_eq!(t.stored(), None);
    t.undo();
    assert_eq!(t.stored().expect("wieder da").values, loaded);
    t.undo();
    assert_eq!(t.stored(), None);
}

#[gpui::test]
fn the_window_has_no_bypass_and_closes_with_its_instrument(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    assert!(t.cx.debug_bounds("effect-presets").is_some());
    let open = |t: &mut Setup| t.shell.read_with(t.cx, |s, _| s.effects.keys().to_vec());
    assert_eq!(open(&mut t), [t.key]);
    // Ein Plugin Instrument übernimmt die Noten.
    let track = t.track;
    t.shell.update(t.cx, |s, cx| {
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| {
                p.track_mut(track).unwrap().inserts[1] = Slot::Plugin {
                    name: "Orgel".into(),
                    bypass: false,
                    external: Some(PluginRef {
                        id: "orgel".into(),
                        path: "/orgel.clap".into(),
                        instance: 7,
                        cables: Default::default(),
                        instrument: true,
                    }),
                };
            });
        });
    });
    t.cx.run_until_parked();
    assert_eq!(open(&mut t), []);
    // Der Knopf im Spurkopf öffnet jetzt das Fenster des Plugins.
    t.open();
    assert_eq!(open(&mut t), [(InsertOwner::Track(track), 1)]);
}

#[gpui::test]
fn a_duplicated_track_keeps_its_sound(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.turn(0, 2.0);
    let track = t.track;
    t.shell.update(t.cx, |s, cx| {
        s.song_page
            .update(cx, |page, cx| page.duplicate_track(track, cx));
    });
    t.cx.run_until_parked();
    let sounds = t.shell.read_with(t.cx, |s, cx| {
        let project = s.song_page.read(cx).project();
        project
            .tracks
            .iter()
            .filter(|t| t.instrument.is_some())
            .count()
    });
    assert_eq!(sounds, 2);
}
