//! Spur einfrieren (ADR 0043): rendert eine Spur offline, vor Fader und Pan.
//!
//! [`render_track`] baut aus dem Projekt einen Plan mit nur dieser Spur, schickt ihre Inserts
//! samt Reglerwerten an eine eigene Engine und rendert vom Songanfang bis zum Ende der Clips
//! und dem Ausklang der Effekte. Die Engine hat nur den Ausgang hinter Fader, Pan und
//! Master Begrenzer. Damit die Datei das Signal davor trägt, läuft die Spur doppelt, einmal mit
//! Pan ganz links (Faktor 1, rechts 0) und einmal ganz rechts, jeweils mit Pegel 1/16: der
//! linke Kanal der ersten, der rechte der zweiten Spur ergibt das Stereosignal, mal 16 (eine
//! Zweierpotenz, also ohne Rundung). Der Begrenzer greift dabei erst bei einem Signal über etwa
//! +23 dBFS vor dem Fader. Die Datei beginnt bei Tick 0 der Zeitleiste und ist daher mit den
//! Clips der Spur deckungsgleich.
//!
//! Die Rechnung steht ohne `ui` hier, damit sie ohne das Feature `gui` getestet wird. Die
//! Anbindung an die Oberfläche ([`FileFreezer`]) lädt die Dateien in den Speicher (nie als Strom,
//! ein Strom braucht den Lese Thread und die Rechenzeit ist hier egal) und schreibt eine
//! 32 Bit Float WAV Datei in `~/.local/share/rustdaw/frozen/`.

use rustdaw_engine::{
    Command, Engine, INSERT_SLOTS, InsertKind, InsertTarget, Plan, command_queue,
};
use rustdaw_io::AudioBuffer;
use rustdaw_model::{AssetId, Project, Slot, TrackId};

use crate::clip_loader::Source;
use crate::plan_build::{AssetTiming, build_plan};

/// Pegel der beiden Render Spuren: 2 hoch minus 4, damit das Zurückrechnen exakt ist.
const RENDER_GAIN: f32 = 1.0 / 16.0;
/// Faktor, der [`RENDER_GAIN`] aufhebt.
const RENDER_SCALE: f32 = 16.0;
/// Blockgröße beim Rendern in Frames.
const BLOCK_FRAMES: usize = 512;
/// Längster Ausklang hinter dem Ende der Clips in Sekunden (Hall und Echo).
pub const MAX_TAIL_SECONDS: usize = 20;
/// So lange Stille hinter dem Ende der Clips beendet den Ausklang, in Sekunden.
const SILENCE_SECONDS: f32 = 0.5;
/// Ab diesem Betrag zählt ein Sample als hörbar (etwa -100 dBFS).
const AUDIBLE: f32 = 1e-5;

/// Ein belegter Insert Platz mit Reglerwerten.
#[derive(Clone, Debug, PartialEq)]
pub struct InsertSetting {
    /// Platz 0 bis 9.
    pub slot: usize,
    /// Art in der Engine.
    pub kind: InsertKind,
    /// Platz umgangen.
    pub bypass: bool,
    /// Werte aller Parameter in der Reihenfolge der Engine Indizes.
    pub values: Vec<f32>,
}

/// Die Insert Plätze der Spur aus dem Modell, mit den Werten aus `values_of(Platz, Art)`
/// (Standardwerte, wo die Oberfläche keine kennt). Fehlt zu einem Namen der eingebaute Effekt,
/// ist es ein Fehler: die Spur ließe sich nicht so rendern, wie sie klingt.
pub fn insert_settings(
    project: &Project,
    track: TrackId,
    kind_of: impl Fn(&str) -> Option<InsertKind>,
    values_of: impl Fn(usize, InsertKind) -> Vec<f32>,
) -> Result<Vec<InsertSetting>, String> {
    let t = project.track(track).ok_or("Spur nicht gefunden")?;
    let mut out = Vec::new();
    for (slot, s) in t.inserts.iter().enumerate().take(INSERT_SLOTS) {
        if let Slot::Plugin { name, bypass } = s {
            let kind = kind_of(name).ok_or_else(|| {
                format!("Plugin „{name}“ wird offline nicht gerendert, daher nicht einfrierbar")
            })?;
            out.push(InsertSetting {
                slot,
                kind,
                bypass: *bypass,
                values: values_of(slot, kind),
            });
        }
    }
    Ok(out)
}

