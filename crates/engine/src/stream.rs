//! Gestreamte Quellen im Plan (ADR 0026, Nachtrag "Einbindung in den Plan").

use std::any::Any;
use std::sync::Mutex;

use crate::notes::NOTE_BLOCK;
use crate::plan::FrameSource;

/// Vorsprung einer Suche in Frames (rund 100 ms bei 48 kHz): die Quittung dauert, bis dahin
/// laeuft die Zeit weiter.
const SEEK_MARGIN: u64 = 4_800;
/// So weit darf die Quelle hinter der Zeit liegen und durch Lesen und Verwerfen aufholen.
const SKIP_MAX: u64 = 9_600;
/// Frames, die ein Block hoechstens verwirft.
const DISCARD_PER_BLOCK: u64 = 4 * NOTE_BLOCK as u64;

struct State {
    source: Box<dyn FrameSource>,
    buf: Box<[f32]>,
    left: Box<[f32]>,
    right: Box<[f32]>,
}

/// Der Strom eines Bereichs mit festen Puffern fuer einen Block.
pub(crate) struct StreamCell {
    frames: usize,
    state: Mutex<State>,
    _keep_alive: Box<dyn Any + Send + Sync>,
}

/// Die Frames, die ein Block aus dem Strom geholt hat.
pub(crate) struct StreamBlock<'a> {
    state: std::sync::MutexGuard<'a, State>,
    frames: usize,
}

impl StreamBlock<'_> {
    pub(crate) fn left(&self) -> &[f32] {
        self.state.left.get(..self.frames).unwrap_or_default()
    }

    pub(crate) fn right(&self) -> &[f32] {
        self.state.right.get(..self.frames).unwrap_or_default()
    }
}

impl StreamCell {
    pub(crate) fn new(
        frames: usize,
        source: Box<dyn FrameSource>,
        keep_alive: Box<dyn Any + Send + Sync>,
    ) -> Self {
        Self {
            frames,
            state: Mutex::new(State {
                source,
                buf: vec![0.0; 2 * NOTE_BLOCK].into_boxed_slice(),
                left: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
                right: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
            }),
            _keep_alive: keep_alive,
        }
    }

    pub(crate) fn frames(&self) -> usize {
        self.frames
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
    pub(crate) fn fetch(&self, src: u64, count: usize, may_seek: bool) -> Option<StreamBlock<'_>> {
        // `try_lock`: nur der Audio Thread greift zu, es gibt keine Konkurrenz und nichts, worauf
        // man warten koennte. Ein Fehlschlag (vergiftet) ergibt Stille.
        let mut guard = self.state.try_lock().ok()?;
        let st = &mut *guard;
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
        Some(StreamBlock {
            state: guard,
            frames: got,
        })
    }
}
