use std::sync::Arc;

use rustdaw_engine::{ClipAudio, Command, Engine, InsertKind, InsertTarget, command_queue};
use rustdaw_model::{
    AutoLane, AutoPoint, AutoTarget, LaneId, PointCurve, Rgb, Tick, Track, TrackKind,
};

use super::*;
use crate::freeze::MAX_TAIL_SECONDS;
use crate::offline::render_aligned;
use crate::plan_build::build_plan;
use crate::plan_build::tests::{add_clip, add_midi_clip, project};

const SR: u32 = 48_000;

/// Zwei Sekunden Audio, links und rechts verschieden.
fn material() -> Arc<ClipAudio> {
    let tone = |hz: f32, i: usize| (i as f32 * hz * std::f32::consts::TAU / SR as f32).sin();
    Arc::new(ClipAudio::new(
        (0..2 * SR as usize).map(|i| 0.3 * tone(220.0, i)).collect(),
        (0..2 * SR as usize).map(|i| 0.2 * tone(330.0, i)).collect(),
    ))
}

fn timing() -> Vec<AssetTiming> {
    vec![AssetTiming {
        id: AssetId(1),
        duration_seconds: 2.0,
        nominal_ticks: Tick(3_840),
    }]
}

fn source(asset: AssetId) -> Option<Source> {
    (asset == AssetId(1)).then(|| Source::Memory(material()))
}

fn delay() -> InsertSetting {
    InsertSetting {
        slot: 0,
        kind: InsertKind::Delay,
        bypass: false,
        values: vec![120.0, 0.5, 0.4, 0.0, 8_000.0],
        plugin: None,
    }
}

fn eq() -> InsertSetting {
    InsertSetting {
        slot: 1,
        kind: InsertKind::Eq,
        bypass: false,
        values: Vec::new(),
        plugin: None,
    }
}

fn add_track(p: &mut Project, kind: TrackKind) -> usize {
    let id = p.next_track_id();
    p.tracks.push(Track::new(id, "t", Rgb(1, 1, 1), kind));
    p.tracks.len() - 1
}

fn lane(id: u32, target: AutoTarget, points: &[(u64, f32)]) -> AutoLane {
    let mut l = AutoLane::new(LaneId(id), target);
    for &(tick, value) in points {
        l.insert_point(AutoPoint {
            tick: Tick(tick),
            value,
            curve: PointCurve::Linear,
        });
    }
    l
}

/// Audio Spur (Send auf den Hall Bus), MIDI Spur, Audio Spur in eine Gruppe, Gruppe, Hall Bus.
fn song() -> Project {
    let mut p = project(120.0);
    add_clip(&mut p, 0, 1, (960, 3_840, 0), -3.0);
    let midi = add_track(&mut p, TrackKind::Midi);
    add_midi_clip(&mut p, midi, (1_920, 1_920, 0), &[(0, 960, 64, 100)]);
    let member = add_track(&mut p, TrackKind::Audio);
    add_clip(&mut p, member, 1, (2_880, 1_920, 0), -6.0);
    let group = add_track(&mut p, TrackKind::Bus);
    let wet = add_track(&mut p, TrackKind::Bus);
    p.tracks[member].output = Some(p.tracks[group].id);
    p.tracks[group].volume_db = -2.0;
    p.tracks[0].pan = -0.4;
    p.tracks[0].sends[0].target = Some(p.tracks[wet].id);
    p.tracks[0].sends[0].level_db = -6.0;
    p
}

fn job<'a>(
    p: &'a Project,
    t: &'a [AssetTiming],
    inserts: &'a [(TrackId, Vec<InsertSetting>)],
    master: &'a [InsertSetting],
    gain: f32,
) -> ExportJob<'a> {
    ExportJob {
        project: p,
        assets: t,
        sample_rate: SR,
        inserts,
        master_inserts: master,
        master_gain: gain,
        rack: None,
    }
}

fn keep(_: f32) -> bool {
    true
}

