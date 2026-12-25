//! Das eingebaute Instrument einer MIDI Spur in der Oberfläche (ADR 0077).
//!
//! Sein Fenster ist ein Effektfenster mit dem Platz [`INSTRUMENT_SLOT`] hinter den Insert Plätzen,
//! so teilen sich beide Aufbau, Regler und Presets. Anders als Reglerwerte der Inserts steht der
//! Klang im Projekt (`Track::instrument`): er geht mit Undo, Kopieren und Speichern der Spur, und
//! das Fenster folgt ihm. Ein Plugin Instrument der Spur geht vor und hat sein eigenes Fenster.
//!
//! Die Reglertabellen stehen auch in `rustdaw_dsp::synth_table` und `player_table`, von denen die Oberfläche nichts
//! wissen darf. Ein Test in `app` vergleicht sie.

use std::any::Any;
use std::collections::BTreeSet;

use rustdaw_model::{
    AssetId, INSERT_SLOTS, Instrument, InstrumentKind, Project, Track, TrackId, TrackKind,
};

use crate::fx_params::{FxKind, FxParam, choice, knob, percent};
use crate::fx_values::{defaults, normalize};
use crate::history::{Commands, Edit};
use crate::popup::effect_logic::{InsertOwner, Key};
use crate::widgets::knob::{KnobSpec, Mapping, Unit};

/// Der Platz des Instruments in einem [`Key`], hinter allen Insert Plätzen.
pub const INSTRUMENT_SLOT: usize = INSERT_SLOTS;

/// Name des Synths in Titel und Ordner der Presets.
pub const SYNTH: &str = "Synth";

/// Name des Samplers in Titel und Ordner der Presets.
pub const SAMPLER: &str = "Sampler";

/// Die eingebauten Instrumente in der Reihenfolge des Umschalters.
pub const BUILTIN: [FxKind; 2] = [FxKind::Synth, FxKind::Sampler];

const WAVES: &[&str] = &["Sinus", "Dreieck", "Säge", "Rechteck"];
const WAVE_VALUES: &[f32] = &[0.0, 1.0, 2.0, 3.0];

/// Eine Zeit in Millisekunden.
const fn time(name: &'static str, max: f32, default: f32) -> FxParam {
    let spec = KnobSpec::new(1.0, max, default, Mapping::Log, Unit::Ms);
    knob(name, spec)
}

/// Ein gleichmäßiger Bereich.
const fn even(name: &'static str, (min, max): (f32, f32), default: f32, unit: Unit) -> FxParam {
    knob(
        name,
        KnobSpec::new(min, max, default, Mapping::Linear, unit),
    )
}

/// Die Regler des Synths, der Index steht im Projekt.
pub(crate) const SYNTH_PARAMS: [FxParam; 30] = [
    choice("Osz 1", WAVES, WAVE_VALUES, 1),
    choice("Osz 2", WAVES, WAVE_VALUES, 0),
    knob("Mischung", percent(0.25, 1.0)),
    even("Halbtöne", (-24.0, 24.0), 12.0, Unit::Steps),
    even("Verstimmung", (-100.0, 100.0), 0.0, Unit::Cent),
    even("Pulsbreite", (0.05, 0.95), 0.5, Unit::Percent),
    knob("Breite", percent(0.0, 1.0)),
    choice("Filtertyp", &["Tief", "Hoch", "Band"], &[0.0, 1.0, 2.0], 0),
    knob(
        "Cutoff",
        KnobSpec::new(20.0, 20_000.0, 6_000.0, Mapping::Log, Unit::Hz),
    ),
    knob("Resonanz", percent(0.1, 1.0)),
    even("Hüllkurve", (-8.0, 8.0), 0.0, Unit::None),
    time("F Attack", 10_000.0, 5.0),
    time("F Decay", 20_000.0, 300.0),
    knob("F Sustain", percent(0.3, 1.0)),
    time("F Release", 20_000.0, 200.0),
    time("Attack", 10_000.0, 3.0),
    time("Decay", 20_000.0, 250.0),
    knob("Sustain", percent(0.7, 1.0)),
    time("Release", 20_000.0, 150.0),
    choice(
        "LFO Form",
        &["Sinus", "Dreieck", "Säge", "Rechteck", "Zufall"],
        &[0.0, 1.0, 2.0, 3.0, 4.0],
        0,
    ),
    knob(
        "LFO Tempo",
        KnobSpec::new(0.05, 30.0, 5.0, Mapping::Log, Unit::Hz),
    ),
    even("LFO Tonhöhe", (0.0, 200.0), 0.0, Unit::Cent),
    even("LFO Filter", (0.0, 4.0), 0.0, Unit::None),
    choice("Stimmen", &["Poly", "Mono", "Legato"], &[0.0, 1.0, 2.0], 0),
    even("Gleiten", (0.0, 1_000.0), 0.0, Unit::Ms),
    even("Punch", (0.0, 48.0), 0.0, Unit::Semitones),
    knob(
        "Punch Zeit",
        KnobSpec::new(5.0, 1_000.0, 50.0, Mapping::Log, Unit::Ms),
    ),
    knob("Drive", percent(0.0, 1.0)),
    knob("Dynamik", percent(0.7, 1.0)),
    even("Lautstärke", (-36.0, 12.0), 0.0, Unit::Db),
];

