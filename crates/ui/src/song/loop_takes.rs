//! Aus der durchlaufenden Datei einer Loop Aufnahme werden Takes (ADR 0038), ohne gpui und ohne
//! Dateizugriff.
//!
//! Die Engine springt am Schleifenende zurück, der Schreiber läuft weiter: die Datei ist ein
//! einziges langes Stück. Ihr Frame 0 klingt, linear gerechnet, bei `f` = Startposition minus
//! Latenz minus Wartezeit (Vorzähler, ladende Dateien: die Datei läuft da schon, die Position
//! noch nicht). Der erste Sprung liegt damit `b - f` Sekunden hinter dem Dateibeginn, jeder
//! weitere eine Schleifenlänge später. So zählen Latenzausgleich und Wartezeit für alle
//! Durchgänge nur einmal. Was in der Wartezeit entstand, gehört zu keinem Take.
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
    /// So viele Sekunden am Dateianfang entstanden, bevor die Position lief (Vorzähler,
    /// ladende Dateien).
    pub wait_seconds: f64,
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
    let map = &project.tempo_map;
    let (a_tick, b_tick) = timing.range;
    let (a, b) = (map.tick_to_seconds(a_tick), map.tick_to_seconds(b_tick));
    let engine_start = map.tick_to_seconds(timing.start);
    // Die Schleife greift nur, wenn die Engine vor ihrem Ende begann.
    let runs = b > a && duration.is_finite() && duration > 0.0 && engine_start < b;
    if !runs {
        return None;
    }
    // Der Bereich der Gruppe: Schleife, mit Punch ihr Schnitt mit dem Punch Bereich.
    let (from_tick, to_tick) = match punch {
        Some((p_in, p_out)) => (a_tick.max(p_in), b_tick.min(p_out)),
        None => (a_tick, b_tick),
    };
    if from_tick >= to_tick {
        return None;
    }
    let (lo, hi) = (map.tick_to_seconds(from_tick), map.tick_to_seconds(to_tick));
    // Ab hier wurde zum Song gespielt, davor liegt in der Datei die Wartezeit.
    let played_from = engine_start - timing.lead_seconds;
    let file_start = played_from - timing.wait_seconds;
    let first_wrap = b - file_start;
    if duration <= first_wrap + EPS {
        return None;
    }
    let loop_len = b - a;
    // Zahl der angefangenen Durchgänge, der erste eingerechnet.
    let passes = 1.0 + ((duration - first_wrap) / loop_len).ceil();
    let min_len = MIN_PASS_SECONDS.min((hi - lo) / 4.0);
    let pass = |k: u64| {
        let raw = if k == 0 {
            Pass {
                from: played_from,
                to: b.min(file_start + duration),
                file: timing.wait_seconds,
            }
        } else {
            let file = first_wrap + (k - 1) as f64 * loop_len;
            Pass {
                from: a,
                to: a + loop_len.min(duration - file),
                file,
            }
        };
        let from = raw.from.max(lo);
        Pass {
            from,
            to: raw.to.min(hi),
            file: raw.file + (from - raw.from),
        }
    };
    // Von hinten, damit bei sehr vielen Durchgängen die letzten bleiben. `as` sättigt.
    let mut kept: Vec<(u64, Pass)> = (0..passes as u64)
        .rev()
        .map(|k| (k, pass(k)))
        .filter(|(_, p)| p.to - p.from >= min_len - EPS)
        .take(MAX_TAKES)
        .collect();
    kept.reverse();
    if kept.is_empty() || matches!(kept.as_slice(), [(0, _)]) {
        return None;
    }
    let length = to_tick.saturating_sub(from_tick);
    // Ticks je Sekunde im Bereich: darauf beziehen sich die Offsets, nicht auf das Tempo am
    // Songbeginn.
    let per_second = length.0 as f64 / (hi - lo);
    let nominal_ticks = Tick(((duration * per_second).round() as u64).max(1));
    let in_group = |seconds: f64| map.seconds_to_tick(seconds).saturating_sub(from_tick);
    let takes = kept
        .into_iter()
        .map(|(_, p)| TakeSpan {
            offset: Tick(
                (p.file / duration * nominal_ticks.0 as f64)
                    .round()
                    .max(0.0) as u64,
            ),
            lead: if p.from <= lo + EPS {
                Tick::ZERO
            } else {
                in_group(p.from)
            },
            length: if p.to >= hi - EPS {
                length
            } else {
                in_group(p.to).min(length)
            },
        })
        .collect();
    Some(LoopTakes {
        start: from_tick,
        length,
        takes,
        nominal_ticks,
    })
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
            wait_seconds: 0.0,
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
    fn two_passes_from_a_stop_with_a_late_first_pass() {
        // Die Datei beginnt 0,2 s hinter dem Schleifenanfang, dann ein ganzer Durchgang.
        let t = run(1.3, 0.1, 3.8 + 4.0).expect("Takes");
        assert_eq!((t.start, t.length), (Tick(1920), Tick(7680)));
        assert_eq!(spans(&t), [(0, 384, 7680), (7296, 0, 7680)]);
        assert_eq!(t.nominal_ticks, Tick(14_976));
    }

    #[test]
    fn latency_moves_the_file_before_the_loop_start() {
        // Frame 0 klingt 0,1 s vor dem Anfang: beide Takes beginnen 0,1 s später in der Datei.
        let t = run(1.0, 0.1, 4.1 + 4.0).expect("Takes");
        assert_eq!(spans(&t), [(192, 0, 7680), (7872, 0, 7680)]);
    }

    #[test]
    fn record_pressed_mid_loop_gives_a_partial_first_take_and_a_short_last_one() {
        let t = run(3.0, 0.0, 2.0 + 4.0 + 1.0).expect("Takes");
        assert_eq!(
            spans(&t),
            [(0, 3840, 7680), (3840, 0, 7680), (11_520, 0, 1920)]
        );
    }

    #[test]
    fn a_pre_roll_is_cut_from_the_first_take() {
        let t = run(0.0, 0.1, 5.1 + 4.0).expect("Takes");
        assert_eq!(spans(&t), [(2112, 0, 7680), (9792, 0, 7680)]);
    }

    #[test]
    fn a_tiny_tail_is_no_take() {
        let t = run(1.0, 0.0, 4.0 + 4.0 + 0.1).expect("Takes");
        assert_eq!(t.takes.len(), 2);
    }

    #[test]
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
    fn a_single_full_pass_after_a_scrap_is_one_span_at_its_place() {
        let t = run(4.9, 0.0, 0.1 + 4.0 + 0.05).expect("ein Stück");
        assert_eq!(spans(&t), [(192, 0, 7680)]);
    }

    /// Wie [`run`], mit `wait` Sekunden in der Datei, bevor die Position lief.
    fn waited(
        (start_s, lead, wait): (f64, f64, f64),
        duration: f64,
        punch: Option<(Tick, Tick)>,
    ) -> Option<LoopTakes> {
        let timing = LoopTiming {
            wait_seconds: wait,
            ..timing(start_s, lead)
        };
        loop_takes(&Project::new("t"), timing, duration, punch)
    }

    #[test]
    fn a_wait_before_the_run_is_skipped_in_the_file() {
        // Ab dem Schleifenanfang, 2 s Vorzähler, dann zwei Durchgänge.
        let t = waited((1.0, 0.0, 2.0), 2.0 + 4.0 + 4.0, None).expect("Takes");
        assert_eq!(spans(&t), [(3840, 0, 7680), (11_520, 0, 7680)]);
        // Mit Latenz: auch sie liegt vor dem ersten Material in der Datei.
        let t = waited((1.0, 0.1, 2.0), 2.0 + 4.1 + 4.0, None).expect("Takes");
        assert_eq!(spans(&t), [(4032, 0, 7680), (11_712, 0, 7680)]);
    }

    #[test]
    fn count_in_material_is_no_part_of_the_first_take() {
        // Aus der Mitte (3 s): Take 1 beginnt um die Latenz davor, nicht um den Vorzähler.
        let t = waited((3.0, 0.1, 2.0), 2.0 + 2.1 + 4.0, None).expect("Takes");
        assert_eq!(spans(&t), [(3840, 3648, 7680), (7872, 0, 7680)]);
    }

    #[test]
    fn punch_after_a_wait_cuts_at_the_punch_points() {
        let punch = Some((Tick(3840), Tick(7680)));
        let t = waited((1.0, 0.0, 1.5), 1.5 + 4.0 + 4.0, punch).expect("Takes");
        assert_eq!((t.start, t.length), (Tick(3840), Tick(3840)));
        assert_eq!(spans(&t), [(4800, 0, 3840), (12_480, 0, 3840)]);
    }

    #[test]
    fn a_wait_counts_no_pass() {
        // Die Datei ist lang genug für zwei Durchgänge, nach dem Vorzähler blieb aber nur einer.
        assert_eq!(waited((1.0, 0.0, 6.0), 6.0 + 3.0, None), None);
        // Gestoppt im Vorzähler.
        assert_eq!(waited((1.0, 0.0, 6.0), 5.0, None), None);
    }

    #[test]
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
    fn offsets_follow_the_tempo_of_the_loop_not_of_the_song_start() {
        let mut project = Project::new("t");
        // Ab der Schleife halbes Tempo: 4 Viertel dauern 4 s.
        project.tempo_map.set_tempo(Tick(1920), 60.0);
        let timing = LoopTiming {
            range: (Tick(1920), Tick(5760)),
            start: Tick(1920),
            lead_seconds: 0.0,
            wait_seconds: 0.0,
        };
        let t = loop_takes(&project, timing, 8.0, None).expect("Takes");
        assert_eq!(t.nominal_ticks, Tick(7680));
        assert_eq!(spans(&t), [(0, 0, 3840), (3840, 0, 3840)]);
    }

    #[test]
    fn many_passes_keep_the_last_ones() {
        let timing = LoopTiming {
            range: (Tick(0), Tick(960)),
            start: Tick(0),
            lead_seconds: 0.0,
            wait_seconds: 0.0,
        };
        let t = loop_takes(&Project::new("t"), timing, 500.0, None).expect("Takes");
        assert_eq!(t.takes.len(), MAX_TAKES);
        assert_eq!(t.takes[0].offset, Tick((1000 - MAX_TAKES as u64) * 960));
    }
}
