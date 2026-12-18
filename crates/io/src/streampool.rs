//! Fester Pool von Lese Threads für alle Datenströme (Issue #299).
//!
//! Früher bekam jeder [`DiskStream`](crate::DiskStream) einen eigenen Thread. Bei hunderten
//! gestreamten Bereichen und mehreren lebenden Plänen waren das hunderte Threads, die im Leerlauf
//! alle 5 ms aufwachten. Jetzt teilen sich wenige Threads alle Aufträge ([`Job`]).
//!
//! Jeder Pool Thread geht die Liste der Aufträge reihum durch und ruft [`Job::step`], je Auftrag
//! höchstens ein Block pro Runde. Ein Auftrag, der gerade von einem anderen Thread bedient wird
//! (Sperre belegt), wird übersprungen: eine langsame Suche in einer Datei hält so nur sich selbst
//! auf. Gab eine Runde keine Arbeit, wartet der Thread und verlängert die Wartezeit schrittweise
//! von [`TICK_MIN`] bis [`TICK_MAX`]; ohne Aufträge schläft er, bis ihn jemand weckt.
//!
//! Der Audio Thread weckt nie (kein Syscall): Suchen und Verbrauch bemerken die Threads spätestens
//! nach [`TICK_MAX`]. Die Steuerseite weckt über [`Pool::wake`].
//!
//! Ein Auftrag endet, wenn `step` [`Step::Done`] meldet. Das Verwerfen eines Stroms setzt nur ein
//! Flag, der Pool räumt den Auftrag beim nächsten Durchgang ab (Datei schließen, Ring freigeben).
//! Niemand wartet darauf.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, TryLockError};
use std::thread::{self, Thread};
use std::time::Duration;

/// Wartezeit nach einer Runde mit Arbeit, und Untergrenze der Wartezeit.
pub(crate) const TICK_MIN: Duration = Duration::from_millis(5);
/// Obergrenze der Wartezeit, wenn lange nichts zu tun war. Der Vorrat eines Rings (Sekunden)
/// reicht für ein Vielfaches davon.
pub(crate) const TICK_MAX: Duration = Duration::from_millis(20);
/// Zahl der Lese Threads des globalen Pools.
pub(crate) const THREADS: usize = 3;

/// Ergebnis eines Arbeitsschritts.
pub(crate) enum Step {
    /// Nichts zu tun.
    Idle,
    /// Ein Block wurde gelesen oder eine Suche ausgeführt.
    Worked,
    /// Fertig: der Auftrag wird entfernt und freigegeben.
    Done,
}

/// Ein Auftrag des Pools. Läuft nie auf zwei Threads gleichzeitig.
pub(crate) trait Job: Send {
    fn step(&mut self) -> Step;
}

struct Task {
    job: Mutex<Option<Box<dyn Job>>>,
    dead: AtomicBool,
}

struct Shared {
    tasks: Mutex<Vec<Arc<Task>>>,
    /// Zählt jede Änderung der Liste, damit die Threads ihre Kopie erneuern.
    version: AtomicU64,
    threads: OnceLock<Vec<Thread>>,
}

/// Der Pool: ein Satz Lese Threads, die ihr Leben lang laufen.
pub(crate) struct Pool {
    shared: Arc<Shared>,
}

impl Pool {
    /// Startet `threads` Lese Threads (mindestens einen). `None`, wenn keiner startet.
    pub(crate) fn new(threads: usize) -> Option<Self> {
        let shared = Arc::new(Shared {
            tasks: Mutex::new(Vec::new()),
            version: AtomicU64::new(0),
            threads: OnceLock::new(),
        });
        let mut handles = Vec::new();
        for index in 0..threads.max(1) {
            let shared = Arc::clone(&shared);
            let spawned = thread::Builder::new()
                .name(format!("arpeo-diskstream-{index}"))
                .spawn(move || run(&shared));
            if let Ok(handle) = spawned {
                handles.push(handle.thread().clone());
            }
        }
        if handles.is_empty() {
            return None;
        }
        let _ = shared.threads.set(handles);
        Some(Self { shared })
    }

