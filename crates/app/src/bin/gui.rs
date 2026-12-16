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

use rustdaw_app::bridge::EngineBridge;
use rustdaw_ui::link::EngineLink;
use rustdaw_ui::mock::{MockEngine, demo_rows};
use rustdaw_ui::step_grid::TrackRow;

/// Ob die Mock Engine ausdrücklich verlangt ist, per Argument oder Umgebungsvariable.
fn mock_requested() -> bool {
    let flag = std::env::args().skip(1).any(|a| a == "--mock");
    let env = std::env::var("RUSTDAW_MOCK").is_ok_and(|v| !v.is_empty() && v != "0");
    flag || env
}

fn mock() -> (Box<dyn EngineLink>, Vec<TrackRow>) {
    let rows = demo_rows();
    (Box::new(MockEngine::new(rows.clone())), rows)
}

fn main() {
    let (link, rows): (Box<dyn EngineLink>, Vec<TrackRow>) = if mock_requested() {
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
                (Box::new(bridge), rows)
            }
            Err(err) => {
                eprintln!("rustdaw: kein Audio ({err}), die Oberflaeche nutzt die Mock Engine");
                mock()
            }
        }
    };
    rustdaw_ui::run(link, rows);
}
