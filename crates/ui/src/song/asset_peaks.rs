//! Wellenform Quelle für importierte Audio Clips: reicht die groben Spitzenwerte aus der
//! [`AssetTable`] an den Peak Cache der Zeitleiste weiter.
//!
//! Die Tabelle gehört der Song Seite und wird nur im UI Thread gelesen und geschrieben, daher
//! `Rc<RefCell<..>>`. Clips ohne Eintrag (Demo Clips, MIDI) zeichnen weiter den Platzhalter.

use std::cell::RefCell;
use std::rc::Rc;

use rustdaw_model::{Clip, ClipContent, TempoMap, Tick};

use super::import::{AssetInfo, AssetTable};
use crate::timeline::peaks::{PeakSource, PlaceholderPeaks};

/// Spitzenwerte aus den Dateien der [`AssetTable`], sonst der Platzhalter.
pub struct AssetPeaks {
    assets: Rc<RefCell<AssetTable>>,
}

impl AssetPeaks {
    /// Quelle über der gemeinsamen Tabelle.
    pub fn new(assets: Rc<RefCell<AssetTable>>) -> Self {
        Self { assets }
    }
}

/// Rechnet den Ausschnitt `from..to` (Anteile der Datei, `0.0..=1.0`) der groben Spitzenwerte
/// auf genau `columns` Spalten um, jede mit dem Maximum ihres Teilstücks. Jede Spalte deckt
/// mindestens einen Wert ab. Bei leeren Werten oder `columns == 0` bleibt `out` leer.
pub fn resample(peaks: &[f32], from: f64, to: f64, columns: usize, out: &mut Vec<f32>) {
    out.clear();
    let n = peaks.len();
    if n == 0 || columns == 0 {
        return;
    }
    let unit = |v: f64, default: f64| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            default
        }
    };
    let (a, b) = (unit(from, 0.0), unit(to, 1.0));
    let (from, to) = if a <= b { (a, b) } else { (b, a) };
    // `as usize` sättigt, `min` hält die Indizes im Bereich.
    let first = ((from * n as f64).floor() as usize).min(n - 1);
    let end = ((to * n as f64).ceil() as usize).clamp(first + 1, n);
    let span = end - first;
    out.reserve(columns);
    for c in 0..columns {
        // Ganzzahlen bleiben klein: höchstens MAX_COLUMNS mal MAX_ASSET_PEAKS.
        let lo = (first + c * span / columns).min(n - 1);
        let hi = (first + (c + 1) * span / columns).clamp(lo + 1, n);
        let peak = peaks
            .get(lo..hi)
            .map_or(0.0, |part| part.iter().copied().fold(0.0, f32::max));
        out.push(peak.clamp(0.0, 1.0));
    }
}

/// Rechnet Anteile eines Clips in Anteile seiner Datei um, so wie der Ton sie spielt: der Offset
/// als Anteil von `nominal_ticks`, ab da in Sekunden über die Tempo Karte.
struct Shares<'a> {
    clip: &'a Clip,
    info: &'a AssetInfo,
    /// `None`: ein Tempo im ganzen Song, Ticks und Sekunden sind dasselbe Maß.
    map: Option<&'a TempoMap>,
}

impl<'a> Shares<'a> {
    fn of(clip: &'a Clip, info: &'a AssetInfo, map: &'a TempoMap) -> Self {
        let many = map.tempo_points().len() > 1 && info.duration_seconds > 0.0;
        Self {
            clip,
            info,
            map: many.then_some(map),
        }
    }

    fn linear(&self) -> bool {
        self.map.is_none()
    }

    fn at(&self, share: f64) -> f64 {
        let total = self.info.nominal_ticks.0 as f64;
        let offset = self.clip.offset.0 as f64;
        let ticks = share * self.clip.length.0 as f64;
        match self.map {
            None => (offset + ticks) / total,
            Some(map) => {
                let start = self.clip.start;
                let at = Tick(start.0.saturating_add(ticks.round().max(0.0) as u64));
                let seconds = map.tick_to_seconds(at) - map.tick_to_seconds(start);
                offset / total + seconds / self.info.duration_seconds
            }
        }
    }

