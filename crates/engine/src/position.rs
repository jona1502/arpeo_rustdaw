//! Songposition fuer die Oberflaeche, lock frei ueber Atomics.
//!
//! Die Engine schreibt am Ende jedes Blocks die Position in Ticks und die Kennung des Plans,
//! zu dessen Tempo Tabelle der Tick gehoert. Beide Werte stehen in getrennten Atomics, ein
//! Sequenzzaehler (Seqlock) sorgt dafuer, dass ein Leser nie Tick und Plan aus zwei
//! verschiedenen Bloecken zusammensetzt. Der Schreiber (Audio Thread) wartet nie, nur ein Leser
//! wiederholt seinen Versuch, wenn er mitten in einen Schreibvorgang geraten ist.
//!
//! Die app liest etwa 60 mal pro Sekunde ueber einen [`PositionReader`] und schickt daraus
//! `Event::Position { tick, plan }`. Der Audio Thread selbst sendet keine Ereignisse.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence};

/// Position der Wiedergabe in Ticks, mit der Kennung des Plans.
///
/// `plan` ist 0, solange kein Plan da ist, `tick` dann ebenfalls 0. Der Tick ist der des naechsten
/// Frames, den die Engine rendert. Der Ausgang ist um `Engine::latency_samples` verspaetet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SongPosition {
    pub tick: u64,
    pub plan: u32,
}

#[derive(Debug, Default)]
struct Cell {
    /// Gerade: Ruhe, ungerade: ein Schreibvorgang laeuft.
    seq: AtomicU32,
    tick: AtomicU64,
    plan: AtomicU32,
    /// Frame im Abgriff, in dem `tick` klingt (siehe [`TapAnchor`]).
    frame: AtomicU64,
    /// Ob die Position lief, Frames des Stehens und Tick des Laufbeginns (siehe [`Motion`]).
    moving: AtomicBool,
    held: AtomicU64,
    from: AtomicU64,
    /// Siehe [`PositionReader::count_in_beat`].
    count_in: AtomicU32,
}

/// Songposition samt der Stelle im Abgriff des Masters, an der sie klingt.
///
/// `frame` zaehlt die Frames seit dem Anlegen der Engine wie [`crate::MasterTap::next_frame`],
/// die Latenz des Ausgangs ist eingerechnet (Begrenzer und Inserts, ADR 0055): in diesem Frame des
/// Abgriffs steckt der Ton von `tick`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TapAnchor {
    pub tick: u64,
    pub frame: u64,
}

/// Songposition samt der Auskunft, ob sie läuft: eine Aufnahme schreibt schon, während Vorzähler
/// oder Laden die Position noch halten (ADR 0027, Nachtrag Vorzähler). Alle Werte stammen aus
/// demselben Block.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Motion {
    /// Wie [`SongPosition::tick`].
    pub tick: u64,
    /// Wie [`TapAnchor::frame`].
    pub frame: u64,
    /// Ob die Position am Ende des Blocks lief (nicht bei Stop, Vorzähler oder ohne Plan).
    pub moving: bool,
    /// Frames seit dem Anlegen der Engine, in denen die Position stand. Die Differenz zweier
    /// Werte ist die Zeit, die dazwischen ohne Fortschritt im Song verging.
    pub held: u64,
    /// Tick, an dem der letzte Lauf begann.
    pub from: u64,
}

/// Lauf der Position, wie die Engine ihn mitschreibt (siehe [`Motion`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) moving: bool,
    pub(crate) held: u64,
    pub(crate) from: u64,
    pub(crate) count_in: u32,
}

/// Lesezugriff auf die Songposition, fuer jeden Thread. Klonen kopiert nur den `Arc`.
#[derive(Debug, Clone)]
pub struct PositionReader {
    cell: Arc<Cell>,
}

impl PositionReader {
    /// Ein einziger Leseversuch ohne Warten, für Audio Threads. `None`, wenn der Schreiber
    /// gerade mitten im Schreiben ist.
    pub fn try_read(&self) -> Option<SongPosition> {
        let c = &*self.cell;
        let before = c.seq.load(Ordering::Acquire);
        if before % 2 == 1 {
            return None;
        }
        let tick = c.tick.load(Ordering::Relaxed);
        let plan = c.plan.load(Ordering::Relaxed);
        fence(Ordering::Acquire);
        (c.seq.load(Ordering::Relaxed) == before).then_some(SongPosition { tick, plan })
    }

    /// Wie [`Self::try_read`], für [`Motion`]: ein Versuch ohne Warten.
    pub fn try_motion(&self) -> Option<Motion> {
        let c = &*self.cell;
        let before = c.seq.load(Ordering::Acquire);
        if before % 2 == 1 {
            return None;
        }
        let motion = load_motion(c);
        fence(Ordering::Acquire);
        (c.seq.load(Ordering::Relaxed) == before).then_some(motion)
    }

    /// Wie [`Self::read`], für [`Motion`].
    pub fn motion(&self) -> Motion {
        self.consistent(load_motion)
    }

    /// Liest Tick und Stelle im Abgriff als zusammengehoeriges Paar, wartet wie [`Self::read`]
    /// hoechstens einen Schreibvorgang ab.
    pub fn anchor(&self) -> TapAnchor {
        self.consistent(|c| TapAnchor {
            tick: c.tick.load(Ordering::Relaxed),
            frame: c.frame.load(Ordering::Relaxed),
        })
    }

    /// Schlaege, die der Vorzaehler noch zaehlt, der gerade laufende eingerechnet: bei drei
    /// Schlaegen 3, 2, 1. 0 ohne Vorzaehler. Stand vom Ende des letzten Blocks.
    pub fn count_in_beat(&self) -> u32 {
        self.cell.count_in.load(Ordering::Relaxed)
    }

