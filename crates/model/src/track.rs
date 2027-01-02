//! Spuren des Songs mit Mixer Zustand, Inserts und Sends.

use std::borrow::Cow;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::automation::AutoLane;
use crate::cable::PluginCables;
use crate::clip::{Clip, ClipContent};
use crate::frozen::FrozenTrack;
use crate::id::{AssetId, TrackId};
use crate::input::InputChannels;
use crate::instrument::Instrument;
use crate::serde_util::{db, slots};
use crate::take::TakeGroup;
use crate::time::Tick;

/// Anzahl der Insert Plätze pro Spur (A bis J).
pub const INSERT_SLOTS: usize = 10;

/// Anzahl der Send Plätze pro Spur (A bis J).
pub const SEND_SLOTS: usize = 10;

/// Eine Farbe in 8 Bit je Kanal (rot, grün, blau).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// Art einer Spur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// Spur mit Audio Clips.
    #[default]
    Audio,
    /// Spur mit MIDI Clips, nur zur Anzeige.
    Midi,
    /// Sammelspur, Ziel von Sends (zum Beispiel ein Hall).
    Bus,
}

/// Ein Plugin aus einer Datei des Systems (ADR 0057). Das Modell benennt es nur, geladen wird es in
/// `app`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PluginRef {
    /// Kennung des Plugins in seiner Datei, bei CLAP etwa `com.u-he.Diva`.
    pub id: String,
    /// Die Datei, in der es beim Einsetzen lag. Fehlt sie, sucht `app` nach der Kennung.
    #[serde(default)]
    pub path: PathBuf,
    /// Kennung dieser Instanz. Jeder Platz hat seine eigene, der Zustand in der Projektdatei
    /// ([`crate::PluginState`]) hängt daran und wandert so beim Verschieben mit.
    pub instance: u64,
    /// Das Plugin ist ein Instrument und spielt die Noten der Spur.
    #[serde(default)]
    pub instrument: bool,
    /// Sidechain Quelle und Ziele der weiteren Ausgänge. Ausgelagert, damit leere Plätze klein
    /// bleiben.
    #[serde(default, skip_serializing_if = "no_cables")]
    pub cables: Box<PluginCables>,
}

fn no_cables(cables: &PluginCables) -> bool {
    cables.is_empty()
}

/// Ein Insert Platz: leer, mit einem eingebauten Effekt oder mit einem Plugin des Systems.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    /// Nichts eingesteckt.
    #[default]
    Empty,
    /// Ein eingebauter Effekt (`external` ist `None`, der Name bestimmt ihn) oder ein Plugin.
    Plugin {
        /// Anzeigename, bei eingebauten Effekten zugleich ihre Kennung.
        #[serde(default)]
        name: String,
        /// Plugin ist umgangen.
        #[serde(default)]
        bypass: bool,
        /// Das Plugin des Systems, `None` bei eingebauten Effekten.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        external: Option<PluginRef>,
        /// Spur, auf die der Sidechain eines eingebauten Effekts hört. Bei Plugins ohne Wirkung,
        /// ihre Kabel stehen in [`PluginRef::cables`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sidechain: Option<TrackId>,
    },
}

impl Slot {
    /// Ein eingebauter Effekt mit diesem Namen, nicht umgangen.
    #[must_use]
    pub fn built_in(name: impl Into<String>) -> Self {
        Self::Plugin {
            name: name.into(),
            bypass: false,
            external: None,
            sidechain: None,
        }
    }

    /// Das Plugin des Systems in diesem Platz, `None` bei leer oder eingebaut.
    #[must_use]
    pub fn external(&self) -> Option<&PluginRef> {
        match self {
            Self::Plugin { external, .. } => external.as_ref(),
            Self::Empty => None,
        }
    }

    /// Die Kabel des Effekts in diesem Platz, `None` bei leer oder wenn keines liegt. Eingebaute
    /// Effekte kennen nur den Sidechain.
    #[must_use]
    pub fn cables(&self) -> Option<Cow<'_, PluginCables>> {
        let cables = match self {
            Self::Empty => return None,
            Self::Plugin {
                external: Some(plugin),
                ..
            } => Cow::Borrowed(plugin.cables.as_ref()),
            Self::Plugin { sidechain, .. } => Cow::Owned(PluginCables {
                sidechain: *sidechain,
                outputs: Vec::new(),
            }),
        };
        (!cables.is_empty()).then_some(cables)
    }
}

/// Ein Send Platz: ein Pegel an eine andere Spur, meist einen Bus.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Send {
    /// Zielspur, `None` für einen freien Platz.
    pub target: Option<TrackId>,
    /// Sendepegel in Dezibel.
    #[serde(with = "db")]
    pub level_db: f32,
    /// Panorama des Sends, -1 links bis 1 rechts, 0 Mitte.
    pub pan: f32,
    /// Der Send ist stumm.
    pub mute: bool,
    /// Abgriff vor dem Spur Regler, sonst dahinter.
    pub pre_fader: bool,
}

