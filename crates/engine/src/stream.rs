//! Gestreamte Quellen im Plan (ADR 0026, Nachtrag "Einbindung in den Plan").

use std::any::Any;

use crate::notes::NOTE_BLOCK;
use crate::plan::{ClipAudio, FrameSource};

/// Vorsprung einer Suche in Frames (rund 100 ms bei 48 kHz): die Quittung dauert, bis dahin
/// laeuft die Zeit weiter.
const SEEK_MARGIN: u64 = 4_800;
/// So weit darf die Quelle hinter der Zeit liegen und durch Lesen und Verwerfen aufholen.
const SKIP_MAX: u64 = 9_600;
/// Frames, die ein Block hoechstens verwirft.
const DISCARD_PER_BLOCK: u64 = 4 * NOTE_BLOCK as u64;

/// Identifiziert einen Strom fuer die Uebergabe an einen neuen Plan: dieselbe Datei und derselbe
/// Offset der Quelle. Die app waehlt `file` (etwa ein Hash des Pfads).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamKey {
    pub file: u64,
    pub offset: u64,
}

struct Inner {
    source: Box<dyn FrameSource>,
    /// Haelt den Lese Thread am Leben, nie gelesen.
    #[allow(dead_code)]
    keep_alive: Box<dyn Any + Send>,
    buf: Box<[f32]>,
    left: Box<[f32]>,
    right: Box<[f32]>,
}

/// Der Strom eines Bereichs mit festen Puffern fuer einen Block. Gehoert dem Plan
/// (`Plan::streams`), der Audio Thread hat ihn mit dem Plan veraenderlich, ohne Sperre. Der
/// Bereich findet ihn ueber `ClipAudio::stream_id`.
pub struct StreamCell {
    id: u64,
    key: StreamKey,
    inner: Box<Inner>,
    /// Kopf der Quelle im Speicher (ADR 0031). Bleibt bei der Zelle, wandert also beim Plan
    /// Tausch nicht mit dem Strom (er gehoert zur Schleife des jeweiligen Plans).
    #[allow(dead_code)]
    head: Option<Head>,
}

/// Vorgeladene Frames der Quelle ab `start` (Frame der Quelle), getrennte Kanaele.
#[allow(dead_code)]
struct Head {
    start: u64,
    left: Box<[f32]>,
    right: Box<[f32]>,
}

impl std::fmt::Debug for StreamCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamCell")
            .field("id", &self.id)
            .field("key", &self.key)
            .finish()
    }
}

impl StreamCell {
    /// Strom fuer den gestreamten Bereich mit `audio` (siehe [`ClipAudio::streamed`]). `None`,
    /// wenn `audio` nicht gestreamt wird. `keep_alive` lebt so lang wie der Strom und wird mit
    /// dem Plan auf der Steuerseite freigegeben (etwa der Lese Thread).
    pub fn new(
        audio: &ClipAudio,
        key: StreamKey,
        source: Box<dyn FrameSource>,
        keep_alive: Box<dyn Any + Send>,
    ) -> Option<Self> {
        Some(Self {
            id: audio.stream_id()?,
            key,
            head: None,
            inner: Box::new(Inner {
                source,
                keep_alive,
                buf: vec![0.0; 2 * NOTE_BLOCK].into_boxed_slice(),
                left: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
                right: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
            }),
        })
    }

    /// Legt den Kopf der Quelle ab: die Frames `[start, start + left.len())` der Quelle, vorab
    /// dekodiert (Steuerseite, vor dem Senden des Plans). Der Audio Thread spielt sie ohne Lesen
    /// des Stroms, solange dieser nicht auf der Position steht (ADR 0031). Der kuerzere Kanal
    /// bestimmt die Laenge.
    pub fn set_head(&mut self, start: u64, mut left: Vec<f32>, mut right: Vec<f32>) {
        let len = left.len().min(right.len());
        left.truncate(len);
        right.truncate(len);
        self.head = (len > 0).then(|| Head {
            start,
            left: left.into_boxed_slice(),
            right: right.into_boxed_slice(),
        });
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// Uebernimmt Strom, Puffer und Lese Thread von `other` und gibt ihr die eigenen. Reine
    /// Zeigertausche, ohne Allokation. Kennung und Schluessel bleiben bei der Zelle, denn der
    /// Bereich findet seine Zelle ueber die Kennung.
    pub(crate) fn swap_inner(&mut self, other: &mut Self) {
        std::mem::swap(&mut self.inner, &mut other.inner);
    }

    pub(crate) fn key(&self) -> StreamKey {
        self.key
    }

    pub(crate) fn left(&self, frames: usize) -> &[f32] {
        self.inner.left.get(..frames).unwrap_or_default()
    }

    pub(crate) fn right(&self, frames: usize) -> &[f32] {
        self.inner.right.get(..frames).unwrap_or_default()
    }

    /// Holt hoechstens `count` Frames (`count <= NOTE_BLOCK`) ab Frame `src` der Quelle. `None`
    /// heisst Stille: eine Suche steht aus, die Quelle steht woanders, oder der Strom ist
    /// gerade in Gebrauch. Weniger Frames als `count` sind ein Unterlauf oder das Dateiende.
    ///
    /// Die Quelle laeuft nur vorwaerts. Steht sie nicht auf `src`:
    ///
    /// * knapp dahinter (hoechstens [`SKIP_MAX`]): die Frames dazwischen werden gelesen und
    ///   verworfen, je Block hoechstens [`DISCARD_PER_BLOCK`], bis sie aufgeholt hat;
    /// * knapp davor (hoechstens [`SEEK_MARGIN`]): Stille, bis die Zeit aufgeholt hat;
    /// * sonst, mit `may_seek`, eine Suche auf `src + SEEK_MARGIN`. Der Vorsprung deckt die
    ///   Zeit bis zur Quittung ab, so liegt die Quelle bei ihr voraus statt dahinter.
    ///
    /// Ohne `may_seek` (Schweif einer Ueberblendung, oder der neue Strom waehrend sie laeuft)
    /// wird nie gesucht, so verliert der auslaufende Strom seine Quelle nicht mitten im Fade.
    pub(crate) fn fetch(&mut self, src: u64, count: usize, may_seek: bool) -> Option<usize> {
        let st = &mut *self.inner;
        let count = count.min(NOTE_BLOCK);
        if !st.source.ready() {
            return None;
        }
        let pos = st.source.position();
        if pos < src && src - pos <= SKIP_MAX {
            let mut gap = src - pos;
            let mut budget = DISCARD_PER_BLOCK;
            while gap > 0 && budget > 0 {
                let c = gap.min(NOTE_BLOCK as u64).min(budget) as usize;
                let got = st.source.read(st.buf.get_mut(..2 * c)?);
                if got == 0 {
                    break;
                }
                gap -= got as u64;
                budget -= got as u64;
            }
            if gap > 0 {
                return None;
            }
        } else if pos != src && !(pos > src && pos - src <= SEEK_MARGIN) {
            if may_seek {
                st.source.seek(src.saturating_add(SEEK_MARGIN));
            }
            return None;
        } else if pos != src {
            return None;
        }
        let got = st.source.read(st.buf.get_mut(..2 * count)?).min(count);
        for (i, f) in st.buf.as_chunks::<2>().0.iter().take(got).enumerate() {
            if let (Some(l), Some(r), [a, b]) = (st.left.get_mut(i), st.right.get_mut(i), f) {
                *l = *a;
                *r = *b;
            }
        }
        Some(got)
    }
}