    /// Anteile der Datei unter Spalte `c` von `columns` im Ausschnitt `from..to`.
    fn column(&self, from: f64, to: f64, c: usize, columns: usize) -> (f64, f64) {
        let edge = |c: usize| self.at(from + (to - from) * c as f64 / columns.max(1) as f64);
        (edge(c), edge(c + 1))
    }
}

impl PeakSource for AssetPeaks {
    fn peaks(&self, clip: &Clip, columns: usize, out: &mut Vec<f32>) {
        if let ClipContent::Audio { asset, .. } = clip.content {
            let assets = self.assets.borrow();
            if let Some(info) = assets.get(asset)
                && info.nominal_ticks.0 > 0
                && !info.peaks.is_empty()
            {
                let shares = Shares::of(clip, info, assets.tempo());
                if shares.linear() {
                    resample(&info.peaks, shares.at(0.0), shares.at(1.0), columns, out);
                } else {
                    let mut one = Vec::new();
                    out.clear();
                    for c in 0..columns {
                        let (from, to) = shares.column(0.0, 1.0, c, columns);
                        resample(&info.peaks, from, to, 1, &mut one);
                        out.extend(&one);
                    }
                }
                return;
            }
        }
        PlaceholderPeaks.peaks(clip, columns, out);
    }

    fn detail(
        &self,
        clip: &Clip,
        from: f64,
        to: f64,
        columns: usize,
        out: &mut Vec<(f32, f32)>,
    ) -> bool {
        let ClipContent::Audio { asset, .. } = clip.content else {
            return false;
        };
        let assets = self.assets.borrow();
        let Some(info) = assets.get(asset) else {
            return false;
        };
        let Some(levels) = info.detail.as_ref().filter(|_| info.nominal_ticks.0 > 0) else {
            return false;
        };
        let shares = Shares::of(clip, info, assets.tempo());
        if shares.linear() {
            levels.columns(shares.at(from), shares.at(to), columns, out);
        } else {
            let mut one = Vec::new();
            out.clear();
            for c in 0..columns {
                let (a, b) = shares.column(from, to, c, columns);
                levels.columns(a, b, 1, &mut one);
                out.extend(&one);
            }
        }
        !out.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::import::AssetInfo;
    use crate::song::peak_levels::PeakLevels;
    use rustdaw_model::{AssetId, ClipId, Tick};
    use std::path::PathBuf;

    fn table_with(peaks: &[f32], nominal: u64) -> (Rc<RefCell<AssetTable>>, AssetId) {
        let mut table = AssetTable::new();
        let id = table.register(AssetInfo {
            path: PathBuf::from("/a/a.wav"),
            duration_seconds: 1.0,
            nominal_ticks: Tick(nominal),
            peaks: peaks.to_vec(),
            detail: None,
        });
        (Rc::new(RefCell::new(table)), id)
    }

    fn audio_clip(asset: AssetId, offset: u64, length: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(1),
            start: Tick::ZERO,
            length: Tick(length),
            offset: Tick(offset),
            name: String::new(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset,
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
            },
        }
    }

    fn run(source: &AssetPeaks, clip: &Clip, columns: usize) -> Vec<f32> {
        let mut out = vec![9.0];
        source.peaks(clip, columns, &mut out);
        out
    }

    #[test]
    fn whole_clip_shows_the_whole_file() {
        let (table, id) = table_with(&[0.0, 1.0], 1000);
        let source = AssetPeaks::new(table);
        assert_eq!(
            run(&source, &audio_clip(id, 0, 1000), 4),
            [0.0, 0.0, 1.0, 1.0]
        );
    }

    #[test]
    fn trimmed_clip_shows_its_part() {
        let (table, id) = table_with(&[0.1, 0.2, 0.3, 0.4], 1000);
        let source = AssetPeaks::new(table);
        // Zweite Hälfte der Datei.
        assert_eq!(run(&source, &audio_clip(id, 500, 500), 2), [0.3, 0.4]);
        // Erste Hälfte.
        assert_eq!(run(&source, &audio_clip(id, 0, 500), 2), [0.1, 0.2]);
    }

    #[test]
    fn a_column_takes_the_maximum_of_its_values() {
        let (table, id) = table_with(&[0.1, 0.9, 0.2, 0.3], 1000);
        let source = AssetPeaks::new(table);
        assert_eq!(run(&source, &audio_clip(id, 0, 1000), 2), [0.9, 0.3]);
        assert_eq!(run(&source, &audio_clip(id, 0, 1000), 1), [0.9]);
    }

