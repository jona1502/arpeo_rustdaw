//! GUI Binary, startet die Oberfläche über der echten Engine (Feature `gui`).
//!
//! Ohne Audio läuft sie über die Mock Engine der Oberfläche:
//!
//! * `--mock` oder `RUSTDAW_MOCK=1` erzwingt die Mock Engine.
//! * Startet das Audio Gerät oder der Stream nicht, fällt das Programm selbst darauf zurück
//!   und meldet das auf stderr.
//!
//! Die Mock Engine zeigt dieselben Zeilen wie die Demo der echten Engine (kick, snare, hat),
//! siehe [`rustdaw_ui::mock::demo_rows`].

use std::sync::Arc;

use rustdaw_app::audio_probe::HoundProbe;
use rustdaw_app::bridge::EngineBridge;
use rustdaw_ui::chrome::AudioInfo;
use rustdaw_ui::link::EngineLink;
use rustdaw_ui::mock::{MockEngine, demo_rows};
use rustdaw_ui::step_grid::TrackRow;

/// Ob die Mock Engine ausdrücklich verlangt ist, per Argument oder Umgebungsvariable.
fn mock_requested() -> bool {
    let flag = std::env::args().skip(1).any(|a| a == "--mock");
    let env = std::env::var("RUSTDAW_MOCK").is_ok_and(|v| !v.is_empty() && v != "0");
    flag || env
}

type Started = (Box<dyn EngineLink>, Vec<TrackRow>, AudioInfo);

fn mock() -> Started {
    let rows = demo_rows();
    (
        Box::new(MockEngine::new(rows.clone())),
        rows,
        AudioInfo::mock(),
    )
}

/// Angaben der Titelleiste aus dem geöffneten Gerät.
fn audio_info(bridge: &EngineBridge) -> AudioInfo {
    bridge
        .device_info()
        .map_or_else(AudioInfo::mock, |d| AudioInfo {
            host: d.host.clone(),
            sample_rate: d.sample_rate,
            buffer: d.buffer,
        })
}

fn main() {
    let (link, rows, audio): Started = if mock_requested() {
        eprintln!("rustdaw: Mock Engine (kein Audio), angefordert");
        mock()
    } else {
        match EngineBridge::try_start() {
            Ok(bridge) => {
                let rows = bridge
                    .initial_tracks()
                    .into_iter()
                    .map(|t| TrackRow {
                        id: t.id,
                        name: t.name,
                        steps: t.steps,
                    })
                    .collect();
                let audio = audio_info(&bridge);
                (Box::new(bridge), rows, audio)
            }
            Err(err) => {
                eprintln!("rustdaw: kein Audio ({err}), die Oberflaeche nutzt die Mock Engine");
                mock()
            }
        }
    };
    rustdaw_ui::run_with_probe(link, rows, audio, Arc::new(HoundProbe));
}
