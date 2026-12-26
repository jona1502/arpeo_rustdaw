//! Automation Lanes für den Plan (ADR 0040, Schritte 2 und 3): macht aus `Track::lanes` und
//! `Project::master_lanes` die [`PlanLane`]s.
//!
//! Reine Funktion, wie [`crate::plan_build`], läuft nie im Audio Thread. Abbildung:
//!
//! * **Zeit.** Der Tick eines Punkts wird über die Tempo Tabelle des Plans zum Sample
//!   (`TempoTable::tick_to_sample`), dieselbe Umrechnung wie bei Clips und Seek.
//! * **Pegel** (Spur, Send, Master). Der normalisierte Wert 0 bis 1 ist der Anteil der Bahn des
//!   Pegel Reglers (`Scale::Level` in `ui`, ADR 0014 Nachtrag Spurkopf): stückweise linear
//!   zwischen (0, -72 dB), (0,25, -36 dB), (0,5, -12 dB), (0,75, 0 dB) und (1, +6 dB). Der Wert
//!   im Plan ist der **Pegel in dB**, 0 wird zu [`LANE_SILENT_DB`] und gilt dort als stumm. Die
//!   Engine blendet linear in dB. Das stimmt mit der Referenz (`AutoLane::value_at` im
//!   normalisierten Raum) überein, solange beide Punkte eines Segments im selben Stück der
//!   Kennlinie liegen, darüber hinaus weicht der Verlauf leicht ab (die Endpunkte stimmen immer).
//!   Die Kennlinie gilt auch für die Sends (sie haben keinen eigenen Regler, der Mixer zeigt ihren
//!   Pegel in dB mit dem Höchstwert +6 dB) und für den Master: Fader im Mixer und Regler der
//!   Master Zeile benutzen `Scale::Level`. Nur der kleine Regler der Titelleiste (`chrome::volume`,
//!   -60 bis +6 dB, 0 dB bei 75 Prozent, stückweise linear in zwei Stücken) hat eine andere Bahn.
//! * **Pan.** Linear, `2 * Wert - 1`, also -1 links bis 1 rechts (`Scale::Pan`).
//! * **Mute.** Stufen: ab 0,5 stumm (Wert 1), sonst hörbar (Wert 0), die Kurve der Punkte wird
//!   `Hold`. Die Engine teilt das Stück an der Stufe.
//! * **Insert Parameter.** Der Wert bleibt **normalisiert**, die Engine bildet ihn mit der
//!   [`ParamScale`] der Lane ab (siehe [`crate::insert_params`]:
//!   `ParamDescriptor::denormalize` in der Kurve des Reglers). So läuft eine Frequenz Lane
//!   logarithmisch wie der Regler. Nur Parameter mit `automatable` und nur Plätze mit einem
//!   eingebauten Effekt (Name wie `FxKind::from_name`), die `ParamId` ist der Index der Engine
//!   Tabelle des Effekts.
//! * **Plugins.** Steckt im Platz ein Plugin des Systems, ist die `ParamId` die Kennung, die das
//!   Plugin seinem Parameter gab, und das Ziel [`PlanTarget::External`]. Der Wert bleibt
//!   normalisiert, erst der Host Prozess kennt den Bereich. Ob es den Parameter gibt, weiß der
//!   Plan nicht: das Plugin lädt vielleicht noch.
//! * **Modus.** `Off` ignoriert die Lane, `Read` und die Aufnahme Modi `Touch`, `Latch` und
//!   `Write` (der Lader macht sie zu `Read`, hier zur Sicherheit gleich behandelt) spielen sie.
//! * **Ziele.** Spurziele (Pegel, Pan, Mute, Send, Insert) stehen in `Track::lanes` und werden
//!   über die `TrackId` im Ziel auf den Index der Plan Spur aufgelöst (Index in
//!   `Project::tracks`), Master Ziele (Pegel, Insert) kommen aus `Project::master_lanes`. Ein
//!   Master Ziel in `Track::lanes` und ein Spurziel in `Master::lanes` gelten nicht. Es fallen
//!   weg: unbekannte Spuren, ein Send Platz ohne Ziel (kein Bus) oder mit Stumm, ein Insert Platz
//!   ohne eingebauten Effekt, ein Parameter jenseits der Tabelle oder ohne `automatable`.
//! * **Grenze.** Mehr als [`PLAN_MAX_LANES`] Lanes werden gekürzt (erst die Lanes der Spuren in
//!   Spurreihenfolge, dann die des Masters), die Zahl der verworfenen meldet
//!   [`PlanLanes::dropped`].

