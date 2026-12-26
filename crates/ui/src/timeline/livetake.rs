//! Der wachsende Clip einer laufenden Aufnahme (ADR 0027, Nachtrag Live Clip).
//!
//! Reiner Zustand der Oberfläche: nichts davon steht im Projekt oder im Undo Verlauf. Die
//! Shell füttert [`LiveRecording`] mit den Spitzen der Engine, die Zeitleiste zeichnet daraus
//! auf jeder scharfen Audio Spur einen Clip in der Farbe der Aufnahme. Beginn und Länge folgen
//! derselben Rechnung wie der Clip, den `plan_recording` nach dem Stopp anlegt, deshalb springt
//! beim Wechsel nichts.
//!
//! Speicher: 8 Byte je Paar zu [`LiveTake::frames_per_peak`] (256) Frames, bei 48 kHz rund
//! 1,5 kB je Sekunde und 5,4 MB je Stunde.

use std::cell::{Ref, RefCell};
use std::rc::Rc;

use rustdaw_model::{Project, Tick, TrackId};

use super::geometry::Rect;
use super::viewport::Viewport;
use crate::design::CLIP_INSET_Y;
use crate::link::LiveTake;
use crate::song::record_place::{Placement, TakeTiming, place};

/// Obergrenze für das Auffüllen verlorener Paare in einem Stapel (eine Stunde bei 48 kHz), damit
/// ein fehlerhafter Wert den Speicher nicht sprengt.
const MAX_FILL: usize = 700_000;

/// Eine Spalte der Anzeige: linke Kante in Pixeln, Minimum, Maximum.
pub type Column = (f32, f32, f32);

/// Die laufende Aufnahme, wie die Zeitleiste sie zeichnet.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveRecording {
    raw_start: Tick,
    lead_micros: u64,
    /// Wartezeit vor dem Lauf, `None`, solange die Position noch steht.
    wait_micros: Option<u64>,
    sample_rate: u32,
    frames_per_peak: u32,
    peaks: Vec<(f32, f32)>,
    /// Punch Bereich, wie er beim Start der Aufnahme galt.
    pub punch: Option<(Tick, Tick)>,
}

impl LiveRecording {
    /// Beginnt mit dem ersten Stapel.
    pub fn new(first: &LiveTake, punch: Option<(Tick, Tick)>) -> Self {
        let mut live = Self {
            raw_start: first.start,
            lead_micros: first.lead_micros,
            wait_micros: first.wait_micros,
            sample_rate: first.sample_rate.max(1),
            frames_per_peak: first.frames_per_peak.max(1),
            peaks: Vec::new(),
            punch,
        };
        live.apply(first);
        live
    }

    /// Hängt einen Stapel an. Verlorene Paare werden mit Stille aufgefüllt, damit der Rest an
    /// seinem Platz bleibt.
    pub fn apply(&mut self, batch: &LiveTake) {
        // Bis die Position läuft, ist der Beginn noch offen.
        if batch.wait_micros.is_some() {
            self.raw_start = batch.start;
            self.wait_micros = batch.wait_micros;
        }
        let lost = usize::try_from(batch.lost).unwrap_or(usize::MAX);
        self.peaks.resize(
            self.peaks.len().saturating_add(lost.min(MAX_FILL)),
            (0.0, 0.0),
        );
        self.peaks.extend_from_slice(&batch.peaks);
    }

    /// Zahl der Paare.
    pub fn len(&self) -> usize {
        self.peaks.len()
    }

    /// Ob noch kein Paar da ist.
    pub fn is_empty(&self) -> bool {
        self.peaks.is_empty()
    }

    /// Platz der Datei wie in `finish_recording`.
    fn placement(&self, project: &Project) -> Placement {
        place(
            project,
            TakeTiming {
                start: self.raw_start,
                lead_micros: self.lead_micros,
                wait_micros: self.wait_micros.unwrap_or(0),
            },
        )
    }

    /// Beginn und Ende des Clips auf der Zeitleiste: der um den Latenzausgleich verschobene
    /// Beginn (wie in `finish_recording`) und das Ende der bisher aufgenommenen Frames. Solange
    /// die Position steht (Vorzähler, Laden), ist er leer.
    pub fn span(&self, project: &Project) -> (Tick, Tick) {
        let map = &project.tempo_map;
        let at = self.placement(project);
        if self.wait_micros.is_none() {
            return (at.start, at.start);
        }
        let shown = (self.seconds(self.peaks.len() as f64) - at.skip_seconds).max(0.0);
        let end_s = map.tick_to_seconds(at.start) + shown;
        (at.start, map.seconds_to_tick(end_s).max(at.start))
    }