/// Rendert die Spur `track` des Projekts vor Fader und Pan, ab Tick 0 bis zum Ende der Clips und
/// dem Ausklang der Inserts, bei der Rate `sample_rate`. `audio` liefert die Puffer der
/// Audio Clips (im Speicher, nie als Strom), `progress` bekommt Werte von 0 bis 1.
///
/// Ein Plan ohne Inhalt ist ein Fehler: es gäbe nichts einzufrieren.
pub fn render_track(
    project: &Project,
    track: TrackId,
    sample_rate: u32,
    assets: &[AssetTiming],
    inserts: &[InsertSetting],
    audio: impl FnMut(AssetId) -> Option<Source>,
    progress: &dyn Fn(f32),
) -> Result<AudioBuffer, String> {
    let _ = (
        project,
        track,
        sample_rate,
        assets,
        inserts,
        audio,
        progress,
        RENDER_GAIN,
        RENDER_SCALE,
        BLOCK_FRAMES,
        MAX_TAIL_SECONDS,
        SILENCE_SECONDS,
        AUDIBLE,
    );
    let _: fn(&mut Engine, &Plan) = |_, _| {};
    let _ = (Command::Play, InsertTarget::Master, command_queue);
    Err("nicht umgesetzt".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offline::render_aligned;
    use crate::plan_build::tests::{add_clip, add_midi_clip, project};
    use rustdaw_engine::ClipAudio;
    use std::sync::Arc;

    const SR: u32 = 48_000;

    /// Zwei Sekunden Audio, links und rechts verschieden, laut genug für Effekte.
    fn material() -> Arc<ClipAudio> {
        let frames = 2 * SR as usize;
        let tone = |hz: f32, i: usize| (i as f32 * hz * std::f32::consts::TAU / SR as f32).sin();
        Arc::new(ClipAudio::new(
            (0..frames).map(|i| 0.6 * tone(220.0, i)).collect(),
            (0..frames).map(|i| 0.4 * tone(330.0, i)).collect(),
        ))
    }

    fn timing() -> Vec<AssetTiming> {
        vec![AssetTiming {
            id: AssetId(1),
            duration_seconds: 2.0,
            nominal_ticks: rustdaw_model::Tick(2 * 2 * u64::from(rustdaw_model::PPQ)),
        }]
    }

    fn source(asset: AssetId) -> Option<Source> {
        (asset == AssetId(1)).then(|| Source::Memory(material()))
    }

    fn delay_and_eq() -> Vec<InsertSetting> {
        vec![
            InsertSetting {
                slot: 0,
                kind: InsertKind::Delay,
                bypass: false,
                // Zeit 120 ms, Rückkopplung 0.5, Mischung 0.4, kein Ping Pong, Dämpfung 8 kHz
                values: vec![120.0, 0.5, 0.4, 0.0, 8_000.0],
            },
            InsertSetting {
                slot: 3,
                kind: InsertKind::Chorus,
                bypass: false,
                values: vec![0.8, 0.5, 12.0, 0.0, 0.5, 1.0, 3.0],
            },
        ]
    }

    /// Schickt die Inserts an die Kette `chain` der Engine.
    fn send_inserts(tx: &mut rustdaw_engine::CommandSender, chain: usize, ins: &[InsertSetting]) {
        for i in ins {
            let target = InsertTarget::Plan(chain);
            tx.send(Command::SetInsertKind {
                target,
                slot: i.slot,
                kind: Some(i.kind),
            })
            .unwrap();
            for (p, v) in i.values.iter().enumerate() {
                tx.send(Command::SetInsertParam {
                    target,
                    slot: i.slot,
                    param: p as u8,
                    value: *v,
                })
                .unwrap();
            }
            tx.send(Command::SetInsertBypass {
                target,
                slot: i.slot,
                bypass: i.bypass,
            })
            .unwrap();
        }
    }

    /// Spielt `plan` mit den Inserts auf Kette 0 live ab und rendert `frames` Frames.
    fn play_live(mut plan: Plan, ins: &[InsertSetting], frames: usize) -> AudioBuffer {
        plan.tracks[0].inserts = Some(0);
        let (mut tx, rx) = command_queue(SR as f32);
        let mut engine = Engine::new(SR as f32, rx, Vec::new());
        tx.set_plan(Box::new(plan)).unwrap();
        send_inserts(&mut tx, 0, ins);
        tx.send(Command::Play).unwrap();
        render_aligned(&mut engine, SR, frames)
    }

    /// Das Projekt der Tests: eine Audio Spur mit einem Clip ab Tick 960 (0,5 s) und einem
    /// MIDI Clip dahinter, Fader und Pan nicht in der Mitte.
    fn song() -> Project {
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (960, 3_840, 0), -3.0);
        add_midi_clip(&mut p, 0, (5_760, 1_920, 0), &[(0, 960, 64, 100)]);
        p.tracks[0].volume_db = -6.0;
        p.tracks[0].pan = 0.25;
        p.tracks[0].inserts[0] = Slot::Plugin {
            name: "Delay".into(),
            bypass: false,
        };
        p.tracks[0].inserts[3] = Slot::Plugin {
            name: "Chorus".into(),
            bypass: false,
        };
        p
    }

    fn max_diff(a: &AudioBuffer, b: &AudioBuffer) -> f32 {
        let n = a.left.len().min(b.left.len());
        (0..n)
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

    /// Das Projekt mit der gerenderten Datei statt Clips und Inserts, wie `ui::freeze::apply` es
    /// macht (Quelle 99).
    fn substituted(p: &Project, frames: usize) -> Project {
        let mut q = p.clone();
        q.tracks[0].clips.clear();
        q.tracks[0].inserts = std::array::from_fn(|_| Slot::Empty);
        add_clip(&mut q, 0, 99, (0, 20_000, 0), 0.0);
        assert!(frames > 0);
        q
    }

    #[test]
    fn the_frozen_render_sounds_like_the_live_track_through_fader_and_pan() {
        let p = song();
        let ins = delay_and_eq();
        // Live: das ganze Projekt wie die Engine es spielt, mit Fader -6 dB und Pan 0,25.
        let frames = 5 * SR as usize;
        let live = play_live(build_plan(1, SR, &p, &timing(), source), &ins, frames);
        assert!(peak(&live) > 0.05, "der Test braucht Signal");

        // Eingefroren: Datei rendern, dann nur die Datei durch dieselben Fader und Pan.
        let rendered =
            render_track(&p, TrackId(0), SR, &timing(), &ins, source, &|_| {}).expect("Render");
        assert!(rendered.left.len() >= 4 * SR as usize);
        let file = Arc::new(ClipAudio::new(
            rendered.left.clone(),
            rendered.right.clone(),
        ));
        let q = substituted(&p, rendered.left.len());
        let q_timing = [AssetTiming {
            id: AssetId(99),
            duration_seconds: rendered.left.len() as f64 / f64::from(SR),
            nominal_ticks: rustdaw_model::Tick(20_000),
        }];
        let plan = build_plan(2, SR, &q, &q_timing, |a| {
            (a == AssetId(99)).then(|| Source::Memory(file.clone()))
        });
        assert_eq!(plan.regions.len(), 1, "genau ein Bereich");
        let frozen = play_live(plan, &[], frames);
        let diff = max_diff(&live, &frozen);
        assert!(diff < 1e-4, "eingefroren weicht um {diff} ab");
    }

    #[test]
    fn the_render_is_the_signal_before_the_fader() {
        // Ohne Inserts ist die Datei der Clip mit seinem Pegel: -3 dB, ab 0,5 s, unabhängig von
        // Fader (-6 dB) und Pan (0,25) der Spur.
        let mut p = song();
        p.tracks[0].inserts = std::array::from_fn(|_| Slot::Empty);
        p.tracks[0].clips.truncate(1);
        let out = render_track(&p, TrackId(0), SR, &timing(), &[], source, &|_| {}).unwrap();
        let src = material();
        let gain = 10.0f32.powf(-3.0 / 20.0);
        let at = SR as usize / 2;
        assert!(
            out.left[..at].iter().all(|s| s.abs() < 1e-7),
            "vorher still"
        );
        for i in [0usize, 1, 100, 4_000, 50_000, 90_000] {
            let want_l = src.left()[i] * gain;
            let want_r = src.right()[i] * gain;
            assert!((out.left[at + i] - want_l).abs() < 1e-5, "links {i}");
            assert!((out.right[at + i] - want_r).abs() < 1e-5, "rechts {i}");
        }
    }

    #[test]
    fn the_tail_of_the_inserts_is_rendered_past_the_last_clip() {
        let mut p = song();
        p.tracks[0].clips.truncate(1);
        let ins = delay_and_eq();
        let out = render_track(&p, TrackId(0), SR, &timing(), &ins, source, &|_| {}).unwrap();
        // Der Clip endet bei Tick 4800 (2,5 s). Das Echo (Rückkopplung 0,5) klingt danach aus.
        let end = 5 * SR as usize / 2;
        assert!(out.left.len() > end + 4_800, "Ausklang dabei");
        assert!(
            out.left[end + 2_400..end + 4_800]
                .iter()
                .any(|s| s.abs() > 1e-4),
            "Echo hinter dem Clip"
        );
        assert!(
            out.left.len() < end + MAX_TAIL_SECONDS * SR as usize,
            "nicht endlos"
        );
        let last = out.left.len() - 1;
        assert!(out.left[last].abs() < 1e-3 && out.right[last].abs() < 1e-3);
    }

    #[test]
    fn midi_clips_render_through_the_built_in_instrument() {
        let mut p = project(120.0);
        add_midi_clip(&mut p, 0, (960, 1_920, 0), &[(0, 960, 60, 100)]);
        let out = render_track(&p, TrackId(0), SR, &[], &[], |_| None, &|_| {}).unwrap();
        assert!(out.left[..SR as usize / 2].iter().all(|s| s.abs() < 1e-7));
        assert!(out.left[SR as usize / 2..].iter().any(|s| s.abs() > 0.01));
    }

    #[test]
    fn progress_climbs_to_one_and_a_track_without_content_fails() {
        let p = song();
        let seen = std::cell::RefCell::new(Vec::new());
        let ins = delay_and_eq();
        render_track(&p, TrackId(0), SR, &timing(), &ins, source, &|f| {
            seen.borrow_mut().push(f)
        })
        .unwrap();
        let seen = seen.into_inner();
        assert!(seen.len() > 10);
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "steigt");
        assert!(seen.iter().all(|f| (0.0..=1.0).contains(f)));
        assert!(*seen.last().unwrap() > 0.9);
        let empty = project(120.0);
        assert!(render_track(&empty, TrackId(0), SR, &[], &[], |_| None, &|_| {}).is_err());
        assert!(render_track(&p, TrackId(42), SR, &timing(), &[], source, &|_| {}).is_err());
    }

    #[test]
    fn insert_settings_read_the_slots_and_reject_unknown_plugins() {
        let mut p = song();
        let kind_of = |n: &str| match n {
            "Delay" => Some(InsertKind::Delay),
            "Chorus" => Some(InsertKind::Chorus),
            _ => None,
        };
        let values = |slot: usize, _k: InsertKind| vec![slot as f32];
        let ins = insert_settings(&p, TrackId(0), kind_of, values).unwrap();
        assert_eq!(ins.len(), 2);
        assert_eq!((ins[0].slot, ins[0].kind), (0, InsertKind::Delay));
        assert_eq!(ins[1].values, vec![3.0]);
        p.tracks[0].inserts[5] = Slot::Plugin {
            name: "Surge".into(),
            bypass: true,
        };
        let err = insert_settings(&p, TrackId(0), kind_of, values).unwrap_err();
        assert!(err.contains("Surge"));
        assert!(insert_settings(&p, TrackId(9), kind_of, values).is_err());
    }
}
