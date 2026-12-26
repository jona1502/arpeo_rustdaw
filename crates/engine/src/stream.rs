//! Gestreamte Quellen im Plan (ADR 0026, Nachtrag "Einbindung in den Plan").

use std::any::Any;

use crate::engine::PLAN_FADE_FRAMES;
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
/// Offset der Quelle. Die app waehlt `file` (etwa ein Hash des Pfads). Die Ordnung (erst `file`,
/// dann `offset`) sortiert `Plan::streams`, so ordnet die Uebergabe zwei Plaene in einem Durchgang
/// ohne Grenze und ohne Speicher zu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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
    /// Ziel der zuletzt angeforderten Suche, solange sie aussteht (verhindert doppelte Suchen).
    pending: Option<u64>,
}

/// Der Strom eines Bereichs mit festen Puffern fuer einen Block. Gehoert dem Plan
/// (`Plan::streams`), der Audio Thread hat ihn mit dem Plan veraenderlich, ohne Sperre. Der
/// Bereich findet ihn ueber `ClipAudio::stream_id`.
pub struct StreamCell {
    id: u64,
    key: StreamKey,
    inner: Box<Inner>,
    /// Koepfe der Quelle im Speicher (ADR 0031): am Schleifenanfang und an der Spielposition beim
    /// Bau des Plans. Bleiben bei der Zelle, wandern also beim Plan Tausch nicht mit dem Strom
    /// (sie gehoeren zum jeweiligen Plan).
    heads: Vec<Head>,
    /// Was beim Plan Tausch schon aus dem Strom gelesen ist, siehe [`StreamCell::hand_over`].
    rest: Box<Rest>,
    /// Frame der Quelle hinter dem zuletzt gelieferten, `None` nach einem Sprung.
    next: Option<u64>,
}

/// Frames einer Ueberblendung.
const FADE: usize = PLAN_FADE_FRAMES as usize;

/// Die naechsten Frames der Quelle ab `start` fuer die Dauer einer Ueberblendung: der alte und der
/// neue Plan spielen sie beide, der Strom liefert sie aber nur einmal.
#[derive(Clone)]
struct Rest {
    start: u64,
    len: usize,
    left: [f32; FADE],
    right: [f32; FADE],
}

impl Rest {
    fn covers(&self, src: u64) -> bool {
        src >= self.start && src < self.start + self.len as u64
    }

    /// Schreibt hoechstens `out_l.len()` Frames ab `src`, liefert ihre Zahl.
    fn copy(&self, src: u64, out_l: &mut [f32], out_r: &mut [f32]) -> usize {
        let from = (src - self.start) as usize;
        let n = (self.len - from).min(out_l.len()).min(out_r.len());
        if let (Some(dl), Some(dr), Some(sl), Some(sr)) = (
            out_l.get_mut(..n),
            out_r.get_mut(..n),
            self.left.get(from..from + n),
            self.right.get(from..from + n),
        ) {
            dl.copy_from_slice(sl);
            dr.copy_from_slice(sr);
        }
        n
    }

    /// Laesst nur die Frames ab `src` stehen.
    fn drop_before(&mut self, src: u64) {
        let gone = if self.covers(src) {
            (src - self.start) as usize
        } else {
            self.len
        };
        self.left.copy_within(gone..self.len, 0);
        self.right.copy_within(gone..self.len, 0);
        self.len -= gone;
        self.start = src;
    }
}

/// Vorgeladene Frames der Quelle ab `start` (Frame der Quelle), getrennte Kanaele.
struct Head {
    start: u64,
    left: Box<[f32]>,
    right: Box<[f32]>,
}

impl Head {
    fn end(&self) -> u64 {
        self.start + self.left.len() as u64
    }