fn run(job: &ExportJob, stem: Option<usize>, loop_only: bool, length: Length) -> AudioBuffer {
    let span = span(job, loop_only).unwrap();
    let stem = stem.map(|track| Stem { track, dry: false });
    render(job, stem, span, length, &mut source, &keep).unwrap()
}

fn dry(job: &ExportJob, track: usize, len: usize) -> AudioBuffer {
    let stem = Some(Stem { track, dry: true });
    let span = span(job, false).unwrap();
    render(job, stem, span, Length::Exact(len), &mut source, &keep).unwrap()
}

fn whole(job: &ExportJob) -> AudioBuffer {
    let (a, b) = span(job, false).unwrap();
    run(job, None, false, Length::Exact((b - a) as usize))
}

fn max_diff(a: &AudioBuffer, b: &AudioBuffer) -> f32 {
    assert_eq!(a.left.len(), b.left.len(), "gleiche Länge");
    (0..a.left.len())
        .map(|i| {
            (a.left[i] - b.left[i])
                .abs()
                .max((a.right[i] - b.right[i]).abs())
        })
        .fold(0.0, f32::max)
}

fn peak(b: &AudioBuffer) -> f32 {
    b.left
        .iter()
        .chain(&b.right)
        .fold(0.0, |p, s| p.max(s.abs()))
}

/// Die Engine wie die laufende: Plan, Inserts, Play, ohne `SetMaster`, danach der Fader.
fn play_live(p: &Project, gain: f32, frames: usize) -> AudioBuffer {
    let mut plan = build_plan(1, SR, p, &timing(), source);
    plan.tracks[0].inserts = Some(0);
    plan.tracks[4].inserts = Some(4);
    let (mut tx, rx) = command_queue(SR as f32);
    let mut engine = Engine::new(SR as f32, rx, Vec::new());
    tx.set_plan(Box::new(plan)).unwrap();
    let chains = [
        (InsertTarget::Plan(0), delay()),
        (InsertTarget::Plan(4), delay()),
        (InsertTarget::Master, eq()),
    ];
    for (target, i) in chains {
        tx.send(Command::SetInsertKind {
            target,
            slot: i.slot,
            kind: Some(i.kind),
        })
        .unwrap();
        for (n, v) in i.values.iter().enumerate() {
            tx.send(Command::SetInsertParam {
                target,
                slot: i.slot,
                param: n as u8,
                value: *v,
            })
            .unwrap();
        }
    }
    tx.send(Command::Play).unwrap();
    let mut out = render_aligned(&mut engine, SR, frames);
    out.left
        .iter_mut()
        .chain(&mut out.right)
        .for_each(|s| *s *= gain);
    out
}

fn inserts(p: &Project) -> Vec<(TrackId, Vec<InsertSetting>)> {
    vec![
        (p.tracks[0].id, vec![delay()]),
        (p.tracks[4].id, vec![delay()]),
    ]
}

#[test]
fn the_export_equals_what_the_live_engine_plays() {
    let mut p = song();
    // Automation auf dem Pegel der MIDI Spur, von -36 dB auf 0 dB.
    let midi = p.tracks[1].id;
    p.tracks[1].lanes.push(lane(
        1,
        AutoTarget::TrackVolume(midi),
        &[(0, 0.25), (3_840, 0.75)],
    ));
    let t = timing();
    let ins = inserts(&p);
    let master = [eq()];
    let j = job(&p, &t, &ins, &master, 0.5);
    let out = whole(&j);
    let live = play_live(&p, 0.5, out.left.len());
    assert!(peak(&live) > 0.02, "der Test braucht Signal");
    let diff = max_diff(&out, &live);
    assert!(diff < 1e-6, "Export weicht um {diff} ab");
}

