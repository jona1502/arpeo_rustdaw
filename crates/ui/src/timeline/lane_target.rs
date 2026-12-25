//! Ziele der Automation Zeilen ohne gpui (ADR 0040, Schritt 5b): wem eine Lane gehört, wie sie
//! ihre Werte zeigt, ob ihr Ziel noch da ist und welche Ziele das Menü "+ Lane" anbietet.
//!
//! Die Lane Werte sind normalisiert (0 bis 1). Die Oberfläche rechnet sie für die Anzeige in die
//! Einheit des Ziels zurück:
//!
//! * Lautstärke von Spur und Master und Send Pegel: [`Scale::Level`] (dieselbe Kennlinie wie die
//!   Fader), Anzeige in dB.
//! * Pan: [`Scale::Pan`].
//! * Mute: Stufe, "an" ab 0,5.
//! * Insert Parameter eines eingebauten Effekts: `ParamId(n)` ist der Index `n` der Tabelle des
//!   Effekts im Platz ([`FxKind::param`], dieselbe Reihenfolge wie die Engine Tabelle in `app`,
//!   siehe `insert_params`), die Art folgt aus dem Namen des Platzes ([`FxKind::from_name`]).
//!   Anzeige in der Einheit des Reglers ([`KnobSpec`](crate::widgets::knob::KnobSpec)).
//!
//! * Parameter eines Plugins: `ParamId` ist die Kennung im Plugin, Name und Bereich kommen aus
//!   [`PluginParams`], sobald das Plugin läuft.
//!
//! Ein Ziel kann verschwinden (Send ohne Ziel, leerer Platz, anderer Effekt). Die Lane bleibt
//! dann im Projekt und wird als "Ziel fehlt" gedimmt gezeigt ([`LaneInfo::missing`]).

use rustdaw_model::{AutoLane, AutoPoint, AutoTarget, ParamId, PointCurve, Project, Slot, TrackId};

use crate::fx_params::{FxKind, FxParam};
use crate::mixer::format_db;
use crate::mixer::layout::slot_letter;
use crate::timeline::plugin_params::{LaneParam, ParamRange, PluginParams};
use crate::widgets::slider::Scale;

/// Wem eine Lane gehört: einer Spur (`Track::lanes`) oder dem Master (`Project::master_lanes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneOwner {
    /// Die Spur mit dieser Kennung.
    Track(TrackId),
    /// Der Master.
    Master,
}

/// Wem die Lane mit diesem Ziel gehört: die Spur im Ziel, bei Master Zielen der Master.
pub fn owner_of(target: AutoTarget) -> LaneOwner {
    match target {
        AutoTarget::TrackVolume(t)
        | AutoTarget::TrackPan(t)
        | AutoTarget::TrackMute(t)
        | AutoTarget::Send { track: t, .. }
        | AutoTarget::Insert { track: t, .. } => LaneOwner::Track(t),
        AutoTarget::MasterVolume | AutoTarget::MasterInsert { .. } => LaneOwner::Master,
    }
}

/// Die Lanes des Besitzers, leer ohne die Spur.
pub fn lanes_of(project: &Project, owner: LaneOwner) -> &[AutoLane] {
    match owner {
        LaneOwner::Master => &project.master_lanes,
        LaneOwner::Track(id) => project.track(id).map_or(&[], |t| t.lanes.as_slice()),
    }
}

/// Wie eine Lane ihre Werte zeigt und rechnet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LaneScale {
    /// Pegel in dB ([`Scale::Level`]): Lautstärke von Spur und Master, Send.
    Level,
    /// Panorama ([`Scale::Pan`]).
    Pan,
    /// Stufe aus und an (Mute), Punkte bekommen `Hold`.
    Switch,
    /// Parameter eines eingebauten Effekts.
    Fx(FxParam),
    /// Parameter eines Plugins.
    Plugin(ParamRange),
    /// Unbekannter Parameter (Ziel fehlt): Anteil in Prozent.
    Plain,
}

impl LaneScale {
    /// Der Wert in der Einheit des Ziels als Text: `-6.0 dB`, `L 35 %`, `an`, `1,5 kHz`.
    pub fn value_text(self, value: f32) -> String {
        let value = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self {
            Self::Level => format!("{} dB", format_db(Scale::Level.from_frac(value))),
            Self::Pan => {
                let pan = Scale::Pan.from_frac(value);
                let percent = (pan.abs() * 100.0).round() as u32;
                match percent {
                    0 => "C".to_owned(),
                    n if pan < 0.0 => format!("L {n} %"),
                    n => format!("R {n} %"),
                }
            }
            Self::Switch => if value >= 0.5 { "an" } else { "aus" }.to_owned(),
            Self::Fx(param) => param.value_text(value),
            Self::Plugin(range) => range.text(value),
            Self::Plain => format!("{} %", (value * 100.0).round() as u32),
        }
    }

    /// Die Hilfslinie: 0 dB beziehungsweise die Mitte, sonst keine.
    pub fn neutral(self) -> Option<f32> {
        match self {
            Self::Level => Some(Scale::Level.to_frac(0.0)),
            Self::Pan => Some(Scale::Pan.to_frac(0.0)),
            Self::Switch | Self::Fx(_) | Self::Plugin(_) | Self::Plain => None,
        }
    }

