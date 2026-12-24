//! Bild und Ton eines Clips: die Wellenform der Oberfläche und der Plan der Engine zeigen an jeder
//! Stelle dasselbe Material, auch nach einem Tempo Wechsel.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use rustdaw_engine::ClipAudio;
use rustdaw_model::{ClipContent, PPQ, Project, TempoMap, Tick, TimeSig};
use rustdaw_ui::song::asset_peaks::AssetPeaks;
use rustdaw_ui::song::import::{AssetInfo, AssetTable};
use rustdaw_ui::song::publish::build_snapshot;
use rustdaw_ui::song::retime::{Retimer, nominal_ticks};
use rustdaw_ui::timeline::peaks::PeakSource;

use crate::clip_loader::Source;
use crate::plan_build::tests::{add_clip, project};
use crate::plan_build::{AssetTiming, build_plan};

const RATE: u32 = 8_000;
const SECONDS: usize = 60;
const COLUMNS: usize = 200;

/// Der Pegel steigt über die Datei von 0 auf 1: jeder Wert nennt seine Stelle.
fn table(map: &TempoMap) -> AssetTable {
    let mut song = Project::new("t");
    song.tempo_map = map.clone();
    let mut assets = AssetTable::seeded_from(&song);
    let n = SECONDS * 100;
    assets.register(AssetInfo {
        path: PathBuf::from("/m/a.wav"),
        duration_seconds: SECONDS as f64,
        nominal_ticks: nominal_ticks(map, SECONDS as f64),
        peaks: (0..n).map(|i| i as f32 / n as f32).collect(),
        detail: None,
    });
    assets
}

/// Vergleicht je Spalte des Clips die gezeichnete mit der gehörten Stelle der Datei.
fn same_place(project: &Project, assets: &AssetTable) {
    let clip = &project.tracks[0].clips[0];
    let mut drawn = Vec::new();
    AssetPeaks::new(Rc::new(RefCell::new(assets.clone()))).peaks(clip, COLUMNS, &mut drawn);
    let bpm = project.tempo_map.tempo_at(Tick::ZERO) as f32;
    let song = build_snapshot(1, project, assets, bpm, None);
    let timings: Vec<AssetTiming> = song
        .assets
        .iter()
        .map(|a| AssetTiming {
            id: a.id,
            duration_seconds: a.duration_seconds,
            nominal_ticks: a.nominal_ticks,
        })
        .collect();
    let frames = SECONDS * RATE as usize;
    let audio = Arc::new(ClipAudio::new(vec![0.5; frames], vec![0.5; frames]));
    let plan = build_plan(1, RATE, &song.project, &timings, |_| {
        Some(Source::Memory(audio.clone()))
    });
    let region = &plan.regions[0];
    for (c, drawn) in drawn.iter().enumerate() {
        // Der Wert einer Spalte ist ihr größter, also ihr rechter Rand.
        let tick = clip.start.0 + clip.length.0 * (c as u64 + 1) / COLUMNS as u64;
        let sample = plan.tempo.tick_to_sample(tick) - region.start_sample;
        let heard = (region.source_offset_samples + sample) as f64 / frames as f64;
        let off = (f64::from(*drawn) - heard).abs() * SECONDS as f64;
        assert!(off < 0.03, "Spalte {c}: {off} s daneben");
    }
}

#[test]
fn drawn_and_heard_agree_after_tempo_changes() {
    let mut song = project(120.0);
    let beat = PPQ;
    add_clip(&mut song, 0, 0, (4 * beat, 80 * beat, 10 * beat), 0.0);
    let mut assets = table(&song.tempo_map);
    same_place(&song, &assets);
    let mut faster = song.tempo_map.clone();
    faster.set_tempo(Tick::ZERO, 150.0);
    let mut points = faster.clone();
    points.set_tempo(Tick(20 * beat), 60.0);
    points.set_tempo(Tick(40 * beat), 200.0);
    let slow = TempoMap::new(71.3, TimeSig::COMMON);
    let mut retimer = Retimer::default();
    for map in [faster, points, slow] {
        let retime = retimer.plan(&mut song, &assets, map).expect("neue Karte");
        retime.apply(&mut song);
        assets.follow_tempo(retime.after());
        same_place(&song, &assets);
        let clip = &song.tracks[0].clips[0];
        assert!(matches!(clip.content, ClipContent::Audio { .. }));
        let at = |t: Tick| song.tempo_map.tick_to_seconds(t);
        assert!((at(clip.end()) - at(clip.start) - 40.0).abs() < 0.001);
    }
}
