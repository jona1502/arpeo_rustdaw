//! MIDI Learn: welcher Controller am Keyboard oder Pult welchen Regler führt (ADR 0071).
//!
//! Reine Logik ohne gpui. [`MidiMap`] hält die Zuweisungen eines Projekts, [`Learn`] findet beim
//! Lernen den gemeinten Controller, [`Pickup`] ist die weiche Übernahme eines Controllers, und
//! [`Gestures`] fasst eine Bewegung zu einem Undo Schritt zusammen. Das Lernen, das Menü und das Weitergeben der Werte liegen in der Shell
//! (`shell/midi_learn.rs`), die Datei schreibt die app.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rustdaw_model::{Project, TrackId};

use crate::fx_params::FxKind;
use crate::mixer::{clamp_db, clamp_pan};
use crate::popup::effect_logic::{InsertOwner, Key, info};
use crate::widgets::slider::Scale;

/// Die Nummer des Pitch Rads neben den Controllern 0 bis 119 (wie in ADR 0060).
pub const PITCH: u8 = 129;
/// Höchste Nummer eines Controllers, darüber stehen Betriebsarten.
const MAX_CONTROLLER: u8 = 119;

/// Ein Controller des MIDI Eingangs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MidiControl {
    channel: u8,
    number: u8,
}

impl MidiControl {
    /// Kanal 0 bis 15 und Controller 0 bis 119 oder [`PITCH`], sonst `None`.
    pub fn new(channel: u8, number: u8) -> Option<Self> {
        (channel < 16 && (number <= MAX_CONTROLLER || number == PITCH))
            .then_some(Self { channel, number })
    }

    /// Kanal, 0 bis 15.
    pub fn channel(self) -> u8 {
        self.channel
    }

    /// Controller 0 bis 119 oder [`PITCH`].
    pub fn number(self) -> u8 {
        self.number
    }
}

impl std::fmt::Display for MidiControl {
    /// "CC 21, Kanal 1", Kanäle zählen für Menschen ab 1.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let channel = self.channel + 1;
        if self.number == PITCH {
            write!(f, "Pitch Rad, Kanal {channel}")
        } else {
            write!(f, "CC {}, Kanal {channel}", self.number)
        }
    }
}

/// Der neue Stand eines Controllers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlMove {
    /// Der Controller.
    pub control: MidiControl,
    /// Seine Stellung, 0 bis 1.
    pub value: f32,
}

/// Ein Regler, den ein Controller führen kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ControlTarget {
    /// Fader einer Spur.
    TrackVolume(TrackId),
    /// Pan einer Spur.
    TrackPan(TrackId),
    /// Fader des Masters.
    MasterVolume,
    /// Regler eines eingebauten Effekts. Die Art gehört dazu: liegt ein anderer Effekt im Platz,
    /// ruht die Zuweisung.
    Effect {
        /// Spur oder Master und Platz.
        key: Key,
        /// Art des Effekts.
        kind: FxKind,
        /// Parameter in der Reihenfolge der Engine.
        index: usize,
    },
    /// Parameter eines Plugins, gebunden an die Instanz, nicht an den Platz.
    Plugin {
        /// Die Instanz im Projekt.
        instance: u64,
        /// Kennung des Parameters im Plugin.
        param: u32,
    },
}

impl ControlTarget {
    /// Ob es den Regler im Projekt gibt.
    pub fn exists(self, project: &Project) -> bool {
        match self {
            Self::TrackVolume(id) | Self::TrackPan(id) => project.track(id).is_some(),
            Self::MasterVolume => true,
            Self::Effect { key, kind, index } => {
                kind.param(index).is_some()
                    && info(project, key).is_some_and(|i| {
                        i.instance.is_none() && FxKind::from_name(&i.effect) == Some(kind)
                    })
            }
            Self::Plugin { instance, .. } => plugin_slot(project, instance).is_some(),
        }
    }

    /// Der Name für Menü und Meldungen, etwa "Bass · Insert C · EQ · Freq". `param` kennt die
    /// Namen der Parameter von Plugins.
    pub fn label(
        self,
        project: &Project,
        param: impl Fn(u64, u32) -> Option<String>,
    ) -> Option<String> {
        let track = |id| project.track(id).map(|t| t.name.as_str());
        Some(match self {
            Self::TrackVolume(id) => format!("{} · Lautstärke", track(id)?),
            Self::TrackPan(id) => format!("{} · Pan", track(id)?),
            Self::MasterVolume => "Master · Lautstärke".to_owned(),
            Self::Effect { key, kind, index } => {
                let name = kind
                    .param_label(index)
                    .or_else(|| kind.param(index).map(|p| p.name.to_owned()))?;
                format!("{} · {name}", info(project, key)?.title)
            }
            Self::Plugin {
                instance,
                param: id,
            } => {
                let title = info(project, plugin_slot(project, instance)?)?.title;
                let name = param(instance, id).unwrap_or_else(|| format!("Parameter {id}"));
                format!("{title} · {name}")
            }
        })
    }
}