/// Die Regler des Samplers, der Index steht im Projekt.
pub(crate) const SAMPLER_PARAMS: [FxParam; 19] = [
    choice(
        "Abspielen",
        &["One Shot", "Gehalten", "Loop"],
        &[0.0, 1.0, 2.0],
        0,
    ),
    even("Grundton", (0.0, 127.0), 60.0, Unit::Note),
    even("Feinstimmung", (-100.0, 100.0), 0.0, Unit::Cent),
    knob("Anfang", percent(0.0, 1.0)),
    knob("Ende", percent(1.0, 1.0)),
    knob("Loop Anfang", percent(0.0, 1.0)),
    even("Loop Blende", (0.0, 500.0), 20.0, Unit::Ms),
    choice("Stimmen", &["Poly", "Mono", "Legato"], &[0.0, 1.0, 2.0], 0),
    even("Gleiten", (0.0, 1_000.0), 0.0, Unit::Ms),
    knob(
        "Attack",
        KnobSpec::new(0.1, 10_000.0, 0.5, Mapping::Log, Unit::Ms),
    ),
    time("Decay", 20_000.0, 1_000.0),
    knob("Sustain", percent(1.0, 1.0)),
    time("Release", 20_000.0, 50.0),
    choice("Filtertyp", &["Tief", "Hoch", "Band"], &[0.0, 1.0, 2.0], 0),
    knob(
        "Cutoff",
        KnobSpec::new(20.0, 20_000.0, 20_000.0, Mapping::Log, Unit::Hz),
    ),
    knob("Resonanz", percent(0.0, 1.0)),
    knob("Drive", percent(0.0, 1.0)),
    knob("Dynamik", percent(0.5, 1.0)),
    even("Lautstärke", (-36.0, 12.0), 0.0, Unit::Db),
];

/// Index von Grundton und Feinstimmung in [`SAMPLER_PARAMS`].
const ROOT: usize = 1;
const TUNE: usize = 2;
/// Anfang, Ende und Anfang der Schleife. Sie gelten nur für ihre Datei.
const PLACES: [usize; 3] = [3, 4, 5];

/// Ob `key` das eingebaute Instrument einer Spur meint.
pub fn is_instrument(key: Key) -> bool {
    key.1 == INSTRUMENT_SLOT
}

/// Das eingebaute Instrument, das die Spur gerade spielt. `None` bei Audio und Bus Spuren und wenn
/// ein Plugin die Noten bekommt.
pub fn builtin(track: &Track) -> Option<FxKind> {
    if track.kind != TrackKind::Midi || plugin_slot(track).is_some() {
        return None;
    }
    Some(match track.instrument.as_ref().map(|i| i.kind) {
        Some(InstrumentKind::Sampler) => FxKind::Sampler,
        _ => FxKind::Synth,
    })
}

/// Der Platz des Plugin Instruments, das die Noten der Spur bekommt.
fn plugin_slot(track: &Track) -> Option<usize> {
    track
        .inserts
        .iter()
        .position(|s| s.external().is_some_and(|p| p.instrument))
}