    /// Anzahl der Stufen bei einer gestuften Lane (Mute, Schalter, Wahl), sonst `None`. Die
    /// Stufen liegen gleichmäßig zwischen 0 und 1.
    pub fn steps(self) -> Option<usize> {
        match self {
            Self::Switch => Some(2),
            Self::Fx(param) => param.steps(),
            Self::Plugin(range) => range.steps(),
            Self::Level | Self::Pan | Self::Plain => None,
        }
    }

    /// Der Wert auf die nächste Stufe, bei einer ungestuften Lane unverändert.
    pub fn snap(self, value: f32) -> f32 {
        let value = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self.steps() {
            Some(n) if n > 1 => {
                let last = (n - 1) as f32;
                (value * last).round() / last
            }
            _ => value,
        }
    }
}

/// Was die Oberfläche über das Ziel einer Lane weiß.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneInfo {
    /// Name für Kopf und Menü, ohne den Zusatz "Ziel fehlt".
    pub label: String,
    /// Kennlinie der Anzeige.
    pub scale: LaneScale,
    /// Das Ziel gibt es nicht mehr: die Lane bleibt, wird aber gedimmt gezeigt.
    pub missing: bool,
}

/// Zusatz im Namen einer Lane, deren Ziel fehlt.
pub const MISSING_SUFFIX: &str = "Ziel fehlt";

/// Der Inhalt eines Insert Platzes, soweit seine Parameter bekannt sind.
enum Effect<'a> {
    /// Ein eingebauter Effekt.
    BuiltIn(FxKind),
    /// Ein Plugin mit seinen Parametern.
    Plugin(&'a [LaneParam]),
}

/// Der Insert Platz mit Name und Inhalt, `None` bei leerem Platz, einem Namen ohne eingebauten
/// Effekt und außerhalb der Plätze.
fn insert_fx<'a>(
    slots: &'a [Slot],
    params: &'a PluginParams,
    slot: u8,
) -> Option<(&'a str, Effect<'a>)> {
    match slots.get(usize::from(slot))? {
        Slot::Plugin {
            name,
            external: Some(plugin),
            ..
        } => Some((name, Effect::Plugin(params.of(plugin.instance)))),
        Slot::Plugin { name, .. } => {
            FxKind::from_name(name).map(|kind| (name.as_str(), Effect::BuiltIn(kind)))
        }
        Slot::Empty => None,
    }
}

/// Die Insert Plätze des Besitzers.
fn inserts_of(project: &Project, owner: LaneOwner) -> &[Slot] {
    match owner {
        LaneOwner::Master => &project.master_inserts,
        LaneOwner::Track(id) => project.track(id).map_or(&[], |t| t.inserts.as_slice()),
    }
}

fn slot_char(slot: u8) -> char {
    slot_letter(usize::from(slot))
}

/// Beschreibt das Ziel gegen den Stand des Projekts und die bekannten Plugin Parameter.
pub fn describe(project: &Project, params: &PluginParams, target: AutoTarget) -> LaneInfo {
    let simple = |label: &str, scale| LaneInfo {
        label: label.to_owned(),
        scale,
        missing: false,
    };
    match target {
        AutoTarget::TrackVolume(_) | AutoTarget::MasterVolume => {
            simple("Lautstärke", LaneScale::Level)
        }
        AutoTarget::TrackPan(_) => simple("Pan", LaneScale::Pan),
        AutoTarget::TrackMute(_) => simple("Mute", LaneScale::Switch),
        AutoTarget::Send { track, slot } => {
            let name = project
                .track(track)
                .and_then(|t| t.sends.get(usize::from(slot)))
                .and_then(|s| s.target)
                .and_then(|id| project.track(id))
                .map(|t| t.name.as_str());
            LaneInfo {
                label: match name {
                    Some(name) => format!("Send {} \u{2192} {name}", slot_char(slot)),
                    None => format!("Send {}", slot_char(slot)),
                },
                scale: LaneScale::Level,
                missing: name.is_none(),
            }
        }
        AutoTarget::Insert { slot, param, .. } | AutoTarget::MasterInsert { slot, param } => {
            let owner = owner_of(target);
            let index = usize::try_from(param.0).unwrap_or(usize::MAX);
            let slots = inserts_of(project, owner);
            let found = insert_fx(slots, params, slot).and_then(|(name, fx)| match fx {
                Effect::BuiltIn(kind) => {
                    let p = kind.param(index).filter(|_| kind.automatable(index))?;
                    Some((name, kind.param_label(index)?, LaneScale::Fx(p)))
                }
                Effect::Plugin(list) => {
                    let p = list.iter().find(|p| p.id == param.0)?;
                    Some((name, p.name.clone(), LaneScale::Plugin(p.range)))
                }
            });
            match found {
                Some((name, label, scale)) => LaneInfo {
                    label: format!("{} {name} \u{b7} {label}", slot_char(slot)),
                    scale,
                    missing: false,
                },
                None => LaneInfo {
                    label: format!("Insert {} \u{b7} Parameter {}", slot_char(slot), param.0),
                    scale: LaneScale::Plain,
                    missing: true,
                },
            }
        }
    }
}

/// Der Name der Lane im Kopf: der Name des Ziels, bei fehlendem Ziel mit Zusatz.
pub fn head_label(info: &LaneInfo) -> String {
    if info.missing {
        format!("{} \u{b7} {MISSING_SUFFIX}", info.label)
    } else {
        info.label.clone()
    }
}

