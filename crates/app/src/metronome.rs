//! Metronom im Wiedergabeplan (ADR 0019, Nachtrag "Metronom").
//!
//! Der Schalter der Transportleiste ist reiner Zustand der Oberfläche, das Protokoll kennt kein
//! Metronom. Er reist deshalb im Song Stand (`SongSnapshot`) zum
//! Thread des Songs, und der Plan Bauer hängt bei eingeschaltetem Metronom die Klicks an den
//! Plan: [`add_clicks`] setzt `Plan::clicks`, eine sortierte Liste kurzer Audio Bereiche auf den
//! Schlägen der Tempo Karte und der Taktart des Modells (nur gelesen). Ein Umschalten ist ein
//! neuer Plan über den vorhandenen Weg.
//!
//! Die zwei Klick Puffer (Akzent und normal) werden hier einmal synthetisiert, im Thread des
//! Songs. Die Engine kopiert sie nur sample genau hinter Master Kette und Master Abgriff auf den
//! Ausgang (ohne Spur, Fader, Mute, Solo, Inserts und Lautheit), im Audio Thread entsteht nichts.
//!
//! Die Klicks reichen bis zum Songende (oder Ende der Schleife), ohne Clips
//! [`DEFAULT_SECONDS`], und sind auf [`MAX_CLICKS`] begrenzt.

use std::f32::consts::TAU;
use std::sync::Arc;

use rustdaw_engine::{AudioRegion, ClipAudio, Plan};
use rustdaw_model::{Project, Tick};

/// Pegel des Akzents, -12 dBFS.
pub const ACCENT_GAIN: f32 = 0.251_188_64;
/// Pegel der anderen Schläge, etwa -15 dBFS.
pub const BEAT_GAIN: f32 = ACCENT_GAIN * 0.7;
/// Tonhöhe des Akzents in Hz.
pub const ACCENT_HZ: f32 = 1_500.0;
/// Tonhöhe der anderen Schläge in Hz.
pub const BEAT_HZ: f32 = 1_000.0;
/// Länge eines Klicks in Sekunden.
pub const CLICK_SECONDS: f32 = 0.030;
/// Abklingzeit der Hüllkurve in Sekunden.
const DECAY_SECONDS: f32 = 0.006;
/// Auslauf am Ende, damit der Klick genau auf 0 endet.
const FADE_OUT_SECONDS: f32 = 0.003;
/// Wie weit ohne Songende geklickt wird.
pub const DEFAULT_SECONDS: u64 = 600;
/// Obergrenze der Klicks je Plan.
pub const MAX_CLICKS: usize = 20_000;

/// Ein Klick: Sinus mit Frequenz `hz`, Spitze 1, schnell abklingend.
fn click(sample_rate: u32, hz: f32) -> Arc<ClipAudio> {
    let rate = sample_rate as f32;
    let frames = (CLICK_SECONDS * rate).round().max(1.0) as usize;
    let fade = ((FADE_OUT_SECONDS * rate) as usize).clamp(1, frames);
    let samples = (0..frames)
        .map(|i| {
            let t = i as f32 / rate;
            let tail = (frames - i) as f32 / fade as f32;
            (TAU * hz * t).sin() * (-t / DECAY_SECONDS).exp() * tail.min(1.0)
        })
        .collect();
    Arc::new(ClipAudio::mono(samples))
}

/// Einstellungen der Klicks, die die Oberfläche meldet (`ClickSettings` in `rustdaw_ui`; das Modul
/// ist ohne Feature `gui` baubar, deshalb steht hier ein eigener Typ).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Click {
    /// Faktor auf die Standardpegel [`ACCENT_GAIN`] und [`BEAT_GAIN`].
    pub gain: f32,
    /// Erster Schlag eines Takts als Akzent. Aus: alle Schläge klingen wie die normalen.
    pub accent: bool,
}

impl Default for Click {
    fn default() -> Self {
        Self {
            gain: 1.0,
            accent: true,
        }
    }
}

/// Hängt die Klicks des Metronoms an `plan` (`Plan::clicks`).
///
/// Ein Schlag liegt auf jeder Zählzeit der Taktart des Projekts, der erste jedes Takts ist der
/// Akzent. Die Lage in Samples kommt aus der Tempo Tabelle des Plans (gleiche Rundung wie bei den
/// Clips), `plan.tempo` muss also schon aus demselben Projekt gebaut sein. Ein Plan mit Rate 0
/// bekommt keine Klicks.
pub fn add_clicks(plan: &mut Plan, project: &Project, cfg: Click) {
    plan.clicks.clear();
    if plan.sample_rate == 0 {
        return;
    }
    let accent = click(plan.sample_rate, ACCENT_HZ);
    let beat = click(plan.sample_rate, BEAT_HZ);
    let horizon = [plan.song_end, plan.loop_range.map(|(_, end)| end)]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or_else(|| u64::from(plan.sample_rate) * DEFAULT_SECONDS);
    let map = &project.tempo_map;
    let mut bar = 1u32;
    'bars: while bar < u32::MAX {
        let sig = map.time_sig_at_bar(bar);
        let start = map.bar_start_tick(bar);
        for i in 0..u64::from(sig.num()) {
            let tick = start.saturating_add(Tick(i * sig.ticks_per_beat())).0;
            let sample = plan.tempo.tick_to_sample(tick);
            if sample >= horizon || plan.clicks.len() >= MAX_CLICKS {
                break 'bars;
            }
            let (audio, gain) = if i == 0 && cfg.accent {
                (&accent, ACCENT_GAIN)
            } else {
                (&beat, BEAT_GAIN)
            };
            let gain = gain * cfg.gain;
            plan.clicks.push(AudioRegion {
                stream_slot: None,
                fade: Default::default(),
                start_sample: sample,
                len_samples: audio.len() as u64,
                source_offset_samples: 0,
                gain,
                track: 0,
                audio: Arc::clone(audio),
            });
        }
        bar += 1;
    }
}