/// Das Fenster hinter dem Klick auf das Instrument der Spur, `None` ohne eines.
pub fn window_key(track: &Track) -> Option<Key> {
    if track.kind != TrackKind::Midi {
        return None;
    }
    let slot = plugin_slot(track).unwrap_or(INSTRUMENT_SLOT);
    Some((InsertOwner::Track(track.id), slot))
}

/// Name des Instruments, das die Spur spielt, `None` ohne eines.
pub fn name(track: &Track) -> Option<&str> {
    if let Some(slot) = plugin_slot(track) {
        return match track.inserts.get(slot) {
            Some(rustdaw_model::Slot::Plugin { name, .. }) => Some(name),
            _ => None,
        };
    }
    builtin(track)?.name()
}

/// Alle Reglerwerte des eingebauten Instruments, Fehlendes als Vorgabe und alles im Bereich.
pub fn values(track: &Track, kind: FxKind) -> Vec<f32> {
    let mut out = defaults(kind);
    let own = track.instrument.as_ref();
    for (index, (slot, value)) in out
        .iter_mut()
        .zip(own.into_iter().flat_map(|i| &i.values))
        .enumerate()
    {
        if let Some(param) = kind.param(index)
            && value.is_finite()
        {
            *slot = normalize(&param, *value);
        }
    }
    out
}

/// Der Klang zu den Werten. Ein Synth mit lauter Vorgaben ist `None`: so bleibt eine unberührte
/// Spur in der Datei, wie sie war.
pub fn sound(kind: FxKind, values: &[f32], sample: Option<AssetId>) -> Option<Instrument> {
    let sampler = kind == FxKind::Sampler;
    (sampler || values != defaults(kind)).then(|| Instrument {
        kind: if sampler {
            InstrumentKind::Sampler
        } else {
            InstrumentKind::Synth
        },
        values: values.to_vec(),
        sample: sample.filter(|_| sampler),
    })
}

/// Die Werte des Samplers für eine neue Datei: Anfang, Ende und Schleife gelten für die alte, der
/// Grundton kommt aus dem Vorschlag `root` (MIDI Note mit Nachkommastellen), ohne ihn ist er C4.
pub fn for_new_file(values: &[f32], root: Option<f32>) -> Vec<f32> {
    let mut out = values.to_vec();
    let fresh = defaults(FxKind::Sampler);
    for index in PLACES.into_iter().chain([ROOT, TUNE]) {
        if let (Some(slot), Some(default)) = (out.get_mut(index), fresh.get(index)) {
            *slot = *default;
        }
    }
    root.map_or(out.clone(), |root| with_root(&out, root))
}

/// Die Werte des Samplers mit dem Grundton `root`, der Rest geht in die Feinstimmung.
pub fn with_root(values: &[f32], root: f32) -> Vec<f32> {
    let mut out = values.to_vec();
    let note = root.round().clamp(0.0, 127.0);
    // Klingt die Datei zu hoch, muss sie tiefer gestimmt werden.
    let cents = ((note - root) * 100.0).round().clamp(-100.0, 100.0);
    for (index, value) in [(ROOT, note), (TUNE, cents)] {
        if let Some(slot) = out.get_mut(index) {
            *slot = value;
        }
    }
    out
}

/// Was am Klang geändert wurde, für Text und Zusammenfassen im Verlauf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundChange {
    /// Ein Regler, Index in der Tabelle. Eine Drehung ist ein Schritt.
    Knob(usize),
    /// Ein Preset mit diesem Namen.
    Preset(String),
    /// Zurück zur Vorgabe.
    Reset,
    /// Ein anderes Instrument.
    Kind,
    /// Eine andere Datei für den Sampler, mit ihrem Namen.
    Sample(String),
    /// Der erkannte Grundton.
    Root,
}

/// Ändert den Klang des eingebauten Instruments einer Spur.
#[derive(Clone, Debug, PartialEq)]
pub struct InstrumentEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Was geändert wurde.
    pub change: SoundChange,
    /// Klang vorher.
    pub from: Option<Instrument>,
    /// Klang nachher.
    pub to: Option<Instrument>,
}