    /// Der Teil von [`Self::span`] im Punch Bereich, `None` ohne Punch oder ohne Überschneidung.
    pub fn punch_part(&self, project: &Project) -> Option<(Tick, Tick)> {
        let (punch_in, punch_out) = self.punch?;
        let (start, end) = self.span(project);
        let (from, to) = (start.max(punch_in), end.min(punch_out));
        (to > from).then_some((from, to))
    }

    /// Dauer von `peaks` Paaren in Sekunden.
    fn seconds(&self, peaks: f64) -> f64 {
        peaks * f64::from(self.frames_per_peak) / f64::from(self.sample_rate)
    }

    /// Spalten von `from_x` bis `to_x` (Pixel der Zeitleiste) im Raster `col_px`, nur dort, wo
    /// Daten liegen. Eine Spalte fasst alle Paare zusammen, die ihr Zeitfenster berühren.
    pub fn columns(
        &self,
        project: &Project,
        viewport: &Viewport,
        (from_x, to_x): (f32, f32),
        col_px: f32,
    ) -> Vec<Column> {
        let col_px = col_px.max(0.5);
        let map = &project.tempo_map;
        let (start, end) = self.span(project);
        if end <= start {
            return Vec::new();
        }
        let start_s = map.tick_to_seconds(start);
        // So weit in der Datei beginnt der Clip.
        let skip = self.placement(project).skip_seconds;
        let pair_s = self.seconds(1.0);
        let n = self.peaks.len();
        let x_end = viewport.tick_to_x(end) as f32;
        let x_start = viewport.tick_to_x(start) as f32;
        let mut x = from_x.max(x_start).max(0.0);
        // Auf das Raster legen, damit die Spalten beim Scrollen nicht flimmern.
        x = (x / col_px).floor() * col_px;
        let mut out = Vec::new();
        while x < to_x && x < x_end {
            let t0 = map.tick_to_seconds(viewport.x_to_tick(f64::from(x)));
            let t1 = map.tick_to_seconds(viewport.x_to_tick(f64::from(x + col_px)));
            let first = ((((t0 - start_s).max(0.0) + skip) / pair_s).floor() as usize).min(n);
            let last = ((((t1 - start_s).max(0.0) + skip) / pair_s).ceil() as usize)
                .max(first + 1)
                .min(n);
            if let Some(window) = self.peaks.get(first..last).filter(|w| !w.is_empty()) {
                let (lo, hi) = window
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                        (lo.min(p.0), hi.max(p.1))
                    });
                out.push((x, lo, hi));
            }
            x += col_px;
        }
        out
    }
}

/// Der geteilte Halter der wachsenden Clips, je Spur einer, `None` steht für alle scharfen
/// Spuren: die Ansicht füttert ihn, der Zeichner liest mit. Geteilt, damit ein langes Take nicht
/// pro Bild kopiert wird. Leer heißt: keine Aufnahme.
#[derive(Clone, Debug, Default)]
pub struct LiveFeed(Vec<(Option<TrackId>, Rc<RefCell<LiveRecording>>)>);

impl LiveFeed {
    /// Nimmt einen Stapel auf. Der erste legt den Clip an (`punch` gilt ab da), jeder weitere
    /// hängt an.
    pub fn apply(&mut self, batch: &LiveTake, punch: Option<(Tick, Tick)>) {
        match self.0.iter().find(|(track, _)| *track == batch.track) {
            Some((_, live)) => live.borrow_mut().apply(batch),
            None => {
                let live = Rc::new(RefCell::new(LiveRecording::new(batch, punch)));
                self.0.push((batch.track, live));
            }
        }
    }

    /// Nimmt den Clip weg, `true` wenn einer da war.
    pub fn clear(&mut self) -> bool {
        !std::mem::take(&mut self.0).is_empty()
    }

    /// Ob gerade ein Clip gezeigt wird.
    pub fn is_active(&self) -> bool {
        !self.0.is_empty()
    }

    fn find(&self, track: Option<TrackId>) -> Option<Ref<'_, LiveRecording>> {
        let (_, live) = self.0.iter().find(|(t, _)| *t == track)?;
        Some(live.borrow())
    }

    /// Der gemeinsame Clip aller scharfen Spuren.
    pub fn get(&self) -> Option<Ref<'_, LiveRecording>> {
        self.find(None)
    }

    /// Der Clip zum Zeichnen auf der Spur: ihr eigener, ist sie scharf, sonst der gemeinsame.
    pub fn on_track(&self, track: TrackId, armed: bool) -> Option<Ref<'_, LiveRecording>> {
        self.find(Some(track))
            .or_else(|| self.get().filter(|_| armed))
    }
}

