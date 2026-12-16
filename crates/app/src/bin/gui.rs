//! GUI Binary, startet die Oberfläche über der echten Engine (Feature `gui`).

use rustdaw_app::bridge::EngineBridge;
use rustdaw_ui::step_grid::TrackRow;

fn main() {
    // Ohne Audio Gerät läuft die Brücke stumm weiter, `start` meldet das auf stderr.
    let bridge = EngineBridge::start();
    let rows = bridge
        .initial_tracks()
        .into_iter()
        .map(|t| TrackRow {
            id: t.id,
            name: t.name,
            steps: t.steps,
        })
        .collect();
    rustdaw_ui::run(Box::new(bridge), rows);
}