use rustdaw_engine::{
    LANE_SILENT_DB, PLAN_MAX_LANES, ParamScale, PlanLane, PlanPoint, PlanTarget, TempoTable,
};
use rustdaw_model::{
    AutoLane, AutoMode, AutoTarget, ParamId, PointCurve, Project, SEND_SLOTS, Slot,
};

use crate::insert_params::{kind_from_name, param_scale};
use crate::plan_build::plan_sends;

/// Stützpunkte der Pegel Kennlinie (Anteil der Bahn, dB), wie `LEVEL_POINTS` in
/// `crates/ui/src/widgets/slider.rs`. Der erste Wert ist die Untergrenze `MIN_DB`.
const LEVEL_POINTS: [(f32, f32); 5] = [
    (0.0, LANE_SILENT_DB),
    (0.25, -36.0),
    (0.5, -12.0),
    (0.75, 0.0),
    (1.0, 6.0),
];

/// Ergebnis von [`build`].
#[derive(Debug, Default)]
pub struct PlanLanes {
    /// Die Lanes für `Plan::lanes`.
    pub lanes: Vec<PlanLane>,
    /// Wie viele Lanes wegen [`PLAN_MAX_LANES`] fehlen.
    pub dropped: usize,
}

/// Wie ein Wert des Modells in den Plan kommt.
#[derive(Clone, Copy)]
enum Unit {
    /// Pegel in dB über die Kennlinie des Pegel Reglers.
    Level,
    /// -1 bis 1.
    Pan,
    /// Stufe 0 oder 1.
    Mute,
    /// Normalisiert, die Engine bildet ab.
    Norm,
}

/// Übersetzt die Lanes aller Spuren und des Masters von `project`, Ticks über `tempo`.
pub fn build(project: &Project, tempo: &TempoTable) -> PlanLanes {
    let mut out = PlanLanes::default();
    let tracks = project
        .tracks
        .iter()
        .flat_map(|t| t.lanes.iter())
        .map(|l| (false, l));
    let master = project.master_lanes.iter().map(|l| (true, l));
    for (master_list, lane) in tracks.chain(master) {
        let Some(lane) = plan_lane(project, tempo, master_list, lane) else {
            continue;
        };
        if out.lanes.len() < PLAN_MAX_LANES {
            out.lanes.push(lane);
        } else {
            out.dropped += 1;
        }
    }
    out
}

