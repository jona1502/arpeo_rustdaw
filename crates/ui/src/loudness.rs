//! Der Lautheitsmesser ohne gpui (ADR 0076): Messwerte, Ziel, Ampel und der Verlauf als Spalten.
//!
//! Gemessen wird in der app. `ui` kennt nur [`LoudnessFrame`], das sie über
//! [`crate::link::EngineLink::insert_loudness`] bekommt, und [`SongLoudness`] vom Messen des
//! ganzen Songs. Werte ohne Messung sind `None`.

use std::sync::Arc;

use rustdaw_model::{PPQ, TempoMap, Tick};

use crate::chords::position_label;
use crate::fx_params::FxKind;

/// Breite eines Punkts im Verlauf in Ticks, ein Test in `app` vergleicht sie mit der Messung.
pub const TRACE_TICKS: u64 = PPQ / 8;
/// Fächer der Verteilung, eines je LU ab -60 LUFS.
pub const DISTRIBUTION_BINS: usize = 60;
/// Unteres und oberes Ende des Graphen in LUFS.
pub const GRAPH_FLOOR: f32 = -48.0;
/// Siehe [`GRAPH_FLOOR`].
pub const GRAPH_TOP: f32 = 0.0;

/// Nummern der Regler, wie sie in der Tabelle stehen.
pub const PRESET: usize = 0;
/// Siehe [`PRESET`].
pub const TARGET: usize = 1;
/// Siehe [`PRESET`].
pub const LIMIT: usize = 2;
/// Siehe [`PRESET`].
pub const KEEP: usize = 3;

/// Ob der Effekt der Lautheitsmesser ist.
pub fn is_loudness(kind: FxKind) -> bool {
    kind.name() == Some("Loudness")
}

/// Ein Punkt des Verlaufs, ohne Messung `-inf`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TracePoint {
    /// Momentan Lautheit in LUFS.
    pub momentary: f32,
    /// Kurzzeit Lautheit in LUFS.
    pub short: f32,
    /// Größter True Peak in dBTP.
    pub peak: f32,
    /// Seine Stelle.
    pub peak_tick: Tick,
}

/// Alles, was der Messer weiß.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoudnessFrame {
    /// Integrierte Lautheit in LUFS.
    pub integrated: Option<f32>,
    /// Kurzzeit Lautheit (3 s) in LUFS.
    pub short: Option<f32>,
    /// Momentan Lautheit (400 ms) in LUFS.
    pub momentary: Option<f32>,
    /// Größte Kurzzeit Lautheit.
    pub max_short: Option<f32>,
    /// Größte Momentan Lautheit.
    pub max_momentary: Option<f32>,
    /// Lautheitsspanne in LU, ohne integrierte Lautheit `None`.
    pub range: Option<f32>,
    /// Größter True Peak in dBTP.
    pub true_peak: Option<f32>,
    /// Seine Stelle, `None`, wenn der Song dabei stand.
    pub peak_tick: Option<Tick>,
    /// Größter True Peak links und rechts.
    pub true_peaks: [Option<f32>; 2],
    /// Größter Abtastwert links und rechts in dBFS.
    pub sample_peaks: [Option<f32>; 2],
    /// Spitze minus integrierte Lautheit in LU.
    pub plr: Option<f32>,
    /// Spitze der letzten 3 s minus Kurzzeit Lautheit in LU.
    pub psr: Option<f32>,
    /// Zehntelsekunden je LU der Kurzzeit Lautheit, leer ohne Messung.
    pub distribution: Vec<u32>,
    /// Der Verlauf, Punkt `i` beginnt bei `i * TRACE_TICKS`.
    pub trace: Arc<[TracePoint]>,
}

/// Der ganze Song, offline gemessen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SongLoudness {
    /// Integrierte Lautheit in LUFS.
    pub integrated: Option<f32>,
    /// Größter True Peak in dBTP.
    pub true_peak: Option<f32>,
    /// Seine Stelle, sie kann hinter dem letzten Clip im Ausklang liegen.
    pub peak_tick: Option<Tick>,
}

