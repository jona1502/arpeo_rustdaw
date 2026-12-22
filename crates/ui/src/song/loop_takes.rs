//! Aus der durchlaufenden Datei einer Loop Aufnahme werden Takes (ADR 0038), ohne gpui und ohne
//! Dateizugriff.
//!
//! Die Engine springt am Schleifenende zurück, der Schreiber läuft weiter: die Datei ist ein
//! einziges langes Stück. Ihr Frame 0 klingt, linear gerechnet, bei `f` = Startposition minus
//! Latenz. Der erste Sprung liegt damit `b - f` Sekunden hinter dem Dateibeginn, jeder weitere
//! eine Schleifenlänge später. So zählt der Latenzausgleich für alle Durchgänge nur einmal.
//! Alles rechnet in Sekunden über die Tempo Karte, erst am Ende in Ticks.

use rustdaw_model::{Project, Tick};

/// Ein Durchgang unter dieser Länge (oder einem Viertel des Bereichs, wenn das kürzer ist) ist
/// kein Take: wer kurz nach dem Schleifenende stoppt, soll damit nicht den Anfang des Comps
/// überschreiben.
pub const MIN_PASS_SECONDS: f64 = 0.5;

/// Höchstzahl der Takes einer Aufnahme, bei mehr Durchgängen zählen die letzten.
pub const MAX_TAKES: usize = 256;

/// Spielraum beim Vergleich von Sekunden, weit unter einem Sample.
const EPS: f64 = 1e-6;

/// Wie die Aufnahme zur Schleife lag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopTiming {
    /// Der Schleifenbereich.
    pub range: (Tick, Tick),
    /// Position der Engine beim ersten Callback, ohne Latenzausgleich.
    pub start: Tick,
    /// Latenzausgleich in Sekunden.
    pub lead_seconds: f64,
}

/// Ein Take, noch ohne Kennung. Alle Werte wie in [`rustdaw_model::Take`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TakeSpan {
    /// Stelle des ersten Materials in der Datei.
    pub offset: Tick,
    /// So weit hinter dem Anfang der Gruppe beginnt das Material.
    pub lead: Tick,
    /// Bis hierher reicht es, ab dem Anfang der Gruppe.
    pub length: Tick,
}

/// Was aus der Datei wird.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopTakes {
    /// Beginn der Gruppe.
    pub start: Tick,
    /// Länge der Gruppe.
    pub length: Tick,
    /// Die Takes in Aufnahme Reihenfolge, mindestens einer. Ein einzelner ist kein Take,
    /// sondern ein normaler Clip an seiner Stelle.
    pub takes: Vec<TakeSpan>,
    /// Länge der Datei in Ticks mit dem Tempo des Bereichs, darauf beziehen sich die Offsets.
    pub nominal_ticks: Tick,
}

/// Ein Durchgang: Material von `from` bis `to` der Zeitleiste, bei `file` Sekunden in der Datei.
#[derive(Clone, Copy, Debug)]
struct Pass {
    from: f64,
    to: f64,
    file: f64,
}

