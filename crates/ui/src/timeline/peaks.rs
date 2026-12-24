//! Wellenform Spitzenwerte für Audio Clips, hinter einer Schnittstelle, damit später echte
//! Peaks andocken.
//!
//! Es gibt noch keinen Peak Cache der Engine Seite (Spur A). [`PlaceholderPeaks`] erzeugt
//! deterministisch aus der [`ClipId`] eine Wellenform mit Hüllkurve und Rauschen, die im Entwurf
//! gut aussieht. Wer echte Peaks hat, implementiert [`PeakSource`] und gibt sie dem
//! [`PeakCache`].
//!
//! Der Cache hält je Clip und Zoomstufe einen fertigen Puffer. Die Zoomstufe ist grob
//! (eine halbe Oktave), damit sich der Puffer beim Zoomen nicht in jedem Frame ändert. Beim
//! Zeichnen wird der Puffer auf die tatsächliche Breite gestreckt. Der Speicher ist in Bytes
//! begrenzt, bei Überschuss fliegen die am längsten unbenutzten Puffer raus (siehe [`ByteLru`]).

use rustdaw_model::{AssetId, Clip, ClipContent, ClipId, PPQ, Tick};

use super::lru::ByteLru;
use super::viewport::{MAX_PX_PER_TICK, MIN_PX_PER_TICK};
use super::wave_cache::WaveCache;

/// Gewünschter Abstand der Spalten in Pixel, bei der gerundeten Zoomstufe.
pub const COLUMN_PX: f32 = 2.0;

/// Obergrenze für die Zahl der Spalten eines Clips, schützt Speicher und Rechenzeit bei sehr
/// langen Clips und starkem Zoom.
pub const MAX_COLUMNS: usize = 8192;

/// Byte Budget des Caches. Ein Puffer hat höchstens [`MAX_COLUMNS`] Werte zu 4 Byte, also 32 KB,
/// das Budget reicht damit für gut 500 solche Puffer oder entsprechend mehr kleine.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Geschätzter Zusatz je Eintrag für Vec Kopf, Schlüssel und Verwaltung.
const ENTRY_OVERHEAD: usize = 96;

/// Quelle der Spitzenwerte eines Audio Clips.
pub trait PeakSource {
    /// Schreibt `columns` Spitzenwerte für den ganzen Clip nach `out`, jeder in `0.0..=1.0`
    /// (größter Betrag der Samples der Spalte, auf Vollaussteuerung 1 bezogen). `out` wird
    /// zuerst geleert. Bei `columns == 0` bleibt `out` leer.
    fn peaks(&self, clip: &Clip, columns: usize, out: &mut Vec<f32>);

    /// Feine Min/Max Spalten für den Ausschnitt `from..to` des Clips (Anteile der Clip Länge,
    /// darf über 1 hinausreichen), genau `columns` Stück in `-1.0..=1.0`, wahrer Verlauf statt
    /// symmetrischer Spitzen. Gibt `false` zurück, wenn die Quelle für den Clip keine Feindaten
    /// hat (Standard), dann bleibt `out` unberührt und der Aufrufer nimmt [`PeakSource::peaks`].
    fn detail(
        &self,
        clip: &Clip,
        from: f64,
        to: f64,
        columns: usize,
        out: &mut Vec<(f32, f32)>,
    ) -> bool {
        let _ = (clip, from, to, columns, out);
        false
    }
}

/// Sichtbarer Ausschnitt eines Clips als Raster aus Spalten zu [`COLUMN_PX`] Pixeln, das am
/// Clip Anfang verankert ist: beim Scrollen wandern die Spalten mit, statt zu flimmern.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetailWindow {
    /// Beginn des Ausschnitts als Anteil der Clip Länge.
    pub from: f64,
    /// Ende des Ausschnitts als Anteil der Clip Länge, durch das Raster leicht über 1 möglich.
    pub to: f64,
    /// Zahl der Spalten, höchstens [`MAX_COLUMNS`].
    pub columns: usize,
    /// Linke Kante der ersten Spalte in Pixeln der Ansicht.
    pub x: f32,
}

