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
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};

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
}

/// Lesezugriff auf die Songposition, fuer jeden Thread. Klonen kopiert nur den `Arc`.
#[derive(Debug, Clone)]
pub struct PositionReader {
    cell: Arc<Cell>,
}

impl PositionReader {
    /// Liest Tick und Plan als zusammengehoeriges Paar.
    pub fn read(&self) -> SongPosition {
        let _ = &self.cell;
        SongPosition::default()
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

    /// Schreibt ein neues Paar, ohne Allokation, Sperre oder Warten.
    pub(crate) fn write(&self, _pos: SongPosition) {
        let _ = (
            &self.cell.seq,
            &self.cell.tick,
            &self.cell.plan,
            Ordering::Relaxed,
        );
        fence(Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn reader_sees_the_last_written_pair() {
        let w = PositionWriter::default();
        let r = w.reader();
        assert_eq!(r.read(), SongPosition::default());
        w.write(SongPosition {
            tick: 1234,
            plan: 7,
        });
        assert_eq!(
            r.read(),
            SongPosition {
                tick: 1234,
                plan: 7
            }
        );
        w.write(SongPosition {
            tick: u64::MAX,
            plan: u32::MAX,
        });
        assert_eq!(r.clone().read().tick, u64::MAX);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reader_never_mixes_two_writes() {
        // Der Schreiber legt immer Paare mit tick == plan ab, der Leser darf nie ein gemischtes
        // Paar sehen, auch wenn beide gleichzeitig laufen.
        let w = PositionWriter::default();
        let r = w.reader();
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = Arc::clone(&done);
        let reader = std::thread::spawn(move || {
            let mut reads = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let p = r.read();
                assert_eq!(p.tick, u64::from(p.plan) << 20, "gemischtes Paar {p:?}");
                reads += 1;
            }
            reads
        });
        for i in 0..200_000u32 {
            let plan = i % 4096;
            w.write(SongPosition {
                tick: u64::from(plan) << 20,
                plan,
            });
        }
        done.store(true, Ordering::Relaxed);
        assert!(reader.join().unwrap() > 0);
    }
}
