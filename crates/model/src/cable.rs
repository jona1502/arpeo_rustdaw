//! Kabel zwischen Plugins und Spuren (ADR 0063): die Spur, auf die der Sidechain eines Plugins
//! hört, und die Spuren, auf denen seine weiteren Ausgänge spielen.
//!
//! Beides steht am Plugin selbst ([`crate::PluginRef`]) und wandert mit ihm beim Verschieben. Ein
//! eingebauter Effekt kennt nur den Sidechain, er steht in seinem Platz ([`crate::Slot`]). Bei
//! den Inserts des Masters wirkt es nicht. Zeigt ein Kabel auf eine gelöschte Spur, tut es nichts,
//! bis ein Undo sie zurückholt. Was wirkt, sagt [`Project::active_cables`].

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::id::TrackId;
use crate::project::Project;
use crate::route::RouteError;
use crate::track::{Slot, Track, TrackKind};

/// So viele weitere Stereo Ausgänge eines Plugins lassen sich legen.
pub const PLUGIN_OUTPUTS: usize = 15;

/// Die Kabel eines Plugins.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginCables {
    /// Spur, auf die der Sidechain hört, `None` für keine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<TrackId>,
    /// Zielspur je weiterem Ausgang, der Haupt Ausgang zählt nicht mit. Was fehlt, liegt frei.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<Option<TrackId>>,
}

impl PluginCables {
    /// Ob nichts gelegt ist.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sidechain.is_none() && self.outputs.iter().all(Option::is_none)
    }

    /// Zielspur des weiteren Ausgangs `output`.
    #[must_use]
    pub fn output(&self, output: usize) -> Option<TrackId> {
        self.outputs.get(output).copied().flatten()
    }

    /// Legt den weiteren Ausgang `output` auf `target`. Ab [`PLUGIN_OUTPUTS`] passiert nichts.
    pub fn set_output(&mut self, output: usize, target: Option<TrackId>) {
        if output >= PLUGIN_OUTPUTS {
            return;
        }
        if output >= self.outputs.len() {
            self.outputs.resize(output + 1, None);
        }
        if let Some(slot) = self.outputs.get_mut(output) {
            *slot = target;
        }
        while self.outputs.last() == Some(&None) {
            self.outputs.pop();
        }
    }

    /// Alle gelegten weiteren Ausgänge mit ihrer Nummer.
    pub fn targets(&self) -> impl Iterator<Item = (usize, TrackId)> + '_ {
        let outputs = self.outputs.iter().take(PLUGIN_OUTPUTS).enumerate();
        outputs.filter_map(|(i, t)| Some((i, (*t)?)))
    }
}

impl Track {
    /// Die Kabel aller Effekte der Spur, mit ihrem Platz.
    pub fn cables(&self) -> impl Iterator<Item = (usize, Cow<'_, PluginCables>)> {
        let slots = self.inserts.iter().enumerate();
        slots.filter_map(|(i, s)| Some((i, Slot::cables(s)?)))
    }
}

impl Project {
    /// Prüft, ob der Sidechain eines Plugins auf `track` auf die Spur `source` hören darf.
    pub fn check_sidechain(&self, track: TrackId, source: TrackId) -> Result<(), RouteError> {
        self.check_cable(source, track)
    }

    /// Prüft, ob ein weiterer Ausgang eines Plugins auf `track` auf der Spur `target` spielen darf.
    /// Instrumente brauchen ihre Spur selbst, Ziel ist also nur eine Audio Spur oder ein Bus.
    pub fn check_plugin_output(&self, track: TrackId, target: TrackId) -> Result<(), RouteError> {
        self.check_cable(track, target)?;
        match self.track(target).map(|t| t.kind) {
            Some(TrackKind::Midi) => Err(RouteError::NoAudio),
            _ => Ok(()),
        }
    }

    /// Die Kabel der Spur, die wirken, je Platz mit mindestens einem. Es fehlen Kabel auf Spuren, die
    /// es nicht gibt, auf die eigene (etwa nach dem Verschieben eines Plugins) und im Kreis (etwa
    /// nach einem neuen Ausgang der Spur).
    #[must_use]
    pub fn active_cables(&self, track: &Track) -> Vec<(usize, PluginCables)> {
        let active = track.cables().map(|(slot, cables)| {
            let source = |s: &TrackId| self.check_sidechain(track.id, *s).is_ok();
            let mut out = PluginCables {
                sidechain: cables.sidechain.filter(source),
                ..PluginCables::default()
            };
            for (i, target) in cables.targets() {
                if self.check_plugin_output(track.id, target).is_ok() {
                    out.set_output(i, Some(target));
                }
            }
            (slot, out)
        });
        active.filter(|(_, c)| !c.is_empty()).collect()
    }