/// Sichtbarer Teil eines Clips, der bei `rect_x` mit Breite `rect_w` liegt, in einer Ansicht der
/// Breite `view_w`. `None`, wenn nichts sichtbar ist oder die Maße ungültig sind.
pub fn detail_window(rect_x: f32, rect_w: f32, view_w: f32) -> Option<DetailWindow> {
    if !(rect_x.is_finite() && rect_w.is_finite() && view_w.is_finite())
        || rect_w <= 0.0
        || view_w <= 0.0
    {
        return None;
    }
    // Sichtbarer Bereich in Pixeln vom Clip Anfang aus.
    let left = (-rect_x).max(0.0);
    let right = rect_w.min(view_w - rect_x);
    if right <= left {
        return None;
    }
    let first = (left / COLUMN_PX).floor();
    let last = (right / COLUMN_PX).ceil();
    // `as usize` sättigt, `clamp` hält die Spaltenzahl in den Grenzen.
    let columns = ((last - first) as usize).clamp(1, MAX_COLUMNS);
    Some(DetailWindow {
        from: f64::from(first * COLUMN_PX) / f64::from(rect_w),
        to: f64::from((first + columns as f32) * COLUMN_PX) / f64::from(rect_w),
        columns,
        x: rect_x + first * COLUMN_PX,
    })
}

/// Platzhalter ohne Audio: Rauschen mit Hüllkurve, bestimmt nur von der Clip Kennung.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlaceholderPeaks;

impl PeakSource for PlaceholderPeaks {
    fn peaks(&self, clip: &Clip, columns: usize, out: &mut Vec<f32>) {
        out.clear();
        if columns == 0 {
            return;
        }
        out.reserve(columns);
        let seed = u64::from(clip.id.0)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .wrapping_add(1);
        // Hüllkurve: eine Zelle je zwei Takte (4/4), mindestens zwei. Zwischen den Zellen
        // wird weich übergeblendet, so entstehen Phrasen mit Pausen dazwischen.
        let cells = (clip.length.0 / (PPQ * 8)).clamp(2, 4096);
        let cells_f = cells as f32;
        for i in 0..columns {
            let t = (i as f32 + 0.5) / columns as f32;
            let pos = t * cells_f;
            let cell = pos.floor();
            let frac = pos - cell;
            let smooth = frac * frac * (3.0 - 2.0 * frac);
            let k = cell as u64;
            let a = unit(seed, k);
            let b = unit(seed, k + 1);
            let phrase = a + (b - a) * smooth;
            let envelope = 0.1 + 0.9 * phrase.powf(1.4);
            // Rauschen je Spalte: ein Spitzenwert schwankt, ohne je ganz zu verschwinden.
            let grain = 0.4 + 0.6 * unit(seed ^ 0xa5a5_a5a5_a5a5_a5a5, i as u64);
            out.push((envelope * grain).clamp(0.0, 1.0));
        }
    }
}

/// SplitMix64: kleiner, guter Hash für Zahlen, ohne Abhängigkeit.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Zufallszahl in `0.0..1.0`, bestimmt von Startwert und Index.
fn unit(seed: u64, index: u64) -> f32 {
    // Obere 24 Bit passen genau in die Mantisse eines f32.
    (mix(seed ^ mix(index)) >> 40) as f32 / (1u64 << 24) as f32
}

/// Zoomstufe zu einem Maßstab: eine Stufe ist eine halbe Oktave. Größerer Maßstab, größere
/// Stufe. Ungültige Werte (NaN, 0, negativ) ergeben die kleinste Stufe.
pub fn zoom_level(px_per_tick: f64) -> i32 {
    let ppt = if px_per_tick.is_finite() && px_per_tick > 0.0 {
        px_per_tick.clamp(MIN_PX_PER_TICK, MAX_PX_PER_TICK)
    } else {
        MIN_PX_PER_TICK
    };
    (ppt.log2() * 2.0).floor() as i32
}

/// Maßstab, für den die Puffer einer Stufe berechnet werden, Pixel pro Tick. Er liegt immer
/// höchstens eine halbe Oktave unter dem Maßstab, der die Stufe ergab.
pub fn level_px_per_tick(level: i32) -> f64 {
    2f64.powf(f64::from(level) / 2.0)
}

/// Zahl der Spalten für einen Clip dieser Länge auf der Stufe `level`, in `1..=MAX_COLUMNS`,
/// bei Länge 0 gleich 0.
pub fn column_count(length: Tick, level: i32) -> usize {
    if length == Tick::ZERO {
        return 0;
    }
    let columns = length.0 as f64 * level_px_per_tick(level) / f64::from(COLUMN_PX);
    // `as usize` sättigt.
    (columns.ceil() as usize).clamp(1, MAX_COLUMNS)
}

/// Schlüssel eines Puffers: alles, was die Spitzenwerte bestimmt. Die Zoomstufe steckt in der
/// Spaltenzahl, Verschiebung im Clip (`offset`) und Datei (`asset`) ändern den Ausschnitt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PeakKey {
    clip: ClipId,
    columns: usize,
    /// Mit mehreren Tempo Punkten hängt der Ausschnitt an der Lage des Clips.
    start: u64,
    offset: u64,
    asset: Option<AssetId>,
}