    /// Liest Tick und Plan als zusammengehoeriges Paar.
    pub fn read(&self) -> SongPosition {
        self.consistent(|c| SongPosition {
            tick: c.tick.load(Ordering::Relaxed),
            plan: c.plan.load(Ordering::Relaxed),
        })
    }

    /// Wiederholt `load`, bis kein Schreibvorgang dazwischen lag.
    fn consistent<T>(&self, load: impl Fn(&Cell) -> T) -> T {
        let c = &*self.cell;
        loop {
            let before = c.seq.load(Ordering::Acquire);
            if before % 2 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let value = load(c);
            // Die Werte muessen gelesen sein, bevor der Zaehler erneut gelesen wird.
            fence(Ordering::Acquire);
            if c.seq.load(Ordering::Relaxed) == before {
                return value;
            }
        }
    }
}

fn load_motion(c: &Cell) -> Motion {
    Motion {
        tick: c.tick.load(Ordering::Relaxed),
        frame: c.frame.load(Ordering::Relaxed),
        moving: c.moving.load(Ordering::Relaxed),
        held: c.held.load(Ordering::Relaxed),
        from: c.from.load(Ordering::Relaxed),
    }
}

/// Schreibseite, gehoert der Engine (Audio Thread).
#[derive(Debug, Default)]
pub(crate) struct PositionWriter {
    cell: Arc<Cell>,
}

impl PositionWriter {
    /// Ein neuer Leser auf dieselbe Zelle.
    pub(crate) fn reader(&self) -> PositionReader {
        PositionReader {
            cell: Arc::clone(&self.cell),
        }
    }

    /// Eine Zelle, deren Ton erst `latency` Frames spaeter im Abgriff ankommt.
    pub(crate) fn new(latency: u64) -> Self {
        let writer = Self::default();
        writer.cell.frame.store(latency, Ordering::Relaxed);
        writer
    }

    /// Schreibt ein neues Paar, ohne Allokation, Sperre oder Warten.
    ///
    /// Es gibt genau einen Schreiber (die Engine), deshalb reicht Laden und Speichern des Zaehlers.
    pub(crate) fn write(&self, pos: SongPosition, frame: u64, run: Run) {
        let c = &*self.cell;
        let seq = c.seq.load(Ordering::Relaxed);
        c.seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        // Der ungerade Zaehler muss sichtbar sein, bevor sich die Werte aendern.
        fence(Ordering::Release);
        c.tick.store(pos.tick, Ordering::Relaxed);
        c.plan.store(pos.plan, Ordering::Relaxed);
        c.frame.store(frame, Ordering::Relaxed);
        c.moving.store(run.moving, Ordering::Relaxed);
        c.held.store(run.held, Ordering::Relaxed);
        c.from.store(run.from, Ordering::Relaxed);
        c.count_in.store(run.count_in, Ordering::Relaxed);
        c.seq.store(seq.wrapping_add(2), Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_sees_the_last_written_pair() {
        let w = PositionWriter::default();
        let r = w.reader();
        assert_eq!(r.read(), SongPosition::default());
        w.write(
            SongPosition {
                tick: 1234,
                plan: 7,
            },
            0,
            Run::default(),
        );
        assert_eq!(
            r.read(),
            SongPosition {
                tick: 1234,
                plan: 7
            }
        );
        w.write(
            SongPosition {
                tick: u64::MAX,
                plan: u32::MAX,
            },
            0,
            Run::default(),
        );
        assert_eq!(r.clone().read().tick, u64::MAX);
    }

    #[test]
    fn try_read_returns_the_pair_or_none_during_a_write_but_never_waits() {
        let w = PositionWriter::default();
        let r = w.reader();
        w.write(SongPosition { tick: 5, plan: 2 }, 0, Run::default());
        assert_eq!(r.try_read(), Some(SongPosition { tick: 5, plan: 2 }));
        // Ein halber Schreibvorgang: der Zähler ist ungerade.
        w.cell
            .seq
            .store(w.cell.seq.load(Ordering::Relaxed) + 1, Ordering::Release);
        assert_eq!(r.try_read(), None);
    }

    #[test]
    fn reader_never_mixes_two_writes() {
        // Der Schreiber legt immer Paare mit tick == plan ab, der Leser darf nie ein gemischtes
        // Paar sehen, auch wenn beide gleichzeitig laufen.
        let w = PositionWriter::default();
        let r = w.reader();
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = Arc::clone(&done);
        // Wie oft der Leser ein neues Paar gesehen hat, also neben dem Schreiber lief.
        let seen = Arc::new(AtomicU32::new(0));
        let changes = Arc::clone(&seen);
        let reader = std::thread::spawn(move || {
            let mut last = 0;
            while !stop.load(Ordering::Relaxed) {
                let p = r.read();
                assert_eq!(p.tick, u64::from(p.plan) << 20, "gemischtes Paar {p:?}");
                if p.plan != last {
                    last = p.plan;
                    changes.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        // Nicht nur eine feste Zahl von Runden: im Release sind 200_000 vorbei, bevor der Thread
        // des Lesers anläuft. Endet der Leser vorzeitig (gemischtes Paar), endet auch der
        // Schreiber.
        let mut i = 0u32;
        while !reader.is_finished() && (i < 200_000 || seen.load(Ordering::Relaxed) < 100) {
            let plan = i % 4096;
            i = i.wrapping_add(1);
            w.write(
                SongPosition {
                    tick: u64::from(plan) << 20,
                    plan,
                },
                0,
                Run::default(),
            );
        }
        done.store(true, Ordering::Relaxed);
        reader.join().unwrap();
    }
}