#[test]
fn a_clip_at_the_start_is_not_faded_in() {
    let mut p = project(120.0);
    add_clip(&mut p, 0, 1, (0, 1_920, 0), 0.0);
    p.tracks[0].pan = -1.0;
    let t = timing();
    let out = whole(&job(&p, &t, &[], &[], 1.0));
    let src = material();
    // 0,8 ist die Master Stufe der Engine wie live.
    for i in [0usize, 1, 5, 63, 64, 1_000] {
        let want = src.left()[i] * 0.8;
        assert!((out.left[i] - want).abs() < 1e-5, "Frame {i}");
    }
}

#[test]
fn the_master_lane_replaces_the_fader() {
    let mut p = project(120.0);
    add_clip(&mut p, 0, 1, (0, 1_920, 0), 0.0);
    // 0,625 der Bahn sind -6 dB.
    p.master_lanes
        .push(lane(7, AutoTarget::MasterVolume, &[(0, 0.625)]));
    let t = timing();
    let quiet = whole(&job(&p, &t, &[], &[], 0.25));
    let same = whole(&job(&p, &t, &[], &[], 1.0));
    assert!(max_diff(&quiet, &same) < 1e-7, "der Fader zählt nicht");
    p.master_lanes.clear();
    let flat = whole(&job(&p, &t, &[], &[], 0.501_187));
    assert!(
        max_diff(&quiet, &flat) < 1e-3,
        "die Lane klingt wie der Fader"
    );
}

#[test]
fn the_span_is_the_song_or_the_loop() {
    let mut p = song();
    let t = timing();
    // 120 BPM: 960 Ticks sind 24 000 Samples.
    let end = span(&job(&p, &t, &[], &[], 1.0), false).unwrap();
    assert_eq!(end, (0, 120_000));
    assert!(
        span(&job(&p, &t, &[], &[], 1.0), true).is_err(),
        "keine Schleife"
    );
    p.loop_range = Some((Tick(960), Tick(2_880)));
    let j = job(&p, &t, &[], &[], 1.0);
    assert_eq!(span(&j, true).unwrap(), (24_000, 72_000));
    let empty = project(120.0);
    assert!(span(&job(&empty, &t, &[], &[], 1.0), false).is_err());
}

#[test]
fn the_loop_range_is_the_slice_of_the_song_without_what_follows() {
    let mut p = project(120.0);
    add_clip(&mut p, 0, 1, (0, 1_920, 0), 0.0);
    add_clip(&mut p, 0, 1, (3_840, 960, 0), 0.0);
    p.loop_range = Some((Tick(960), Tick(2_880)));
    let t = timing();
    let j = job(&p, &t, &[], &[], 1.0);
    let part = run(&j, None, true, Length::Exact(48_000));
    let all = whole(&j);
    for i in 0..24_000 {
        assert_eq!(part.left[i], all.left[24_000 + i], "Frame {i}");
    }
    // Mit Ausklang darf der Clip hinter der Schleife nicht auftauchen.
    let tail = run(&j, None, true, Length::Tail);
    assert_eq!(tail.left.len(), 48_000, "ohne Effekt kein Ausklang");
}

#[test]
fn the_tail_is_rendered_until_the_effects_are_silent() {
    let mut p = project(120.0);
    add_clip(&mut p, 0, 1, (0, 1_920, 0), 0.0);
    let t = timing();
    let ins = vec![(p.tracks[0].id, vec![delay()])];
    let j = job(&p, &t, &ins, &[], 1.0);
    let cut = whole(&j);
    assert_eq!(cut.left.len(), 48_000, "ohne Ausklang genau der Bereich");
    let tail = run(&j, None, false, Length::Tail);
    assert!(tail.left.len() > 60_000, "Echo hinter dem Clip");
    assert!(tail.left.len() < 48_000 + MAX_TAIL_SECONDS * SR as usize);
    assert!(peak(&tail) > 0.0);
    assert!(tail.left[tail.left.len() - 1].abs() < 1e-3);
}

