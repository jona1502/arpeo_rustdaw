//! Aus einer Loop Aufnahme wird je scharfer Audio Spur eine Take Gruppe (ADR 0038): alle Takes
//! sind Ausschnitte derselben Datei, das Comp ist der letzte Take, wo er nichts hat der jüngste
//! davor.

use rustdaw_model::{Project, Tick};

use crate::song::comp_edit::CompEdit;
use crate::song::import::{AssetTable, ImportAudioEdit, Probed};
use crate::song::loop_takes::LoopTiming;

/// Was aus einer Loop Aufnahme wird.
#[derive(Clone, Debug, PartialEq)]
pub enum LoopRecording {
    /// Je scharfer Spur eine Take Gruppe.
    Takes(CompEdit),
    /// Nur ein Durchgang trägt, aber nicht der erste: ein normaler Clip an seiner Stelle.
    Clip(ImportAudioEdit),
}

/// Plant die Takes einer Loop Aufnahme. `None`, wenn alles wie ohne Schleife bleibt, dann gilt
/// [`crate::song::import::plan_recording`]. Der Edit ist noch nicht angewendet.
pub fn plan_loop_recording(
    project: &mut Project,
    assets: &mut AssetTable,
    probed: &Probed,
    timing: LoopTiming,
    punch: Option<(Tick, Tick)>,
) -> Option<LoopRecording> {
    let _ = (project, assets, probed, timing, punch);
    None
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::history::Edit;
    use crate::song::comp_edit::CompKind;
    use crate::song::import::{AudioInfo, Skip, plan_recording};
    use rustdaw_model::{ClipContent, Rgb, Track, TrackKind};

    /// 120 BPM, Schleife von 1 s bis 5 s.
    const LOOP: (Tick, Tick) = (Tick(1920), Tick(9600));

    fn project(armed: usize) -> Project {
        let mut p = Project::new("t");
        for i in 0..armed {
            let id = p.next_track_id();
            let mut t = Track::new(id, format!("{i}"), Rgb(0, 0, 0), TrackKind::Audio);
            t.rec_arm = true;
            p.tracks.push(t);
        }
        p
    }

    fn file(seconds: f64) -> Probed {
        Probed {
            path: PathBuf::from("/r/rec-1.wav"),
            result: Ok(AudioInfo {
                duration_seconds: seconds,
                peaks: vec![0.5],
                detail: None,
            }),
        }
    }

    fn timing(start: u64) -> LoopTiming {
        LoopTiming {
            range: LOOP,
            start: Tick(start),
            lead_seconds: 0.0,
        }
    }

    fn takes(p: &mut Project, seconds: f64, start: u64) -> (CompEdit, AssetTable) {
        let mut assets = AssetTable::new();
        match plan_loop_recording(p, &mut assets, &file(seconds), timing(start), None) {
            Some(LoopRecording::Takes(e)) => (e, assets),
            other => panic!("keine Takes: {other:?}"),
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn every_armed_track_gets_its_own_group_on_the_same_file_in_one_step() {
        let mut p = project(2);
        let before = p.clone();
        let (edit, assets) = takes(&mut p, 10.0, 1920);
        assert_eq!((edit.kind, edit.changes.len()), (CompKind::Record, 2));
        edit.apply_project(&mut p);
        let (a, b) = (&p.tracks[0], &p.tracks[1]);
        let (ga, gb) = (&a.take_groups[0], &b.take_groups[0]);
        assert_ne!(ga.id, gb.id);
        assert_ne!(ga.takes[0].id, gb.takes[0].id);
        assert_eq!(ga.takes[0].asset, gb.takes[0].asset);
        assert_eq!(assets.len(), 1);
        let names: Vec<&str> = ga.takes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Take 1", "Take 2", "Take 3"]);
        // Der letzte Take hat 2 s, dahinter der vorige.
        let comp: Vec<(usize, u64, u64)> = ga
            .comp
            .iter()
            .map(|s| {
                let k = ga.takes.iter().position(|t| t.id == s.take).unwrap();
                (k, s.start.0, s.end().0)
            })
            .collect();
        assert_eq!(comp, [(2, 1920, 5760), (1, 5760, 9600)]);
        assert_eq!(a.clips.len(), 2);
        assert!(a.clips.iter().all(|c| c.comp_of == Some(ga.id)));
        assert_eq!(a.clips[0].name, "Take 3");
        edit.revert_project(&mut p);
        assert_eq!(p.tracks, before.tracks);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn two_passes_from_a_stop_with_a_late_first_pass_make_a_group() {
        // Die Position beim ersten Callback liegt 0,3 s hinter dem Schleifenanfang.
        let mut p = project(1);
        let (edit, _) = takes(&mut p, 3.7 + 4.0, 2496);
        edit.apply_project(&mut p);
        let g = &p.tracks[0].take_groups[0];
        assert_eq!((g.start, g.length), (Tick(1920), Tick(7680)));
        assert_eq!(g.takes.len(), 2);
        assert_eq!((g.takes[0].lead, g.takes[0].offset), (Tick(576), Tick(0)));
        assert_eq!(g.takes[1].lead, Tick::ZERO);
        let clips = &p.tracks[0].clips;
        assert_eq!(clips.len(), 1);
        assert_eq!((clips[0].start, clips[0].length), (Tick(1920), Tick(7680)));
        assert_eq!(clips[0].offset, g.takes[1].offset);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn record_pressed_mid_loop_fills_the_comp_from_the_partial_first_take() {
        // Ab 3 s (Mitte), ein Sprung, Stopp 1 s danach.
        let mut p = project(1);
        let (edit, _) = takes(&mut p, 2.0 + 1.0, 5760);
        edit.apply_project(&mut p);
        let g = &p.tracks[0].take_groups[0];
        let comp: Vec<(u64, u64)> = g.comp.iter().map(|s| (s.start.0, s.end().0)).collect();
        // Take 2 bis 2 s, dahinter erst wieder ab 3 s Material aus Take 1.
        assert_eq!(comp, [(1920, 3840), (5760, 9600)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn one_pass_stays_a_plain_recording() {
        let mut p = project(1);
        let mut assets = AssetTable::new();
        let got = plan_loop_recording(&mut p, &mut assets, &file(3.0), timing(1920), None);
        assert_eq!(got, None);
        assert!(assets.is_empty(), "nichts eingetragen");
        let plain = plan_recording(&mut p, &mut assets, file(3.0), Tick(1920), None);
        assert_eq!(plain.edit.expect("Clip").entries.len(), 1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_single_late_pass_becomes_a_trimmed_clip_without_a_group() {
        let mut p = project(1);
        let mut assets = AssetTable::new();
        // Kurz vor dem Ende begonnen: ein Fetzen, dann ein ganzer Durchgang.
        let got = plan_loop_recording(&mut p, &mut assets, &file(4.1), timing(9408), None);
        let Some(LoopRecording::Clip(edit)) = got else {
            panic!("kein Clip: {got:?}");
        };
        let clip = &edit.entries[0].clip;
        assert_eq!((clip.start, clip.length), (Tick(1920), Tick(7680)));
        assert_eq!((clip.offset, clip.comp_of), (Tick(192), None));
        assert!(matches!(clip.content, ClipContent::Audio { fades, .. } if fades.fade_in.0 > 0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn without_armed_track_or_readable_file_there_are_no_takes() {
        let mut assets = AssetTable::new();
        let mut p = project(0);
        assert_eq!(
            plan_loop_recording(&mut p, &mut assets, &file(10.0), timing(1920), None),
            None
        );
        let mut p = project(1);
        let broken = Probed {
            path: PathBuf::from("/r/x.wav"),
            result: Err(Skip::Empty),
        };
        assert_eq!(
            plan_loop_recording(&mut p, &mut assets, &broken, timing(1920), None),
            None
        );
    }
}