    /// Der Pool des Prozesses. `None`, wenn kein Thread startet.
    pub(crate) fn global() -> Option<&'static Self> {
        static POOL: OnceLock<Option<Pool>> = OnceLock::new();
        POOL.get_or_init(|| Self::new(THREADS)).as_ref()
    }

    /// Nimmt einen Auftrag auf und weckt die Threads.
    pub(crate) fn add(&self, job: Box<dyn Job>) {
        let task = Arc::new(Task {
            job: Mutex::new(Some(job)),
            dead: AtomicBool::new(false),
        });
        let mut tasks = lock(&self.shared.tasks);
        tasks.push(task);
        self.shared.version.fetch_add(1, Ordering::Release);
        drop(tasks);
        self.wake();
    }

    /// Weckt alle Threads (Steuerseite, nie im Audio Thread).
    pub(crate) fn wake(&self) {
        for t in self.shared.threads.get().into_iter().flatten() {
            t.unpark();
        }
    }

    /// Zahl der Aufträge in der Liste (für Tests).
    #[cfg(test)]
    pub(crate) fn tasks(&self) -> usize {
        lock(&self.shared.tasks).len()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Gibt den Auftrag frei. Panict sein Drop, wird das verschluckt: der Pool Thread lebt weiter.
fn discard(job: &mut Option<Box<dyn Job>>) {
    if let Some(job) = job.take() {
        let _ = catch_unwind(AssertUnwindSafe(move || drop(job)));
    }
}

fn run(shared: &Shared) {
    let mut local: Vec<Arc<Task>> = Vec::new();
    let mut seen = u64::MAX;
    let mut tick = TICK_MIN;
    let mut first = 0usize;
    loop {
        // Die Version innerhalb der Sperre lesen: jede Änderung zählt unter ihr hoch.
        if shared.version.load(Ordering::Acquire) != seen {
            let tasks = lock(&shared.tasks);
            seen = shared.version.load(Ordering::Acquire);
            local.clone_from(&tasks);
        }
        let mut worked = false;
        let mut finished = false;
        let n = local.len();
        for i in 0..n {
            let Some(task) = local.get((first + i) % n) else {
                continue;
            };
            if task.dead.load(Ordering::Acquire) {
                continue;
            }
            // Belegt heißt: ein anderer Thread bedient den Auftrag gerade.
            let mut guard = match task.job.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::WouldBlock) => continue,
                // Vergiftet kann nur ein Auftrag sein, dessen Drop gepanict hat: abräumen.
                Err(TryLockError::Poisoned(p)) => {
                    let mut guard = p.into_inner();
                    discard(&mut guard);
                    task.dead.store(true, Ordering::Release);
                    finished = true;
                    continue;
                }
            };
            let Some(job) = guard.as_mut() else {
                continue;
            };
            // Ein Panic im Auftrag (Dekoder oder Resampler an einer kaputten Datei) darf den
            // Pool Thread nicht beenden: der Strom endet (Stille), die anderen lesen weiter.
            match catch_unwind(AssertUnwindSafe(|| job.step())) {
                Ok(Step::Idle) => {}
                Ok(Step::Worked) => worked = true,
                Ok(Step::Done) | Err(_) => {
                    // Freigeben hier im Pool Thread, nie im Thread des Aufrufers.
                    discard(&mut guard);
                    task.dead.store(true, Ordering::Release);
                    finished = true;
                }
            }
        }
        if finished {
            let mut tasks = lock(&shared.tasks);
            tasks.retain(|t| !t.dead.load(Ordering::Acquire));
            shared.version.fetch_add(1, Ordering::Release);
        }
        first = first.wrapping_add(1);
        if worked {
            tick = TICK_MIN;
        } else if local.is_empty() && !finished {
            thread::park();
        } else {
            thread::park_timeout(tick);
            tick = (tick * 2).min(TICK_MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    struct Counter {
        steps: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
        dropped: Arc<AtomicBool>,
    }

    impl Job for Counter {
        fn step(&mut self) -> Step {
            if self.stop.load(Ordering::Acquire) {
                return Step::Done;
            }
            self.steps.fetch_add(1, Ordering::Relaxed);
            Step::Idle
        }
    }

    impl Drop for Counter {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::Release);
        }
    }

    fn wait(cond: impl Fn() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(1));
        }
        cond()
    }

    #[test]
    fn jobs_are_served_and_finished_jobs_are_freed_on_a_pool_thread() {
        let pool = Pool::new(2).unwrap();
        let steps = Arc::new(AtomicUsize::new(0));
        let mut stops = Vec::new();
        let mut dropped = Vec::new();
        for _ in 0..50 {
            let (stop, gone) = (
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicBool::new(false)),
            );
            pool.add(Box::new(Counter {
                steps: Arc::clone(&steps),
                stop: Arc::clone(&stop),
                dropped: Arc::clone(&gone),
            }));
            stops.push(stop);
            dropped.push(gone);
        }
        assert!(
            wait(|| steps.load(Ordering::Relaxed) >= 100),
            "jeder Auftrag kommt dran"
        );
        assert_eq!(pool.tasks(), 50);
        for s in &stops {
            s.store(true, Ordering::Release);
        }
        assert!(wait(|| dropped.iter().all(|d| d.load(Ordering::Acquire))));
        assert!(
            wait(|| pool.tasks() == 0),
            "Liste leer, {} übrig",
            pool.tasks()
        );
    }

    struct Panicker {
        on: &'static str,
        fired: Arc<AtomicBool>,
    }

    impl Job for Panicker {
        fn step(&mut self) -> Step {
            self.fired.store(true, Ordering::Release);
            panic!("{}", self.on);
        }
    }

    #[test]
    fn a_panicking_job_ends_alone_and_the_pool_keeps_serving() {
        // Mehr kaputte Aufträge als Threads: früher wären alle Threads tot gewesen.
        let pool = Pool::new(2).unwrap();
        let fired: Vec<_> = (0..6).map(|_| Arc::new(AtomicBool::new(false))).collect();
        for f in &fired {
            pool.add(Box::new(Panicker {
                on: "kaputte Datei (Test)",
                fired: Arc::clone(f),
            }));
        }
        assert!(wait(|| fired.iter().all(|f| f.load(Ordering::Acquire))));
        assert!(
            wait(|| pool.tasks() == 0),
            "{} Aufträge übrig",
            pool.tasks()
        );
        let steps = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        pool.add(Box::new(Counter {
            steps: Arc::clone(&steps),
            stop: Arc::clone(&stop),
            dropped: Arc::new(AtomicBool::new(false)),
        }));
        assert!(
            wait(|| steps.load(Ordering::Relaxed) >= 3),
            "Pool liest weiter"
        );
        stop.store(true, Ordering::Release);
        assert!(wait(|| pool.tasks() == 0));
    }
}