impl Default for Send {
    /// Ein freier Platz: kein Ziel, 0 dB, Mitte, nicht stumm, hinter dem Regler.
    fn default() -> Self {
        Self {
            target: None,
            level_db: 0.0,
            pan: 0.0,
            mute: false,
            pre_fader: false,
        }
    }
}

/// Eine Spur mit ihren Clips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Kennung, im Projekt eindeutig.
    pub id: TrackId,
    /// Anzeigename.
    #[serde(default)]
    pub name: String,
    /// Spurfarbe.
    #[serde(default)]
    pub color: Rgb,
    /// Audio, MIDI oder Bus.
    #[serde(default)]
    pub kind: TrackKind,
    /// Spur ist stumm.
    #[serde(default)]
    pub mute: bool,
    /// Spur ist solo.
    #[serde(default)]
    pub solo: bool,
    /// Aufnahme ist scharf.
    #[serde(default)]
    pub rec_arm: bool,
    /// Spurpegel in Dezibel.
    #[serde(default, with = "db")]
    pub volume_db: f32,
    /// Panorama, -1 links bis 1 rechts, 0 Mitte.
    #[serde(default)]
    pub pan: f32,
    /// Insert Plätze A bis J.
    #[serde(default = "slots::empty", deserialize_with = "slots::deserialize")]
    pub inserts: [Slot; INSERT_SLOTS],
    /// Send Plätze A bis J.
    #[serde(default = "slots::empty", deserialize_with = "slots::deserialize")]
    pub sends: [Send; SEND_SLOTS],
    /// Ausgang nach dem Fader: `None` für den Master, sonst eine Bus Spur. Erlaubte Ziele prüft
    /// `Project::check_output`. Ein älterer Stand ohne diese Angabe geht auf den Master.
    #[serde(default)]
    pub output: Option<TrackId>,
    /// Hauptspur, wenn dies eine Unterspur ist (ADR 0096): das Signal geht in deren Inserts, die
    /// Spur selbst hat weder Inserts noch Sends noch einen Ausgang. Erlaubte Verknüpfungen prüft
    /// `Project::check_parent`. `None` fehlt in der Datei.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<TrackId>,
    /// Clips in der Reihenfolge, in der sie angelegt wurden, nicht nach Zeit sortiert.
    #[serde(default)]
    pub clips: Vec<Clip>,
    /// Automation Lanes mit Zielen dieser Spur, Standard leer.
    #[serde(default)]
    pub lanes: Vec<AutoLane>,
    /// Eingangskanäle der Aufnahme, `None` für die globale Wahl der Audio Einstellungen.
    #[serde(default)]
    pub input: Option<InputChannels>,
    /// Eingefrorene Fassung der Spur (ADR 0043), `None` wenn sie live läuft.
    #[serde(default)]
    pub frozen: Option<FrozenTrack>,
    /// Takes mit ihrem Comp (ADR 0038), Standard leer.
    #[serde(default)]
    pub take_groups: Vec<TakeGroup>,
    /// Klang des eingebauten Instruments (ADR 0077), nur bei MIDI Spuren. `None` ist die Vorgabe,
    /// dann fehlt das Feld in der Datei.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument: Option<Instrument>,
    /// Gemerkte Zeile, ab 0 gezählt. Wo die Spur steht, rechnet [`Project::track_rows`], bei Bus
    /// und Unterspur ohne Wirkung. `None` heißt direkt unter der Vorgängerin und fehlt in der
    /// Datei.
    ///
    /// [`Project::track_rows`]: crate::Project::track_rows
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<u32>,
}

impl Track {
    /// Legt eine Spur an: nicht stumm, nicht solo, nicht scharf, 0 dB, Mitte, alle Plätze
    /// frei, Ausgang auf den Master, keine Unterspur, ohne Clips.
    #[must_use]
    pub fn new(id: TrackId, name: impl Into<String>, color: Rgb, kind: TrackKind) -> Self {
        Self {
            id,
            name: name.into(),
            color,
            kind,
            mute: false,
            solo: false,
            rec_arm: false,
            volume_db: 0.0,
            pan: 0.0,
            inserts: std::array::from_fn(|_| Slot::Empty),
            sends: [Send::default(); SEND_SLOTS],
            output: None,
            parent: None,
            clips: Vec::new(),
            lanes: Vec::new(),
            input: None,
            frozen: None,
            take_groups: Vec::new(),
            instrument: None,
            row: None,
        }
    }