/// Der normalisierte Wert, den das Ziel ohne Lane hat (eine leere Lane zeigt ihn gestrichelt):
/// Fader, Pan und Mute der Spur, Pegel des Sends, bei Master Lautstärke und Insert Parametern
/// der Standard (der Regler steht nicht im Projekt).
pub fn fixed_value(project: &Project, params: &PluginParams, target: AutoTarget) -> f32 {
    match target {
        AutoTarget::TrackVolume(t) => project
            .track(t)
            .map_or(0.5, |t| Scale::Level.to_frac(t.volume_db)),
        AutoTarget::TrackPan(t) => project.track(t).map_or(0.5, |t| Scale::Pan.to_frac(t.pan)),
        AutoTarget::TrackMute(t) => project
            .track(t)
            .map_or(0.0, |t| f32::from(u8::from(t.mute))),
        AutoTarget::Send { track, slot } => project
            .track(track)
            .and_then(|t| t.sends.get(usize::from(slot)))
            .map_or(0.5, |s| Scale::Level.to_frac(s.level_db)),
        AutoTarget::MasterVolume => Scale::Level.to_frac(0.0),
        AutoTarget::Insert { slot, param, .. } | AutoTarget::MasterInsert { slot, param } => {
            let slots = inserts_of(project, owner_of(target));
            let value = insert_fx(slots, params, slot).and_then(|(_, fx)| match fx {
                Effect::BuiltIn(kind) => {
                    let index = usize::try_from(param.0).ok()?;
                    let p = kind.param(index).filter(|_| kind.automatable(index))?;
                    Some(p.default_frac())
                }
                Effect::Plugin(list) => list.iter().find(|p| p.id == param.0).map(|p| p.default),
            });
            value.unwrap_or(0.5)
        }
    }
}

/// Die Lane mit gestuften Werten: alle Punkte auf einer Stufe und mit `Hold` (Mute, Schalter und
/// Wahl springen, sie laufen nicht). Eine Lane mit stufenlosem Ziel bleibt unverändert.
pub fn normalize_steps(project: &Project, params: &PluginParams, lane: &AutoLane) -> AutoLane {
    let scale = describe(project, params, lane.target).scale;
    if scale.steps().is_none() {
        return lane.clone();
    }
    let mut out = lane.clone();
    for p in &mut out.points {
        *p = AutoPoint {
            tick: p.tick,
            value: scale.snap(p.value),
            curve: PointCurve::Hold,
        };
    }
    out
}

/// Ein Eintrag im Menü "+ Lane".
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    /// Ein Ziel, `taken` wenn es schon eine Lane hat (ausgegraut).
    Target {
        /// Beschriftung.
        label: String,
        /// Das Ziel der neuen Lane.
        target: AutoTarget,
        /// Es gibt schon eine Lane für das Ziel.
        taken: bool,
    },
    /// Ein Untermenü. Ohne Einträge ist es ausgegraut.
    Group {
        /// Beschriftung.
        label: String,
        /// Die Einträge.
        children: Vec<MenuEntry>,
    },
}

impl MenuEntry {
    /// Beschriftung.
    pub fn label(&self) -> &str {
        match self {
            Self::Target { label, .. } | Self::Group { label, .. } => label,
        }
    }

    /// Ob der Eintrag zu wählen ist: ein freies Ziel, oder ein Untermenü mit einem wählbaren
    /// Eintrag.
    pub fn enabled(&self) -> bool {
        match self {
            Self::Target { taken, .. } => !taken,
            Self::Group { children, .. } => children.iter().any(Self::enabled),
        }
    }
}

/// Der Eintrag zu `path` (Indizes ab der Wurzel), `None` bei einem ungültigen Pfad.
pub fn entry_at<'a>(entries: &'a [MenuEntry], path: &[usize]) -> Option<&'a MenuEntry> {
    let (first, rest) = path.split_first()?;
    let entry = entries.get(*first)?;
    if rest.is_empty() {
        Some(entry)
    } else {
        match entry {
            MenuEntry::Group { children, .. } => entry_at(children, rest),
            MenuEntry::Target { .. } => None,
        }
    }
}

