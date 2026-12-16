//! Der Wiedergabeplan (ADR 0019): ein unveraenderlicher Schnappschuss des Arrangements.
//!
//! Die app baut einen [`Plan`] ausserhalb des Audio Threads aus Projekt und geladenen Quellen
//! und reicht ihn mit `CommandSender::set_plan` an die Engine. Der Plan ist reine Daten: Zeiten
//! stehen schon in Samples der Engine Rate, die Engine rechnet im Audio Thread keine Tempo Karte,
//! nur die Umrechnung zwischen Tick und Sample fuer `Seek` und die Positionsmeldung, ohne
//! Allokation per Binaersuche in der [`TempoTable`].
//!
//! Wer den Plan baut, darf ungepruefte Werte eintragen: [`Plan::normalize`] (laeuft in
//! `set_plan` auf der Seite der Oberflaeche) saettigt Laengen, begrenzt Pegel, sortiert und
//! entfernt Unbrauchbares, ohne zu paniken. Die Engine begrenzt jeden Index trotzdem selbst.
//!
//! Audio Quellen liegen in [`ClipAudio`] hinter einem `Arc`, mehrere Bereiche teilen sich eine
//! Quelle. Freigegeben wird eine Quelle nur zusammen mit einem Plan, den die Engine ueber den
//! Rueckgabe Ring zurueckschickt, also nie im Audio Thread.

use std::sync::Arc;

/// Samples je Tick, wenn eine Tempo Tabelle ohne brauchbaren Abschnitt gebaut wird:
/// 120 BPM bei 960 Ticks je Viertel und 48 kHz.
pub const DEFAULT_SAMPLES_PER_TICK: f64 = 25.0;

/// Groesster linearer Pegel eines Bereichs (rund +24 dB).
pub const MAX_REGION_GAIN: f32 = 16.0;
/// Groesster linearer Pegel einer Plan Spur (rund +12 dB).
pub const MAX_TRACK_GAIN: f32 = 4.0;

/// Eine Audio Quelle: Stereo, getrennte Kanaele, Rate der Engine, unveraenderlich.
///
/// Die Engine haengt nicht von `io` ab, die app wandelt `io::AudioBuffer` mit [`ClipAudio::new`].
pub struct ClipAudio {
    left: Box<[f32]>,
    right: Box<[f32]>,
}

impl ClipAudio {
    /// Stereo aus zwei Kanaelen. Ist einer laenger, wird er auf die Laenge des anderen gekuerzt.
    pub fn new(left: Vec<f32>, right: Vec<f32>) -> Self {
        let _ = (left, right);
        Self {
            left: Box::new([]),
            right: Box::new([]),
        }
    }

    /// Mono, auf beide Kanaele gedoppelt.
    pub fn mono(samples: Vec<f32>) -> Self {
        Self::new(samples.clone(), samples)
    }

    /// Laenge in Frames.
    pub fn len(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn left(&self) -> &[f32] {
        &self.left
    }

    pub fn right(&self) -> &[f32] {
        &self.right
    }
}

impl std::fmt::Debug for ClipAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipAudio")
            .field("frames", &self.len())
            .finish()
    }
}

/// Ein Abschnitt konstanten Tempos: ab `tick` (zugleich `sample`) dauert ein Tick
/// `samples_per_tick` Samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoSegment {
    pub tick: u64,
    pub sample: u64,
    pub samples_per_tick: f64,
}

/// Tempo Tabelle des Plans, nach Tick sortiert, nie leer, erster Abschnitt bei Tick 0 und Sample 0.
#[derive(Debug, Clone, PartialEq)]
pub struct TempoTable {
    segments: Box<[TempoSegment]>,
}

impl TempoTable {
    /// Baut die Tabelle aus Abschnitten in beliebigem Zustand.
    pub fn new(segments: Vec<TempoSegment>) -> Self {
        let _ = segments;
        Self::constant(DEFAULT_SAMPLES_PER_TICK)
    }

    /// Ein einziges Tempo ueber den ganzen Song.
    pub fn constant(samples_per_tick: f64) -> Self {
        Self {
            segments: Box::new([TempoSegment {
                tick: 0,
                sample: 0,
                samples_per_tick,
            }]),
        }
    }

    /// Rechnet Tempo Wechsel `(tick, bpm)` in Abschnitte um.
    pub fn from_bpm(sample_rate: u32, ppq: u32, changes: &[(u64, f64)]) -> Self {
        let _ = (sample_rate, ppq, changes);
        Self::constant(DEFAULT_SAMPLES_PER_TICK)
    }

    pub fn segments(&self) -> &[TempoSegment] {
        &self.segments
    }

    /// Erstes Sample, das zu `tick` gehoert.
    pub fn tick_to_sample(&self, tick: u64) -> u64 {
        let _ = tick;
        0
    }

    /// Tick, in dem `sample` liegt.
    pub fn sample_to_tick(&self, sample: u64) -> u64 {
        let _ = sample;
        0
    }
}