    /// Alle Dateien der Datei Tabelle, die die Spur braucht: Audio Clips, Takes und die Datei des
    /// Samplers. Doppelte kommen mehrfach.
    pub fn assets(&self) -> impl Iterator<Item = AssetId> + '_ {
        let takes = self.take_groups.iter().flat_map(|g| &g.takes);
        self.played_assets().chain(takes.map(|t| t.asset))
    }

    /// Wie [`Track::assets`], aber nur, was klingen kann: ohne die Takes, von denen spielt, was als
    /// Clip auf der Spur liegt.
    pub fn played_assets(&self) -> impl Iterator<Item = AssetId> + '_ {
        let clips = self.clips.iter().filter_map(|c| match c.content {
            ClipContent::Audio { asset, .. } => Some(asset),
            ClipContent::Midi { .. } => None,
        });
        clips.chain(self.sample())
    }

    /// Die Datei des Samplers, `None` ohne.
    #[must_use]
    pub fn sample(&self) -> Option<AssetId> {
        self.instrument.as_ref()?.sample
    }

    /// Die Clips, die den Bereich `[start, end)` berühren. Clips ohne Länge werden nie
    /// geliefert, ebenso keine Clips bei einem leeren Bereich (`start >= end`). Ein Clip, der
    /// genau am Rand endet oder beginnt, liegt außerhalb.
    pub fn clips_in_range(&self, start: Tick, end: Tick) -> impl Iterator<Item = &Clip> + '_ {
        self.clips.iter().filter(move |c| {
            start < end && c.length > Tick::ZERO && c.start < end && c.end() > start
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::ClipId;

    fn clip(id: u32, start: u64, length: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: format!("clip {id}"),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(1),
                gain_db: 0.0,
                fades: crate::Fades::NONE,
                reversed: false,
                transpose_cents: 0,
                markers: Vec::new(),
            },
            muted: false,
            loop_len: None,
            loop_phase: Tick::ZERO,
            lanes: Vec::new(),
        }
    }

    fn track_with(clips: Vec<Clip>) -> Track {
        let mut track = Track::new(TrackId(1), "Drums", Rgb(0, 200, 150), TrackKind::Audio);
        track.clips = clips;
        track
    }

    fn ids(track: &Track, start: u64, end: u64) -> Vec<u32> {
        track
            .clips_in_range(Tick(start), Tick(end))
            .map(|c| c.id.0)
            .collect()
    }

    #[test]
    fn new_track_has_neutral_mixer_state_and_free_slots() {
        let track = Track::new(TrackId(7), "Bass", Rgb(1, 2, 3), TrackKind::Midi);
        assert_eq!(track.id, TrackId(7));
        assert_eq!(track.name, "Bass");
        assert_eq!(track.color, Rgb(1, 2, 3));
        assert_eq!(track.kind, TrackKind::Midi);
        assert!(!track.mute && !track.solo && !track.rec_arm);
        assert_eq!((track.volume_db, track.pan), (0.0, 0.0));
        assert_eq!(track.inserts.len(), 10);
        assert!(track.inserts.iter().all(|s| *s == Slot::Empty));
        assert_eq!(track.sends.len(), 10);
        assert!(track.sends.iter().all(|s| *s == Send::default()));
        assert!(track.sends.iter().all(|s| s.target.is_none()));
        assert_eq!(track.output, None, "auf den Master");
        assert!(track.clips.is_empty());
    }

    #[test]
    fn clips_in_range_returns_overlapping_clips_in_stored_order() {
        let track = track_with(vec![
            clip(1, 0, 3840),
            clip(2, 3840, 3840),
            clip(3, 7680, 3840),
            clip(4, 1000, 100),
        ]);
        assert_eq!(ids(&track, 1000, 4000), [1, 2, 4]);
        assert_eq!(ids(&track, 0, u64::MAX), [1, 2, 3, 4]);
        assert_eq!(ids(&track, 3000, 3001), [1]);
    }

    #[test]
    fn clips_in_range_excludes_clips_that_only_touch_the_edges() {
        let track = track_with(vec![clip(1, 0, 3840), clip(2, 7680, 3840)]);
        // Clip 1 endet genau bei 3840, Clip 2 beginnt genau bei 7680.
        assert_eq!(ids(&track, 3840, 7680), Vec::<u32>::new());
        assert_eq!(ids(&track, 3839, 7681), [1, 2]);
    }

    #[test]
    fn clips_in_range_ignores_empty_ranges_and_empty_clips() {
        let track = track_with(vec![clip(1, 0, 3840), clip(2, 100, 0)]);
        assert_eq!(ids(&track, 50, 200), [1]);
        assert_eq!(ids(&track, 100, 100), Vec::<u32>::new());
        assert_eq!(ids(&track, 200, 100), Vec::<u32>::new());
    }

    #[test]
    fn clips_in_range_handles_clips_at_the_end_of_time() {
        let track = track_with(vec![clip(1, u64::MAX - 10, 100)]);
        assert_eq!(ids(&track, u64::MAX - 5, u64::MAX), [1]);
    }
}
