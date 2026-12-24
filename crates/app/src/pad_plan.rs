//! Was spielt, wenn ein Scratch Pad gewählt ist (ADR 0039, Schritt 4): die Abschnitte des Pads
//! hintereinander, als eigenes Projekt für den Plan Bauer. Engine und Protokoll merken davon
//! nichts.
//!
//! Clips werden an den Grenzen der Abschnitte geschnitten ([`Clip::split_at`], wie beim Teilen),
//! MIDI Noten mit ihnen, Automation Lanes bekommen an den Grenzen die Werte des Originals. Die
//! Tempo Karte bleibt die des Projekts, sie gilt auf der Zeitleiste des Pads. Eine Schleife gibt
//! es dabei nicht. An den Schnitten liegt keine Blende.

use rustdaw_model::{AutoLane, AutoPoint, Clip, PointCurve, Project, Tick};

/// Größte Zahl an Wiederholungen eines Eintrags, wie in der Pad Ansicht. Eine Datei mit mehr
/// soll den Plan nicht sprengen.
const MAX_REPEAT: u16 = 99;

/// Das Projekt in der Reihenfolge des Pads.
#[derive(Debug, Clone)]
pub struct Played {
    /// Spuren und Lanes in der Reihenfolge des Pads.
    pub project: Project,
    /// Länge des Pads, hier endet der Song auch dann, wenn am Ende nichts mehr klingt.
    pub length: Tick,
}

/// Die Bereiche der Zeitleiste, die das gewählte Pad nacheinander spielt. `None` ohne gewähltes
/// Pad, dann gilt das Projekt, wie es ist.
fn ranges(project: &Project) -> Option<Vec<(Tick, Tick)>> {
    let pad = project.pad(project.active_pad?)?;
    let mut out = Vec::new();
    for item in &pad.items {
        let Some(section) = project.sections.iter().find(|s| s.id == item.section) else {
            continue;
        };
        if section.length == Tick::ZERO {
            continue;
        }
        for _ in 0..item.repeat.clamp(1, MAX_REPEAT) {
            out.push((section.start, section.end()));
        }
    }
    Some(out)
}

/// Das Stück von `clip` im Bereich `[from, to)`, `None` wenn er ihn nicht berührt.
fn piece(clip: &Clip, from: Tick, to: Tick) -> Option<Clip> {
    let from = clip.start.max(from);
    let to = clip.end().min(to);
    if to <= from {
        return None;
    }
    let mut piece = clip.clone();
    if piece.start < from {
        piece = piece.split_at(from, piece.id)?.1;
    }
    if to < piece.end() {
        piece = piece.split_at(to, piece.id)?.0;
    }
    Some(piece)
}

/// Die Punkte einer Lane in der Reihenfolge der Bereiche. Eine gleichbleibende Lane bleibt, wie
/// sie ist.
fn rearrange_lane(lane: &mut AutoLane, ranges: &[(Tick, Tick)]) {
    if lane.points.windows(2).all(|w| w[0].value == w[1].value) {
        return;
    }
    let mut points: Vec<AutoPoint> = Vec::new();
    let mut dest = 0u64;
    for &(from, to) in ranges {
        let length = to.0.saturating_sub(from.0);
        let after = lane.points.partition_point(|p| p.tick <= from);
        let curve = after
            .checked_sub(1)
            .and_then(|i| lane.points.get(i))
            .map_or(PointCurve::Linear, |p| p.curve);
        if let Some(value) = lane.value_at(from) {
            points.push(AutoPoint {
                tick: Tick(dest),
                value,
                curve,
            });
        }
        let inner = lane.points.iter().filter(|p| from < p.tick && p.tick < to);
        points.extend(inner.map(|p| AutoPoint {
            tick: Tick(dest.saturating_add(p.tick.0 - from.0)),
            ..*p
        }));
        // Der Wert kurz vor der Grenze, damit der nächste Bereich nicht hineinzieht.
        let last = Tick(to.0.saturating_sub(1));
        let end = Tick(dest.saturating_add(length.saturating_sub(1)));
        if points.last().is_none_or(|p| p.tick < end)
            && let Some(value) = lane.value_at(last)
        {
            points.push(AutoPoint {
                tick: end,
                value,
                curve: PointCurve::Linear,
            });
        }
        dest = dest.saturating_add(length);
    }
    lane.points = points;
}