    /// Ob von `from` ein Kabel nach `to` gehen darf, ohne dass ein Kreis entsteht.
    fn check_cable(&self, from: TrackId, to: TrackId) -> Result<(), RouteError> {
        if from == to {
            return Err(RouteError::SelfRoute);
        }
        if self.track(from).is_none() || self.track(to).is_none() {
            return Err(RouteError::UnknownTarget);
        }
        if self.feeds(to, from) {
            return Err(RouteError::Cycle);
        }
        Ok(())
    }

    /// Ob das Signal der Spur `from` bei `to` ankommt: über Ausgänge, Sends und Kabel. Ein Kabel
    /// gegen den Strom der Ausgänge und Sends wirkt nicht und zählt nicht mit.
    #[must_use]
    pub fn feeds(&self, from: TrackId, to: TrackId) -> bool {
        self.reaches(from, to, |from, to| !self.reaches(to, from, |_, _| false))
    }

    /// Wie [`Project::feeds`], über die Kabel, für die `counts` mit Anfang und Ende gilt.
    fn reaches(
        &self,
        from: TrackId,
        to: TrackId,
        counts: impl Fn(TrackId, TrackId) -> bool,
    ) -> bool {
        let mut seen = Vec::new();
        let mut open = vec![from];
        while let Some(id) = open.pop() {
            if id == to {
                return true;
            }
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let counts = |to: &TrackId| counts(id, *to);
            if let Some(t) = self.track(id) {
                open.extend(t.output);
                open.extend(t.sends.iter().filter_map(|s| s.target));
                for (_, cables) in t.cables() {
                    open.extend(cables.targets().map(|(_, t)| t).filter(counts));
                }
            }
            let listens = |t: &&Track| t.cables().any(|(_, c)| c.sidechain == Some(id));
            let listening = self.tracks.iter().filter(listens).map(|t| t.id);
            open.extend(listening.filter(counts));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::{PluginRef, Rgb};

    const DRUMS: TrackId = TrackId(0);
    const KEYS: TrackId = TrackId(1);
    const BASS: TrackId = TrackId(2);
    const BUS: TrackId = TrackId(3);

    fn project() -> Project {
        let mut p = Project::new("t");
        for (name, kind) in [
            ("Drums", TrackKind::Audio),
            ("Keys", TrackKind::Midi),
            ("Bass", TrackKind::Audio),
            ("Bus", TrackKind::Bus),
        ] {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
        }
        p
    }

    fn plug(p: &mut Project, track: usize, cables: PluginCables) {
        p.tracks[track].inserts[1] = Slot::Plugin {
            name: "P".to_owned(),
            bypass: false,
            external: Some(PluginRef {
                id: "a.b".to_owned(),
                path: "/x.clap".into(),
                instance: 1,
                instrument: false,
                cables: Box::new(cables),
            }),
            sidechain: None,
        };
    }

    #[test]
    fn a_cable_never_closes_a_circle() {
        let mut p = project();
        assert_eq!(p.check_sidechain(BASS, DRUMS), Ok(()));
        assert_eq!(p.check_sidechain(BASS, BASS), Err(RouteError::SelfRoute));
        assert_eq!(
            p.check_sidechain(BASS, TrackId(9)),
            Err(RouteError::UnknownTarget)
        );
        plug(
            &mut p,
            2,
            PluginCables {
                sidechain: Some(DRUMS),
                outputs: vec![None, Some(BUS)],
            },
        );
        assert_eq!(p.check_sidechain(DRUMS, BASS), Err(RouteError::Cycle));
        assert_eq!(
            p.check_sidechain(DRUMS, BUS),
            Err(RouteError::Cycle),
            "über den Bass"
        );
        assert_eq!(p.check_plugin_output(BUS, DRUMS), Err(RouteError::Cycle));
        assert_eq!(p.check_plugin_output(KEYS, BASS), Ok(()));
        assert_eq!(p.check_plugin_output(DRUMS, KEYS), Err(RouteError::NoAudio));
        assert!(p.feeds(DRUMS, BUS) && !p.feeds(BUS, DRUMS));
        p.tracks[3].sends[0].target = Some(KEYS);
        assert_eq!(p.check_sidechain(DRUMS, KEYS), Err(RouteError::Cycle));
    }

    #[test]
    fn a_dead_cable_blocks_no_other() {
        let mut p = project();
        let listen = |to| PluginCables {
            sidechain: Some(to),
            ..PluginCables::default()
        };
        plug(&mut p, 2, listen(BUS));
        assert_eq!(p.check_sidechain(BUS, BASS), Err(RouteError::Cycle));
        // Der neue Ausgang nimmt dem Kabel die Wirkung, in Gegenrichtung ist jetzt Platz.
        p.tracks[2].output = Some(BUS);
        assert_eq!(p.check_sidechain(BUS, BASS), Ok(()));
        plug(&mut p, 3, listen(BASS));
        assert!(p.active_cables(&p.tracks[2]).is_empty());
        assert_eq!(p.active_cables(&p.tracks[3]), [(1, listen(BASS))]);
        // Dasselbe mit einem weiteren Ausgang gegen den Strom.
        let mut out = PluginCables::default();
        out.set_output(0, Some(BASS));
        plug(&mut p, 3, out);
        assert!(p.active_cables(&p.tracks[3]).is_empty());
        assert!(!p.feeds(BUS, BASS) && p.feeds(BASS, BUS));
        // Zwei Kabel allein im Kreis bleiben beide ohne Wirkung.
        p.tracks[2].output = None;
        plug(&mut p, 2, listen(BUS));
        plug(&mut p, 3, listen(BASS));
        for track in [2, 3] {
            assert!(p.active_cables(&p.tracks[track]).is_empty());
        }
    }

    #[test]
    fn only_valid_cables_are_active() {
        let mut p = project();
        let mut cables = PluginCables {
            sidechain: Some(BUS),
            ..PluginCables::default()
        };
        for (i, t) in [BASS, DRUMS, KEYS, TrackId(9)].into_iter().enumerate() {
            cables.set_output(i, Some(t));
        }
        plug(&mut p, 2, cables.clone());
        let active = |p: &Project| p.active_cables(&p.tracks[2]);
        let mut want = PluginCables {
            sidechain: Some(BUS),
            ..PluginCables::default()
        };
        want.set_output(1, Some(DRUMS));
        assert_eq!(active(&p), [(1, want.clone())]);
        // Ein später gelegter Ausgang schließt den Kreis, er geht vor.
        p.tracks[2].output = Some(BUS);
        want.sidechain = None;
        assert_eq!(active(&p), [(1, want)]);
        assert_eq!(
            p.tracks[2].cables().next(),
            Some((1, Cow::Borrowed(&cables))),
            "gemerkt"
        );
    }

    #[test]
    fn a_built_in_effect_listens_like_a_plugin() {
        let mut p = project();
        let listen = |p: &mut Project, track: usize, to: Option<TrackId>| {
            p.tracks[track].inserts[0] = Slot::Plugin {
                name: "Comp".to_owned(),
                bypass: false,
                external: None,
                sidechain: to,
            };
        };
        listen(&mut p, 2, Some(DRUMS));
        let want = PluginCables {
            sidechain: Some(DRUMS),
            ..PluginCables::default()
        };
        assert_eq!(p.active_cables(&p.tracks[2]), [(0, want)]);
        assert_eq!(p.check_sidechain(DRUMS, BASS), Err(RouteError::Cycle));
        // Ein neuer Ausgang schließt den Kreis, er geht vor.
        p.tracks[2].output = Some(DRUMS);
        assert!(p.active_cables(&p.tracks[2]).is_empty());
        for (track, to) in [(2, Some(BASS)), (2, Some(TrackId(9))), (3, None)] {
            listen(&mut p, track, to);
            assert!(p.active_cables(&p.tracks[track]).is_empty());
        }
    }

    #[test]
    fn a_built_in_effect_without_a_source_reads_and_writes_as_before() {
        let old = r#"{"plugin":{"name":"Comp","bypass":true}}"#;
        let slot: Slot = serde_json::from_str(old).unwrap();
        assert_eq!(slot.cables(), None);
        assert_eq!(serde_json::to_string(&slot).unwrap(), old);
        let new = r#"{"plugin":{"name":"Comp","bypass":true,"sidechain":0}}"#;
        let slot: Slot = serde_json::from_str(new).unwrap();
        assert_eq!(slot.cables().unwrap().sidechain, Some(DRUMS));
        assert_eq!(serde_json::to_string(&slot).unwrap(), new);
    }

    #[test]
    fn free_outputs_leave_no_gaps_at_the_end() {
        let mut c = PluginCables::default();
        c.set_output(3, Some(BUS));
        c.set_output(PLUGIN_OUTPUTS, Some(BUS));
        assert_eq!(c.targets().collect::<Vec<_>>(), [(3, BUS)]);
        assert_eq!(
            (c.output(3), c.output(2), c.output(9)),
            (Some(BUS), None, None)
        );
        c.set_output(3, None);
        assert_eq!(c, PluginCables::default());
        assert!(c.is_empty());
    }

    #[test]
    fn a_plugin_without_cables_reads_and_writes_as_before() {
        let old = r#"{"id":"a.b","path":"/x.clap","instance":1,"instrument":true}"#;
        let plugin: PluginRef = serde_json::from_str(old).unwrap();
        assert!(plugin.cables.is_empty());
        assert_eq!(serde_json::to_string(&plugin).unwrap(), old);
        let mut wired = plugin;
        wired.cables.sidechain = Some(DRUMS);
        wired.cables.set_output(1, Some(BUS));
        let text = serde_json::to_string(&wired).unwrap();
        assert_eq!(serde_json::from_str::<PluginRef>(&text).unwrap(), wired);
    }
}
