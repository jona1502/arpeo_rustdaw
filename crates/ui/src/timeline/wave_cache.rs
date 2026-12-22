//! Fertige Wellenform Formen der Zeitleiste, damit ein unverändertes Bild sie nicht neu baut.
//!
//! Beim Abspielen zeichnet die Zeitleiste jedes Bild neu, die Wellenformen der Clips ändern sich
//! dabei nicht. Eine [`WaveShape`] ist das fertige Polygon samt den Clip Markern eines Clips. Sie
//! steht im [`WaveCache`] unter einem [`WaveKey`], der alles enthält, was die Form bestimmt:
//! Clip, Ausschnitt, Zoomstufe, Lage in Pixeln, Höhe und Gain. Ändert sich eines davon, gibt es
//! einen neuen Schlüssel und die Form wird neu gebaut. Der Pfad liegt in Fensterkoordinaten
//! (gpui kann einen gebauten Pfad nicht verschieben), deshalb gehört auch der Ursprung der
//! Zeichenfläche zum Schlüssel. Beim Scrollen wandert die Form, trifft also nicht, und läuft
//! wie vor dem Cache. Der Speicher ist wie bei den Spitzenwerten in Bytes begrenzt.

use std::rc::Rc;

use gpui::{Bounds, Path, Pixels};
use rustdaw_model::{AssetId, Clip, ClipContent, ClipId};

use super::geometry::Rect;
use super::lru::ByteLru;

/// Byte Budget für alle Formen. Sichtbar sind je Zeile höchstens so viele Spalten wie die Ansicht
/// breit ist, 16 MiB reichen damit für mehrere Dutzend volle Zeilen. Wäre das Budget kleiner als
/// die Formen eines Bildes, würde die LRU Reihenfolge beim Durchlaufen nie treffen.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Geschätzte Bytes je Polygonpunkt: gpui zerlegt den Pfad in Kurven zu je 40 Byte, ein Punkt
/// ergibt gut eine davon, dazu die Punkte im Aufbau.
const BYTES_PER_POINT: usize = 64;
/// Geschätzte Bytes je Clip Marker (ein `Bounds<Pixels>`).
const BYTES_PER_MARK: usize = 16;
/// Zusatz je Form für Verwaltung und Schlüssel.
const SHAPE_OVERHEAD: usize = 160;

/// Alles, was eine Form bestimmt. Zahlen mit Nachkommastellen stehen als Bits, so gilt "gleich"
/// genau dann, wenn die Rechnung dieselben Zahlen bekam.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WaveKey {
    clip: ClipId,
    asset: Option<AssetId>,
    offset: u64,
    length: u64,
    /// Grobe Zoomstufe, bestimmt die Spaltenzahl der Spitzenwerte.
    level: i32,
    /// Lage und Größe des Clips in der Ansicht: x, y, Breite, Höhe.
    rect: [u32; 4],
    /// Ursprung der Zeichenfläche im Fenster.
    origin: [u32; 2],
    /// Breite der Ansicht, bestimmt den sichtbaren Ausschnitt.
    view_w: u32,
    /// Linearer Clip Gain.
    gain: u32,
}

impl WaveKey {
    /// Schlüssel für `clip`, gezeichnet in `rect` einer Fläche mit Ursprung `origin`.
    pub fn new(
        clip: &Clip,
        rect: Rect,
        origin: (f32, f32),
        view_w: f32,
        level: i32,
        linear_gain: f32,
    ) -> Self {
        Self {
            clip: clip.id,
            asset: match clip.content {
                ClipContent::Audio { asset, .. } => Some(asset),
                ClipContent::Midi { .. } => None,
            },
            offset: clip.offset.0,
            length: clip.length.0,
            level,
            rect: [rect.x, rect.y, rect.w, rect.h].map(f32::to_bits),
            origin: [origin.0, origin.1].map(f32::to_bits),
            view_w: view_w.to_bits(),
            gain: linear_gain.to_bits(),
        }
    }

    fn clip(&self) -> ClipId {
        self.clip
    }
}

/// Eine fertig gebaute Wellenform: das Polygon und die Marker für übersteuerte Spalten.
pub struct WaveShape {
    /// Das Polygon, `None` wenn nichts zu zeichnen ist.
    pub path: Option<Path>,
    /// Streifen am oberen und unteren Rand, wo die Spitze über Vollaussteuerung läge.
    pub marks: Vec<Bounds<Pixels>>,
    bytes: usize,
}