/// Das Projekt, wie das gewählte Pad es spielt, `None` ohne gewähltes Pad.
pub fn played(project: &Project) -> Option<Played> {
    let ranges = ranges(project)?;
    let mut out = project.clone();
    out.active_pad = None;
    out.loop_range = None;
    // Jedes Stück braucht eine eigene Kennung, derselbe Clip kann mehrfach spielen.
    let mut next_id = 0u32;
    let mut length = Tick::ZERO;
    for track in &mut out.tracks {
        let source = std::mem::take(&mut track.clips);
        let mut dest = 0u64;
        for &(from, to) in &ranges {
            for clip in &source {
                if let Some(mut piece) = piece(clip, from, to) {
                    piece.start = Tick(dest.saturating_add(piece.start.0 - from.0));
                    piece.id.0 = next_id;
                    next_id = next_id.saturating_add(1);
                    track.clips.push(piece);
                }
            }
            dest = dest.saturating_add(to.0.saturating_sub(from.0));
        }
        length = Tick(dest);
        for lane in &mut track.lanes {
            rearrange_lane(lane, &ranges);
        }
    }
    if out.tracks.is_empty() {
        length = Tick(ranges.iter().map(|(a, b)| b.0.saturating_sub(a.0)).sum());
    }
    for lane in &mut out.master_lanes {
        rearrange_lane(lane, &ranges);
    }
    Some(Played {
        project: out,
        length,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustdaw_engine::{ClipAudio, Plan};
    use rustdaw_model::{
        AutoLane, AutoMode, AutoTarget, LaneId, PadId, PadItem, Rgb, ScratchPad, Section, SectionId,
    };

    use super::*;
    use crate::clip_loader::Source;
    use crate::freeze::render_track;
    use crate::plan_build::build_plan;
    use crate::plan_build::tests::{add_clip, add_midi_clip, project};

    const SR: u32 = 48_000;
    const BAR: u64 = 3840;
    /// Ein Takt in Samples bei 120 BPM.
    const BAR_S: u64 = 96_000;

    fn audio() -> Arc<ClipAudio> {
        let ramp: Vec<f32> = (0..3 * BAR_S).map(|i| (i % 997) as f32 * 0.0005).collect();
        Arc::new(ClipAudio::new(ramp.clone(), ramp))
    }

    fn plan(p: &Project) -> Plan {
        let a = audio();
        build_plan(1, SR, p, &[], |_| Some(Source::Memory(Arc::clone(&a))))
    }

    fn section(id: u32, start_bar: u64, bars: u64) -> Section {
        Section {
            id: SectionId(id),
            name: format!("S{id}"),
            start: Tick(start_bar * BAR),
            length: Tick(bars * BAR),
            color: Rgb(1, 1, 1),
        }
    }

    /// Ein Audio und ein MIDI Clip über zwei Takte, Abschnitte 1 (Takt 0) und 2 (Takt 1), ein
    /// leerer Abschnitt 3 (Takt 4). Kein Pad gewählt.
    fn two_bars() -> Project {
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (0, 2 * BAR, 0), 0.0);
        add_midi_clip(
            &mut p,
            0,
            (0, 2 * BAR, 0),
            &[(0, 960, 60, 100), (BAR, 960, 64, 100)],
        );
        p.sections = vec![section(1, 0, 1), section(2, 1, 1), section(3, 4, 1)];
        p
    }

    /// Wählt ein Pad aus `(Abschnitt, Wiederholungen)`.
    fn with_pad(mut p: Project, items: &[(u32, u16)]) -> Project {
        p.pads.push(ScratchPad {
            id: PadId(1),
            name: "Idee".into(),
            items: items
                .iter()
                .map(|&(section, repeat)| PadItem {
                    section: SectionId(section),
                    repeat,
                })
                .collect(),
        });
        p.active_pad = Some(PadId(1));
        p
    }

    fn regions(plan: &Plan) -> Vec<(u64, u64, u64)> {
        plan.regions
            .iter()
            .map(|r| (r.start_sample, r.len_samples, r.source_offset_samples))
            .collect()
    }

    fn notes(plan: &Plan) -> Vec<(u64, bool, u8)> {
        let mut v: Vec<_> = plan
            .notes
            .iter()
            .map(|n| (n.sample, n.on, n.pitch))
            .collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn without_a_chosen_pad_nothing_changes() {
        let p = two_bars();
        assert!(played(&p).is_none());
        let mut q = with_pad(p.clone(), &[(2, 1)]);
        q.active_pad = None;
        assert!(played(&q).is_none());
        let (a, b) = (plan(&p), plan(&q));
        assert_eq!(regions(&a), regions(&b));
        assert_eq!(notes(&a), notes(&b));
        assert_eq!(a.song_end, b.song_end);
        q.active_pad = Some(PadId(9));
        assert!(played(&q).is_none(), "ein fehlendes Pad gilt nicht");
    }

    #[test]
    fn the_pad_plays_its_sections_one_after_another() {
        let mut p = with_pad(two_bars(), &[(2, 2), (1, 1)]);
        p.loop_range = Some((Tick::ZERO, Tick(BAR)));
        let got = plan(&p);
        assert_eq!(
            regions(&got),
            [
                (0, BAR_S, BAR_S),
                (BAR_S, BAR_S, BAR_S),
                (2 * BAR_S, BAR_S, 0)
            ]
        );
        assert_eq!(
            notes(&got),
            [
                (0, true, 64),
                (24_000, false, 64),
                (BAR_S, true, 64),
                (BAR_S + 24_000, false, 64),
                (2 * BAR_S, true, 60),
                (2 * BAR_S + 24_000, false, 60),
            ]
        );
        assert_eq!(got.song_end, Some(3 * BAR_S));
        assert_eq!(got.loop_range, None);
    }

    #[test]
    fn a_clip_is_cut_at_both_ends_of_a_section() {
        let mut p = two_bars();
        p.sections = vec![Section {
            start: Tick(BAR / 2),
            ..section(1, 0, 1)
        }];
        let p = with_pad(p, &[(1, 1)]);
        assert_eq!(regions(&plan(&p)), [(0, BAR_S, BAR_S / 2)]);
    }

    #[test]
    fn silence_at_the_end_of_the_pad_belongs_to_the_song() {
        let got = plan(&with_pad(two_bars(), &[(1, 1), (3, 1)]));
        assert_eq!(got.song_end, Some(2 * BAR_S));
        assert_eq!(regions(&got), [(0, BAR_S, 0)]);
    }

    #[test]
    fn repeats_stay_within_the_limit_of_the_pad_view() {
        let got = played(&with_pad(two_bars(), &[(1, u16::MAX), (2, 0)])).expect("Pad");
        assert_eq!(got.length, Tick(100 * BAR));
    }

    #[test]
    fn an_empty_pad_plays_nothing() {
        let got = plan(&with_pad(two_bars(), &[]));
        assert!(got.regions.is_empty() && got.notes.is_empty());
        assert_eq!(got.song_end, None);
    }

    #[test]
    fn automation_follows_the_order_of_the_pad() {
        let mut p = two_bars();
        let track = p.tracks[0].id;
        let mut lane = AutoLane {
            id: LaneId(1),
            target: AutoTarget::TrackVolume(track),
            mode: AutoMode::Read,
            points: Vec::new(),
        };
        for (tick, value) in [(0, 0.0), (2 * BAR, 1.0)] {
            lane.insert_point(AutoPoint {
                tick: Tick(tick),
                value,
                curve: PointCurve::Linear,
            });
        }
        p.tracks[0].lanes.push(lane.clone());
        p.master_lanes.push(lane.clone());
        let got = played(&with_pad(p, &[(2, 1), (1, 1)])).expect("Pad");
        for new in [
            &got.project.tracks[0].lanes[0],
            &got.project.master_lanes[0],
        ] {
            for (dest, source) in [(0, BAR), (BAR, 0)] {
                for x in [0, BAR / 2, BAR - 1] {
                    let want = lane.value_at(Tick(source + x)).expect("Wert");
                    let is = new.value_at(Tick(dest + x)).expect("Wert");
                    assert!((want - is).abs() < 1e-3, "{dest}+{x}: {is} statt {want}");
                }
            }
        }
    }

    #[test]
    fn freezing_renders_the_timeline_and_not_the_pad() {
        let p = two_bars();
        let q = with_pad(p.clone(), &[(2, 1)]);
        let render = |p: &Project| {
            let a = audio();
            render_track(
                p,
                p.tracks[0].id,
                SR,
                &[],
                (&[], None),
                |_| Some(Source::Memory(Arc::clone(&a))),
                &|_| {},
            )
            .expect("Freeze")
        };
        let (a, b) = (render(&p), render(&q));
        assert_eq!(a.left.len(), b.left.len());
        assert_eq!(a.left, b.left);
    }
}