/// Hängt den Vorzähler an `plan` (`Plan::count_in`, `Plan::count_in_frames`): `bars` Takte Klicks,
/// gezählt nach Taktart und Tempo des ersten Takts des Projekts, der erste Schlag jedes Takts ist
/// der Akzent (mit `click.accent`). Der Vorzähler gilt auch ab einer anderen Position, er richtet
/// sich nicht nach dem Tempo dort. Unabhängig vom Schalter des Metronoms. Mit `bars == 0` oder
/// Rate 0 bleibt er leer.
pub fn add_count_in(plan: &mut Plan, project: &Project, click: Click, bars: u8) {
    plan.count_in.clear();
    plan.count_in_frames = 0;
    if plan.sample_rate == 0 || bars == 0 {
        return;
    }
    let map = &project.tempo_map;
    // Die ersten `bars` Takte des Songs liefern Taktart und Tempo, gespielt wird davor.
    let beats: Vec<(Tick, bool)> = (1..=u32::from(bars))
        .flat_map(|bar| {
            let sig = map.time_sig_at_bar(bar);
            let start = map.bar_start_tick(bar);
            (0..u64::from(sig.num())).map(move |i| {
                let tick = start.saturating_add(Tick(i * sig.ticks_per_beat()));
                (tick, i == 0 && click.accent)
            })
        })
        .collect();
    let end = map.bar_start_tick(1 + u32::from(bars));
    push_count_in(plan, &beats, end, map.bar_start_tick(1), click.gain);
}

/// Wie [`add_count_in`], aber genau drei Schläge der ersten Taktart: hoher, tiefer, hoher Klick
/// ("tik tak tik"), auch ohne `click.accent`. Der Song beginnt auf dem vierten Schlag.
pub fn add_three_beats(plan: &mut Plan, project: &Project, click: Click) {
    plan.count_in.clear();
    plan.count_in_frames = 0;
    if plan.sample_rate == 0 {
        return;
    }
    let map = &project.tempo_map;
    let origin = map.bar_start_tick(1);
    let beat = map.time_sig_at_bar(1).ticks_per_beat();
    let at = |i: u64| origin.saturating_add(Tick(i * beat));
    let beats = [(at(0), true), (at(1), false), (at(2), true)];
    push_count_in(plan, &beats, at(3), origin, click.gain);
}