/// Der Platz, in dem die Instanz steckt.
fn plugin_slot(project: &Project, instance: u64) -> Option<Key> {
    let find = |slots: &[rustdaw_model::Slot]| {
        slots
            .iter()
            .position(|s| s.external().is_some_and(|p| p.instance == instance))
    };
    if let Some(slot) = find(&project.master_inserts) {
        return Some((InsertOwner::Master, slot));
    }
    project
        .tracks
        .iter()
        .find_map(|t| Some((InsertOwner::Track(t.id), find(&t.inserts)?)))
}

/// Die Zuweisungen eines Projekts. Jeder Controller führt höchstens einen Regler, und jeder
/// Regler hat höchstens einen Controller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiMap(Vec<(MidiControl, ControlTarget)>);

impl MidiMap {
    /// Verbindet `control` mit `target`, frühere Zuweisungen beider enden. Sortiert nach
    /// Controller, damit die Datei und Vergleiche eine feste Reihenfolge haben.
    pub fn assign(&mut self, control: MidiControl, target: ControlTarget) {
        self.0.retain(|&(c, t)| c != control && t != target);
        let at = self.0.partition_point(|&(c, _)| c < control);
        self.0.insert(at, (control, target));
    }

    /// Löst die Zuweisung des Reglers. `true`, wenn es eine gab.
    pub fn release(&mut self, target: ControlTarget) -> bool {
        let before = self.0.len();
        self.0.retain(|&(_, t)| t != target);
        self.0.len() != before
    }

    /// Der Controller des Reglers.
    pub fn control_of(&self, target: ControlTarget) -> Option<MidiControl> {
        self.0.iter().find(|&&(_, t)| t == target).map(|&(c, _)| c)
    }

    /// Der Regler des Controllers.
    pub fn target_of(&self, control: MidiControl) -> Option<ControlTarget> {
        self.0.iter().find(|&&(c, _)| c == control).map(|&(_, t)| t)
    }

    /// Alle Zuweisungen, nach Controller sortiert.
    pub fn entries(&self) -> &[(MidiControl, ControlTarget)] {
        &self.0
    }

    /// Nur die Zuweisungen, deren Regler es im Projekt gibt. Die anderen ruhen, solange das
    /// Projekt offen ist: Undo kann eine gelöschte Spur zurückholen.
    pub fn existing(&self, project: &Project) -> Self {
        let live = self.0.iter().filter(|(_, t)| t.exists(project));
        Self(live.copied().collect())
    }

    /// Ob es keine Zuweisung gibt.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// So weit (drei von 127 Stufen, mit Luft für die Rundung) muss ein Controller beim Lernen gehen.
/// Ein zitternder Regler kommt um höchstens zwei Stufen vom Fleck.
const CLEAR: f32 = 2.5 / 127.0;

/// Sucht beim Lernen den Controller, der gemeint ist: den ersten, der deutlich bewegt wird.
#[derive(Clone, Debug, Default)]
pub struct Learn {
    /// Wo jeder Controller stand, als das Lernen begann oder er sich zum ersten Mal meldete,
    /// und wo er zuletzt stand.
    seen: HashMap<MidiControl, (f32, f32)>,
}

impl Learn {
    /// `known` sind die Controller, deren Stellung schon bekannt ist.
    pub fn new(known: impl IntoIterator<Item = (MidiControl, f32)>) -> Self {
        Self {
            seen: known.into_iter().map(|(c, at)| (c, (at, at))).collect(),
        }
    }

    /// Der gemeinte unter `moves` (in der Reihenfolge der Bewegung), `None`, solange keiner
    /// deutlich bewegt wurde. Eine Taste gilt mit dem ersten Druck, auch eine, die immer nur
    /// ihren höchsten Wert sendet.
    pub fn pick(&mut self, moves: &[ControlMove]) -> Option<ControlMove> {
        moves
            .iter()
            .copied()
            .find(|&ControlMove { control, value }| {
                let known = self.seen.get(&control).copied();
                let start = known.map_or(value, |(start, _)| start);
                self.seen.insert(control, (start, value));
                let pressed = value >= 1.0 && known.is_none_or(|(_, last)| last >= 1.0);
                pressed || (value - start).abs() >= CLEAR
            })
    }
}

/// So nah am Regler (halbe Stufe eines Controllers mit 128 Stufen) gilt er als getroffen.
const NEAR: f32 = 0.5 / 127.0;
/// Weicht der Regler um weniger als das vom zuletzt gesetzten Wert ab, hat ihn niemand bewegt.
const SAME: f32 = 1.0e-3;

/// Die weiche Übernahme eines Controllers: er führt seinen Regler erst, wenn er dessen Wert
/// erreicht oder gekreuzt hat, und verliert ihn, sobald den Regler etwas anderes bewegt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pickup {
    /// Letzte Stellung des Controllers.
    last: Option<f32>,
    /// Stand des Reglers nach dem letzten Setzen, und wann das war.
    wrote: Option<(f32, Instant)>,
}