/// Was der Messer als richtig ansieht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// Ziel der integrierten Lautheit in LUFS.
    pub lufs: f32,
    /// Grenze des True Peaks in dBTP.
    pub limit: f32,
}

/// Die festen Vorgaben in der Reihenfolge der Wahl, dahinter kommt "Eigene".
const PRESETS: [Target; 3] = [
    Target {
        lufs: -14.0,
        limit: -1.0,
    },
    Target {
        lufs: -9.0,
        limit: -1.0,
    },
    Target {
        lufs: -23.0,
        limit: -1.0,
    },
];

impl Target {
    /// Das Ziel nach den Reglerwerten.
    pub fn of(values: &[f32]) -> Self {
        let value = |i: usize| values.get(i).copied().unwrap_or(0.0);
        let preset = value(PRESET).round() as usize;
        PRESETS.get(preset).copied().unwrap_or(Self {
            lufs: value(TARGET),
            limit: value(LIMIT),
        })
    }

    /// Ob die Spitze über der Grenze liegt. Verglichen wird, was angezeigt wird: -1,04 steht als
    /// -1,0 da und ist nicht rot.
    pub fn is_over(&self, peak: Option<f32>) -> bool {
        peak.is_some_and(|p| tenth(p) > tenth(self.limit))
    }

    /// Wie weit die Lautheit am Ziel ist.
    pub fn light(&self, integrated: Option<f32>) -> Light {
        match integrated.map(|i| (tenth(i) - tenth(self.lufs)).abs()) {
            None => Light::Dark,
            Some(off) if off < 1.05 => Light::Green,
            Some(off) if off < 3.05 => Light::Yellow,
            Some(_) => Light::Red,
        }
    }

    /// Was bis zum Ziel fehlt oder zu viel ist.
    pub fn loudness_text(&self, integrated: Option<f32>) -> String {
        let Some(i) = integrated else {
            return format!("Ziel {} LUFS", number(self.lufs));
        };
        let missing = tenth(self.lufs) - tenth(i);
        if missing.abs() < 0.05 {
            "genau am Ziel".to_owned()
        } else if missing > 0.0 {
            format!("{} dB bis zum Ziel", number(missing))
        } else {
            format!("{} dB über dem Ziel", number(-missing))
        }
    }

    /// Wie viel Platz bis zur Grenze bleibt oder wie weit die Spitze darüber liegt.
    pub fn peak_text(&self, peak: Option<f32>) -> String {
        let Some(p) = peak else {
            return format!("Grenze {} dBTP", number(self.limit));
        };
        let room = tenth(self.limit) - tenth(p);
        if room < -0.05 {
            format!("{} dB über der Grenze", number(-room))
        } else if room < 0.05 {
            "genau an der Grenze".to_owned()
        } else {
            format!("{} dB Platz bis zur Grenze", number(room))
        }
    }
}

/// Die Ampel am Ziel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// Noch keine Messung.
    Dark,
    /// Höchstens 1 dB daneben.
    Green,
    /// Höchstens 3 dB daneben.
    Yellow,
    /// Weiter weg.
    Red,
}

/// Auf eine Nachkommastelle gerundet, ohne -0.
fn tenth(v: f32) -> f32 {
    (v * 10.0).round() / 10.0 + 0.0
}

/// Zahl mit einer Nachkommastelle und Komma.
pub fn number(v: f32) -> String {
    format!("{:.1}", tenth(v)).replace('.', ",")
}

/// Wie [`number`], "–" ohne Messung.
pub fn reading(v: Option<f32>) -> String {
    v.map_or_else(|| "–".to_owned(), number)
}