/// Cache der Spitzenwerte je Clip und Zoomstufe, mit Byte Budget und LRU Verdrängung.
pub struct PeakCache {
    source: Box<dyn PeakSource>,
    entries: ByteLru<PeakKey, Vec<f32>>,
    /// Fertige Wellenform Formen, wird mit der Quelle ausgetauscht und verliert mit den Clips.
    pub waves: WaveCache,
}

impl PeakCache {
    /// Legt einen leeren Cache über einer Quelle an, mit dem Budget [`MAX_BYTES`].
    pub fn new(source: Box<dyn PeakSource>) -> Self {
        Self::with_budget(source, MAX_BYTES)
    }

    /// Wie [`PeakCache::new`], mit eigenem Byte Budget.
    pub fn with_budget(source: Box<dyn PeakSource>, budget: usize) -> Self {
        Self {
            source,
            entries: ByteLru::new(budget),
            waves: WaveCache::default(),
        }
    }

    /// Spitzenwerte des Clips für den Maßstab `px_per_tick`. Beim ersten Aufruf je Clip und
    /// Stufe wird gerechnet, danach nur gelesen. Ist das Byte Budget überschritten, geht der am
    /// längsten unbenutzte Puffer zuerst, ein Zoomwechsel leert den Cache nicht mehr. Bei Clips
    /// ohne Länge ist das Ergebnis leer.
    pub fn get(&mut self, clip: &Clip, px_per_tick: f64) -> &[f32] {
        let level = zoom_level(px_per_tick);
        let columns = column_count(clip.length, level);
        if columns == 0 {
            return &[];
        }
        let key = PeakKey {
            clip: clip.id,
            columns,
            start: clip.start.0,
            offset: clip.offset.0,
            asset: match clip.content {
                ClipContent::Audio { asset, .. } => Some(asset),
                ClipContent::Midi { .. } => None,
            },
        };
        if !self.entries.touch(&key) {
            let mut buffer = Vec::new();
            self.source.peaks(clip, columns, &mut buffer);
            let bytes = buffer.len() * size_of::<f32>() + ENTRY_OVERHEAD;
            self.entries.insert(key, buffer, bytes);
        }
        self.entries.peek(&key).map_or(&[], Vec::as_slice)
    }

    /// Feine Min/Max Spalten der Quelle, siehe [`PeakSource::detail`]. Nicht gepuffert: die
    /// Quelle rechnet nur den sichtbaren Ausschnitt aus der Pyramide, das ist billig.
    pub fn detail(&self, clip: &Clip, window: &DetailWindow, out: &mut Vec<(f32, f32)>) -> bool {
        self.source
            .detail(clip, window.from, window.to, window.columns, out)
    }

    /// Wirft Einträge von Clips weg, die `keep` ablehnt, etwa nach einer Projektänderung.
    pub fn retain_clips(&mut self, keep: impl Fn(ClipId) -> bool) {
        self.entries.retain(|key| keep(key.clip));
        self.waves.retain_clips(keep);
    }

    /// Vergisst alles, etwa nach einem Tempo Wechsel: er ändert, was unter einem Clip liegt.
    pub fn clear(&mut self) {
        self.retain_clips(|_| false);
    }

    /// Zahl der gespeicherten Puffer.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Geschätzte Bytes aller gespeicherten Puffer.
    pub fn bytes(&self) -> usize {
        self.entries.bytes()
    }

    /// Ob der Cache leer ist.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::ClipContent;
    use std::cell::Cell;
    use std::rc::Rc;