#[test]
fn master_bound_stems_sum_to_the_mix() {
    let p = song();
    let t = timing();
    let ins = inserts(&p);
    let j = job(&p, &t, &ins, &[], 0.7);
    let mix = run(&j, None, false, Length::Tail);
    let len = mix.left.len();
    assert_eq!(stem_tracks(&j), vec![0, 1, 2, 3, 4]);
    let stem = |i| run(&j, Some(i), false, Length::Exact(len));
    // Spur 2 läuft in die Gruppe (3): sie steckt in deren Datei.
    let mut sum = stem(0);
    for i in [1, 3, 4] {
        let s = stem(i);
        sum.left.iter_mut().zip(&s.left).for_each(|(a, b)| *a += b);
        sum.right
            .iter_mut()
            .zip(&s.right)
            .for_each(|(a, b)| *a += b);
    }
    let diff = max_diff(&sum, &mix);
    assert!(diff < 1e-5, "Summe weicht um {diff} ab");
    // Die Spur in der Gruppe allein ist ihr Clip hinter dem eigenen Fader, ohne die Gruppe:
    // erst die Gruppe legt ihren Fader (-2 dB, Pan Mitte mit gleicher Leistung) darauf.
    let member = stem(2);
    let group = stem(3);
    let want = 10f32.powf(-2.0 / 20.0) * std::f32::consts::FRAC_1_SQRT_2;
    for i in (80_000..100_000).step_by(997) {
        assert!((group.left[i] - member.left[i] * want).abs() < 1e-5, "{i}");
    }
}

#[test]
fn muted_tracks_get_no_stem_and_solo_keeps_its_path() {
    let mut p = song();
    let t = timing();
    p.tracks[1].mute = true;
    let j = job(&p, &t, &[], &[], 1.0);
    assert_eq!(stem_tracks(&j), vec![0, 2, 3, 4]);
    p.tracks[1].mute = false;
    p.tracks[2].solo = true;
    let j = job(&p, &t, &[], &[], 1.0);
    // Die Solo Spur und ihr Bus.
    assert_eq!(stem_tracks(&j), vec![2, 3]);
    let mix = whole(&j);
    let group = run(&j, Some(3), false, Length::Exact(mix.left.len()));
    assert!(
        max_diff(&mix, &group) < 1e-5,
        "der Mix ist die Gruppe allein"
    );
    assert!(peak(&group) > 0.02);
}

/// Trocken heißt: das Material des Clips, wie es ist. Fader, Pan, Mute, Solo, Effekte, Sends,
/// Automation und Master ändern nichts daran.
#[test]
fn a_dry_stem_is_the_clip_itself() {
    let mut p = song();
    let t = timing();
    let id = p.tracks[0].id;
    if let rustdaw_model::ClipContent::Audio { gain_db, .. } = &mut p.tracks[0].clips[0].content {
        *gain_db = 0.0;
    }
    p.tracks[0].volume_db = -20.0;
    p.tracks[0].mute = true;
    p.tracks[1].solo = true;
    p.tracks[0].lanes = vec![
        lane(90, AutoTarget::TrackVolume(id), &[(0, 0.2), (3_840, 0.9)]),
        lane(91, AutoTarget::TrackPan(id), &[(0, 0.0)]),
    ];
    p.master_lanes = vec![lane(92, AutoTarget::MasterVolume, &[(0, 0.3)])];
    let ins = vec![(id, vec![delay(), pure_delay()])];
    let j = job(&p, &t, &ins, &[], 0.3);
    let got = dry(&j, 0, 140_000);
    // Der Clip beginnt bei Tick 960, eine halbe Sekunde.
    let want = material();
    assert!(got.left[..24_000].iter().all(|s| *s == 0.0));
    for i in (24_100..110_000).step_by(83) {
        let (l, r) = (want.left()[i - 24_000], want.right()[i - 24_000]);
        assert!((got.left[i] - l).abs() < 1e-5, "{i}: {} {l}", got.left[i]);
        assert!((got.right[i] - r).abs() < 1e-5, "{i}: {} {r}", got.right[i]);
    }
    assert!(got.left[121_000..].iter().all(|s| *s == 0.0), "kein Echo");
}