/// Legt je Schlag (Stelle im Song, hoher Klick) einen Klick in den Vorzähler, gerechnet ab
/// `origin`, und setzt seine Länge bis `end`.
fn push_count_in(plan: &mut Plan, beats: &[(Tick, bool)], end: Tick, origin: Tick, gain: f32) {
    let accent = click(plan.sample_rate, ACCENT_HZ);
    let beat = click(plan.sample_rate, BEAT_HZ);
    let origin = plan.tempo.tick_to_sample(origin.0);
    for &(tick, high) in beats {
        let (audio, level) = if high {
            (&accent, ACCENT_GAIN)
        } else {
            (&beat, BEAT_GAIN)
        };
        plan.count_in.push(AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: plan.tempo.tick_to_sample(tick.0).saturating_sub(origin),
            len_samples: audio.len() as u64,
            source_offset_samples: 0,
            gain: level * gain,
            track: 0,
            audio: Arc::clone(audio),
        });
    }
    plan.count_in_frames = plan.tempo.tick_to_sample(end.0).saturating_sub(origin);
}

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
            stream_slot: None,
            fade: Default::default(),
            start_sample: 0,
            len_samples: 10,
            source_offset_samples: 0,
            gain: 1.0,
            track: 0,
            audio: Arc::new(ClipAudio::mono(vec![0.0; 10])),
        });
        if metronome {
            add_clicks(&mut plan, project, Click::default());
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

    fn plan_with(click: Click) -> Box<Plan> {
        let p = project(120.0);
        let mut plan = plan(&p, false);
        add_clicks(&mut plan, &p, click);
        plan
    }

    #[test]
    fn the_volume_scales_every_click_in_db() {
        let base = plan_with(Click::default());
        let louder = plan_with(Click {
            gain: 1.995_262_3,
            accent: true,
        });
        let quiet = plan_with(Click {
            gain: 0.251_188_64,
            accent: true,
        });
        for ((b, l), q) in base
            .clicks
            .iter()
            .zip(&louder.clicks)
            .zip(&quiet.clicks)
            .take(9)
        {
            assert!((l.gain / b.gain - 1.995_262_3).abs() < 1e-4);
            assert!((q.gain / b.gain - 0.251_188_64).abs() < 1e-4);
        }
    }

    #[test]
    fn without_the_accent_every_beat_is_equal() {
        let flat = plan_with(Click {
            gain: 1.0,
            accent: false,
        });
        let first = &flat.clicks[0];
        for c in flat.clicks.iter().take(9) {
            assert_eq!(c.gain, first.gain);
            assert!(
                Arc::ptr_eq(&c.audio, &first.audio),
                "alle mit dem normalen Klick"
            );
        }
        assert_eq!(first.gain, BEAT_GAIN);
    }

    #[test]
    fn the_count_in_is_whole_bars_of_clicks_with_an_accent_on_each_one() {
        let p = project(120.0);
        let mut plan = plan(&p, false);
        add_count_in(&mut plan, &p, Click::default(), 2);
        // 120 BPM in 4/4 bei 48 kHz: 96 000 Samples je Takt.
        assert_eq!(plan.count_in_frames, 2 * 96_000);
        let at: Vec<u64> = plan.count_in.iter().map(|c| c.start_sample).collect();
        assert_eq!(at, (0..8).map(|i| i * 24_000).collect::<Vec<u64>>());
        let g: Vec<f32> = plan.count_in.iter().map(|c| c.gain).collect();
        assert!(g[0] > g[1] && g[4] == g[0] && g[5] == g[1]);
        assert!(plan.clicks.is_empty(), "unabhaengig vom Metronom");
    }

    #[test]
    fn three_beats_alternate_high_and_low_even_without_the_accent() {
        let mut p = project(90.0);
        p.tempo_map.set_time_sig(1, TimeSig::new(6, 8).unwrap());
        let mut plan = plan(&p, true);
        let click = Click {
            gain: 0.5,
            accent: false,
        };
        add_three_beats(&mut plan, &p, click);
        // 90 BPM: 32 000 Samples je Viertel, die Schläge von 6/8 sind Achtel.
        let at: Vec<u64> = plan.count_in.iter().map(|c| c.start_sample).collect();
        assert_eq!(at, [0, 16_000, 32_000]);
        assert_eq!(plan.count_in_frames, 48_000);
        let g: Vec<f32> = plan.count_in.iter().map(|c| c.gain).collect();
        assert_eq!(g, [ACCENT_GAIN * 0.5, BEAT_GAIN * 0.5, ACCENT_GAIN * 0.5]);
        let [tik, tak, tik2] = &plan.count_in[..] else {
            panic!("drei Klicks");
        };
        assert!(Arc::ptr_eq(&tik.audio, &tik2.audio));
        assert!(!Arc::ptr_eq(&tik.audio, &tak.audio), "anderer Ton");
    }

    #[test]
    fn three_beats_are_heard_before_the_song_starts_on_the_next_beat() {
        let p = project(120.0);
        let mut plan = plan(&p, false);
        plan.regions[0].start_sample = 0;
        plan.regions[0].audio = Arc::new(ClipAudio::mono(vec![0.5; 10]));
        add_three_beats(&mut plan, &p, Click::default());
        let out = render(plan, 80_000);
        for beat in 0..3 {
            assert!(peak(&out, beat * 24_000, 1_000) > 0.05, "Schlag {beat}");
            assert!(peak(&out, beat * 24_000 + 10_000, 13_990) < 1e-4);
        }
        let song = out.iter().rposition(|x| x.abs() > 1e-3).expect("Song");
        assert!(
            (72_000..72_010).contains(&song),
            "der Song beginnt auf {song}"
        );
    }

    #[test]
    fn the_count_in_follows_the_click_settings_and_zero_bars_is_off() {
        let p = project(120.0);
        let mut plan = plan(&p, false);
        add_count_in(
            &mut plan,
            &p,
            Click {
                gain: 2.0,
                accent: false,
            },
            1,
        );
        assert_eq!(plan.count_in_frames, 96_000);
        assert!(plan.count_in.iter().all(|c| c.gain == BEAT_GAIN * 2.0));
        add_count_in(&mut plan, &p, Click::default(), 0);
        assert!(plan.count_in.is_empty());
        assert_eq!(plan.count_in_frames, 0);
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
        add_clicks(&mut plan, &project(120.0), Click::default());
        assert_eq!(plan.clicks.len(), 5);
        let mut fast = build_plan(1, SR, &project(999.0), &[], |_| None);
        add_clicks(&mut fast, &project(999.0), Click::default());
        assert!(!fast.clicks.is_empty() && fast.clicks.len() <= 20_000);
    }
}