/// Die Einträge des Menüs "+ Lane" für den Besitzer, gegen den Stand des Projekts: bei einer Spur
/// Lautstärke, Pan, Mute, die belegten Sends (je mit dem Namen des Ziels) und die belegten
/// Inserts mit ihren automatisierbaren Parametern, beim Master Lautstärke und seine Inserts.
/// Ziele mit einer Lane sind `taken`. Eine Spur, die es nicht gibt, hat keine Einträge.
pub fn add_menu(project: &Project, params: &PluginParams, owner: LaneOwner) -> Vec<MenuEntry> {
    let lanes = lanes_of(project, owner);
    let taken = |target: AutoTarget| lanes.iter().any(|l| l.target == target);
    let leaf = |label: &str, target: AutoTarget| MenuEntry::Target {
        label: label.to_owned(),
        target,
        taken: taken(target),
    };
    let mut out = Vec::new();
    let insert_target = |slot: u8, param: u32| match owner {
        LaneOwner::Master => AutoTarget::MasterInsert {
            slot,
            param: ParamId(param),
        },
        LaneOwner::Track(track) => AutoTarget::Insert {
            track,
            slot,
            param: ParamId(param),
        },
    };
    match owner {
        LaneOwner::Master => out.push(leaf("Lautstärke", AutoTarget::MasterVolume)),
        LaneOwner::Track(id) => {
            let Some(track) = project.track(id) else {
                return out;
            };
            out.push(leaf("Lautstärke", AutoTarget::TrackVolume(id)));
            out.push(leaf("Pan", AutoTarget::TrackPan(id)));
            out.push(leaf("Mute", AutoTarget::TrackMute(id)));
            let sends = track
                .sends
                .iter()
                .enumerate()
                .filter_map(|(slot, send)| {
                    let slot = u8::try_from(slot).ok()?;
                    let name = project.track(send.target?)?.name.as_str();
                    let label = format!("Send {} \u{2192} {name}", slot_char(slot));
                    Some(leaf(&label, AutoTarget::Send { track: id, slot }))
                })
                .collect();
            out.push(MenuEntry::Group {
                label: "Sends".to_owned(),
                children: sends,
            });
        }
    }
    let inserts = inserts_of(project, owner)
        .iter()
        .enumerate()
        .filter_map(|(slot, _)| {
            let slot = u8::try_from(slot).ok()?;
            let (name, fx) = insert_fx(inserts_of(project, owner), params, slot)?;
            let children = match fx {
                Effect::BuiltIn(kind) => (0..kind.param_count())
                    .filter(|&i| kind.automatable(i))
                    .filter_map(|i| {
                        let param = u32::try_from(i).ok()?;
                        Some(leaf(&kind.param_label(i)?, insert_target(slot, param)))
                    })
                    .collect(),
                Effect::Plugin(list) => list
                    .iter()
                    .map(|p| leaf(&p.name, insert_target(slot, p.id)))
                    .collect(),
            };
            Some(MenuEntry::Group {
                label: format!("{} {name}", slot_char(slot)),
                children,
            })
        })
        .collect();
    out.push(MenuEntry::Group {
        label: "Inserts".to_owned(),
        children: inserts,
    });
    out
}

