//! GUI Binary, startet nur die Oberfläche (Feature `gui`).

use rustdaw_protocol::{Command, Event};
use rustdaw_ui::link::EngineLink;

/// Platzhalter ohne Engine, bis die Bridge angeschlossen ist.
struct NoEngine;

impl EngineLink for NoEngine {
    fn send(&mut self, _cmd: Command) {}

    fn poll(&mut self, _sink: &mut dyn FnMut(Event)) {}
}

fn main() {
    rustdaw_ui::run(Box::new(NoEngine));
}