/// Laute Spuren kommen trocken heil heraus, der Begrenzer der Engine greift nicht.
#[test]
fn a_loud_dry_stem_is_not_limited() {
    let mut p = song();
    let t = timing();
    if let rustdaw_model::ClipContent::Audio { gain_db, .. } = &mut p.tracks[0].clips[0].content {
        *gain_db = 12.0;
    }
    let got = dry(&job(&p, &t, &[], &[], 1.0), 0, 60_000);
    let want = 0.3 * 10f32.powf(12.0 / 20.0);
    assert!((peak(&got) - want).abs() < 0.01, "{} {want}", peak(&got));
}

/// Ein MIDI Spur klingt trocken wie ohne Effekte bei 0 dB.
#[test]
fn a_dry_midi_stem_keeps_its_instrument() {
    let mut p = song();
    let t = timing();
    let id = p.tracks[1].id;
    let plain = run(
        &job(&p, &t, &[], &[], 1.0),
        Some(1),
        false,
        Length::Exact(120_000),
    );
    p.tracks[1].volume_db = -9.0;
    let ins = vec![(id, vec![delay()])];
    let got = dry(&job(&p, &t, &ins, &[], 1.0), 1, 120_000);
    assert!(peak(&got) > 0.01);
    // Pan Mitte und die Master Stufe der Engine liegen nur auf dem Stem mit Effekten.
    let factor = 0.8 * std::f32::consts::FRAC_1_SQRT_2;
    for i in (0..120_000).step_by(61) {
        assert!((got.left[i] * factor - plain.left[i]).abs() < 1e-5, "{i}");
    }
}

/// Wer eine stumme Spur ausdrücklich wählt, will sie hören.
#[test]
fn a_chosen_muted_or_unsoloed_track_sounds_in_its_stem() {
    let t = timing();
    let p = song();
    let want = run(
        &job(&p, &t, &[], &[], 1.0),
        Some(3),
        false,
        Length::Exact(140_000),
    );
    assert!(peak(&want) > 0.01);
    for change in [
        (|p: &mut Project| p.tracks[3].mute = true) as fn(&mut Project),
        |p| p.tracks[1].solo = true,
    ] {
        let mut p = song();
        change(&mut p);
        let j = job(&p, &t, &[], &[], 1.0);
        let got = run(&j, Some(3), false, Length::Exact(140_000));
        assert!(max_diff(&got, &want) < 1e-6);
    }
}

/// Was die Auswahl im Fenster über jede Spur weiß, ohne Audio zu laden.
#[test]
fn the_tracks_tell_whether_they_sound_and_what_they_hold() {
    let mut p = song();
    let t = timing();
    add_track(&mut p, TrackKind::Audio);
    p.tracks[1].mute = true;
    let of = |p: &Project| -> Vec<(bool, bool, bool)> {
        let found = stem_infos(&job(p, &t, &[], &[], 1.0));
        found
            .iter()
            .map(|s| (s.audible, s.content, s.own))
            .collect()
    };
    let (own, bus) = ((true, true, true), (true, true, false));
    assert_eq!(
        of(&p),
        [
            own,
            (false, true, true),
            own,
            bus,
            bus,
            (true, false, false)
        ]
    );
    p.tracks[1].mute = false;
    p.tracks[2].solo = true;
    let heard: Vec<bool> = of(&p).iter().map(|s| s.0).collect();
    assert_eq!(heard, [false, false, true, true, false, false]);
    // Das Solo nimmt dem Hall Bus nichts weg: ohne es liefe die erste Spur hinein.
    let filled: Vec<bool> = of(&p).iter().map(|s| s.1).collect();
    assert_eq!(filled, [true, true, true, true, true, false]);
}

/// Die Spuren, die von sich aus eine Datei bekommen.
fn stem_tracks(job: &ExportJob) -> Vec<usize> {
    let infos = stem_infos(job).into_iter().enumerate();
    let heard = infos.filter(|(_, s)| s.audible && s.content);
    heard.map(|(i, _)| i).collect()
}