/// Stelle im Song als "Takt 12.3".
pub fn place(map: &TempoMap, tick: Tick) -> String {
    format!("Takt {}", position_label(map, tick))
}

/// Höhe eines Werts im Graphen, 0 unten bis 1 oben.
pub fn height(lufs: f32) -> f32 {
    ((lufs - GRAPH_FLOOR) / (GRAPH_TOP - GRAPH_FLOOR)).clamp(0.0, 1.0)
}

/// Eine Spalte des Graphen, die Werte sind Höhen von 0 bis 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    /// Größte Momentan Lautheit der Spalte.
    pub momentary: f32,
    /// Größte Kurzzeit Lautheit der Spalte, `None` ohne Messung.
    pub short: Option<f32>,
}

/// Fasst den Verlauf auf `width` Spalten über `end` Ticks zusammen, `None` ohne Messung.
pub fn columns(trace: &[TracePoint], end: Tick, width: usize) -> Vec<Option<Column>> {
    let loudest = |points: &[TracePoint], get: fn(&TracePoint) -> f32| {
        points.iter().map(get).fold(f32::NEG_INFINITY, f32::max)
    };
    (0..width)
        .map(|x| {
            let at = |x: usize| (x as u64 * end.0 / width as u64 / TRACE_TICKS) as usize;
            let from = at(x);
            let to = at(x + 1).max(from + 1).min(trace.len());
            let points = trace.get(from..to)?;
            if points.iter().all(|p| p.peak == f32::NEG_INFINITY) {
                return None;
            }
            let short = loudest(points, |p| p.short);
            Some(Column {
                momentary: height(loudest(points, |p| p.momentary)),
                short: short.is_finite().then(|| height(short)),
            })
        })
        .collect()
}

/// Eine Stelle, an der der True Peak über der Grenze lag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    /// Stelle der größten Spitze.
    pub tick: Tick,
    /// Ihr Wert in dBTP.
    pub peak: f32,
}