impl InstrumentEdit {
    /// Der Edit zu `values` für das Instrument, das die Spur spielt. `None` ohne Änderung, ohne die
    /// Spur oder ohne eingebautes Instrument.
    pub fn new(
        project: &Project,
        track: TrackId,
        change: SoundChange,
        values: &[f32],
    ) -> Option<Self> {
        let t = project.track(track)?;
        let kind = builtin(t)?;
        Self::with(project, track, change, sound(kind, values, t.sample()))
    }

    /// Der Edit zum Klang `to`, `None` unter denselben Bedingungen.
    pub fn with(
        project: &Project,
        track: TrackId,
        change: SoundChange,
        to: Option<Instrument>,
    ) -> Option<Self> {
        let t = project.track(track)?;
        builtin(t)?;
        (t.instrument != to).then(|| Self {
            track,
            change,
            from: t.instrument.clone(),
            to,
        })
    }

    fn set(&self, project: &mut Project, to: &Option<Instrument>) {
        if let Some(t) = project.track_mut(self.track) {
            t.instrument.clone_from(to);
        }
    }
}

impl Edit for InstrumentEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.set(project, &self.to);
    }

    fn revert_project(&self, project: &mut Project) {
        self.set(project, &self.from);
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        let sounds = [&self.from, &self.to].into_iter().flatten();
        out.extend(sounds.filter_map(|i| i.sample));
    }

    fn approx_bytes(&self) -> usize {
        let values = [&self.from, &self.to].into_iter().flatten();
        std::mem::size_of_val(self)
            + values
                .map(|i| std::mem::size_of_val(i.values.as_slice()))
                .sum::<usize>()
    }

    fn label(&self) -> String {
        let kind = |i: &Option<Instrument>| match i.as_ref().map(|i| i.kind) {
            Some(InstrumentKind::Sampler) => (FxKind::Sampler, SAMPLER),
            _ => (FxKind::Synth, SYNTH),
        };
        let (kind, name) = kind(&self.to);
        match &self.change {
            SoundChange::Knob(index) => {
                let knob = kind.param(*index).map_or("Regler", |p| p.name);
                format!("{name}: {knob} ändern")
            }
            SoundChange::Kind => format!("{name} als Instrument"),
            SoundChange::Sample(file) => format!("\u{201e}{file}\u{201c} in den Sampler laden"),
            SoundChange::Root => "Grundton erkennen".to_owned(),
            SoundChange::Preset(preset) => format!("Preset \u{201e}{preset}\u{201c} laden"),
            SoundChange::Reset => format!("{name} zurücksetzen"),
        }
    }

    /// Nimmt die Fortsetzung derselben Drehung auf.
    fn merge(&mut self, next: &dyn Edit) -> bool {
        let Some(next) = next.as_any().and_then(|a| a.downcast_ref::<Self>()) else {
            return false;
        };
        let same = matches!(self.change, SoundChange::Knob(_))
            && self.track == next.track
            && self.change == next.change
            && self.to == next.from;
        if same {
            self.to.clone_from(&next.to);
        }
        same
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use rustdaw_model::{PluginRef, Rgb, Slot};

    const T: TrackId = TrackId(0);

    fn project(kind: TrackKind) -> Project {
        let mut p = Project::new("t");
        let id = p.next_track_id();
        p.tracks.push(Track::new(id, "Bass", Rgb(1, 2, 3), kind));
        p
    }

    fn turned(p: &Project, index: usize, value: f32) -> InstrumentEdit {
        let mut v = values(&p.tracks[0], FxKind::Synth);
        v[index] = value;
        InstrumentEdit::new(p, T, SoundChange::Knob(index), &v).expect("geändert")
    }

    #[test]
    fn only_a_midi_track_without_a_plugin_instrument_plays_the_builtin_one() {
        assert_eq!(builtin(&project(TrackKind::Audio).tracks[0]), None);
        assert_eq!(window_key(&project(TrackKind::Bus).tracks[0]), None);
        let mut p = project(TrackKind::Midi);
        assert_eq!(builtin(&p.tracks[0]), Some(FxKind::Synth));
        assert_eq!(name(&p.tracks[0]), Some("Synth"));
        let key = (InsertOwner::Track(T), INSTRUMENT_SLOT);
        assert_eq!(window_key(&p.tracks[0]), Some(key));
        p.tracks[0].inserts[3] = Slot::Plugin {
            name: "Orgel".into(),
            bypass: false,
            external: Some(PluginRef {
                id: "orgel".into(),
                path: "/orgel.clap".into(),
                instance: 1,
                instrument: true,
            }),
        };
        assert_eq!(builtin(&p.tracks[0]), None);
        assert_eq!(name(&p.tracks[0]), Some("Orgel"));
        assert_eq!(window_key(&p.tracks[0]), Some((InsertOwner::Track(T), 3)));
    }

    #[test]
    fn values_come_from_the_project_and_fit_the_knobs() {
        let mut p = project(TrackKind::Midi);
        assert_eq!(values(&p.tracks[0], FxKind::Synth), defaults(FxKind::Synth));
        p.tracks[0].instrument = Some(Instrument {
            values: vec![2.0, f32::NAN, 9.0],
            ..Instrument::default()
        });
        let v = values(&p.tracks[0], FxKind::Synth);
        assert_eq!(v[..4], [2.0, 0.0, 1.0, 12.0]);
        assert_eq!(v.len(), FxKind::Synth.param_count());
    }

    #[test]
    fn a_new_file_brings_its_root_and_resets_only_its_places() {
        let mut v = defaults(FxKind::Sampler);
        (v[0], v[3], v[4], v[5], v[8]) = (1.0, 0.2, 0.7, 0.3, 80.0);
        let to = for_new_file(&v, Some(28.7));
        assert_eq!(to[..6], [1.0, 29.0, 30.0, 0.0, 1.0, 0.0]);
        assert_eq!(to[8], 80.0, "Gleiten bleibt");
        assert_eq!(for_new_file(&to, None)[1..3], [60.0, 0.0]);
    }

    #[test]
    fn a_sampler_keeps_its_file_while_turning_and_names_it_for_undo() {
        let mut p = project(TrackKind::Midi);
        let to = sound(
            FxKind::Sampler,
            &defaults(FxKind::Sampler),
            Some(AssetId(4)),
        );
        let edit =
            InstrumentEdit::with(&p, T, SoundChange::Sample("808.wav".into()), to).expect("Edit");
        edit.apply_project(&mut p);
        assert_eq!(builtin(&p.tracks[0]), Some(FxKind::Sampler));
        assert_eq!(name(&p.tracks[0]), Some("Sampler"));
        let mut v = values(&p.tracks[0], FxKind::Sampler);
        v[8] = 90.0;
        let turn = InstrumentEdit::new(&p, T, SoundChange::Knob(8), &v).expect("Edit");
        assert_eq!(turn.to.as_ref().and_then(|i| i.sample), Some(AssetId(4)));
        assert_eq!(turn.label(), "Sampler: Gleiten ändern");
        let back = InstrumentEdit::with(&p, T, SoundChange::Kind, None).expect("Edit");
        let mut used = BTreeSet::new();
        back.assets(&mut used);
        assert_eq!(used, BTreeSet::from([AssetId(4)]), "Undo braucht die Datei");
    }

    #[test]
    fn one_turn_is_one_undo_step_and_the_default_leaves_no_trace() {
        let mut p = project(TrackKind::Midi);
        let mut h = History::new();
        for value in [900.0, 700.0, 500.0] {
            let edit = turned(&p, 8, value);
            edit.apply_project(&mut p);
            h.push(edit);
        }
        assert_eq!(h.list().current, 1);
        let edit = turned(&p, 9, 0.6);
        edit.apply_project(&mut p);
        h.push(edit);
        assert_eq!(h.list().current, 2, "ein anderer Regler");
        assert_eq!(values(&p.tracks[0], FxKind::Synth)[8], 500.0);
        let reset =
            InstrumentEdit::new(&p, T, SoundChange::Reset, &defaults(FxKind::Synth)).unwrap();
        assert_eq!(reset.to, None);
        reset.apply_project(&mut p);
        assert_eq!(p.tracks[0].instrument, None);
        reset.revert_project(&mut p);
        assert_eq!(values(&p.tracks[0], FxKind::Synth)[9], 0.6);
        let same = values(&p.tracks[0], FxKind::Synth);
        assert_eq!(InstrumentEdit::new(&p, T, SoundChange::Reset, &same), None);
    }
}
