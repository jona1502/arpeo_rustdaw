//! Automation Lanes für den Plan (ADR 0040, Schritt 2): macht aus `Track::lanes` die
//! [`PlanLane`]s für Spur Lautstärke und Spur Pan.
//!
//! Reine Funktion, wie [`crate::plan_build`], läuft nie im Audio Thread. Abbildung:
//!
//! * **Zeit.** Der Tick eines Punkts wird über die Tempo Tabelle des Plans zum Sample
//!   (`TempoTable::tick_to_sample`), dieselbe Umrechnung wie bei Clips und Seek.
//! * **Lautstärke.** Der normalisierte Wert 0 bis 1 ist der Anteil der Bahn des Pegel Reglers
//!   (`Scale::Level` in `ui`, ADR 0014 Nachtrag Spurkopf): stückweise linear zwischen
//!   (0, -72 dB), (0,25, -36 dB), (0,5, -12 dB), (0,75, 0 dB) und (1, +6 dB). Der Wert im Plan
//!   ist der **Pegel in dB**, 0 wird zu [`LANE_SILENT_DB`] und gilt dort als stumm. Die Engine
//!   blendet linear in dB. Das stimmt mit der Referenz (`AutoLane::value_at` im normalisierten
//!   Raum) überein, solange beide Punkte eines Segments im selben Stück der Kennlinie liegen,
//!   darüber hinaus weicht der Verlauf leicht ab (die Endpunkte stimmen immer).
//! * **Pan.** Linear, `2 * Wert - 1`, also -1 links bis 1 rechts (`Scale::Pan`).
//! * **Modus.** `Off` ignoriert die Lane, `Read` und die Aufnahme Modi `Touch`, `Latch` und
//!   `Write` (der Lader macht sie zu `Read`, hier zur Sicherheit gleich behandelt) spielen sie.
//! * **Ziele.** Nur Lautstärke und Pan einer Spur des Projekts, aufgelöst auf den Index der
//!   Plan Spur (Index in `Project::tracks`). Alles andere (Mute, Sends, Inserts, Master) gehört
//!   zu Schritt 3 und fällt hier weg, ebenso Lanes auf unbekannte Spuren.
//! * **Grenze.** Mehr als [`PLAN_MAX_LANES`] Lanes werden gekürzt, die Zahl der verworfenen
//!   meldet [`PlanLanes::dropped`].

use rustdaw_engine::{LANE_SILENT_DB, PLAN_MAX_LANES, PlanLane, PlanPoint, PlanTarget, TempoTable};
use rustdaw_model::{AutoLane, AutoMode, AutoTarget, Project};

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

/// Übersetzt die Lanes aller Spuren von `project`, Ticks über `tempo`.
pub fn build(project: &Project, tempo: &TempoTable) -> PlanLanes {
    let mut out = PlanLanes::default();
    for track in &project.tracks {
        for lane in &track.lanes {
            let Some(lane) = plan_lane(project, tempo, lane) else {
                continue;
            };
            if out.lanes.len() < PLAN_MAX_LANES {
                out.lanes.push(lane);
            } else {
                out.dropped += 1;
            }
        }
    }
    out
}

fn plan_lane(project: &Project, tempo: &TempoTable, lane: &AutoLane) -> Option<PlanLane> {
    if lane.mode == AutoMode::Off {
        return None;
    }
    let (id, volume) = match lane.target {
        AutoTarget::TrackVolume(id) => (id, true),
        AutoTarget::TrackPan(id) => (id, false),
        _ => return None,
    };
    let index = project.tracks.iter().position(|t| t.id == id)?;
    let points = lane
        .points
        .iter()
        .map(|p| PlanPoint {
            sample: tempo.tick_to_sample(p.tick.0),
            value: if volume {
                level_db(p.value)
            } else {
                pan(p.value)
            },
            curve: p.curve,
        })
        .collect();
    Some(PlanLane {
        id: lane.id.0,
        target: if volume {
            PlanTarget::TrackVolume(index)
        } else {
            PlanTarget::TrackPan(index)
        },
        points,
    })
}

/// Anteil 0 bis 1 der Bahn des Pegel Reglers als dB. Nicht endlich zählt als 0.
fn level_db(frac: f32) -> f32 {
    let frac = if frac.is_finite() {
        frac.clamp(0.0, 1.0)
    } else {
        0.0
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{AutoPoint, LaneId, PointCurve, Rgb, Tick, Track, TrackId, TrackKind};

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
        let pts: Vec<_> = v.points.iter().map(|q| (q.sample, q.value)).collect();
        assert_eq!(pts.len(), 2);
        assert_eq!(pts[0].0, 0);
        assert!(pts[0].1.abs() < 1e-4);
        assert_eq!(pts[1].0, 480);
        assert!((pts[1].1 + 12.0).abs() < 1e-4);
        assert_eq!(v.points[0].curve, PointCurve::EaseIn);
        let pn = &out.lanes[1];
        assert_eq!((pn.id, pn.target), (11, PlanTarget::TrackPan(1)));
        assert_eq!(
            pn.points
                .iter()
                .map(|q| (q.sample, q.value))
                .collect::<Vec<_>>(),
            vec![(100, -1.0), (200, 1.0)]
        );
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
    fn off_other_targets_and_unknown_tracks_are_skipped() {
        let mut p = project(2);
        let mut off = lane(1, AutoTarget::TrackPan(TrackId(1)), &[(0, 1.0)]);
        off.mode = AutoMode::Off;
        p.tracks[0].lanes = vec![
            off,
            lane(2, AutoTarget::TrackMute(TrackId(1)), &[(0, 1.0)]),
            lane(
                3,
                AutoTarget::Send {
                    track: TrackId(1),
                    slot: 0,
                },
                &[(0, 1.0)],
            ),
            lane(4, AutoTarget::MasterVolume, &[(0, 1.0)]),
            lane(5, AutoTarget::TrackPan(TrackId(99)), &[(0, 1.0)]),
            lane(6, AutoTarget::TrackPan(TrackId(2)), &[(0, 1.0)]),
        ];
        p.master_lanes = vec![lane(7, AutoTarget::MasterVolume, &[(0, 1.0)])];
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
    fn lanes_beyond_the_cap_are_counted() {
        let mut p = project(1);
        p.tracks[0].lanes = (0..PLAN_MAX_LANES as u32 + 5)
            .map(|i| lane(i, AutoTarget::TrackPan(TrackId(1)), &[(0, 1.0)]))
            .collect();
        let out = build(&p, &unit());
        assert_eq!(out.lanes.len(), PLAN_MAX_LANES);
        assert_eq!(out.dropped, 5);
    }

    #[test]
    fn an_empty_project_has_no_lanes() {
        let out = build(&project(2), &unit());
        assert!(out.lanes.is_empty() && out.dropped == 0);
    }

    #[test]
    fn build_plan_carries_the_lanes_into_the_plan() {
        let mut p = project(2);
        p.tracks[1].lanes = vec![lane(
            3,
            AutoTarget::TrackVolume(TrackId(2)),
            &[(0, 0.75), (960, 0.25)],
        )];
        let plan = crate::plan_build::build_plan(7, 48_000, &p, &[], |_| None);
        assert_eq!(plan.lanes.len(), 1);
        assert_eq!(plan.lanes[0].target, PlanTarget::TrackVolume(1));
        // Standardtempo 120 BPM: ein Viertel sind 24 000 Samples.
        assert_eq!(plan.lanes[0].points[1].sample, 24_000);
        assert!((plan.lanes[0].points[1].value + 36.0).abs() < 1e-4);
    }
}
