//! GUI Binary, startet die Oberfläche über der echten Engine (Feature `gui`).

use rustdaw_app::bridge::EngineBridge;

fn main() {
    // Ohne Audio Gerät läuft die Brücke stumm weiter, `start` meldet das auf stderr.
    rustdaw_ui::run(Box::new(EngineBridge::start()));
}