    #[test]
    fn a_clip_past_the_end_of_the_file_is_clamped() {
        let (table, id) = table_with(&[0.5, 0.5], 1000);
        let source = AssetPeaks::new(table);
        let out = run(&source, &audio_clip(id, 900, 5000), 8);
        assert_eq!(out.len(), 8);
        assert!(out.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn more_columns_than_values_still_fills_every_column() {
        let (table, id) = table_with(&[0.25, 0.75], 1000);
        let source = AssetPeaks::new(table);
        let out = run(&source, &audio_clip(id, 0, 1000), 7);
        assert_eq!(out.len(), 7);
        assert!(out.iter().all(|v| *v == 0.25 || *v == 0.75), "{out:?}");
    }

    #[test]
    fn unknown_assets_and_midi_clips_fall_back_to_the_placeholder() {
        let (table, _) = table_with(&[0.5], 1000);
        let source = AssetPeaks::new(table);
        let mut expected = Vec::new();
        let unknown = audio_clip(AssetId(500), 0, 3840);
        PlaceholderPeaks.peaks(&unknown, 16, &mut expected);
        assert_eq!(run(&source, &unknown, 16), expected);

        let mut midi = audio_clip(AssetId(0), 0, 3840);
        midi.content = ClipContent::Midi { notes: Vec::new() };
        PlaceholderPeaks.peaks(&midi, 16, &mut expected);
        assert_eq!(run(&source, &midi, 16), expected);
    }

    #[test]
    fn zero_columns_give_nothing() {
        let (table, id) = table_with(&[0.5], 1000);
        let source = AssetPeaks::new(table);
        assert!(run(&source, &audio_clip(id, 0, 1000), 0).is_empty());
    }

    #[test]
    fn resample_handles_empty_and_inverted_input() {
        let mut out = vec![1.0];
        resample(&[], 0.0, 1.0, 4, &mut out);
        assert!(out.is_empty());
        resample(&[0.5, 0.7], 0.8, 0.2, 3, &mut out);
        assert_eq!(out.len(), 3);
        resample(&[0.5], f64::NAN, f64::NAN, 2, &mut out);
        assert_eq!(out.len(), 2);
    }

    fn table_with_detail(
        frames: u64,
        base: Vec<(f32, f32)>,
        nominal: u64,
    ) -> (AssetPeaks, AssetId) {
        let levels = vec![base];
        let mut table = AssetTable::new();
        let id = table.register(AssetInfo {
            path: PathBuf::from("/a/d.wav"),
            duration_seconds: 1.0,
            nominal_ticks: Tick(nominal),
            peaks: vec![0.5],
            detail: Some(PeakLevels::new(256, frames, levels)),
        });
        (AssetPeaks::new(Rc::new(RefCell::new(table))), id)
    }

    fn detail_of(
        source: &AssetPeaks,
        clip: &Clip,
        from: f64,
        to: f64,
        columns: usize,
    ) -> Option<Vec<(f32, f32)>> {
        let mut out = Vec::new();
        source
            .detail(clip, from, to, columns, &mut out)
            .then_some(out)
    }

    const BLOCKS: [(f32, f32); 4] = [(-0.5, 0.5), (-1.0, 0.2), (-0.1, 0.9), (0.0, 0.3)];

    #[test]
    fn detail_follows_clip_offset_and_length() {
        let (source, id) = table_with_detail(1024, BLOCKS.to_vec(), 1000);
        // Ganzer Clip, ganze Datei.
        let whole = audio_clip(id, 0, 1000);
        assert_eq!(detail_of(&source, &whole, 0.0, 1.0, 4).unwrap(), BLOCKS);
        // Auf der zweiten Hälfte der Datei gekürzt: nur die letzten zwei Blöcke.
        let trimmed = audio_clip(id, 500, 500);
        assert_eq!(
            detail_of(&source, &trimmed, 0.0, 1.0, 2).unwrap(),
            [BLOCKS[2], BLOCKS[3]]
        );
        // Zweite Hälfte des gekürzten Clips: der letzte Block.
        assert_eq!(
            detail_of(&source, &trimmed, 0.5, 1.0, 1).unwrap(),
            [BLOCKS[3]]
        );
    }

    #[test]
    fn detail_past_the_file_end_is_silent() {
        let (source, id) = table_with_detail(1024, BLOCKS.to_vec(), 1000);
        let clip = audio_clip(id, 500, 1000);
        let out = detail_of(&source, &clip, 0.0, 1.0, 4).unwrap();
        assert_eq!(out[0], BLOCKS[2]);
        assert_eq!(out[3], (0.0, 0.0));
    }

    #[test]
    fn detail_is_absent_without_data() {
        let (table, id) = table_with_peaks_only();
        let source = AssetPeaks::new(table);
        let clip = audio_clip(id, 0, 1000);
        assert!(detail_of(&source, &clip, 0.0, 1.0, 4).is_none());
        // Unbekanntes Asset (Demo) und MIDI ebenso.
        assert!(detail_of(&source, &audio_clip(AssetId(500), 0, 1000), 0.0, 1.0, 4).is_none());
        let mut midi = audio_clip(id, 0, 1000);
        midi.content = ClipContent::Midi { notes: Vec::new() };
        assert!(detail_of(&source, &midi, 0.0, 1.0, 4).is_none());
    }

    fn table_with_peaks_only() -> (Rc<RefCell<AssetTable>>, AssetId) {
        table_with(&[0.5, 0.5], 1000)
    }

    /// Importierter Clip, dann mit dem Clip Zug (`timeline::edit`) am linken Rand gekürzt und
    /// verschoben: die Wellenform folgt `offset` und `length`, nicht dem Beginn.
    #[test]
    fn peaks_follow_the_offset_after_resize_left_and_move() {
        use crate::history::Edit;
        use crate::song::import::{
            AudioInfo, AudioProbe, DropTarget, ProbeError, plan_import, probe_files,
        };
        use crate::theme::Theme;
        use crate::timeline::edit::{DragState, GrabZone, Pointer};
        use crate::timeline::viewport::Snap;
        use rustdaw_model::{Project, TrackId};
        use std::path::Path;

        struct Probe;
        impl AudioProbe for Probe {
            fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
                Ok(AudioInfo {
                    duration_seconds: 2.0,
                    peaks: vec![0.1, 0.2, 0.3, 0.4],
                    detail: None,
                })
            }
        }
        let ptr = |tick: f64, track: u32| Pointer {
            tick,
            track: Some(TrackId(track)),
            px: (tick as f32, 0.0),
            copy: false,
        };

        let mut project = Project::new("t");
        let mut assets = AssetTable::new();
        let probed = probe_files(&Probe, &[PathBuf::from("/a/a.wav")]);
        let plan = plan_import(
            &mut project,
            &mut assets,
            &Theme::dark(),
            probed,
            DropTarget::new_track(Tick(1920)),
        );
        let edit = plan.edit.expect("edit");
        edit.apply_project(&mut project);
        let track = project.tracks[0].id;
        let clip = project.tracks[0].clips[0].clone();
        // 2 s bei 120 bpm: 3840 Ticks, ab 1920.
        assert_eq!((clip.start, clip.length), (Tick(1920), Tick(3840)));
        let source = AssetPeaks::new(Rc::new(RefCell::new(assets)));
        assert_eq!(run(&source, &clip, 4), [0.1, 0.2, 0.3, 0.4]);

        // Linken Rand um eine Viertel (960 Ticks) nach rechts: der Inhalt bleibt stehen.
        let mut drag = DragState::default();
        assert!(drag.begin(
            &project,
            track,
            clip.id,
            GrabZone::LeftEdge,
            ptr(1920.0, track.0)
        ));
        drag.update(&project, Snap::Div(4), ptr(1920.0 + 960.0, track.0));
        let view = drag.preview().expect("Vorschau");
        assert_eq!(
            (view.start, view.length, view.offset),
            (Tick(2880), Tick(2880), Tick(960))
        );
        let trimmed = Clip {
            start: view.start,
            length: view.length,
            offset: view.offset,
            ..clip.clone()
        };
        // Es bleiben die letzten drei Viertel der Datei.
        assert_eq!(run(&source, &trimmed, 3), [0.2, 0.3, 0.4]);

        // Verschieben ändert Beginn, aber nicht den Ausschnitt.
        let moved = Clip {
            start: Tick(9600),
            ..trimmed
        };
        assert_eq!(run(&source, &moved, 3), [0.2, 0.3, 0.4]);
    }
}