/// Rechteck des Clips einer Zeile, wie `clip_rect` für einen echten Clip.
pub fn live_rect(span: (Tick, Tick), viewport: &Viewport, row_top: f32, row_h: f32) -> Rect {
    Rect::new(
        viewport.tick_to_x(span.0) as f32,
        row_top + CLIP_INSET_Y,
        (span.1.0.saturating_sub(span.0.0) as f64 * viewport.px_per_tick()) as f32,
        row_h - 2.0 * CLIP_INSET_Y,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::geometry::clip_rect;
    use rustdaw_model::{Clip, ClipContent, ClipId, Fades};

    fn batch(start: u64, lead: u64, peaks: Vec<(f32, f32)>, lost: u64) -> LiveTake {
        LiveTake {
            track: None,
            start: Tick(start),
            lead_micros: lead,
            wait_micros: Some(0),
            sample_rate: 48_000,
            frames_per_peak: 256,
            peaks,
            lost,
        }
    }

    fn project() -> Project {
        Project::new("t")
    }

    /// 120 bpm: eine Sekunde sind 1920 Ticks.
    const SEC: u64 = 1920;

    #[test]
    fn the_span_starts_earlier_by_the_latency_like_the_final_clip() {
        let p = project();
        // 3 ms Eingabe plus 10 ms Ausgabe.
        let live = LiveRecording::new(&batch(4 * SEC, 13_000, vec![(0.0, 0.1); 10], 0), None);
        let (start, _) = live.span(&p);
        assert_eq!(
            start,
            crate::song::import::shift_earlier(&p, Tick(4 * SEC), 0.013)
        );
        assert!(start < Tick(4 * SEC));
    }

    #[test]
    fn the_span_grows_with_the_recorded_frames() {
        let p = project();
        // 48000 / 256 = 187,5 Paare je Sekunde: 375 Paare sind genau zwei Sekunden.
        let mut live = LiveRecording::new(&batch(0, 0, vec![(0.0, 0.1); 375], 0), None);
        assert_eq!(live.span(&p), (Tick(0), Tick(2 * SEC)));
        live.apply(&batch(0, 0, vec![(0.0, 0.1); 375], 0));
        assert_eq!(live.span(&p), (Tick(0), Tick(4 * SEC)));
    }

    #[test]
    fn the_span_never_ends_before_it_starts() {
        let p = project();
        let live = LiveRecording::new(&batch(SEC, 0, vec![], 0), None);
        let (s, e) = live.span(&p);
        assert_eq!(s, e);
        assert!(live.is_empty());
    }

    #[test]
    fn lost_peaks_become_silence_and_keep_later_peaks_in_place() {
        let mut live = LiveRecording::new(&batch(0, 0, vec![(-1.0, 1.0)], 0), None);
        live.apply(&batch(0, 0, vec![(-0.5, 0.5)], 2));
        assert_eq!(live.len(), 4);
        let p = project();
        let cols = live.columns(&p, &Viewport::new(800.0, 5.0), (0.0, 800.0), 1.0);
        let all: Vec<(f32, f32)> = cols.iter().map(|c| (c.1, c.2)).collect();
        assert!(all.contains(&(-1.0, 1.0)) && all.contains(&(-0.5, 0.5)));
        assert!(all.contains(&(0.0, 0.0)), "the lost pairs are silence");
    }

    #[test]
    fn the_punch_part_is_the_overlap_and_only_with_punch_on() {
        let p = project();
        let peaks = vec![(0.0, 0.1); 375 * 4]; // acht Sekunden ab 0
        let none = LiveRecording::new(&batch(0, 0, peaks.clone(), 0), None);
        assert_eq!(none.punch_part(&p), None);
        let inside = LiveRecording::new(
            &batch(0, 0, peaks.clone(), 0),
            Some((Tick(2 * SEC), Tick(5 * SEC))),
        );
        assert_eq!(inside.punch_part(&p), Some((Tick(2 * SEC), Tick(5 * SEC))));
        // Der Clip endet vor dem Punch Out: nur bis zum Ende der Daten.
        let early = LiveRecording::new(
            &batch(0, 0, peaks.clone(), 0),
            Some((Tick(6 * SEC), Tick(20 * SEC))),
        );
        assert_eq!(early.punch_part(&p), Some((Tick(6 * SEC), Tick(8 * SEC))));
        // Davor oder danach: gar nichts stark.
        let before = LiveRecording::new(
            &batch(0, 0, peaks, 0),
            Some((Tick(10 * SEC), Tick(12 * SEC))),
        );
        assert_eq!(before.punch_part(&p), None);
    }

    #[test]
    fn the_rect_matches_the_rect_of_a_real_clip_at_the_same_place() {
        let vp = Viewport::new(1000.0, 0.025);
        let span = (Tick(960), Tick(960 + 3840));
        let real = Clip {
            comp_of: None,
            id: ClipId(1),
            start: span.0,
            length: Tick(3840),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: rustdaw_model::AssetId(1),
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        };
        assert_eq!(
            live_rect(span, &vp, 100.0, 80.0),
            clip_rect(&real, &vp, 100.0, 80.0),
            "no jump when the real clip replaces the overlay"
        );
    }

    #[test]
    fn columns_reduce_the_pairs_of_their_time_window() {
        let p = project();
        // Zwei Sekunden: erste Hälfte leise, zweite laut. 0,05 px je Tick: 96 px je Sekunde.
        let mut peaks = vec![(-0.1, 0.1); 187];
        peaks.extend(vec![(-0.9, 0.9); 188]);
        let live = LiveRecording::new(&batch(0, 0, peaks, 0), None);
        let vp = Viewport::new(400.0, 0.05);
        let cols = live.columns(&p, &vp, (0.0, 400.0), 2.0);
        assert!(!cols.is_empty());
        let first = cols.first().unwrap();
        let last = cols.last().unwrap();
        assert_eq!((first.1, first.2), (-0.1, 0.1));
        assert_eq!((last.1, last.2), (-0.9, 0.9));
        // Keine Spalte hinter dem Ende der Daten (192 px).
        assert!(last.0 < 192.0 + 2.0);
        // Ein Ausschnitt weit rechts der Daten ist leer.
        assert!(live.columns(&p, &vp, (300.0, 400.0), 2.0).is_empty());
    }

    #[test]
    fn the_feed_creates_on_the_first_batch_grows_and_clears_at_stop() {
        let mut feed = LiveFeed::default();
        assert!(!feed.is_active() && feed.get().is_none());
        let punch = Some((Tick(0), Tick(SEC)));
        feed.apply(&batch(0, 0, vec![(0.0, 0.1); 4], 0), punch);
        // Der Punch Bereich gilt vom ersten Stapel an, spätere ändern ihn nicht.
        feed.apply(&batch(0, 0, vec![(0.0, 0.1); 4], 0), None);
        {
            let live = feed.get().unwrap();
            assert_eq!(live.len(), 8);
            assert_eq!(live.punch, punch);
        }
        let shared = feed.clone();
        assert!(feed.clear(), "removal at stop");
        assert!(!feed.is_active());
        assert!(!feed.clear());
        assert!(shared.is_active(), "a clone drawn this frame stays valid");
    }

    #[test]
    fn every_track_grows_its_own_clip() {
        let mut feed = LiveFeed::default();
        let (a, b) = (TrackId(1), TrackId(2));
        for (track, len) in [(a, 4), (b, 4), (a, 2)] {
            let mut batch = batch(0, 0, vec![(0.0, 0.1); len], 0);
            batch.track = Some(track);
            feed.apply(&batch, None);
        }
        assert_eq!(feed.on_track(a, false).map(|l| l.len()), Some(6));
        assert_eq!(feed.on_track(b, true).map(|l| l.len()), Some(4));
        assert!(feed.on_track(TrackId(3), true).is_none(), "nimmt nicht auf");
        // Der gemeinsame Clip steht nur auf scharfen Spuren.
        feed.apply(&batch(0, 0, vec![(0.0, 0.1)], 0), None);
        assert!(feed.on_track(TrackId(3), true).is_some());
        assert!(feed.on_track(TrackId(3), false).is_none());
        assert!(feed.clear() && !feed.is_active());
    }

    #[test]
    fn the_live_overlay_is_gone_once_it_is_dropped_and_changes_no_project() {
        // Der Zustand liegt nur hier: ein Projekt kennt ihn nicht.
        let p = project();
        let before = p.clone();
        let live = Some(LiveRecording::new(
            &batch(0, 0, vec![(0.0, 0.2); 5], 0),
            None,
        ));
        let _ = live.as_ref().map(|l| l.span(&p));
        drop(live);
        assert_eq!(p, before);
    }
}