/// Die Stellen über der Grenze. Was näher als `apart` beieinander liegt, ist eine Markierung an
/// der größten Spitze, sonst ließe sich im dichten Song keine mehr treffen.
pub fn markers(trace: &[TracePoint], target: Target, apart: u64) -> Vec<Marker> {
    let mut out: Vec<Marker> = Vec::new();
    // Beginn der laufenden Gruppe, damit sie nicht über den ganzen Song wächst.
    let mut start = 0;
    for p in trace.iter().filter(|p| target.is_over(Some(p.peak))) {
        let marker = Marker {
            tick: p.peak_tick,
            peak: p.peak,
        };
        match out.last_mut() {
            Some(last) if p.peak_tick.0.saturating_sub(start) < apart => {
                if marker.peak > last.peak {
                    *last = marker;
                }
            }
            _ => {
                start = p.peak_tick.0;
                out.push(marker);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(short: f32, peak: f32, tick: u64) -> TracePoint {
        TracePoint {
            momentary: short + 2.0,
            short,
            peak,
            peak_tick: Tick(tick),
        }
    }

    const EMPTY: TracePoint = TracePoint {
        momentary: f32::NEG_INFINITY,
        short: f32::NEG_INFINITY,
        peak: f32::NEG_INFINITY,
        peak_tick: Tick(0),
    };

    #[test]
    fn presets_win_over_the_own_knobs() {
        let of = |preset| Target::of(&[preset, -18.0, -2.0, 0.0]);
        assert_eq!((of(0.0).lufs, of(0.0).limit), (-14.0, -1.0));
        assert_eq!((of(1.0).lufs, of(1.0).limit), (-9.0, -1.0));
        assert_eq!((of(2.0).lufs, of(2.0).limit), (-23.0, -1.0));
        assert_eq!((of(3.0).lufs, of(3.0).limit), (-18.0, -2.0));
    }

    #[test]
    fn the_effect_and_its_numbers_match_the_table() {
        let kind = FxKind::from_name("Loudness").unwrap();
        assert!(is_loudness(kind) && !is_loudness(FxKind::Eq));
        let name = |i| kind.param(i).unwrap().name;
        assert_eq!(name(PRESET), "Vorgabe");
        assert_eq!(name(TARGET), "Lautheit");
        assert_eq!(name(LIMIT), "Grenze");
        assert_eq!(name(KEEP), "Werte behalten");
    }

    #[test]
    fn a_peak_is_over_only_when_the_shown_number_is() {
        let t = PRESETS[0];
        assert!(!t.is_over(None));
        assert!(!t.is_over(Some(-1.04)) && !t.is_over(Some(-0.96)));
        assert!(t.is_over(Some(-0.94)));
        assert_eq!(t.peak_text(Some(-0.3)), "0,7 dB über der Grenze");
        assert_eq!(t.peak_text(Some(-2.5)), "1,5 dB Platz bis zur Grenze");
        assert_eq!(t.peak_text(Some(-1.0)), "genau an der Grenze");
        assert_eq!(t.peak_text(None), "Grenze -1,0 dBTP");
    }

    #[test]
    fn the_light_and_the_text_say_what_is_missing() {
        let t = PRESETS[0];
        for (lufs, light, text) in [
            (Some(-14.0), Light::Green, "genau am Ziel"),
            (Some(-15.0), Light::Green, "1,0 dB bis zum Ziel"),
            (Some(-11.0), Light::Yellow, "3,0 dB über dem Ziel"),
            (Some(-20.2), Light::Red, "6,2 dB bis zum Ziel"),
            (None, Light::Dark, "Ziel -14,0 LUFS"),
        ] {
            assert_eq!(t.light(lufs), light, "{lufs:?}");
            assert_eq!(t.loudness_text(lufs), text);
        }
        assert_eq!(reading(None), "–");
        assert_eq!(number(-0.04), "0,0");
    }

    #[test]
    fn columns_keep_the_loudest_and_leave_gaps_open() {
        let trace = [
            point(-24.0, -6.0, 0),
            point(-12.0, -6.0, 120),
            EMPTY,
            EMPTY,
            point(f32::NEG_INFINITY, -20.0, 480),
        ];
        let got = columns(&trace, Tick(8 * TRACE_TICKS), 4);
        assert_eq!(got.len(), 4);
        assert_eq!(got[0].unwrap().short, Some(0.75));
        assert_eq!(got[1], None);
        assert_eq!(got[2].unwrap().short, None);
        assert_eq!(got[3], None);
        // Mehr Spalten als Punkte und leere Eingaben.
        assert_eq!(columns(&trace, Tick(TRACE_TICKS), 3).len(), 3);
        assert!(columns(&[], Tick(0), 5).iter().all(Option::is_none));
    }

    #[test]
    fn close_peaks_share_a_marker_at_the_loudest() {
        let trace = [
            point(-10.0, -0.5, 10),
            point(-10.0, 0.2, 130),
            point(-10.0, -1.0, 250),
            point(-10.0, -0.1, 5_000),
        ];
        let got = markers(&trace, PRESETS[0], 960);
        let ticks: Vec<_> = got.iter().map(|m| m.tick.0).collect();
        assert_eq!(ticks, [130, 5_000]);
        assert_eq!(got[0].peak, 0.2);
        // Dicht an dicht entsteht trotzdem mehr als eine.
        let dense: Vec<_> = (0..40).map(|i| point(-9.0, 0.0, i * 120)).collect();
        assert_eq!(markers(&dense, PRESETS[0], 960).len(), 5);
    }

    #[test]
    fn a_place_is_named_by_bar_and_beat() {
        let map = rustdaw_model::Project::new("t").tempo_map;
        assert_eq!(place(&map, Tick(0)), "Takt 1.1");
        assert_eq!(place(&map, Tick(PPQ * 6)), "Takt 2.3");
    }
}