/// Ein Plugin mit Kabeln im Projekt. Den Klang im Platz bestimmt [`InsertSetting`].
fn wired(sidechain: Option<TrackId>, output: Option<TrackId>) -> rustdaw_model::Slot {
    let mut cables = rustdaw_model::PluginCables {
        sidechain,
        ..Default::default()
    };
    cables.set_output(0, output);
    rustdaw_model::Slot::Plugin {
        name: "P".to_owned(),
        bypass: false,
        external: Some(rustdaw_model::PluginRef {
            id: "a.b".to_owned(),
            path: "/x.clap".into(),
            instance: 1,
            instrument: false,
            cables: Box::new(cables),
        }),
    }
}

/// Die Datei einer Spur mit Sidechain klingt wie im Mix, die Quelle ist darin nicht zu hören.
#[test]
fn a_stem_keeps_the_sidechain_of_its_track() {
    let mut p = song();
    let t = timing();
    let (first, member) = (p.tracks[0].id, p.tracks[2].id);
    p.tracks[2].inserts[0] = wired(Some(first), None);
    // Die Quelle selbst ist stumm, der Schlüssel kommt trotzdem.
    p.tracks[0].mute = true;
    let gate = InsertSetting {
        slot: 0,
        kind: InsertKind::Compressor,
        bypass: false,
        values: vec![-40.0, 100.0, 0.0, 0.01, 50.0, 24.0],
        plugin: None,
    };
    let ins = vec![(member, vec![gate])];
    let j = job(&p, &t, &ins, &[], 1.0);
    let len = 140_000;
    let mix = run(&j, None, false, Length::Exact(len));
    let mut sum = run(&j, Some(1), false, Length::Exact(len));
    let group = run(&j, Some(3), false, Length::Exact(len));
    sum.left
        .iter_mut()
        .zip(&group.left)
        .for_each(|(a, b)| *a += b);
    sum.right
        .iter_mut()
        .zip(&group.right)
        .for_each(|(a, b)| *a += b);
    let diff = max_diff(&sum, &mix);
    assert!(diff < 1e-5, "Summe weicht um {diff} ab");
    p.tracks[2].inserts[0] = wired(None, None);
    let j = job(&p, &t, &ins, &[], 1.0);
    let own = run(&j, Some(3), false, Length::Exact(len));
    assert!(max_diff(&own, &group) > 0.01, "der Schlüssel wirkt");
}

/// Eine Spur, auf der nur der weitere Ausgang eines Plugins spielt, bekommt eine Datei, auch wenn
/// die Spur des Plugins stumm ist.
#[test]
fn a_track_fed_by_a_plugin_output_gets_a_stem() {
    let mut p = song();
    let t = timing();
    let extra = add_track(&mut p, TrackKind::Audio);
    p.tracks[1].inserts[0] = wired(None, Some(p.tracks[extra].id));
    let j = job(&p, &t, &[], &[], 1.0);
    assert_eq!(stem_tracks(&j), [0, 1, 2, 3, 4, 5]);
    p.tracks[1].mute = true;
    let j = job(&p, &t, &[], &[], 1.0);
    assert_eq!(stem_tracks(&j), [0, 2, 3, 4, 5]);
    p.tracks[1].mute = false;
    // Solo wirkt vorwärts über das Kabel, nicht rückwärts.
    p.tracks[1].solo = true;
    let j = job(&p, &t, &[], &[], 1.0);
    assert_eq!(stem_tracks(&j), [1, 5]);
    p.tracks[1].solo = false;
    p.tracks[extra].solo = true;
    let j = job(&p, &t, &[], &[], 1.0);
    assert_eq!(stem_tracks(&j), [5]);
}

/// Die Rauschunterdrückung mit Stärke 0 verzögert nur, um 1024 Frames (ADR 0055).
fn pure_delay() -> InsertSetting {
    InsertSetting {
        slot: 0,
        kind: InsertKind::Denoise,
        bypass: false,
        values: vec![0.0, 0.0],
        plugin: None,
    }
}