/// Ob der Besitzer noch ein freies Ziel hat, also ob die Zeile "+ Lane" gebraucht wird. Ein Plugin
/// zählt immer als frei: die Zeile soll nicht springen, wenn es seine Parameter meldet.
pub fn has_free_target(project: &Project, owner: LaneOwner) -> bool {
    inserts_of(project, owner)
        .iter()
        .any(|s| s.external().is_some())
        || add_menu(project, &PluginParams::default(), owner)
            .iter()
            .any(MenuEntry::enabled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{LaneId, PluginRef, Rgb, Send, Track, TrackKind};

    // Die meisten Ziele kommen ohne Plugins aus.
    fn describe(project: &Project, target: AutoTarget) -> LaneInfo {
        super::describe(project, &PluginParams::default(), target)
    }
    fn fixed_value(project: &Project, target: AutoTarget) -> f32 {
        super::fixed_value(project, &PluginParams::default(), target)
    }
    fn normalize_steps(project: &Project, lane: &AutoLane) -> AutoLane {
        super::normalize_steps(project, &PluginParams::default(), lane)
    }
    fn add_menu(project: &Project, owner: LaneOwner) -> Vec<MenuEntry> {
        super::add_menu(project, &PluginParams::default(), owner)
    }

    /// Ein Plugin mit zwei Parametern, einer davon gestuft.
    #[test]
    fn plugins_offer_their_own_parameters() {
        let mut p = project();
        let t = drums(&p);
        // Der Name gleicht einem eingebauten Effekt, es bleibt ein Plugin.
        p.tracks[0].inserts[2] = Slot::Plugin {
            name: "EQ".to_owned(),
            bypass: false,
            external: Some(PluginRef {
                id: "a.b".to_owned(),
                path: "/x.clap".into(),
                instance: 9,
                instrument: false,
                cables: Default::default(),
            }),
            sidechain: None,
        };
        let param = |id, name: &str, max, stepped| LaneParam {
            id,
            name: name.to_owned(),
            range: ParamRange {
                min: 0.0,
                max,
                stepped,
            },
            default: 0.25,
        };
        let params = PluginParams::with(
            9,
            vec![param(900, "Drive", 10.0, false), param(4, "Art", 2.0, true)],
        );
        let target = |id| AutoTarget::Insert {
            track: t,
            slot: 2,
            param: ParamId(id),
        };
        let info = super::describe(&p, &params, target(900));
        assert_eq!(
            (info.label.as_str(), info.missing),
            ("C EQ \u{b7} Drive", false)
        );
        assert_eq!(info.scale.value_text(0.5), "5.00");
        assert_eq!(super::fixed_value(&p, &params, target(900)), 0.25);
        // Nicht gemeldet, oder das Plugin läuft noch nicht: das Ziel fehlt, die Lane bleibt.
        assert!(super::describe(&p, &params, target(1)).missing);
        assert!(describe(&p, target(900)).missing);

        let menu = super::add_menu(&p, &params, LaneOwner::Track(t));
        assert_eq!(
            entry_at(&menu, &[4, 1, 0]),
            Some(&MenuEntry::Target {
                label: "Drive".to_owned(),
                target: target(900),
                taken: false
            })
        );
        let mut lane = AutoLane::new(LaneId(1), target(4));
        lane.insert_point(AutoPoint {
            tick: rustdaw_model::Tick(0),
            value: 0.6,
            curve: PointCurve::Linear,
        });
        let stepped = super::normalize_steps(&p, &params, &lane);
        assert_eq!(stepped.points[0].value, 0.5);
        assert_eq!(stepped.points[0].curve, PointCurve::Hold);
        assert!(has_free_target(&p, LaneOwner::Track(t)));
    }

    fn fx(name: &str) -> Slot {
        Slot::Plugin {
            name: name.to_owned(),
            bypass: false,
            external: None,
            sidechain: None,
        }
    }

    /// Spur 0 "Drums" mit EQ auf A, einem unbekannten Plugin auf B und einem Send A an "Hall".
    fn project() -> Project {
        let mut p = Project::new("t");
        let drums = p.next_track_id();
        let hall = p.next_track_id();
        let mut t = Track::new(drums, "Drums", Rgb(1, 2, 3), TrackKind::Audio);
        t.inserts[0] = fx("EQ");
        t.inserts[1] = fx("Super Synth");
        t.sends[0] = Send {
            target: Some(hall),
            ..Send::default()
        };
        p.tracks.push(t);
        p.tracks
            .push(Track::new(hall, "Hall", Rgb(9, 9, 9), TrackKind::Bus));
        p
    }

    fn drums(p: &Project) -> TrackId {
        p.tracks[0].id
    }

    fn lane(p: &mut Project, owner: LaneOwner, target: AutoTarget) {
        let id = p.next_lane_id();
        let l = AutoLane::new(id, target);
        match owner {
            LaneOwner::Master => p.master_lanes.push(l),
            LaneOwner::Track(t) => p.track_mut(t).unwrap().lanes.push(l),
        }
    }

    fn find<'a>(entries: &'a [MenuEntry], label: &str) -> &'a MenuEntry {
        entries
            .iter()
            .find(|e| e.label() == label)
            .unwrap_or_else(|| panic!("kein Eintrag {label}"))
    }

    #[test]
    fn owner_follows_the_target() {
        let t = TrackId(4);
        for target in [
            AutoTarget::TrackVolume(t),
            AutoTarget::TrackPan(t),
            AutoTarget::TrackMute(t),
            AutoTarget::Send { track: t, slot: 2 },
            AutoTarget::Insert {
                track: t,
                slot: 0,
                param: ParamId(1),
            },
        ] {
            assert_eq!(owner_of(target), LaneOwner::Track(t));
        }
        assert_eq!(owner_of(AutoTarget::MasterVolume), LaneOwner::Master);
        let m = AutoTarget::MasterInsert {
            slot: 3,
            param: ParamId(0),
        };
        assert_eq!(owner_of(m), LaneOwner::Master);
    }

    #[test]
    fn the_track_menu_offers_the_occupied_sends_and_inserts() {
        let p = project();
        let menu = add_menu(&p, LaneOwner::Track(drums(&p)));
        let labels: Vec<_> = menu.iter().map(MenuEntry::label).collect();
        assert_eq!(labels, ["Lautstärke", "Pan", "Mute", "Sends", "Inserts"]);
        let MenuEntry::Group { children, .. } = find(&menu, "Sends") else {
            panic!("Sends ist ein Untermenü");
        };
        // Nur der belegte Send, mit dem Namen des Ziels.
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].label(), "Send A \u{2192} Hall");
        let MenuEntry::Group { children, .. } = find(&menu, "Inserts") else {
            panic!("Inserts ist ein Untermenü");
        };
        // Nur der EQ, das unbekannte Plugin hat keine Tabelle.
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].label(), "A EQ");
        let MenuEntry::Group {
            children: params, ..
        } = &children[0]
        else {
            panic!("Platz ist ein Untermenü");
        };
        assert_eq!(params.len(), 20);
        assert_eq!(params[0].label(), "Low Shelf Freq");
        assert_eq!(params[19].label(), "High Shelf Band an");
    }

    #[test]
    fn a_track_without_sends_or_inserts_has_empty_groups_that_are_disabled() {
        let mut p = Project::new("t");
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "A", Rgb(0, 0, 0), TrackKind::Audio));
        let menu = add_menu(&p, LaneOwner::Track(id));
        assert!(!find(&menu, "Sends").enabled());
        assert!(!find(&menu, "Inserts").enabled());
        assert!(find(&menu, "Mute").enabled());
        assert!(add_menu(&p, LaneOwner::Track(TrackId(99))).is_empty());
    }

    #[test]
    fn taken_targets_are_greyed_out() {
        let mut p = project();
        let t = drums(&p);
        let owner = LaneOwner::Track(t);
        lane(&mut p, owner, AutoTarget::TrackMute(t));
        lane(&mut p, owner, AutoTarget::Send { track: t, slot: 0 });
        lane(
            &mut p,
            owner,
            AutoTarget::Insert {
                track: t,
                slot: 0,
                param: ParamId(2),
            },
        );
        let menu = add_menu(&p, owner);
        assert!(!find(&menu, "Mute").enabled());
        assert!(find(&menu, "Pan").enabled());
        // Der einzige Send ist belegt: das Untermenü ist nichts mehr zu wählen.
        assert!(!find(&menu, "Sends").enabled());
        let MenuEntry::Group { children, .. } = find(&menu, "Inserts") else {
            panic!();
        };
        let MenuEntry::Group {
            children: params, ..
        } = &children[0]
        else {
            panic!();
        };
        assert!(!params[2].enabled(), "Low Shelf Gain ist belegt");
        assert!(params[1].enabled());
        assert!(children[0].enabled());
    }

    #[test]
    fn the_master_menu_offers_volume_and_its_inserts() {
        let mut p = project();
        p.master_inserts[2] = fx("Limiter");
        let menu = add_menu(&p, LaneOwner::Master);
        let labels: Vec<_> = menu.iter().map(MenuEntry::label).collect();
        assert_eq!(labels, ["Lautstärke", "Inserts"]);
        let MenuEntry::Group { children, .. } = find(&menu, "Inserts") else {
            panic!();
        };
        assert_eq!(children[0].label(), "C Limiter");
        let MenuEntry::Group {
            children: params, ..
        } = &children[0]
        else {
            panic!();
        };
        let MenuEntry::Target { target, .. } = &params[1] else {
            panic!();
        };
        assert_eq!(
            *target,
            AutoTarget::MasterInsert {
                slot: 2,
                param: ParamId(1)
            }
        );
        lane(&mut p, LaneOwner::Master, AutoTarget::MasterVolume);
        assert!(!find(&add_menu(&p, LaneOwner::Master), "Lautstärke").enabled());
        assert!(has_free_target(&p, LaneOwner::Master));
    }

    #[test]
    fn entry_at_walks_the_tree() {
        let p = project();
        let menu = add_menu(&p, LaneOwner::Track(drums(&p)));
        assert_eq!(
            entry_at(&menu, &[0]).map(MenuEntry::label),
            Some("Lautstärke")
        );
        assert_eq!(
            entry_at(&menu, &[4, 0, 3]).map(MenuEntry::label),
            Some("Peak 1 Freq")
        );
        assert!(entry_at(&menu, &[0, 0]).is_none());
        assert!(entry_at(&menu, &[9]).is_none());
        assert!(entry_at(&menu, &[]).is_none());
    }

    #[test]
    fn only_automatable_params_are_offered() {
        let mut p = project();
        let t = drums(&p);
        let track = p.track_mut(t).unwrap();
        track.inserts[2] = fx("Phaser");
        track.inserts[3] = fx("Sat");
        track.inserts[4] = fx("DeEss");
        let menu = add_menu(&p, LaneOwner::Track(t));
        let MenuEntry::Group { children, .. } = find(&menu, "Inserts") else {
            panic!();
        };
        let count = |name: &str| match find(children, name) {
            MenuEntry::Group { children, .. } => children.len(),
            MenuEntry::Target { .. } => panic!(),
        };
        assert_eq!(count("C Phaser"), 6, "ohne die Stufenzahl");
        assert_eq!(count("D Sat"), 5, "ohne 2x Oversampling");
        assert_eq!(count("E DeEss"), 8, "ohne den Hörmodus");
    }

    #[test]
    fn values_are_shown_in_the_unit_of_the_target() {
        let p = project();
        let t = drums(&p);
        let level = describe(&p, AutoTarget::TrackVolume(t)).scale;
        assert_eq!(level.value_text(0.75), "0.0 dB");
        assert_eq!(level.value_text(0.0), "-inf dB");
        let send = describe(&p, AutoTarget::Send { track: t, slot: 0 });
        assert_eq!(send.scale.value_text(0.5), "-12.0 dB");
        assert_eq!(send.label, "Send A \u{2192} Hall");
        assert_eq!(
            describe(&p, AutoTarget::MasterVolume).scale.value_text(1.0),
            "+6.0 dB"
        );
        let mute = describe(&p, AutoTarget::TrackMute(t));
        assert_eq!(mute.scale.value_text(0.0), "aus");
        assert_eq!(mute.scale.value_text(1.0), "an");
        assert_eq!(mute.scale.value_text(0.49), "aus");
        // EQ Parameter 0: Freq des Low Shelf, 20 Hz bis 20 kHz, logarithmisch.
        let freq = describe(
            &p,
            AutoTarget::Insert {
                track: t,
                slot: 0,
                param: ParamId(0),
            },
        );
        assert_eq!(freq.label, "A EQ \u{b7} Low Shelf Freq");
        assert_eq!(freq.scale.value_text(0.0), "20 Hz");
        assert_eq!(freq.scale.value_text(1.0), "20 kHz");
        // Gain 2: -36 bis 36 dB, Mitte 0.
        let gain = describe(
            &p,
            AutoTarget::Insert {
                track: t,
                slot: 0,
                param: ParamId(2),
            },
        );
        assert_eq!(gain.scale.value_text(0.5), "0,0 dB");
        assert_eq!(gain.scale.value_text(1.0), "+36,0 dB");
        // Schalter "Band an" (15).
        let band = describe(
            &p,
            AutoTarget::Insert {
                track: t,
                slot: 0,
                param: ParamId(15),
            },
        );
        assert_eq!(band.scale.value_text(0.2), "aus");
        assert_eq!(band.scale.value_text(0.8), "an");
    }

    #[test]
    fn level_and_pan_text_follow_the_fader_curves() {
        // 0,75 der Bahn sind 0 dB, 0,5 sind -12 dB, 1 sind +6 dB, 0 ist minus unendlich.
        for v in [0.1, 0.33, 0.6, 0.9] {
            let db = Scale::Level.from_frac(v);
            assert_eq!(
                LaneScale::Level.value_text(v),
                format!("{} dB", format_db(db)),
                "{v}"
            );
        }
        let pan = LaneScale::Pan;
        assert_eq!(pan.value_text(0.5), "C");
        assert_eq!(pan.value_text(0.0), "L 100 %");
        assert_eq!(pan.value_text(1.0), "R 100 %");
        assert_eq!(pan.value_text(0.325), "L 35 %");
        assert_eq!(pan.value_text(0.75), "R 50 %");
        assert_eq!(LaneScale::Level.neutral(), Some(0.75));
        assert_eq!(LaneScale::Pan.neutral(), Some(0.5));
        assert_eq!(LaneScale::Switch.neutral(), None);
        assert_eq!(LaneScale::Level.value_text(f32::NAN), "-inf dB");
    }

    #[test]
    fn delay_time_and_percent_use_their_units() {
        let mut p = project();
        let t = drums(&p);
        p.track_mut(t).unwrap().inserts[2] = fx("Delay");
        let at = |param| {
            describe(
                &p,
                AutoTarget::Insert {
                    track: t,
                    slot: 2,
                    param: ParamId(param),
                },
            )
        };
        assert_eq!(at(0).scale.value_text(1.0), "2,0 s");
        assert_eq!(at(1).scale.value_text(1.0), "95 %");
        assert_eq!(at(2).scale.value_text(0.5), "50 %");
        assert_eq!(at(3).scale.value_text(1.0), "an");
        assert_eq!(at(4).scale.value_text(0.0), "100 Hz");
    }

    #[test]
    fn a_choice_shows_its_label() {
        let mut p = project();
        let t = drums(&p);
        p.track_mut(t).unwrap().inserts[2] = fx("Comp");
        let det = describe(
            &p,
            AutoTarget::Insert {
                track: t,
                slot: 2,
                param: ParamId(9),
            },
        );
        assert_eq!(det.scale.value_text(0.0), "Spitze");
        assert_eq!(det.scale.value_text(1.0), "RMS");
        assert_eq!(det.scale.steps(), Some(2));
    }

    #[test]
    fn the_param_order_is_pinned_to_the_ui_table() {
        // Dieselbe Reihenfolge wie die Engine Tabelle (`crates/app/src/insert_params.rs`):
        // die Lane speichert den Index. Ändert sich eine Tabelle, muss die andere folgen.
        let names = |kind: FxKind| -> Vec<String> {
            (0..kind.param_count())
                .map(|i| kind.param_label(i).expect("Parameter"))
                .collect()
        };
        assert_eq!(
            names(FxKind::Delay),
            ["Zeit", "Feedback", "Mix", "Ping Pong", "Dämpfung"]
        );
        assert_eq!(
            names(FxKind::Reverb),
            ["Raum", "Dämpfung", "Breite", "Mix", "Pre-Delay"]
        );
        assert_eq!(names(FxKind::Limiter), ["Ceiling", "Release"]);
        assert_eq!(
            names(FxKind::Compressor),
            [
                "Schwelle",
                "Ratio",
                "Knie",
                "Attack",
                "Release",
                "Makeup",
                "Mix",
                "Auto Release",
                "Auto Makeup",
                "Detektor",
                "Hochpass",
                "Link"
            ]
        );
        assert_eq!(
            names(FxKind::Chorus),
            [
                "Rate", "Tiefe", "Delay", "Feedback", "Mix", "Breite", "Stimmen"
            ]
        );
        assert_eq!(
            names(FxKind::Flanger),
            ["Rate", "Tiefe", "Delay", "Feedback", "Mix", "Versatz"]
        );
        assert_eq!(
            names(FxKind::Phaser),
            [
                "Rate", "Tiefe", "Mitte", "Feedback", "Mix", "Versatz", "Stufen"
            ]
        );
        assert_eq!(
            names(FxKind::Saturation),
            [
                "Kennlinie",
                "Drive",
                "Output",
                "Mix",
                "Klang",
                "2x Oversampling"
            ]
        );
        assert_eq!(names(FxKind::Bitcrusher), ["Bits", "Rate", "Mix"]);
        assert_eq!(
            names(FxKind::Gate),
            [
                "Schwelle",
                "Tiefe",
                "Ratio",
                "Attack",
                "Hold",
                "Release",
                "Hysterese",
                "Hochpass",
                "Tiefpass"
            ]
        );
        assert_eq!(
            names(FxKind::DeEsser),
            [
                "Freq",
                "Q",
                "Detektor",
                "Schwelle",
                "Ratio",
                "Attack",
                "Release",
                "Modus",
                "Hörmodus"
            ]
        );
        assert_eq!(names(FxKind::Denoise), ["Stärke", "Höhen schonen"]);
        let eq = names(FxKind::Eq);
        assert_eq!(eq.len(), 20);
        assert_eq!(
            &eq[..6],
            [
                "Low Shelf Freq",
                "Low Shelf Q",
                "Low Shelf Gain",
                "Peak 1 Freq",
                "Peak 1 Q",
                "Peak 1 Gain"
            ]
        );
        assert_eq!(eq[15], "Low Shelf Band an");
    }

    #[test]
    fn missing_targets_are_marked_but_keep_their_lane() {
        let mut p = project();
        let t = drums(&p);
        // Send ohne Ziel.
        let free = describe(&p, AutoTarget::Send { track: t, slot: 3 });
        assert!(free.missing);
        assert_eq!(head_label(&free), "Send D \u{b7} Ziel fehlt");
        // Leerer Platz.
        let empty = AutoTarget::Insert {
            track: t,
            slot: 5,
            param: ParamId(0),
        };
        assert!(describe(&p, empty).missing);
        // Plugin ohne Tabelle.
        let unknown = AutoTarget::Insert {
            track: t,
            slot: 1,
            param: ParamId(0),
        };
        assert!(describe(&p, unknown).missing);
        // Parameter jenseits der Tabelle und nicht automatisierbarer.
        let beyond = AutoTarget::Insert {
            track: t,
            slot: 0,
            param: ParamId(20),
        };
        assert!(describe(&p, beyond).missing);
        p.track_mut(t).unwrap().inserts[2] = fx("Phaser");
        let stages = AutoTarget::Insert {
            track: t,
            slot: 2,
            param: ParamId(6),
        };
        assert!(describe(&p, stages).missing);
        // Der Effekt wird entfernt: die Lane bleibt, das Ziel fehlt.
        let target = AutoTarget::Insert {
            track: t,
            slot: 0,
            param: ParamId(0),
        };
        lane(&mut p, LaneOwner::Track(t), target);
        assert!(!describe(&p, target).missing);
        p.track_mut(t).unwrap().inserts[0] = Slot::Empty;
        assert!(describe(&p, target).missing);
        assert_eq!(p.track(t).unwrap().lanes.len(), 1);
        assert!(head_label(&describe(&p, target)).ends_with("Ziel fehlt"));
        // Master Insert ohne Effekt.
        let master = AutoTarget::MasterInsert {
            slot: 0,
            param: ParamId(0),
        };
        assert!(describe(&p, master).missing);
        p.master_inserts[0] = fx("Limiter");
        assert!(!describe(&p, master).missing);
        // Der Send fehlt, wenn sein Ziel gelöscht wird.
        let send = AutoTarget::Send { track: t, slot: 0 };
        assert!(!describe(&p, send).missing);
        p.tracks.retain(|tr| tr.name != "Hall");
        assert!(describe(&p, send).missing);
    }

    #[test]
    fn fixed_values_come_from_the_project() {
        let mut p = project();
        let t = drums(&p);
        let track = p.track_mut(t).unwrap();
        track.volume_db = -12.0;
        track.pan = -1.0;
        track.mute = true;
        track.sends[0].level_db = 0.0;
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        assert!(close(fixed_value(&p, AutoTarget::TrackVolume(t)), 0.5));
        assert!(close(fixed_value(&p, AutoTarget::TrackPan(t)), 0.0));
        assert!(close(fixed_value(&p, AutoTarget::TrackMute(t)), 1.0));
        assert!(close(
            fixed_value(&p, AutoTarget::Send { track: t, slot: 0 }),
            0.75
        ));
        assert!(close(fixed_value(&p, AutoTarget::MasterVolume), 0.75));
        // Der Standard des Reglers: Q des Low Shelf ist 1/sqrt(2) in 0,1 bis 20 (log).
        let q = AutoTarget::Insert {
            track: t,
            slot: 0,
            param: ParamId(1),
        };
        let v = fixed_value(&p, q);
        assert!(v > 0.3 && v < 0.6, "{v}");
    }

    #[test]
    fn stepped_lanes_snap_to_steps_and_hold() {
        let mut p = project();
        let t = drums(&p);
        let mut l = AutoLane::new(LaneId(0), AutoTarget::TrackMute(t));
        for (tick, v) in [(0, 0.2), (480, 0.7), (960, 1.0)] {
            l.insert_point(AutoPoint {
                tick: rustdaw_model::Tick(tick),
                value: v,
                curve: PointCurve::Linear,
            });
        }
        let out = normalize_steps(&p, &l);
        let values: Vec<f32> = out.points.iter().map(|x| x.value).collect();
        assert_eq!(values, [0.0, 1.0, 1.0]);
        assert!(out.points.iter().all(|x| x.curve == PointCurve::Hold));
        // Stufenlose Lanes bleiben unberührt.
        let vol = AutoLane {
            target: AutoTarget::TrackVolume(t),
            ..l.clone()
        };
        assert_eq!(normalize_steps(&p, &vol), vol);
        // Ein Schalter und eine Wahl des Effekts stufen auch.
        p.track_mut(t).unwrap().inserts[2] = fx("Sat");
        let kennlinie = AutoLane {
            target: AutoTarget::Insert {
                track: t,
                slot: 2,
                param: ParamId(0),
            },
            ..l
        };
        let out = normalize_steps(&p, &kennlinie);
        let values: Vec<f32> = out.points.iter().map(|x| x.value).collect();
        // Vier Stufen: 0, 1/3, 2/3, 1.
        assert!((values[0] - 1.0 / 3.0).abs() < 1e-6);
        assert!((values[1] - 2.0 / 3.0).abs() < 1e-6);
        assert!((values[2] - 1.0).abs() < 1e-6);
        assert_eq!(LaneScale::Level.snap(0.37), 0.37);
    }
}