impl WaveShape {
    /// Form aus Pfad und Markern. `points` ist die Zahl der Polygonpunkte, daraus folgt die
    /// geschätzte Größe.
    pub fn new(path: Option<Path>, marks: Vec<Bounds<Pixels>>, points: usize) -> Self {
        let bytes = SHAPE_OVERHEAD + points * BYTES_PER_POINT + marks.len() * BYTES_PER_MARK;
        Self { path, marks, bytes }
    }

    /// Geschätzte Größe in Bytes.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

/// Formen aller sichtbaren Clips, mit Byte Budget und LRU Verdrängung.
pub struct WaveCache {
    shapes: ByteLru<WaveKey, Rc<WaveShape>>,
}

impl Default for WaveCache {
    fn default() -> Self {
        Self::new(MAX_BYTES)
    }
}

impl WaveCache {
    /// Leerer Cache mit dem Byte Budget `budget`.
    pub fn new(budget: usize) -> Self {
        Self {
            shapes: ByteLru::new(budget),
        }
    }

    /// Die Form zum Schlüssel, falls schon gebaut. Ein Treffer macht sie zur jüngsten.
    pub fn get(&mut self, key: &WaveKey) -> Option<Rc<WaveShape>> {
        self.shapes.get(key).cloned()
    }

    /// Merkt eine frisch gebaute Form.
    pub fn insert(&mut self, key: WaveKey, shape: Rc<WaveShape>) {
        let bytes = shape.bytes();
        self.shapes.insert(key, shape, bytes);
    }

    /// Wirft die Formen von Clips weg, die `keep` ablehnt.
    pub fn retain_clips(&mut self, keep: impl Fn(ClipId) -> bool) {
        self.shapes.retain(|key| keep(key.clip()));
    }

    /// Zahl der Formen.
    pub fn len(&self) -> usize {
        self.shapes.len()
    }

    /// Ob der Cache leer ist.
    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }

    /// Geschätzte Bytes aller Formen.
    pub fn bytes(&self) -> usize {
        self.shapes.bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{PathBuilder, point, px};
    use rustdaw_model::Tick;

    fn clip(id: u32) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick::ZERO,
            length: Tick(38_400),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(1),
                gain_db: 0.0,
                fades: Default::default(),
            },
        }
    }

    const RECT: Rect = Rect {
        x: 10.0,
        y: 20.0,
        w: 300.0,
        h: 60.0,
    };

    fn key(c: &Clip) -> WaveKey {
        WaveKey::new(c, RECT, (5.0, 6.0), 1000.0, -5, 1.0)
    }

    fn shape(points: usize) -> Rc<WaveShape> {
        let mut b = PathBuilder::fill();
        b.move_to(point(px(0.0), px(0.0)));
        for i in 1..points {
            b.line_to(point(px(i as f32), px((i % 3) as f32)));
        }
        b.close();
        Rc::new(WaveShape::new(b.build().ok(), Vec::new(), points))
    }

    #[test]
    fn same_inputs_give_the_same_key() {
        let c = clip(1);
        assert_eq!(key(&c), key(&c.clone()));
    }

    #[test]
    fn every_input_changes_the_key() {
        let c = clip(1);
        let base = key(&c);
        let mut other = clip(2);
        assert_ne!(base, key(&other));
        other = c.clone();
        other.offset = Tick(960);
        assert_ne!(base, key(&other), "Offset");
        other = c.clone();
        other.length = Tick(1);
        assert_ne!(base, key(&other), "Länge");
        other = c.clone();
        other.content = ClipContent::Audio {
            warp: None,
            asset: AssetId(2),
            gain_db: 0.0,
            fades: Default::default(),
        };
        assert_ne!(base, key(&other), "Datei");
        let moved = |rect| WaveKey::new(&c, rect, (5.0, 6.0), 1000.0, -5, 1.0);
        for rect in [
            Rect { x: 11.0, ..RECT },
            Rect { y: 21.0, ..RECT },
            Rect { w: 301.0, ..RECT },
            Rect { h: 61.0, ..RECT },
        ] {
            assert_ne!(base, moved(rect), "{rect:?}");
        }
        assert_ne!(base, WaveKey::new(&c, RECT, (6.0, 6.0), 1000.0, -5, 1.0));
        assert_ne!(base, WaveKey::new(&c, RECT, (5.0, 7.0), 1000.0, -5, 1.0));
        assert_ne!(base, WaveKey::new(&c, RECT, (5.0, 6.0), 999.0, -5, 1.0));
        assert_ne!(base, WaveKey::new(&c, RECT, (5.0, 6.0), 1000.0, -4, 1.0));
        assert_ne!(base, WaveKey::new(&c, RECT, (5.0, 6.0), 1000.0, -5, 2.0));
    }

    #[test]
    fn a_stored_shape_is_found_and_a_changed_key_misses() {
        let mut cache = WaveCache::default();
        let c = clip(1);
        assert!(cache.get(&key(&c)).is_none());
        let built = shape(100);
        cache.insert(key(&c), built.clone());
        let hit = cache.get(&key(&c)).expect("Treffer");
        assert!(Rc::ptr_eq(&hit, &built), "dieselbe Form, nicht neu gebaut");
        let mut longer = c.clone();
        longer.length = Tick(76_800);
        assert!(
            cache.get(&key(&longer)).is_none(),
            "Clip länger: Fehlschlag"
        );
    }

    #[test]
    fn the_byte_budget_drops_the_least_recently_used_shape() {
        let one = shape(100).bytes();
        let mut cache = WaveCache::new(one * 3);
        for id in 1..=3 {
            cache.insert(key(&clip(id)), shape(100));
        }
        // Clip 1 wird benutzt, damit ist Clip 2 der älteste.
        assert!(cache.get(&key(&clip(1))).is_some());
        cache.insert(key(&clip(4)), shape(100));
        assert!(cache.bytes() <= one * 3);
        assert!(cache.get(&key(&clip(2))).is_none());
        assert!(cache.get(&key(&clip(1))).is_some());
        assert!(cache.get(&key(&clip(3))).is_some());
        assert!(cache.get(&key(&clip(4))).is_some());
    }

    #[test]
    fn bigger_shapes_count_more_bytes() {
        assert!(shape(1000).bytes() > shape(10).bytes());
        let marks = vec![Bounds::default(); 4];
        assert!(
            WaveShape::new(None, marks, 0).bytes() > WaveShape::new(None, Vec::new(), 0).bytes()
        );
    }

    #[test]
    fn retain_clips_drops_shapes_of_removed_clips() {
        let mut cache = WaveCache::default();
        for id in 1..=3 {
            cache.insert(key(&clip(id)), shape(10));
        }
        cache.retain_clips(|id| id == ClipId(2));
        assert_eq!(cache.len(), 1);
        assert!(!cache.is_empty());
        assert!(cache.get(&key(&clip(2))).is_some());
    }

    /// Messung ohne Fenster: Aufbau eines Polygons mit 2000 Spalten gegen einen Treffer im
    /// Cache. Nur mit `cargo test --release -- --ignored --nocapture wave_cache`.
    #[test]
    #[ignore = "Messung"]
    fn timing_build_versus_hit() {
        use std::time::Instant;
        const CLIPS: usize = 200;
        const COLUMNS: usize = 200;
        const FRAMES: usize = 50;
        let clips: Vec<Clip> = (0..CLIPS as u32).map(clip).collect();
        let build = |c: &Clip| -> Rc<WaveShape> {
            let ranges: Vec<(f32, f32)> = (0..COLUMNS)
                .map(|i| {
                    let v = ((i as u32 ^ c.id.0) % 17) as f32 / 17.0;
                    (-v, v)
                })
                .collect();
            let edges: Vec<(f32, f32)> = ranges
                .iter()
                .map(|&(lo, hi)| (30.0 - hi * 25.0, 30.0 - lo * 25.0))
                .collect();
            let x_of = |i: usize| 10.0 + (i as f32 + 0.5) * 2.0;
            let mut path = PathBuilder::fill();
            path.move_to(point(px(x_of(0)), px(edges[0].0)));
            for (i, e) in edges.iter().enumerate().skip(1) {
                path.line_to(point(px(x_of(i)), px(e.0)));
            }
            for (i, e) in edges.iter().enumerate().rev() {
                path.line_to(point(px(x_of(i)), px(e.1)));
            }
            path.close();
            Rc::new(WaveShape::new(path.build().ok(), Vec::new(), COLUMNS * 2))
        };
        let t = Instant::now();
        let mut sink = 0usize;
        for _ in 0..FRAMES {
            for c in &clips {
                sink += usize::from(build(c).path.is_some());
            }
        }
        let uncached = t.elapsed() / FRAMES as u32;
        let mut cache = WaveCache::default();
        let t = Instant::now();
        for _ in 0..FRAMES {
            for c in &clips {
                let k = key(c);
                let s = match cache.get(&k) {
                    Some(s) => s,
                    None => {
                        let s = build(c);
                        cache.insert(k, s.clone());
                        s
                    }
                };
                sink += usize::from(s.path.is_some());
            }
        }
        let cached = t.elapsed() / FRAMES as u32;
        println!(
            "{CLIPS} Clips, {COLUMNS} Spalten, je Bild: ohne Cache {uncached:?}, mit Cache {cached:?} (inkl. erstem Aufbau), Summe {sink}, Cache {} Formen {} Bytes",
            cache.len(),
            cache.bytes()
        );
    }
}