/// Ziel, Einheit und Abbildung (nur bei Insert Parametern) einer Lane, `None` wenn sie wegfällt.
fn target_of(
    project: &Project,
    master_list: bool,
    target: AutoTarget,
) -> Option<(PlanTarget, Unit, Option<ParamScale>)> {
    let index = |id| project.tracks.iter().position(|t| t.id == id);
    Some(match target {
        AutoTarget::TrackVolume(id) if !master_list => {
            (PlanTarget::TrackVolume(index(id)?), Unit::Level, None)
        }
        AutoTarget::TrackPan(id) if !master_list => {
            (PlanTarget::TrackPan(index(id)?), Unit::Pan, None)
        }
        AutoTarget::TrackMute(id) if !master_list => {
            (PlanTarget::TrackMute(index(id)?), Unit::Mute, None)
        }
        AutoTarget::Send { track, slot } if !master_list => {
            let at = index(track)?;
            let owner = project.tracks.get(at)?;
            // Nur ein Send mit Bus als Ziel, der nicht stumm ist: die Lane ersetzt den Pegel und
            // dürfte ihn sonst gegen das Stumm des Modells hören lassen.
            let k = usize::from(slot);
            if k >= SEND_SLOTS
                || owner.sends.get(k)?.mute
                || plan_sends(project, owner)[k].is_none()
            {
                return None;
            }
            (PlanTarget::Send { track: at, slot }, Unit::Level, None)
        }
        AutoTarget::MasterVolume if master_list => (PlanTarget::MasterVolume, Unit::Level, None),
        AutoTarget::Insert { track, slot, param } if !master_list => {
            let at = index(track)?;
            if is_external(&project.tracks.get(at)?.inserts, slot) {
                let target = PlanTarget::External {
                    track: at,
                    slot,
                    param: param.0,
                };
                return Some((target, Unit::Norm, None));
            }
            let (kind, param, scale) =
                insert_param(project.tracks.get(at)?.inserts.as_slice(), slot, param)?;
            let target = PlanTarget::Insert {
                track: at,
                slot,
                param,
                kind,
            };
            (target, Unit::Norm, Some(scale))
        }
        AutoTarget::MasterInsert { slot, param } if master_list => {
            if is_external(&project.master_inserts, slot) {
                let param = param.0;
                let target = PlanTarget::MasterExternal { slot, param };
                return Some((target, Unit::Norm, None));
            }
            let (kind, param, scale) =
                insert_param(project.master_inserts.as_slice(), slot, param)?;
            (
                PlanTarget::MasterInsert { slot, param, kind },
                Unit::Norm,
                Some(scale),
            )
        }
        _ => return None,
    })
}

/// Ob im Platz ein Plugin des Systems steckt.
fn is_external(slots: &[Slot], slot: u8) -> bool {
    slots
        .get(usize::from(slot))
        .is_some_and(|s| s.external().is_some())
}

/// Art, Index und Abbildung des Parameters `param` im Platz `slot`, `None` ohne eingebauten
/// Effekt im Platz oder bei einem Parameter, den es nicht gibt oder der nicht automatisierbar ist.
fn insert_param(
    slots: &[Slot],
    slot: u8,
    param: ParamId,
) -> Option<(rustdaw_engine::InsertKind, u8, ParamScale)> {
    let Slot::Plugin { name, .. } = slots.get(usize::from(slot))? else {
        return None;
    };
    let kind = kind_from_name(name)?;
    let param = u8::try_from(param.0).ok()?;
    Some((kind, param, param_scale(kind, param)?))
}

fn plan_lane(
    project: &Project,
    tempo: &TempoTable,
    master_list: bool,
    lane: &AutoLane,
) -> Option<PlanLane> {
    if lane.mode == AutoMode::Off {
        return None;
    }
    let (target, unit, scale) = target_of(project, master_list, lane.target)?;
    let points = lane
        .points
        .iter()
        .map(|p| PlanPoint {
            sample: tempo.tick_to_sample(p.tick.0),
            value: match unit {
                Unit::Level => level_db(p.value),
                Unit::Pan => pan(p.value),
                Unit::Mute => mute(p.value),
                Unit::Norm => unit_value(p.value),
            },
            curve: if matches!(unit, Unit::Mute) {
                PointCurve::Hold
            } else {
                p.curve
            },
        })
        .collect();
    Some(PlanLane {
        id: lane.id.0,
        target,
        points,
        scale,
    })
}