    fn covers(&self, src: u64) -> bool {
        src >= self.start && src < self.end()
    }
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
            heads: Vec::new(),
            next: None,
            rest: Box::new(Rest {
                start: 0,
                len: 0,
                left: [0.0; FADE],
                right: [0.0; FADE],
            }),
            inner: Box::new(Inner {
                source,
                keep_alive,
                buf: vec![0.0; 2 * NOTE_BLOCK].into_boxed_slice(),
                left: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
                right: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
                pending: None,
            }),
        })
    }

    /// Legt einen Kopf der Quelle ab, zusaetzlich zu den schon abgelegten: die Frames `[start, start + left.len())` der Quelle, vorab
    /// dekodiert (Steuerseite, vor dem Senden des Plans). Der Audio Thread spielt sie ohne Lesen
    /// des Stroms, solange dieser nicht auf der Position steht (ADR 0031). Der kuerzere Kanal
    /// bestimmt die Laenge.
    pub fn set_head(&mut self, start: u64, mut left: Vec<f32>, mut right: Vec<f32>) {
        let len = left.len().min(right.len());
        left.truncate(len);
        right.truncate(len);
        if len > 0 {
            self.heads.push(Head {
                start,
                left: left.into_boxed_slice(),
                right: right.into_boxed_slice(),
            });
        }
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// Uebernimmt Strom, Puffer und Lese Thread von `other` und gibt ihr die eigenen. Reine
    /// Zeigertausche, ohne Allokation. Kennung und Schluessel bleiben bei der Zelle, denn der
    /// Bereich findet seine Zelle ueber die Kennung.
    ///
    /// Laeuft die Wiedergabe (`playing`), klingt `other` in seinem alten Plan noch fuer eine
    /// Ueberblendung weiter. Die Frames dafuer liest der Strom jetzt und beide Zellen bekommen sie.
    pub(crate) fn hand_over(&mut self, other: &mut Self, playing: bool) {
        if playing {
            other.read_rest();
            self.rest.clone_from(&other.rest);
        }
        std::mem::swap(&mut self.inner, &mut other.inner);
    }

    /// Fuellt `rest` ab dem naechsten Frame auf eine Ueberblendung auf, soweit der Strom dort
    /// steht. Nur Ring und feste Puffer.
    fn read_rest(&mut self) {
        let (rest, st) = (&mut *self.rest, &mut *self.inner);
        let Some(next) = self.next else {
            rest.len = 0;
            return;
        };
        rest.drop_before(next);
        if !Self::in_sync(st, next + rest.len as u64) {
            return;
        }
        while rest.len < FADE {
            let want = (FADE - rest.len).min(NOTE_BLOCK);
            let Some(buf) = st.buf.get_mut(..2 * want) else {
                return;
            };
            let got = st.source.read(buf).min(want);
            let frames = buf.as_chunks::<2>().0.iter().take(got);
            let left = rest.left.iter_mut().zip(&mut rest.right).skip(rest.len);
            for ((l, r), f) in left.zip(frames) {
                (*l, *r) = (f[0], f[1]);
            }
            rest.len += got;
            if got == 0 {
                return;
            }
        }
    }

    pub(crate) fn key(&self) -> StreamKey {
        self.key
    }

    /// Stellt einen Strom ohne laufendes Gegenstueck im alten Plan auf den Offset seines
    /// Schluessels (wie [`StreamCell::preseek`] dorthin). Das tut `hand_over_streams` fuer jede
    /// Zelle des neuen Plans, die keinen laufenden Strom bekommt (neuer Bereich, anderer Offset,
    /// erster Plan), unabhaengig davon, wie weit der Bereich von der Position entfernt ist: der
    /// Pool oeffnet und fuellt diese Stroeme alle auf einmal. Zellen mit Gegenstueck bleiben
    /// untaetig, ihr frischer Strom wird nie gelesen. Nur Atomics, ohne Wecken, ohne Allokation.
    pub(crate) fn start(&mut self) {
        self.preseek(self.key.offset, false);
    }

    pub(crate) fn left(&self, frames: usize) -> &[f32] {
        self.inner.left.get(..frames).unwrap_or_default()
    }

    pub(crate) fn right(&self, frames: usize) -> &[f32] {
        self.inner.right.get(..frames).unwrap_or_default()
    }

    /// Stellt den Strom vorab auf Frame `src` der Quelle (ADR 0031), damit er bereit steht, wenn
    /// die Wiedergabe dort ankommt. Deckt der Kopf `src` ab, geht der Strom hinter den Kopf. Tut
    /// nichts, wenn er schon dort steht oder die Suche dorthin aussteht. Nur Atomics (Suche ohne
    /// Wecken), kein Lesen, keine Allokation.
    /// Mit `running` laeuft der Bereich gerade durch `src`: ein Strom, der schon dort oder knapp
    /// davor steht (siehe [`StreamCell::fetch`]), bleibt dort, eine neue Suche dauerte nur laenger.
    pub(crate) fn preseek(&mut self, src: u64, running: bool) {
        let target = Self::head_at(&self.heads, src).map_or(src, Head::end);
        let st = &mut *self.inner;
        let at = if st.source.ready() {
            Some(st.source.position())
        } else {
            st.pending
        };
        if at.is_some_and(|at| at == target || (running && at >= src && at - src <= SEEK_MARGIN)) {
            return;
        }
        st.source.seek(target);
        st.pending = Some(target);
        self.next = None;
    }

    /// Holt hoechstens `count` Frames (`count <= NOTE_BLOCK`) ab Frame `src` der Quelle. `None`
    /// heisst Stille: eine Suche steht aus, die Quelle steht woanders, oder der Strom ist
    /// gerade in Gebrauch. Weniger Frames als `count` sind ein Unterlauf oder das Dateiende.
    ///
    /// Steht der Strom nicht auf `src` und deckt der Kopf (siehe [`StreamCell::set_head`]) die
    /// Position ab, kommen die Frames aus dem Kopf und der Strom sucht (mit `may_seek`) hinter
    /// den Kopf. Am Ende des Kopfes geht der Rest des Blocks nahtlos an den Strom.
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
        let got = self.fetch_any(src, count.min(NOTE_BLOCK), may_seek);
        self.next = got.map(|got| src + got as u64);
        got
    }

    fn fetch_any(&mut self, src: u64, count: usize, may_seek: bool) -> Option<usize> {
        if self.rest.covers(src) && !Self::in_sync(&mut self.inner, src) {
            let st = &mut *self.inner;
            let (l, r) = (st.left.get_mut(..count)?, st.right.get_mut(..count)?);
            let done = self.rest.copy(src, l, r);
            if done == count {
                return Some(done);
            }
            let more = self.fetch_stream(src + done as u64, count - done, done, may_seek);
            return Some(done + more.unwrap_or(0));
        }
        let mut done = 0;
        if let Some(h) = Self::head_at(&self.heads, src)
            && !Self::in_sync(&mut self.inner, src)
        {
            let n = count.min((h.end() - src) as usize);
            let from = (src - h.start) as usize;
            let st = &mut *self.inner;
            if let (Some(dl), Some(dr), Some(sl), Some(sr)) = (
                st.left.get_mut(..n),
                st.right.get_mut(..n),
                h.left.get(from..from + n),
                h.right.get(from..from + n),
            ) {
                dl.copy_from_slice(sl);
                dr.copy_from_slice(sr);
                done = n;
            }
            let end = h.end();
            if may_seek
                && st.pending != Some(end)
                && !(st.source.ready() && st.source.position() == end)
            {
                st.source.seek(end);
                st.pending = Some(end);
            }
            if done == count {
                return Some(done);
            }
        }
        match self.fetch_stream(src + done as u64, count - done, done, may_seek) {
            Some(got) => Some(done + got),
            None if done > 0 => Some(done),
            None => None,
        }
    }

    /// Der Kopf, der `src` abdeckt und am weitesten reicht.
    fn head_at(heads: &[Head], src: u64) -> Option<&Head> {
        heads
            .iter()
            .filter(|h| h.covers(src))
            .max_by_key(|h| h.end())
    }

    /// Steht der Strom bereit genau auf `src`?
    fn in_sync(st: &mut Inner, src: u64) -> bool {
        st.source.ready() && st.source.position() == src
    }

    /// Liest `count` Frames ab `src` aus dem Strom nach `left` und `right` ab Index `at`.
    fn fetch_stream(&mut self, src: u64, count: usize, at: usize, may_seek: bool) -> Option<usize> {
        let st = &mut *self.inner;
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
                let target = src.saturating_add(SEEK_MARGIN);
                st.source.seek(target);
                st.pending = Some(target);
            }
            return None;
        } else if pos != src {
            return None;
        }
        let got = st.source.read(st.buf.get_mut(..2 * count)?).min(count);
        for (i, f) in st.buf.as_chunks::<2>().0.iter().take(got).enumerate() {
            if let (Some(l), Some(r), [a, b]) =
                (st.left.get_mut(at + i), st.right.get_mut(at + i), f)
            {
                *l = *a;
                *r = *b;
            }
        }
        Some(got)
    }
}
