//! Metronom im Wiedergabeplan (ADR 0019, Nachtrag "Metronom").
//!
//! Stub, wird im nächsten Commit gefüllt.

use rustdaw_engine::Plan;
use rustdaw_model::Project;

/// Hängt die Klicks des Metronoms an `plan` (`Plan::clicks`).
pub fn add_clicks(_plan: &mut Plan, _project: &Project) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_build::build_plan;
    use rustdaw_engine::{AudioRegion, ClipAudio, Command, PlanTrack, demo_engine};
    use rustdaw_model::{Tick, TimeSig};
    use std::sync::Arc;

    const SR: u32 = 48_000;

    fn project(bpm: f64) -> Project {
        let mut p = Project::new("t");
        p.tempo_map.set_tempo(Tick::ZERO, bpm);
        p
    }

    /// Plan mit Tempo Karte des Projekts, einer Spur und einem stummen Bereich (damit der Plan
    /// Inhalt hat und das Testmuster schweigt), Klicks nur mit `metronome`.
    fn plan(project: &Project, metronome: bool) -> Box<Plan> {
        let mut plan = build_plan(1, SR, project, &[], |_| None);
        plan.tracks = vec![PlanTrack::default()];
        plan.regions.push(AudioRegion {
            start_sample: 0,
            len_samples: 10,
            source_offset_samples: 0,
            gain: 1.0,
            track: 0,
            audio: Arc::new(ClipAudio::mono(vec![0.0; 10])),
        });
        if metronome {
            add_clicks(&mut plan, project);
        }
        Box::new(plan)
    }

    fn starts(plan: &Plan, n: usize) -> Vec<u64> {
        plan.clicks.iter().take(n).map(|c| c.start_sample).collect()
    }

    /// Rendert `frames` Frames ab Play, Latenz des Begrenzers abgezogen, nur links.
    fn render(plan: Box<Plan>, frames: usize) -> Vec<f32> {
        let (mut engine, mut tx) = demo_engine(SR as f32);
        tx.send(Command::SetMaster(1.0)).unwrap();
        tx.set_plan(plan).unwrap();
        tx.send(Command::Play).unwrap();
        let latency = engine.latency_samples();
        let mut out = vec![0.0f32; 2 * (frames + latency)];
        for block in out.chunks_mut(2 * 256) {
            engine.render(block);
        }
        out.chunks(2).skip(latency).map(|f| f[0]).collect()
    }

    fn peak(out: &[f32], from: usize, len: usize) -> f32 {
        out[from..from + len]
            .iter()
            .fold(0.0, |m, x| m.max(x.abs()))
    }

    #[test]
    fn clicks_sit_on_every_beat_at_120_bpm() {
        let p = plan(&project(120.0), true);
        // 120 BPM bei 48 kHz: 24 000 Samples je Viertel.
        assert_eq!(
            starts(&p, 9),
            (0..9).map(|i| i * 24_000).collect::<Vec<u64>>()
        );
    }

    #[test]
    fn the_first_beat_of_a_bar_is_louder() {
        let p = plan(&project(120.0), true);
        let gains: Vec<f32> = p.clicks.iter().take(9).map(|c| c.gain).collect();
        for (i, g) in gains.iter().enumerate() {
            if i % 4 == 0 {
                assert!(*g > gains[1], "Schlag {i} ist der Akzent");
                assert_eq!(*g, gains[0]);
            } else {
                assert_eq!(*g, gains[1]);
            }
        }
    }

    #[test]
    fn rendered_clicks_start_exactly_on_the_beat() {
        let out = render(plan(&project(120.0), true), 3 * 24_000 + 2_000);
        for beat in 0..4usize {
            let at = beat * 24_000;
            if at > 0 {
                assert_eq!(out[at - 1], 0.0, "vor Schlag {beat}");
            }
            assert!(
                out[at + 1].abs() > 0.0,
                "Schlag {beat} beginnt auf dem Sample"
            );
        }
        let accent = peak(&out, 0, 2_000);
        let normal = peak(&out, 24_000, 2_000);
        assert!(accent > normal && normal > 0.01, "{accent} gegen {normal}");
        assert!(accent <= 0.26, "etwa -12 dBFS: {accent}");
    }

    #[test]
    fn off_is_silence() {
        let p = plan(&project(120.0), false);
        assert!(p.clicks.is_empty());
        assert!(render(p, 30_000).iter().all(|&x| x == 0.0));
    }

    #[test]
    fn a_tempo_change_moves_the_clicks() {
        let mut project = project(120.0);
        // Ab Takt 2 (Tick 3840) halb so schnell: 48 000 Samples je Viertel.
        project.tempo_map.set_tempo(Tick(3840), 60.0);
        let p = plan(&project, true);
        assert_eq!(
            starts(&p, 7),
            vec![0, 24_000, 48_000, 72_000, 96_000, 144_000, 192_000]
        );
    }

    #[test]
    fn the_time_signature_sets_the_accent_and_the_beat_length() {
        let mut project = project(120.0);
        project
            .tempo_map
            .set_time_sig(1, TimeSig::new(3, 4).unwrap());
        // Ab Takt 3 7/8: Achtel, 12 000 Samples, Akzent alle 7 Schläge.
        project
            .tempo_map
            .set_time_sig(3, TimeSig::new(7, 8).unwrap());
        let p = plan(&project, true);
        let loud = p.clicks[0].gain;
        let accents: Vec<usize> = p
            .clicks
            .iter()
            .take(20)
            .enumerate()
            .filter(|(_, c)| c.gain == loud)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(accents, vec![0, 3, 6, 13]);
        assert_eq!(starts(&p, 9)[6..], [144_000, 156_000, 168_000]);
    }

    #[test]
    fn clicks_cover_the_song_to_its_end_and_stay_bounded() {
        let mut plan = build_plan(1, SR, &project(120.0), &[], |_| None);
        plan.song_end = Some(5 * 24_000);
        add_clicks(&mut plan, &project(120.0));
        assert_eq!(plan.clicks.len(), 5);
        let mut fast = build_plan(1, SR, &project(999.0), &[], |_| None);
        add_clicks(&mut fast, &project(999.0));
        assert!(!fast.clicks.is_empty() && fast.clicks.len() <= 20_000);
    }
}