/// Zerlegt eine Datei der Länge `duration` in Takes. `punch` kürzt den Bereich der Gruppe.
/// `None`, wenn alles wie ohne Schleife bleibt: die Aufnahme kam nicht über das Schleifenende,
/// oder nur der erste Durchgang trägt genug Material.
#[must_use]
pub fn loop_takes(
    project: &Project,
    timing: LoopTiming,
    duration: f64,
    punch: Option<(Tick, Tick)>,
) -> Option<LoopTakes> {
    let _ = (project, timing, duration, punch);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 120 BPM: 1920 Ticks je Sekunde. Schleife von 1 s bis 5 s.
    const LOOP: (Tick, Tick) = (Tick(1920), Tick(9600));

    fn timing(start_s: f64, lead_seconds: f64) -> LoopTiming {
        LoopTiming {
            range: LOOP,
            start: Tick((start_s * 1920.0) as u64),
            lead_seconds,
        }
    }

    fn run(start_s: f64, lead: f64, duration: f64) -> Option<LoopTakes> {
        loop_takes(&Project::new("t"), timing(start_s, lead), duration, None)
    }

    fn spans(t: &LoopTakes) -> Vec<(u64, u64, u64)> {
        t.takes
            .iter()
            .map(|s| (s.offset.0, s.lead.0, s.length.0))
            .collect()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn two_passes_from_a_stop_with_a_late_first_pass() {
        // Die Datei beginnt 0,2 s hinter dem Schleifenanfang, dann ein ganzer Durchgang.
        let t = run(1.3, 0.1, 3.8 + 4.0).expect("Takes");
        assert_eq!((t.start, t.length), (Tick(1920), Tick(7680)));
        assert_eq!(spans(&t), [(0, 384, 7680), (7296, 0, 7680)]);
        assert_eq!(t.nominal_ticks, Tick(14_976));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn latency_moves_the_file_before_the_loop_start() {
        // Frame 0 klingt 0,1 s vor dem Anfang: beide Takes beginnen 0,1 s später in der Datei.
        let t = run(1.0, 0.1, 4.1 + 4.0).expect("Takes");
        assert_eq!(spans(&t), [(192, 0, 7680), (7872, 0, 7680)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn record_pressed_mid_loop_gives_a_partial_first_take_and_a_short_last_one() {
        let t = run(3.0, 0.0, 2.0 + 4.0 + 1.0).expect("Takes");
        assert_eq!(
            spans(&t),
            [(0, 3840, 7680), (3840, 0, 7680), (11_520, 0, 1920)]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_pre_roll_is_cut_from_the_first_take() {
        let t = run(0.0, 0.1, 5.1 + 4.0).expect("Takes");
        assert_eq!(spans(&t), [(2112, 0, 7680), (9792, 0, 7680)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_tiny_tail_is_no_take() {
        let t = run(1.0, 0.0, 4.0 + 4.0 + 0.1).expect("Takes");
        assert_eq!(t.takes.len(), 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn one_pass_or_no_wrap_stays_as_before() {
        assert_eq!(run(1.0, 0.0, 3.0), None, "nicht über das Ende");
        assert_eq!(run(1.0, 0.0, 4.2), None, "nur ein Rest dahinter");
        assert_eq!(run(1.3, 0.1, 3.9), None, "spät, nur ein Rest dahinter");
        assert_eq!(
            run(5.0, 0.0, 20.0),
            None,
            "hinter der Schleife läuft sie nicht"
        );
        assert_eq!(run(0.0, 0.0, 0.5), None, "nur Vorlauf");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_single_full_pass_after_a_scrap_is_one_span_at_its_place() {
        let t = run(4.9, 0.0, 0.1 + 4.0 + 0.05).expect("ein Stück");
        assert_eq!(spans(&t), [(192, 0, 7680)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn punch_cuts_the_range_of_the_group() {
        let t = loop_takes(
            &Project::new("t"),
            timing(1.0, 0.0),
            8.0,
            Some((Tick(3840), Tick(7680))),
        )
        .expect("Takes");
        assert_eq!((t.start, t.length), (Tick(3840), Tick(3840)));
        assert_eq!(spans(&t), [(1920, 0, 3840), (9600, 0, 3840)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn offsets_follow_the_tempo_of_the_loop_not_of_the_song_start() {
        let mut project = Project::new("t");
        // Ab der Schleife halbes Tempo: 4 Viertel dauern 4 s.
        project.tempo_map.set_tempo(Tick(1920), 60.0);
        let timing = LoopTiming {
            range: (Tick(1920), Tick(5760)),
            start: Tick(1920),
            lead_seconds: 0.0,
        };
        let t = loop_takes(&project, timing, 8.0, None).expect("Takes");
        assert_eq!(t.nominal_ticks, Tick(7680));
        assert_eq!(spans(&t), [(0, 0, 3840), (3840, 0, 3840)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn many_passes_keep_the_last_ones() {
        let timing = LoopTiming {
            range: (Tick(0), Tick(960)),
            start: Tick(0),
            lead_seconds: 0.0,
        };
        let t = loop_takes(&Project::new("t"), timing, 500.0, None).expect("Takes");
        assert_eq!(t.takes.len(), MAX_TAKES);
        assert_eq!(t.takes[0].offset, Tick((1000 - MAX_TAKES as u64) * 960));
    }
}
