//! Aus einer Loop Aufnahme wird je scharfer Audio Spur eine Take Gruppe (ADR 0038): alle Takes
//! einer Spur sind Ausschnitte derselben Datei, das Comp ist der letzte Take, wo er nichts hat der jüngste
//! davor.

use rustdaw_model::{Clip, ClipContent, Project, Take, TakeGroup, Tick, TrackId};

use crate::song::comp::fill_gaps;
use crate::song::comp_edit::{CompEdit, CompKind, create_group};
use crate::song::import::{
    AssetInfo, AssetTable, AudioInfo, ImportAudioEdit, ImportEntry, Probed, RecordedFile,
    punch_fades,
};
use crate::song::loop_takes::{LoopTiming, loop_takes};
use crate::timeline::edit::edge_fade_ticks;

/// Was aus einer Loop Aufnahme wird.
#[derive(Clone, Debug, PartialEq)]
pub enum LoopRecording {
    /// Je scharfer Spur eine Take Gruppe.
    Takes(Box<CompEdit>),
    /// Nur ein Durchgang trägt, aber nicht der erste: ein normaler Clip an seiner Stelle.
    Clip(ImportAudioEdit),
}

/// Plant die Takes einer Loop Aufnahme. `None`, wenn alles wie ohne Schleife bleibt, dann gilt
/// [`crate::song::import::plan_recording`]. Die Datei wird in `assets` eingetragen, die
/// Kennungen kommen aus `project`, der Edit ist noch nicht angewendet.
pub fn plan_loop_recording(
    project: &mut Project,
    assets: &mut AssetTable,
    probed: &Probed,
    timing: LoopTiming,
    punch: Option<(Tick, Tick)>,
) -> Option<LoopRecording> {
    let file = RecordedFile::for_armed(project, probed.clone());
    plan_loop_recordings(project, assets, &[file], timing, punch)
}

/// Wie [`plan_loop_recording`] für mehrere Dateien derselben Aufnahme, jede auf ihre Spuren. Die
/// Durchgänge sind für alle dieselben, die längste Datei gibt sie vor.
pub fn plan_loop_recordings(
    project: &mut Project,
    assets: &mut AssetTable,
    files: &[RecordedFile],
    timing: LoopTiming,
    punch: Option<(Tick, Tick)>,
) -> Option<LoopRecording> {
    let mut usable = Vec::new();
    for file in files {
        let known = |id: &TrackId| project.track(*id).is_some();
        let tracks: Vec<TrackId> = file.tracks.iter().copied().filter(known).collect();
        if let (Ok(info), false) = (&file.probed.result, tracks.is_empty()) {
            usable.push((file, info, tracks));
        }
    }
    let duration = usable
        .iter()
        .map(|(_, info, _)| info.duration_seconds)
        .reduce(f64::max)?;
    let found = loop_takes(project, timing, duration, punch)?;
    let end = found.start.saturating_add(found.length);
    let mut register = |file: &RecordedFile, info: &AudioInfo| {
        assets.register(AssetInfo {
            path: file.probed.path.clone(),
            duration_seconds: info.duration_seconds,
            nominal_ticks: found.nominal_ticks,
            peaks: info.peaks.clone(),
            detail: info.detail.clone(),
        })
    };
    if let [only] = found.takes.as_slice() {
        let start = found.start.saturating_add(only.lead);
        let length = only.length.saturating_sub(only.lead);
        let fades = punch_fades(project, start, length, true, true);
        let mut entries = Vec::new();
        for (file, info, tracks) in usable {
            let asset = register(file, info);
            entries.extend(tracks.into_iter().map(|track| ImportEntry {
                new_track: None,
                insert_after: None,
                rename: None,
                track,
                clip: Clip {
                    id: project.next_clip_id(),
                    start,
                    length,
                    offset: only.offset,
                    name: file.clip_name(),
                    color: None,
                    content: ClipContent::Audio {
                        asset,
                        gain_db: 0.0,
                        fades,
                        warp: None,
                    },
                    comp_of: None,
                },
            }));
        }
        return Some(LoopRecording::Clip(ImportAudioEdit { entries }));
    }
    // Kurze Blende an jeder Kante, die Takes sind mitten aus einer Datei geschnitten.
    let fade = edge_fade_ticks(project, found.start).min(edge_fade_ticks(project, end));
    let mut changes = Vec::new();
    for (file, info, tracks) in usable {
        let asset = register(file, info);
        for track in tracks {
            let mut group = TakeGroup {
                id: project.next_take_group_id(),
                start: found.start,
                length: found.length,
                takes: Vec::with_capacity(found.takes.len()),
                comp: Vec::new(),
            };
            for (i, span) in found.takes.iter().enumerate() {
                group.takes.push(Take {
                    id: project.next_take_id(),
                    name: take_name(file.name.as_deref(), i + 1),
                    asset,
                    offset: span.offset,
                    lead: span.lead,
                    length: span.length,
                    gain_db: 0.0,
                });
            }
            fill_gaps(&mut group, fade);
            changes.extend(create_group(project, track, group));
        }
    }
    Some(LoopRecording::Takes(Box::new(CompEdit {
        kind: CompKind::Record,
        changes,
        new_track: None,
    })))
}

/// Name des Takes `number`: "Lead Vocal 03 Take 2", ohne Namen der Aufnahme "Take 2".
fn take_name(recording: Option<&str>, number: usize) -> String {
    match recording {
        Some(recording) => format!("{recording} Take {number}"),
        None => format!("Take {number}"),
    }
}

/// Der Name in der Take Zeile unter der Spur: nur "Take 2", die Spur steht darüber.
#[must_use]
pub fn short_take_name(name: &str) -> &str {
    name.rfind(" Take ").map_or(name, |at| &name[at + 1..])
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::history::Edit;
    use crate::song::import::{Skip, plan_recording};
    use rustdaw_model::{Rgb, Track, TrackKind};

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
            wait_seconds: 0.0,
        }
    }

    fn takes(p: &mut Project, seconds: f64, start: u64) -> (CompEdit, AssetTable) {
        let mut assets = AssetTable::new();
        match plan_loop_recording(p, &mut assets, &file(seconds), timing(start), None) {
            Some(LoopRecording::Takes(e)) => (*e, assets),
            other => panic!("keine Takes: {other:?}"),
        }
    }

    #[test]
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