impl Default for TempoTable {
    fn default() -> Self {
        Self::constant(DEFAULT_SAMPLES_PER_TICK)
    }
}

/// Startwerte einer Plan Spur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanTrack {
    /// Linear, 1.0 ist unveraendert.
    pub gain: f32,
    /// -1.0 links bis 1.0 rechts, gleiche Leistung wie bei den Spuren des Testmusters.
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
}

impl Default for PlanTrack {
    fn default() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
        }
    }
}

/// Ein Audio Bereich auf der Zeitleiste, alle Zeiten in Samples der Engine Rate.
#[derive(Debug, Clone)]
pub struct AudioRegion {
    /// Erstes Sample des Bereichs auf der Zeitleiste.
    pub start_sample: u64,
    /// Laenge auf der Zeitleiste.
    pub len_samples: u64,
    /// Erstes Sample der Quelle, das am Beginn erklingt.
    pub source_offset_samples: u64,
    /// Linear, aus `gain_db` des Clips.
    pub gain: f32,
    /// Index in `Plan::tracks`.
    pub track: usize,
    pub audio: Arc<ClipAudio>,
}

/// Noten Ereignis, vorbereitet fuer MIDI Clips (ADR 0019 Schritt 6). Die Engine spielt Noten
/// noch nicht, ein Plan mit Noten schaltet aber schon das Testmuster stumm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteEvent {
    pub sample: u64,
    pub on: bool,
    pub pitch: u8,
    pub velocity: f32,
    pub track: usize,
}

/// Der Wiedergabeplan.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Kennung, zaehlt in der app hoch. 0 heisst in der Positionsmeldung "kein Plan".
    pub id: u32,
    /// Rate, fuer die die Samples gelten. Weicht sie von der Engine ab, bleiben die Bereiche still.
    pub sample_rate: u32,
    pub tempo: TempoTable,
    pub tracks: Vec<PlanTrack>,
    /// Nach `start_sample` sortiert (sorgt [`Plan::normalize`] fuer).
    pub regions: Vec<AudioRegion>,
    /// Nach `sample` sortiert, noch ohne Wirkung.
    pub notes: Vec<NoteEvent>,
    /// Schleife `(start, ende)` in Samples, `ende` ausgeschlossen.
    pub loop_range: Option<(u64, u64)>,
}

impl Plan {
    /// Ein leerer Plan: konstantes Standardtempo, keine Spuren, keine Bereiche.
    pub fn new(id: u32, sample_rate: u32) -> Self {
        Self {
            id,
            sample_rate,
            ..Self::default()
        }
    }

    /// Macht den Plan stimmig, ohne zu paniken. Laeuft in `set_plan` vor dem Senden.
    pub fn normalize(&mut self) {}