impl Pickup {
    /// Wo der Controller zuletzt stand.
    pub fn last(&self) -> Option<f32> {
        self.last
    }

    /// Der Controller steht bei `value`, führt aber noch nichts.
    pub fn at(value: f32) -> Self {
        Self {
            last: Some(value),
            wrote: None,
        }
    }

    /// Der Controller steht jetzt bei `value`, der Regler bei `current` (beide 0 bis 1). `true`,
    /// wenn der Regler folgen soll. `lag` ist die Zeit, in der ein Plugin nach dem Setzen noch
    /// einen alten Wert melden kann.
    pub fn follow(&mut self, value: f32, current: f32, now: Instant, lag: Duration) -> bool {
        let held = self.wrote.is_some_and(|(wrote, at)| {
            (current - wrote).abs() <= SAME || now.saturating_duration_since(at) < lag
        });
        let crossed = self
            .last
            .is_some_and(|last| (last - current) * (value - current) <= 0.0);
        self.last = Some(value);
        let follows = held || crossed || (value - current).abs() <= NEAR;
        if !follows {
            self.wrote = None;
        }
        follows
    }

    /// Der Regler steht nach dem Setzen bei `current`. Ein gestufter rastet neben dem Controller.
    pub fn wrote(&mut self, current: f32, now: Instant) {
        self.wrote = Some((current, now));
    }
}

/// Fader und Pan als Anteil 0 bis 1, dieselbe Kennlinie wie die Regler.
pub(crate) fn level_frac(db: f32) -> f32 {
    Scale::Level.to_frac(clamp_db(db))
}

/// Pegel zum Anteil.
pub(crate) fn level_at(frac: f32) -> f32 {
    clamp_db(Scale::Level.from_frac(frac))
}

/// Panorama als Anteil.
pub(crate) fn pan_frac(pan: f32) -> f32 {
    Scale::Pan.to_frac(clamp_pan(pan))
}

/// Panorama zum Anteil.
pub(crate) fn pan_at(frac: f32) -> f32 {
    clamp_pan(Scale::Pan.from_frac(frac))
}

/// Ruhe, nach der eine Bewegung endet und als ein Schritt ins Undo geht.
pub const GESTURE_IDLE: Duration = Duration::from_millis(500);

/// Eine laufende Bewegung an Fader oder Pan.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    /// Der Regler.
    pub target: ControlTarget,
    /// Name der Spur, für das Label im Verlauf. Die Spur kann am Ende schon gelöscht sein.
    pub name: String,
    /// Wert vor der Bewegung, in der Einheit des Reglers.
    pub from: f32,
    /// Letzter Wert.
    pub to: f32,
    last: Instant,
}

/// Die laufenden Bewegungen. Mehrere Controller zugleich ergeben je einen Undo Schritt, die
/// Zusammenfassung der Historie allein schafft das nur für einen.
#[derive(Clone, Debug, Default)]
pub struct Gestures(Vec<Gesture>);

impl Gestures {
    /// Der Regler ging von `from` nach `to`. Führt die laufende Bewegung fort oder beginnt eine.
    pub fn note(&mut self, target: ControlTarget, name: &str, from: f32, to: f32, now: Instant) {
        if let Some(open) = self.0.iter_mut().find(|g| g.target == target) {
            (open.to, open.last) = (to, now);
        } else {
            self.0.push(Gesture {
                target,
                name: name.to_owned(),
                from,
                to,
                last: now,
            });
        }
    }

    /// Die Bewegungen, die seit [`GESTURE_IDLE`] ruhen.
    pub fn take_idle(&mut self, now: Instant) -> Vec<Gesture> {
        self.take(|g| now.saturating_duration_since(g.last) >= GESTURE_IDLE)
    }

    /// Alle Bewegungen, bevor etwas anderes in die Historie geht.
    pub fn take_all(&mut self) -> Vec<Gesture> {
        self.take(|_| true)
    }

    /// Bewegungen, die am Ende wieder am Anfang stehen, fallen weg.
    fn take(&mut self, done: impl Fn(&Gesture) -> bool) -> Vec<Gesture> {
        let (mut out, open) = std::mem::take(&mut self.0)
            .into_iter()
            .partition::<Vec<_>, _>(done);
        self.0 = open;
        out.retain(|g| g.from != g.to);
        out
    }
}

#[cfg(test)]
mod tests;