#[test]
fn a_latent_insert_neither_shifts_nor_shortens_the_mix() {
    let p = song();
    let t = timing();
    let plain = whole(&job(&p, &t, &[], &[], 1.0));
    assert!(peak(&plain) > 0.1, "der Test braucht Signal");
    let ins = vec![(p.tracks[0].id, vec![pure_delay()])];
    let track = whole(&job(&p, &t, &ins, &[], 1.0));
    let diff = max_diff(&plain, &track);
    assert!(diff < 1e-5, "Spur Insert: Abweichung {diff}");
    let master = [pure_delay()];
    let summed = whole(&job(&p, &t, &[], &master, 1.0));
    let diff = max_diff(&plain, &summed);
    assert!(diff < 1e-5, "Master Insert: Abweichung {diff}");
}

#[test]
fn stems_stay_aligned_with_a_latent_track() {
    let p = song();
    let t = timing();
    let plain_job = job(&p, &t, &[], &[], 1.0);
    let mix = whole(&plain_job);
    let len = mix.left.len();
    let stem = |j: &ExportJob, i| run(j, Some(i), false, Length::Exact(len));
    // Spur 0 geht in die Summe und in den Hall Bus, Spur 2 in die Gruppe.
    for latent in [0, 2] {
        let ins = vec![(p.tracks[latent].id, vec![pure_delay()])];
        let j = job(&p, &t, &ins, &[], 1.0);
        let mut sum = AudioBuffer {
            sample_rate: SR,
            left: vec![0.0; len],
            right: vec![0.0; len],
        };
        for i in 0..5 {
            let s = stem(&j, i);
            let diff = max_diff(&s, &stem(&plain_job, i));
            assert!(diff < 1e-5, "latent {latent}, Stem {i}: Abweichung {diff}");
            // Spur 2 steckt in der Datei der Gruppe.
            if i != 2 {
                sum.left.iter_mut().zip(&s.left).for_each(|(a, b)| *a += b);
                sum.right
                    .iter_mut()
                    .zip(&s.right)
                    .for_each(|(a, b)| *a += b);
            }
        }
        let diff = max_diff(&sum, &mix);
        assert!(diff < 1e-5, "latent {latent}: Summe weicht um {diff} ab");
    }
}

#[test]
fn progress_climbs_and_cancel_stops_the_render() {
    let p = song();
    let t = timing();
    let j = job(&p, &t, &[], &[], 1.0);
    let s = span(&j, false).unwrap();
    let seen = std::cell::RefCell::new(Vec::new());
    render(&j, None, s, Length::Tail, &mut source, &|f| {
        seen.borrow_mut().push(f);
        true
    })
    .unwrap();
    let seen = seen.into_inner();
    assert!(seen.len() > 10);
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "steigt");
    let calls = std::cell::Cell::new(0);
    let stopped = render(&j, None, s, Length::Tail, &mut source, &|_| {
        calls.set(calls.get() + 1);
        calls.get() < 3
    });
    assert_eq!(stopped.unwrap_err(), RenderError::Cancelled);
    assert_eq!(calls.get(), 3);
}

#[test]
fn many_tracks_with_many_parameters_do_not_overflow_the_command_ring() {
    let mut p = project(120.0);
    add_clip(&mut p, 0, 1, (0, 960, 0), 0.0);
    for _ in 0..59 {
        add_track(&mut p, TrackKind::Audio);
    }
    let ten: Vec<InsertSetting> = (0..10)
        .map(|slot| InsertSetting {
            slot,
            kind: InsertKind::Delay,
            bypass: true,
            values: vec![120.0, 0.5, 0.4, 0.0, 8_000.0],
            plugin: None,
        })
        .collect();
    let ins: Vec<_> = p.tracks.iter().map(|t| (t.id, ten.clone())).collect();
    let t = timing();
    let out = whole(&job(&p, &t, &ins, &[], 1.0));
    assert!(peak(&out) > 0.02);
}