    /// Ob der Plan Bereiche oder Noten hat. Nur ohne Inhalt spielt das Testmuster.
    pub fn has_content(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(tick: u64, sample: u64, spt: f64) -> TempoSegment {
        TempoSegment {
            tick,
            sample,
            samples_per_tick: spt,
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn clip_audio_trims_to_the_shorter_channel_and_doubles_mono() {
        let a = ClipAudio::new(vec![1.0, 2.0, 3.0], vec![4.0, 5.0]);
        assert_eq!(a.len(), 2);
        assert_eq!(a.left(), &[1.0, 2.0]);
        assert_eq!(a.right(), &[4.0, 5.0]);
        let m = ClipAudio::mono(vec![0.5, 0.25]);
        assert_eq!(m.left(), m.right());
        assert_eq!(m.len(), 2);
        assert!(ClipAudio::new(vec![], vec![1.0]).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn constant_table_converts_both_ways() {
        let t = TempoTable::constant(25.0);
        assert_eq!(t.tick_to_sample(0), 0);
        assert_eq!(t.tick_to_sample(960), 24_000);
        assert_eq!(t.sample_to_tick(24_000), 960);
        assert_eq!(t.sample_to_tick(24_024), 960);
        assert_eq!(t.sample_to_tick(24_025), 961);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn from_bpm_builds_segments_with_tempo_changes() {
        // 120 BPM, ab Takt 2 (Tick 3840 bei 960 PPQ) 60 BPM, ab Tick 7680 240 BPM.
        let t = TempoTable::from_bpm(48_000, 960, &[(0, 120.0), (3840, 60.0), (7680, 240.0)]);
        assert_eq!(
            t.segments(),
            &[
                seg(0, 0, 25.0),
                seg(3840, 96_000, 50.0),
                seg(7680, 288_000, 12.5)
            ]
        );
        assert_eq!(t.tick_to_sample(4800), 96_000 + 48_000);
        assert_eq!(t.tick_to_sample(7680 + 960), 288_000 + 12_000);
        assert_eq!(t.sample_to_tick(96_000 + 48_000), 4800);
        assert_eq!(t.sample_to_tick(95_999), 3839);
        assert_eq!(t.sample_to_tick(300_000), 8640);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn conversion_round_trips_and_stays_monotonic() {
        let t = TempoTable::from_bpm(44_100, 960, &[(0, 133.0), (1000, 71.5), (5000, 187.25)]);
        let mut last = 0;
        for tick in (0..20_000).step_by(7) {
            let s = t.tick_to_sample(tick);
            assert!(s >= last, "Tick {tick}");
            last = s;
            assert_eq!(t.sample_to_tick(s), tick, "Tick {tick} -> Sample {s}");
        }
        let mut last = 0;
        for sample in (0..1_000_000).step_by(997) {
            let tick = t.sample_to_tick(sample);
            assert!(tick >= last);
            last = tick;
            assert!(t.tick_to_sample(tick) <= sample);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn table_repairs_bad_input_without_panic() {
        // Leer: Standardtempo.
        assert_eq!(
            TempoTable::new(vec![]).segments(),
            &[seg(0, 0, DEFAULT_SAMPLES_PER_TICK)]
        );
        // Unsortiert, doppelter Tick (der letzte gilt), NaN und 0 fallen weg, kein Abschnitt bei 0.
        let t = TempoTable::new(vec![
            seg(2000, 40_000, 10.0),
            seg(1000, 20_000, f64::NAN),
            seg(1000, 30_000, 30.0),
            seg(500, 9_000, 0.0),
            seg(1000, 25_000, 20.0),
        ]);
        assert_eq!(
            t.segments(),
            &[
                seg(0, 0, 20.0),
                seg(1000, 25_000, 20.0),
                seg(2000, 40_000, 10.0)
            ]
        );
        // Samples, die rueckwaerts laufen, werden angehoben, damit die Umrechnung monoton bleibt.
        let t = TempoTable::new(vec![
            seg(0, 0, 10.0),
            seg(100, 500, 10.0),
            seg(200, 400, 10.0),
        ]);
        assert_eq!(t.segments()[2].sample, 500);
        // Riesige Werte saettigen.
        let t = TempoTable::constant(1.0e9);
        assert_eq!(t.tick_to_sample(u64::MAX), u64::MAX);
        assert_eq!(t.sample_to_tick(u64::MAX), (u64::MAX as f64 / 1.0e9) as u64);
        let t = TempoTable::from_bpm(0, 0, &[(0, f64::NAN)]);
        assert_eq!(t.segments(), &[seg(0, 0, DEFAULT_SAMPLES_PER_TICK)]);
    }

    fn region(start: u64, len: u64, track: usize, gain: f32) -> AudioRegion {
        AudioRegion {
            start_sample: start,
            len_samples: len,
            source_offset_samples: 0,
            gain,
            track,
            audio: Arc::new(ClipAudio::mono(vec![0.5; 8])),
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn normalize_sorts_saturates_and_drops_unusable_parts() {
        let mut p = Plan::new(7, 48_000);
        p.tracks = vec![
            PlanTrack {
                gain: f32::NAN,
                pan: 3.0,
                ..PlanTrack::default()
            },
            PlanTrack {
                gain: 100.0,
                pan: f32::INFINITY,
                ..PlanTrack::default()
            },
        ];
        p.regions = vec![
            region(500, 10, 1, f32::NAN),
            region(100, 10, 0, -1.0),
            region(300, 0, 0, 1.0),              // leer
            region(200, 10, 2, 1.0),             // unbekannte Spur
            region(u64::MAX - 5, 100, 0, 100.0), // Ende laeuft ueber
        ];
        p.notes = vec![
            NoteEvent {
                sample: 9,
                on: true,
                pitch: 60,
                velocity: 1.0,
                track: 0,
            },
            NoteEvent {
                sample: 3,
                on: true,
                pitch: 60,
                velocity: 1.0,
                track: 0,
            },
        ];
        p.loop_range = Some((1000, 1000));
        p.normalize();

        assert_eq!(p.tracks[0].gain, 0.0);
        assert_eq!(p.tracks[0].pan, 1.0);
        assert_eq!(p.tracks[1].gain, MAX_TRACK_GAIN);
        assert_eq!(p.tracks[1].pan, 0.0);
        let starts: Vec<u64> = p.regions.iter().map(|r| r.start_sample).collect();
        assert_eq!(starts, [100, 500, u64::MAX - 5]);
        assert_eq!(p.regions[0].gain, 0.0);
        assert_eq!(p.regions[1].gain, 0.0);
        assert_eq!(p.regions[2].gain, MAX_REGION_GAIN);
        assert_eq!(p.regions[2].len_samples, 5);
        assert_eq!(p.notes[0].sample, 3);
        assert_eq!(p.loop_range, None);
        assert!(p.has_content());

        let mut p = Plan::new(1, 48_000);
        p.loop_range = Some((10, 20));
        p.normalize();
        assert_eq!(p.loop_range, Some((10, 20)));
        assert!(!p.has_content());
    }
}
