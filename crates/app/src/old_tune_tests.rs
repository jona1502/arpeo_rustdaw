//! Projekte aus der Zeit, als Tune sieben Regler hatte, klingen nach dem Laden wie gemeint.

use std::path::Path;

use rustdaw_model::{
    AutoLane, AutoPoint, AutoTarget, InsertValues, LaneId, ParamId, PointCurve, ProjectDocument,
    Slot, Tick, TrackId,
};
use rustdaw_ui::fx_params::{Control, FxKind};
use rustdaw_ui::persist::document::fx_values;
use rustdaw_ui::popup::effect_logic::InsertOwner;

use crate::plan_build::tests::project;
use crate::project_file::{decode, encode};

/// Grundton D, Moll, 80 ms, 60 %, 15 Cent tiefer, hoch, 40 % im Mix.
const OLD: [f32; 7] = [2.0, 2.0, 80.0, 0.6, -15.0, 2.0, 0.4];

/// Speichert und laedt ein Projekt mit den alten Werten und je einer Lane auf Tempo und Mix.
fn loaded(values: &[f32]) -> ProjectDocument {
    let mut p = project(120.0);
    let id = p.tracks[0].id;
    p.tracks[0].inserts[0] = Slot::Plugin {
        name: "Tune".into(),
        bypass: false,
        external: None,
        sidechain: None,
    };
    for (n, param) in [(1, 2), (2, 6)] {
        let target = AutoTarget::Insert {
            track: id,
            slot: 0,
            param: ParamId(param),
        };
        let mut lane = AutoLane::new(LaneId(n), target);
        lane.insert_point(AutoPoint {
            tick: Tick(0),
            value: 0.25,
            curve: PointCurve::Linear,
        });
        p.tracks[0].lanes.push(lane);
    }
    let document = ProjectDocument {
        project: p,
        assets: Vec::new(),
        inserts: vec![InsertValues {
            track: Some(id),
            slot: 0,
            effect: "Tune".into(),
            values: values.to_vec(),
        }],
        plugins: Vec::new(),
        beat: Vec::new(),
        master_volume_db: 0.0,
    };
    let root = Path::new("/tmp");
    let text = encode(&document, root).unwrap();
    decode(text.as_bytes(), root).unwrap().document
}

#[test]
fn the_knobs_of_an_old_project_keep_their_meaning() {
    let document = loaded(&OLD);
    let kind = FxKind::from_name("Tune").unwrap();
    let track: TrackId = document.project.tracks[0].id;
    let values = fx_values(&document.project, &document.inserts);
    let values = values.values((InsertOwner::Track(track), 0), kind);
    let shown = |name: &str| {
        let index = (0..kind.param_count())
            .find(|i| kind.param(*i).unwrap().name == name)
            .expect(name);
        let param = kind.param(index).unwrap();
        match param.control {
            Control::Choice { labels, .. } => {
                labels[param.control.choice_index(values[index])].to_owned()
            }
            _ => values[index].to_string(),
        }
    };
    for (name, want) in [
        ("Grundton", "D"),
        ("Tonleiter", "Minor"),
        ("Tempo", "80"),
        ("Natürlich", "0.6"),
        ("Feinstimmung", "-15"),
        ("Stimmlage", "Sopran"),
        ("Mix", "0.4"),
        // Was es damals nicht gab, steht auf der Vorgabe.
        ("Modus", "Natürlich"),
        ("Tonart", "Fest"),
        ("Live", "Aus"),
        ("Ziel", "Tonart"),
        ("Quelle", "0"),
    ] {
        assert_eq!(shown(name), want, "{name}");
    }
}

#[test]
fn old_lanes_still_move_tempo_and_mix() {
    let document = loaded(&OLD);
    let plan = crate::plan_build::build_plan(1, 48_000, &document.project, &[], |_| None);
    let values: Vec<f32> = (plan.lanes.iter())
        .map(|l| l.scale.as_ref().unwrap().value(l.points[0].value))
        .collect();
    assert_eq!(values, [100.0, 0.25]);
}
