//! Live Wiedergabe ueber die Soundkarte (cpal, unter Linux ALSA und damit auch PipeWire).
//! Gesteuert wird ueber das Terminal, siehe `help`.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rustdaw_engine::{Command, STEPS, demo_engine, enable_ftz_daz};
use std::io::{self, BufRead, Write};
use std::sync::atomic::Ordering;

const HELP: &str = "\
Befehle
  play | stop
  bpm 140
  t kick 3        Step umschalten, Spur per Name oder Nummer, Step 0 bis 15
  mute hat | unmute hat
  gain kick 0.9   Lautstaerke 0 bis 2
  pan hat -0.5    Panorama links minus 1 bis rechts plus 1
  show            Pattern anzeigen
  quit";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    rustdaw_app::migrate::run_from_env();
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("kein Ausgabegeraet gefunden")?;
    let supported = device.default_output_config()?;
    if supported.sample_format() != cpal::SampleFormat::F32 {
        return Err(
            "das Geraet nutzt kein f32 Format, bitte PipeWire oder PulseAudio ALSA Plugin nutzen"
                .into(),
        );
    }
    let config: cpal::StreamConfig = supported.config();
    let sr = config.sample_rate as f32;
    let channels = config.channels as usize;

    let (mut engine, mut tx) = demo_engine(sr);
    let playhead = engine.playhead();
    let names = engine.track_names();
    let mut pattern = engine.pattern_snapshot();

    let mut scratch = [0.0f32; 2 * 1024];
    let mut denormals_off = false;
    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], _| {
            // Der Schalter gilt je Thread, also im Callback und nur beim ersten Aufruf.
            if !denormals_off {
                enable_ftz_daz();
                denormals_off = true;
            }
            if channels == 2 {
                engine.render(data);
                return;
            }
            // Andere Kanalzahlen, wir rendern Stereo und verteilen es.
            for chunk in data.chunks_mut(channels * 1024) {
                let frames = chunk.len() / channels;
                let s = &mut scratch[..frames * 2];
                engine.render(s);
                for (i, f) in chunk.chunks_exact_mut(channels).enumerate() {
                    f[0] = s[2 * i];
                    if channels > 1 {
                        f[1] = s[2 * i + 1];
                    }
                    for x in f.iter_mut().skip(2) {
                        *x = 0.0;
                    }
                }
            }
        },
        |err| eprintln!("Audio Fehler {err}"),
        None,
    )?;
    stream.play()?;

    println!(
        "Ausgabe {} mit {} Hz, {} Kanaele",
        device.id()?.id(),
        sr,
        channels
    );
    println!("{HELP}");

    let find = |s: &str| -> Option<usize> {
        s.parse::<usize>()
            .ok()
            .filter(|&i| i < names.len())
            .or_else(|| names.iter().position(|n| n == s))
    };

    let stdin = io::stdin();
    loop {
        print!("> ");
        io::stdout().flush()?;
        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            break;
        }
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.as_slice() {
            ["play"] => tx.send(Command::Play)?,
            ["stop"] => tx.send(Command::Stop)?,
            ["bpm", v] => match v.parse() {
                Ok(b) => tx.send(Command::SetBpm(b))?,
                Err(_) => println!("keine Zahl"),
            },
            ["t", tr, st] => match (find(tr), st.parse::<usize>()) {
                (Some(track), Ok(step)) if step < STEPS => {
                    pattern[track][step] = !pattern[track][step];
                    tx.send(Command::ToggleStep { track, step })?;
                }
                _ => println!("Spur oder Step passt nicht"),
            },
            ["mute", tr] | ["unmute", tr] => match find(tr) {
                Some(track) => tx.send(Command::SetMute {
                    track,
                    mute: w[0] == "mute",
                })?,
                None => println!("Spur unbekannt"),
            },
            ["gain", tr, v] => match (find(tr), v.parse()) {
                (Some(track), Ok(gain)) => tx.send(Command::SetGain { track, gain })?,
                _ => println!("Spur oder Wert passt nicht"),
            },
            ["pan", tr, v] => match (find(tr), v.parse()) {
                (Some(track), Ok(pan)) => tx.send(Command::SetPan { track, pan })?,
                _ => println!("Spur oder Wert passt nicht"),
            },
            ["show"] => {
                let head = playhead.load(Ordering::Relaxed);
                print!("        ");
                for s in 0..STEPS {
                    print!("{}", if s == head { "v" } else { " " });
                }
                println!();
                for (n, p) in names.iter().zip(pattern.iter()) {
                    let row: String = p.iter().map(|&b| if b { 'x' } else { '.' }).collect();
                    println!("{:<7} {}", n, row);
                }
            }
            ["quit"] | ["q"] => break,
            [] => {}
            _ => println!("{HELP}"),
        }
    }
    Ok(())
}