    fn clip(id: u32, length: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick::ZERO,
            length: Tick(length),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    fn peaks(id: u32, columns: usize) -> Vec<f32> {
        let mut out = Vec::new();
        PlaceholderPeaks.peaks(&clip(id, 38_400), columns, &mut out);
        out
    }

    #[test]
    fn placeholder_is_deterministic() {
        assert_eq!(peaks(7, 300), peaks(7, 300));
    }

    #[test]
    fn placeholder_differs_between_clips() {
        assert_ne!(peaks(1, 300), peaks(2, 300));
    }

    #[test]
    fn placeholder_has_the_requested_length_and_clears_the_buffer() {
        let mut out = vec![9.0; 5];
        PlaceholderPeaks.peaks(&clip(3, 3840), 40, &mut out);
        assert_eq!(out.len(), 40);
        PlaceholderPeaks.peaks(&clip(3, 3840), 0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn placeholder_stays_within_zero_and_one() {
        for id in [0, 1, 2, 17, 255, 65_535, u32::MAX] {
            for columns in [1, 2, 31, 500, MAX_COLUMNS] {
                for p in peaks(id, columns) {
                    assert!((0.0..=1.0).contains(&p), "id {id} columns {columns}: {p}");
                }
            }
        }
    }

    #[test]
    fn placeholder_looks_like_a_waveform_not_a_constant() {
        for id in 0..20 {
            let p = peaks(id, 400);
            let (min, max) = p
                .iter()
                .fold((1.0f32, 0.0f32), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
            let mean = p.iter().sum::<f32>() / p.len() as f32;
            assert!(max - min > 0.3, "id {id}: flach, {min}..{max}");
            assert!((0.15..=0.8).contains(&mean), "id {id}: Mittel {mean}");
        }
    }

    #[test]
    fn zoom_level_grows_with_scale_in_half_octaves() {
        let l = zoom_level(0.0135);
        assert_eq!(zoom_level(0.0135 * 2.0), l + 2);
        assert!(zoom_level(0.0135 * 1.5) > l);
        assert_eq!(zoom_level(f64::NAN), zoom_level(0.0));
        assert_eq!(zoom_level(-1.0), zoom_level(0.0));
    }

    #[test]
    fn level_scale_is_at_most_half_an_octave_below_the_real_one() {
        for ppt in [0.001, 0.0135, 0.02, 0.1, 0.4] {
            let base = level_px_per_tick(zoom_level(ppt));
            assert!(base <= ppt * 1.000_001, "{ppt}: {base}");
            assert!(base * 2f64.sqrt() > ppt * 0.999_999, "{ppt}: {base}");
        }
    }

    #[test]
    fn column_count_follows_length_and_is_bounded() {
        let level = zoom_level(0.0135);
        let n = column_count(Tick(3840), level);
        let expect = (3840.0 * level_px_per_tick(level) / f64::from(COLUMN_PX)).ceil() as usize;
        assert_eq!(n, expect);
        assert!(n >= 1);
        assert_eq!(column_count(Tick::ZERO, level), 0);
        assert_eq!(column_count(Tick(1), level), 1);
        assert_eq!(column_count(Tick(u64::MAX), level), MAX_COLUMNS);
    }

    /// Zählt, wie oft gerechnet wurde.
    struct Counting(Rc<Cell<usize>>);

    impl PeakSource for Counting {
        fn peaks(&self, _clip: &Clip, columns: usize, out: &mut Vec<f32>) {
            self.0.set(self.0.get() + 1);
            out.clear();
            out.resize(columns, 0.5);
        }
    }

    fn counting_cache() -> (PeakCache, Rc<Cell<usize>>) {
        let calls = Rc::new(Cell::new(0));
        (PeakCache::new(Box::new(Counting(calls.clone()))), calls)
    }

    #[test]
    fn cache_computes_once_per_clip_and_level() {
        let (mut cache, calls) = counting_cache();
        let c = clip(1, 38_400);
        let n = cache.get(&c, 0.0135).len();
        assert!(n > 0);
        // Etwas anderer Maßstab, gleiche Stufe: kein neuer Puffer.
        assert_eq!(cache.get(&c, 0.0136).len(), n);
        assert_eq!(calls.get(), 1);
        cache.get(&clip(2, 38_400), 0.0135);
        assert_eq!(calls.get(), 2);
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn a_level_change_keeps_the_old_buffers() {
        let (mut cache, calls) = counting_cache();
        let c = clip(1, 38_400);
        cache.get(&c, 0.0135);
        cache.get(&c, 0.05);
        assert_eq!(calls.get(), 2);
        assert_eq!(cache.len(), 2);
        // Zurück auf die erste Stufe: Treffer, kein neues Rechnen.
        cache.get(&c, 0.0135);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn cache_recomputes_when_the_offset_changes() {
        let (mut cache, calls) = counting_cache();
        let mut c = clip(1, 38_400);
        cache.get(&c, 0.0135);
        c.offset = Tick(960);
        cache.get(&c, 0.0135);
        assert_eq!(calls.get(), 2);
    }

    fn one_buffer_bytes() -> usize {
        column_count(Tick(38_400), zoom_level(0.0135)) * size_of::<f32>() + ENTRY_OVERHEAD
    }

    #[test]
    fn cache_stays_within_the_byte_budget() {
        let calls = Rc::new(Cell::new(0));
        let budget = one_buffer_bytes() * 3;
        let mut cache = PeakCache::with_budget(Box::new(Counting(calls.clone())), budget);
        for id in 1..=10 {
            cache.get(&clip(id, 38_400), 0.0135);
            assert!(cache.bytes() <= budget, "{} > {budget}", cache.bytes());
        }
        assert_eq!(cache.len(), 3);
        assert_eq!(calls.get(), 10);
    }

    #[test]
    fn cache_drops_the_least_recently_used_buffer_first() {
        let calls = Rc::new(Cell::new(0));
        let budget = one_buffer_bytes() * 3;
        let mut cache = PeakCache::with_budget(Box::new(Counting(calls.clone())), budget);
        for id in 1..=3 {
            cache.get(&clip(id, 38_400), 0.0135);
        }
        // Clip 1 wird erneut gebraucht, damit ist Clip 2 der älteste.
        cache.get(&clip(1, 38_400), 0.0135);
        cache.get(&clip(4, 38_400), 0.0135);
        assert_eq!(calls.get(), 4);
        cache.get(&clip(1, 38_400), 0.0135);
        cache.get(&clip(3, 38_400), 0.0135);
        assert_eq!(calls.get(), 4, "Clip 1 und 3 sind noch da");
        cache.get(&clip(2, 38_400), 0.0135);
        assert_eq!(calls.get(), 5, "Clip 2 wurde verdrängt");
    }

    #[test]
    fn a_full_cache_does_not_recompute_everything() {
        // Früher leerte das Erreichen der Grenze den ganzen Cache.
        let (mut cache, calls) = counting_cache();
        for id in 1..=50 {
            cache.get(&clip(id, 3840), 0.0135);
        }
        assert_eq!(calls.get(), 50);
        for id in 1..=50 {
            cache.get(&clip(id, 3840), 0.0135);
        }
        assert_eq!(calls.get(), 50);
    }

    #[test]
    fn cache_recomputes_when_the_clip_length_changes() {
        let (mut cache, calls) = counting_cache();
        cache.get(&clip(1, 38_400), 0.0135);
        cache.get(&clip(1, 76_800), 0.0135);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn cache_retain_drops_removed_clips() {
        let (mut cache, _) = counting_cache();
        cache.get(&clip(1, 3840), 0.0135);
        cache.get(&clip(2, 3840), 0.0135);
        cache.retain_clips(|id| id == ClipId(2));
        assert_eq!(cache.len(), 1);
        assert!(!cache.is_empty());
    }

    #[test]
    fn empty_clip_gives_no_peaks_and_no_entry() {
        let (mut cache, calls) = counting_cache();
        assert!(cache.get(&clip(1, 0), 0.0135).is_empty());
        assert_eq!(calls.get(), 0);
        assert!(cache.is_empty());
    }

    #[test]
    fn window_of_a_fully_visible_clip_covers_the_clip() {
        let w = detail_window(100.0, 400.0, 1000.0).unwrap();
        assert_eq!((w.from, w.columns, w.x), (0.0, 200, 100.0));
        assert!((w.to - 1.0).abs() < 1e-9);
    }

    #[test]
    fn window_of_a_scrolled_clip_starts_on_the_clip_grid() {
        // Clip beginnt 101 px links der Ansicht, die Ansicht ist 300 px breit.
        let w = detail_window(-101.0, 1000.0, 300.0).unwrap();
        // Spalte 50 beginnt bei Clip Pixel 100, Bildschirm Pixel -1.
        assert_eq!(w.x, -1.0);
        assert!((w.from - 0.1).abs() < 1e-9);
        // Bis Clip Pixel 401 sind es 151 Spalten, das Raster endet bei 402.
        assert_eq!(w.columns, 151);
        assert!((w.to - 0.402).abs() < 1e-9);
    }

    #[test]
    fn window_is_none_when_nothing_is_visible_or_input_is_bad() {
        assert!(detail_window(1000.0, 50.0, 800.0).is_none());
        assert!(detail_window(-60.0, 50.0, 800.0).is_none());
        assert!(detail_window(0.0, 0.0, 800.0).is_none());
        assert!(detail_window(f32::NAN, 50.0, 800.0).is_none());
        assert!(detail_window(0.0, 50.0, 0.0).is_none());
    }

    #[test]
    fn window_columns_are_bounded() {
        let w = detail_window(0.0, 1.0e9, 1.0e9).unwrap();
        assert_eq!(w.columns, MAX_COLUMNS);
    }

    #[test]
    fn sources_have_no_detail_by_default() {
        let mut out = vec![(1.0, 1.0)];
        assert!(!PlaceholderPeaks.detail(&clip(1, 3840), 0.0, 1.0, 4, &mut out));
        assert_eq!(out, [(1.0, 1.0)]);
    }
}
