//! CPU und RAM Verbrauch des Prozesses für die Titelleiste, ohne gpui.
//!
//! Das Trait [`SystemLoad`] setzt die app um (Messung über `/proc`, nie im Audio Thread). `ui`
//! kennt nur das Trait und die eigenen Werte [`LoadView`]. [`LoadPoll`] fragt den Port gedrosselt
//! ab, alle [`LOAD_POLL_SECS`], damit das Lesen den Oberflächen Thread nicht bei jedem Takt
//! kostet.

use std::rc::Rc;

/// Abstand zweier Abfragen des Ports in Sekunden (etwa zweimal pro Sekunde).
pub const LOAD_POLL_SECS: f32 = 0.5;

/// Was die Titelleiste zeigt. `None` heißt nicht gemessen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoadView {
    /// CPU Auslastung des Prozesses in Prozent der ganzen Maschine (alle Kerne = 100).
    pub cpu_percent: Option<f32>,
    /// Residenter Speicher des Prozesses in MB.
    pub ram_mb: Option<u32>,
}

impl LoadView {
    /// Nichts gemessen.
    pub const NONE: Self = Self {
        cpu_percent: None,
        ram_mb: None,
    };

    /// Zeile für die CPU, etwa "CPU 12 %" oder "CPU –".
    pub fn cpu_text(&self) -> String {
        match self.cpu_percent {
            Some(p) => format!("CPU {} %", p.clamp(0.0, 100.0).round() as u32),
            None => "CPU –".to_owned(),
        }
    }

    /// Zeile für den Speicher, etwa "RAM 412 MB" oder "RAM –".
    pub fn ram_text(&self) -> String {
        match self.ram_mb {
            Some(mb) => format!("RAM {mb} MB"),
            None => "RAM –".to_owned(),
        }
    }

    /// Füllgrad des CPU Balkens von 0 bis 1.
    pub fn cpu_fraction(&self) -> f32 {
        self.cpu_percent
            .map_or(0.0, |p| (p / 100.0).clamp(0.0, 1.0))
    }
}

/// Messung des Prozesses aus der app. Der Aufruf kommt vom Oberflächen Thread und darf nicht
/// blockieren.
pub trait SystemLoad {
    /// Die aktuellen Werte.
    fn read(&self) -> LoadView;
}

/// Port ohne Messung. Vorgabe, die Titelleiste zeigt dann "–".
#[derive(Clone, Copy, Debug, Default)]
pub struct NoLoad;

impl SystemLoad for NoLoad {
    fn read(&self) -> LoadView {
        LoadView::NONE
    }
}

/// Fragt den Port gedrosselt ab und merkt sich den zuletzt gezeigten Stand.
pub struct LoadPoll {
    port: Rc<dyn SystemLoad>,
    since: f32,
    shown: LoadView,
}

impl Default for LoadPoll {
    fn default() -> Self {
        Self::new(Rc::new(NoLoad))
    }
}

impl LoadPoll {
    /// Abfrage über `port`, beim ersten Takt wird sofort gelesen.
    pub fn new(port: Rc<dyn SystemLoad>) -> Self {
        Self {
            port,
            since: LOAD_POLL_SECS,
            shown: LoadView::NONE,
        }
    }

    /// Der zuletzt gelesene Stand.
    pub fn shown(&self) -> LoadView {
        self.shown
    }

    /// Ein Takt nach `dt` Sekunden. `true`, wenn sich der gezeigte Text geändert hat.
    pub fn tick(&mut self, dt: f32) -> bool {
        self.since += dt.max(0.0);
        if self.since < LOAD_POLL_SECS {
            return false;
        }
        self.since = (self.since - LOAD_POLL_SECS).min(LOAD_POLL_SECS);
        let next = self.port.read();
        let changed = next.cpu_text() != self.shown.cpu_text()
            || next.ram_text() != self.shown.ram_text()
            || next.cpu_fraction() != self.shown.cpu_fraction();
        self.shown = next;
        changed
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn lines_show_rounded_percent_and_megabytes() {
        let v = LoadView {
            cpu_percent: Some(12.4),
            ram_mb: Some(412),
        };
        assert_eq!(v.cpu_text(), "CPU 12 %");
        assert_eq!(v.ram_text(), "RAM 412 MB");
    }

    #[test]
    fn unmeasured_values_show_a_dash() {
        assert_eq!(LoadView::NONE.cpu_text(), "CPU –");
        assert_eq!(LoadView::NONE.ram_text(), "RAM –");
        assert_eq!(LoadView::NONE.cpu_fraction(), 0.0);
    }

    #[test]
    fn cpu_is_clamped_to_the_bar() {
        let v = LoadView {
            cpu_percent: Some(130.0),
            ram_mb: None,
        };
        assert_eq!(v.cpu_text(), "CPU 100 %");
        assert_eq!(v.cpu_fraction(), 1.0);
    }

    struct Counting(Cell<u32>);

    impl SystemLoad for Counting {
        fn read(&self) -> LoadView {
            self.0.set(self.0.get() + 1);
            LoadView {
                cpu_percent: Some(self.0.get() as f32),
                ram_mb: Some(100),
            }
        }
    }

    #[test]
    fn poll_reads_at_most_twice_per_second() {
        let port = Rc::new(Counting(Cell::new(0)));
        let mut poll = LoadPoll::new(port.clone());
        assert!(poll.tick(0.016), "first tick reads at once");
        assert_eq!(port.0.get(), 1);
        for _ in 0..10 {
            assert!(!poll.tick(0.016));
        }
        assert_eq!(port.0.get(), 1);
        assert!(poll.tick(0.5));
        assert_eq!(port.0.get(), 2);
        assert_eq!(poll.shown().cpu_text(), "CPU 2 %");
    }
}