/// Anteil 0 bis 1 der Bahn des Pegel Reglers als dB. Nicht endlich zählt als 0.
fn level_db(frac: f32) -> f32 {
    let frac = unit_value(frac);
    for pair in LEVEL_POINTS.windows(2) {
        let ((f0, d0), (f1, d1)) = (pair[0], pair[1]);
        if frac <= f1 {
            return d0 + (frac - f0) / (f1 - f0) * (d1 - d0);
        }
    }
    LEVEL_POINTS[LEVEL_POINTS.len() - 1].1
}

/// Normalisierter Wert 0 bis 1 als Pan -1 bis 1. Nicht endlich zählt als Mitte.
fn pan(norm: f32) -> f32 {
    if norm.is_finite() {
        norm.clamp(0.0, 1.0) * 2.0 - 1.0
    } else {
        0.0
    }
}

/// Stufe: ab 0,5 stumm (1), sonst hörbar (0). Nicht endlich zählt als hörbar.
fn mute(norm: f32) -> f32 {
    if norm.is_finite() && norm >= 0.5 {
        1.0
    } else {
        0.0
    }
}

/// Auf 0 bis 1 begrenzt, nicht endlich zählt als 0.
fn unit_value(norm: f32) -> f32 {
    if norm.is_finite() {
        norm.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::InsertKind;
    use rustdaw_model::{AutoPoint, LaneId, Rgb, Send, Tick, Track, TrackId, TrackKind};

    fn project(tracks: u32) -> Project {
        let mut p = Project::new("t");
        for i in 1..=tracks {
            p.tracks.push(Track::new(
                TrackId(i),
                format!("T{i}"),
                Rgb(0, 0, 0),
                TrackKind::Audio,
            ));
        }
        p
    }

    fn lane(id: u32, target: AutoTarget, points: &[(u64, f32)]) -> AutoLane {
        let mut l = AutoLane::new(LaneId(id), target);
        for &(tick, value) in points {
            l.insert_point(AutoPoint {
                tick: Tick(tick),
                value,
                curve: PointCurve::EaseIn,
            });
        }
        l
    }

    /// Ein Tick ist ein Sample.
    fn unit() -> TempoTable {
        TempoTable::constant(1.0)
    }

    fn plugin(name: &str) -> Slot {
        Slot::Plugin {
            name: name.into(),
            bypass: false,
            external: None,
            sidechain: None,
        }
    }

    /// Ein Plugin des Systems, das zufällig heißt wie ein eingebauter Effekt.
    fn hosted(instance: u64) -> Slot {
        Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: Some(rustdaw_model::PluginRef {
                id: "a.b".into(),
                path: "/usr/lib/clap/a.clap".into(),
                instance,
                instrument: false,
                cables: Default::default(),
            }),
            sidechain: None,
        }
    }

    #[test]
    fn plugin_parameters_keep_their_id_and_the_normalized_value() {
        let mut p = project(1);
        p.tracks[0].inserts[2] = hosted(7);
        p.master_inserts[1] = hosted(8);
        let param = ParamId(4_000_000_000);
        let track = AutoTarget::Insert {
            track: TrackId(1),
            slot: 2,
            param,
        };
        p.tracks[0]
            .lanes
            .push(lane(1, track, &[(0, 0.25), (9, 1.0)]));
        let master = AutoTarget::MasterInsert { slot: 1, param };
        p.master_lanes.push(lane(2, master, &[(0, 0.5)]));
        let lanes = build(&p, &unit()).lanes;
        assert_eq!(
            lanes.iter().map(|l| l.target).collect::<Vec<_>>(),
            [
                PlanTarget::External {
                    track: 0,
                    slot: 2,
                    param: param.0
                },
                PlanTarget::MasterExternal {
                    slot: 1,
                    param: param.0
                },
            ]
        );
        assert_eq!(values(&lanes[0]), [(0, 0.25), (9, 1.0)]);
        assert!(lanes.iter().all(|l| l.scale.is_none()));
    }

    fn values(l: &PlanLane) -> Vec<(u64, f32)> {
        l.points.iter().map(|q| (q.sample, q.value)).collect()
    }

    #[test]
    fn level_curve_hits_the_marks_of_the_fader() {
        assert_eq!(level_db(0.0), LANE_SILENT_DB);
        assert!((level_db(0.25) + 36.0).abs() < 1e-4);
        assert!((level_db(0.5) + 12.0).abs() < 1e-4);
        assert!(level_db(0.75).abs() < 1e-4);
        assert!((level_db(1.0) - 6.0).abs() < 1e-4);
        // Mitten in einem Stück linear: halber Weg zwischen -12 und 0 dB.
        assert!((level_db(0.625) + 6.0).abs() < 1e-4);
        assert_eq!(level_db(-3.0), LANE_SILENT_DB);
        assert!((level_db(9.0) - 6.0).abs() < 1e-4);
        assert_eq!(level_db(f32::NAN), LANE_SILENT_DB);
    }

    #[test]
    fn pan_maps_the_unit_range_to_minus_one_to_one() {
        assert_eq!(pan(0.0), -1.0);
        assert_eq!(pan(0.5), 0.0);
        assert_eq!(pan(1.0), 1.0);
        assert_eq!(pan(7.0), 1.0);
        assert_eq!(pan(f32::NAN), 0.0);
    }

    #[test]
    fn mute_is_a_step_at_one_half() {
        assert_eq!(mute(0.0), 0.0);
        assert_eq!(mute(0.49), 0.0);
        assert_eq!(mute(0.5), 1.0);
        assert_eq!(mute(1.0), 1.0);
        assert_eq!(mute(f32::NAN), 0.0);
    }

    #[test]
    fn volume_and_pan_lanes_become_plan_lanes_on_the_track_index() {
        let mut p = project(3);
        p.tracks[1].lanes = vec![
            lane(
                10,
                AutoTarget::TrackVolume(TrackId(2)),
                &[(0, 0.75), (480, 0.5)],
            ),
            lane(
                11,
                AutoTarget::TrackPan(TrackId(2)),
                &[(100, 0.0), (200, 1.0)],
            ),
        ];
        let out = build(&p, &unit());
        assert_eq!(out.dropped, 0);
        assert_eq!(out.lanes.len(), 2);
        let v = &out.lanes[0];
        assert_eq!((v.id, v.target), (10, PlanTarget::TrackVolume(1)));
        let pts = values(v);
        assert_eq!(pts.len(), 2);
        assert_eq!(pts[0].0, 0);
        assert!(pts[0].1.abs() < 1e-4);
        assert_eq!(pts[1].0, 480);
        assert!((pts[1].1 + 12.0).abs() < 1e-4);
        assert_eq!(v.points[0].curve, PointCurve::EaseIn);
        assert!(v.scale.is_none());
        let pn = &out.lanes[1];
        assert_eq!((pn.id, pn.target), (11, PlanTarget::TrackPan(1)));
        assert_eq!(values(pn), vec![(100, -1.0), (200, 1.0)]);
    }

    #[test]
    fn ticks_follow_the_tempo_table() {
        let mut p = project(1);
        p.tracks[0].lanes = vec![lane(
            1,
            AutoTarget::TrackPan(TrackId(1)),
            &[(0, 0.5), (960, 1.0), (1920, 0.0)],
        )];
        // 120 BPM bei 48 kHz: ein Viertel (960 Ticks) sind 24 000 Samples.
        let tempo = TempoTable::from_bpm(48_000, 960, &[(0, 120.0)]);
        let out = build(&p, &tempo);
        let samples: Vec<u64> = out.lanes[0].points.iter().map(|q| q.sample).collect();
        assert_eq!(samples, vec![0, 24_000, 48_000]);
        // Nach einem Tempowechsel auf 60 BPM bei Tick 960 dauert das nächste Viertel doppelt.
        let tempo = TempoTable::from_bpm(48_000, 960, &[(0, 120.0), (960, 60.0)]);
        let out = build(&p, &tempo);
        let samples: Vec<u64> = out.lanes[0].points.iter().map(|q| q.sample).collect();
        assert_eq!(samples, vec![0, 24_000, 72_000]);
    }

    #[test]
    fn a_mute_lane_becomes_hold_steps() {
        let mut p = project(2);
        p.tracks[1].lanes = vec![lane(
            4,
            AutoTarget::TrackMute(TrackId(2)),
            &[(0, 0.0), (100, 1.0), (200, 0.3), (300, 0.5)],
        )];
        let out = build(&p, &unit());
        let m = &out.lanes[0];
        assert_eq!(m.target, PlanTarget::TrackMute(1));
        assert_eq!(
            values(m),
            vec![(0, 0.0), (100, 1.0), (200, 0.0), (300, 1.0)]
        );
        assert!(m.points.iter().all(|q| q.curve == PointCurve::Hold));
    }

    /// Spur 1 sendet mit Platz 0 auf den Bus (Spur 2), Platz 1 auf eine Spur (kein Bus).
    fn send_project() -> Project {
        let mut p = project(3);
        p.tracks[1].kind = TrackKind::Bus;
        let to = |id| Send {
            target: Some(TrackId(id)),
            level_db: -6.0,
            pan: 0.0,
            mute: false,
            pre_fader: false,
        };
        p.tracks[0].sends[0] = to(2);
        p.tracks[0].sends[1] = to(3);
        p.tracks[0].sends[2] = Send {
            mute: true,
            ..to(2)
        };
        p
    }

    #[test]
    fn a_send_lane_maps_the_level_curve_and_needs_a_live_send_on_a_bus() {
        let mut p = send_project();
        let send = |slot| AutoTarget::Send {
            track: TrackId(1),
            slot,
        };
        p.tracks[0].lanes = vec![
            lane(1, send(0), &[(0, 0.5), (100, 0.75)]),
            // Ziel ist keine Bus Spur, stummer Send, freier Platz, Platz jenseits der zehn.
            lane(2, send(1), &[(0, 0.5)]),
            lane(3, send(2), &[(0, 0.5)]),
            lane(4, send(5), &[(0, 0.5)]),
            lane(5, send(10), &[(0, 0.5)]),
            lane(
                6,
                AutoTarget::Send {
                    track: TrackId(99),
                    slot: 0,
                },
                &[(0, 0.5)],
            ),
        ];
        let out = build(&p, &unit());
        assert_eq!(out.lanes.len(), 1);
        let l = &out.lanes[0];
        assert_eq!(l.target, PlanTarget::Send { track: 0, slot: 0 });
        let v = values(l);
        assert!((v[0].1 + 12.0).abs() < 1e-4 && v[1].1.abs() < 1e-4, "{v:?}");
    }

    #[test]
    fn master_lanes_come_from_the_project_and_only_with_master_targets() {
        let mut p = project(1);
        p.master_inserts[3] = plugin("Limiter");
        p.master_lanes = vec![
            lane(1, AutoTarget::MasterVolume, &[(0, 0.75), (10, 0.5)]),
            lane(
                2,
                AutoTarget::MasterInsert {
                    slot: 3,
                    param: ParamId(0),
                },
                &[(0, 0.5)],
            ),
            // Ein Spurziel in der Master Liste gilt nicht.
            lane(3, AutoTarget::TrackPan(TrackId(1)), &[(0, 0.5)]),
        ];
        // Ein Master Ziel in der Liste einer Spur gilt nicht.
        p.tracks[0].lanes = vec![lane(4, AutoTarget::MasterVolume, &[(0, 0.5)])];
        let out = build(&p, &unit());
        let ids: Vec<u32> = out.lanes.iter().map(|l| l.id).collect();
        assert_eq!(ids, vec![1, 2]);
        let vol = &out.lanes[0];
        assert_eq!(vol.target, PlanTarget::MasterVolume);
        let v = values(vol);
        assert!(v[0].1.abs() < 1e-4 && (v[1].1 + 12.0).abs() < 1e-4);
        let ins = &out.lanes[1];
        assert_eq!(
            ins.target,
            PlanTarget::MasterInsert {
                slot: 3,
                param: 0,
                kind: InsertKind::Limiter
            }
        );
        assert_eq!(
            ins.points[0].value, 0.5,
            "Insert Werte bleiben normalisiert"
        );
        // Obergrenze des Limiters -60 bis 0 dBFS: 0,5 sind -30.
        assert_eq!(ins.scale.as_ref().unwrap().value(0.5), -30.0);
    }

    #[test]
    fn insert_lanes_need_a_built_in_effect_and_an_automatable_parameter() {
        let mut p = project(2);
        p.tracks[1].inserts[0] = plugin("EQ");
        p.tracks[1].inserts[1] = plugin("Fremdes Plugin");
        p.tracks[1].inserts[2] = plugin("Phaser");
        p.tracks[1].inserts[3] = plugin("Delay");
        let ins = |slot, param| AutoTarget::Insert {
            track: TrackId(2),
            slot,
            param: ParamId(param),
        };
        p.tracks[1].lanes = vec![
            // EQ Band 2 Frequenz (Parameter 3) logarithmisch 20 Hz bis 20 kHz.
            lane(1, ins(0, 3), &[(0, 0.0), (10, 0.5), (20, 1.0)]),
            lane(2, ins(1, 0), &[(0, 0.5)]), // kein eingebauter Effekt
            lane(3, ins(4, 0), &[(0, 0.5)]), // leerer Platz
            lane(4, ins(2, 6), &[(0, 0.5)]), // Phaser Stufen: nicht automatisierbar
            lane(5, ins(2, 7), &[(0, 0.5)]), // jenseits der Tabelle
            lane(6, ins(3, 300), &[(0, 0.5)]), // größer als 255
            lane(7, ins(10, 0), &[(0, 0.5)]), // Platz jenseits der zehn
            lane(
                8,
                AutoTarget::Insert {
                    track: TrackId(1),
                    slot: 0,
                    param: ParamId(0),
                },
                &[(0, 0.5)],
            ), // Spur 1 hat keinen Effekt
            lane(9, ins(3, 4), &[(0, 0.5), (10, 2.0), (20, f32::NAN)]),
        ];
        let out = build(&p, &unit());
        let ids: Vec<u32> = out.lanes.iter().map(|l| l.id).collect();
        assert_eq!(ids, vec![1, 9]);
        let eq = &out.lanes[0];
        assert_eq!(
            eq.target,
            PlanTarget::Insert {
                track: 1,
                slot: 0,
                param: 3,
                kind: InsertKind::Eq
            }
        );
        assert_eq!(values(eq), vec![(0, 0.0), (10, 0.5), (20, 1.0)]);
        let scale = eq.scale.as_ref().unwrap();
        assert!((scale.value(0.0) - 20.0).abs() < 1e-3);
        assert!(
            (scale.value(0.5) - 632.46).abs() < 0.1,
            "geometrische Mitte"
        );
        assert!((scale.value(1.0) - 20_000.0).abs() < 0.1);
        // Werte außerhalb 0 bis 1 werden begrenzt, nicht endliche zählen als 0.
        let delay = &out.lanes[1];
        assert_eq!(values(delay), vec![(0, 0.5), (10, 1.0), (20, 0.0)]);
    }

    #[test]
    fn off_and_unknown_tracks_are_skipped() {
        let mut p = project(2);
        let mut off = lane(1, AutoTarget::TrackPan(TrackId(1)), &[(0, 1.0)]);
        off.mode = AutoMode::Off;
        p.tracks[0].lanes = vec![
            off,
            lane(5, AutoTarget::TrackPan(TrackId(99)), &[(0, 1.0)]),
            lane(6, AutoTarget::TrackPan(TrackId(2)), &[(0, 1.0)]),
            lane(7, AutoTarget::TrackMute(TrackId(99)), &[(0, 1.0)]),
        ];
        let out = build(&p, &unit());
        let ids: Vec<u32> = out.lanes.iter().map(|l| l.id).collect();
        assert_eq!(ids, vec![6]);
        assert_eq!(out.lanes[0].target, PlanTarget::TrackPan(1));
    }

    #[test]
    fn recording_modes_play_like_read() {
        let mut p = project(1);
        for (i, mode) in [AutoMode::Touch, AutoMode::Latch, AutoMode::Write]
            .into_iter()
            .enumerate()
        {
            let mut l = lane(i as u32, AutoTarget::TrackPan(TrackId(1)), &[(0, 1.0)]);
            l.mode = mode;
            p.tracks[0].lanes.push(l);
        }
        assert_eq!(build(&p, &unit()).lanes.len(), 3);
    }

    #[test]
    fn lanes_beyond_the_cap_are_counted_and_the_master_comes_last() {
        let mut p = project(1);
        p.tracks[0].lanes = (0..PLAN_MAX_LANES as u32 + 5)
            .map(|i| lane(i, AutoTarget::TrackPan(TrackId(1)), &[(0, 1.0)]))
            .collect();
        p.master_lanes = vec![lane(999, AutoTarget::MasterVolume, &[(0, 1.0)])];
        let out = build(&p, &unit());
        assert_eq!(out.lanes.len(), PLAN_MAX_LANES);
        assert_eq!(out.dropped, 6, "fünf Spurlanes und die des Masters");
        assert!(out.lanes.iter().all(|l| l.id != 999));
        // Mit Platz bleibt die Master Lane erhalten.
        p.tracks[0].lanes.truncate(3);
        let out = build(&p, &unit());
        assert_eq!(out.lanes.last().map(|l| l.id), Some(999));
        assert_eq!(out.dropped, 0);
    }

    #[test]
    fn an_empty_project_has_no_lanes() {
        let out = build(&project(2), &unit());
        assert!(out.lanes.is_empty() && out.dropped == 0);
    }

    #[test]
    fn build_plan_carries_the_lanes_into_the_plan() {
        let mut p = send_project();
        p.tracks[0].inserts[0] = plugin("Limiter");
        p.master_inserts[0] = plugin("Limiter");
        let ins = AutoTarget::Insert {
            track: TrackId(1),
            slot: 0,
            param: ParamId(0),
        };
        p.tracks[0].lanes = vec![
            lane(
                3,
                AutoTarget::TrackVolume(TrackId(1)),
                &[(0, 0.75), (960, 0.25)],
            ),
            lane(
                4,
                AutoTarget::TrackMute(TrackId(1)),
                &[(0, 0.0), (960, 1.0)],
            ),
            lane(
                5,
                AutoTarget::Send {
                    track: TrackId(1),
                    slot: 0,
                },
                &[(0, 0.5)],
            ),
            lane(6, ins, &[(0, 0.5)]),
        ];
        p.master_lanes = vec![lane(7, AutoTarget::MasterVolume, &[(0, 0.5)])];
        let mut plan = crate::plan_build::build_plan(7, 48_000, &p, &[], |_| None);
        assert_eq!(plan.lanes.len(), 5);
        // Standardtempo 120 BPM: ein Viertel sind 24 000 Samples.
        assert_eq!(plan.lanes[0].points[1].sample, 24_000);
        assert!((plan.lanes[0].points[1].value + 36.0).abs() < 1e-4);
        // Die Engine behält alle: Spur, Send, Insert, Master sind gültige Ziele.
        plan.normalize();
        assert_eq!(plan.lanes.len(), 5);
    }
}
