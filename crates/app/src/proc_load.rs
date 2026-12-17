//! CPU und RAM des eigenen Prozesses aus `/proc`, für die Titelleiste.
//!
//! Die Parser sind reine Funktionen über dem Text der Dateien. [`ProcSampler`] liest sie auf
//! dem Oberflächen Thread, nie im Audio Thread, und rechnet aus zwei Messungen die CPU
//! Auslastung. Mit dem Feature `gui` setzt [`UiSystemLoad`] das Trait der Oberfläche um.

use std::time::{Duration, Instant};

/// Takte pro Sekunde, in denen `/proc/<pid>/stat` die CPU Zeit angibt. Auf Linux ist
/// `USER_HZ` seit Jahrzehnten 100 (`sysconf(_SC_CLK_TCK)`), ohne libc Abhängigkeit fest gesetzt.
const CLOCK_TICKS_PER_SEC: f64 = 100.0;

/// Seitengröße für `/proc/<pid>/statm`. Ohne rustix oder libc in der app angenommen: 4096 Byte
/// (x86_64 und die üblichen aarch64 Kernel).
const PAGE_SIZE: u64 = 4096;

/// Kürzester Abstand zweier Messungen, davor bleibt der alte Wert stehen.
const MIN_INTERVAL: Duration = Duration::from_millis(400);

/// Summe aus `utime` und `stime` in Takten, aus dem Text von `/proc/self/stat`. Der Name des
/// Prozesses steht in Klammern und kann Leerzeichen und Klammern enthalten, deshalb zählen die
/// Felder erst nach der letzten schließenden Klammer.
pub fn parse_stat_ticks(stat: &str) -> Option<u64> {
    let rest = stat.get(stat.rfind(')')? + 1..)?;
    // Nach der Klammer: state (Feld 3), ..., utime ist Feld 14, stime Feld 15.
    let mut fields = rest.split_whitespace();
    let utime: u64 = fields.nth(11)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime.saturating_add(stime))
}

/// Residenter Speicher in Byte aus dem Text von `/proc/self/statm` (zweites Feld, in Seiten).
pub fn parse_statm_bytes(statm: &str) -> Option<u64> {
    let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages.saturating_mul(PAGE_SIZE))
}

/// Anzahl der CPUs aus dem Text von `/proc/cpuinfo`, nur zur Rückfallebene.
pub fn parse_cpu_count(cpuinfo: &str) -> usize {
    cpuinfo
        .lines()
        .filter(|l| l.starts_with("processor"))
        .count()
}

/// CPU Auslastung in Prozent der ganzen Maschine aus der Differenz der CPU Takte über `wall`.
/// Alle Kerne ausgelastet ergeben 100.
pub fn cpu_percent(delta_ticks: u64, wall: Duration, cpus: usize) -> f32 {
    let wall_s = wall.as_secs_f64();
    if wall_s <= 0.0 || cpus == 0 {
        return 0.0;
    }
    let busy_s = delta_ticks as f64 / CLOCK_TICKS_PER_SEC;
    (busy_s / (wall_s * cpus as f64) * 100.0).clamp(0.0, 100.0) as f32
}

/// Byte in volle MB, gerundet.
pub fn megabytes(bytes: u64) -> u32 {
    u32::try_from((bytes + 512 * 1024) / (1024 * 1024)).unwrap_or(u32::MAX)
}

/// Messwerte des Prozesses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// CPU Auslastung in Prozent der ganzen Maschine, `None` bis zur zweiten Messung.
    pub cpu_percent: Option<f32>,
    /// Residenter Speicher in MB.
    pub ram_mb: Option<u32>,
}

/// Misst den Prozess aus zwei Messungen heraus.
pub struct ProcSampler {
    cpus: usize,
    last: Option<(Instant, u64)>,
    shown: Sample,
}

impl Default for ProcSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcSampler {
    /// Neuer Sampler. Die CPU Zahl kommt aus `available_parallelism`, sonst aus `/proc/cpuinfo`.
    pub fn new() -> Self {
        let cpus = std::thread::available_parallelism()
            .map(usize::from)
            .or_else(|_| {
                let n =
                    parse_cpu_count(&std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default());
                if n > 0 { Ok(n) } else { Err(()) }
            })
            .unwrap_or(1);
        Self {
            cpus,
            last: None,
            shown: Sample {
                cpu_percent: None,
                ram_mb: None,
            },
        }
    }

    /// Eine Messung zum Zeitpunkt `now` aus den Texten von `stat` und `statm`. Näher als
    /// [`MIN_INTERVAL`] an der letzten Messung bleibt der alte Wert stehen.
    pub fn sample_texts(&mut self, now: Instant, stat: &str, statm: &str) -> Sample {
        if let Some((at, _)) = self.last
            && now.saturating_duration_since(at) < MIN_INTERVAL
            && self.shown.ram_mb.is_some()
        {
            return self.shown;
        }
        if let Some(bytes) = parse_statm_bytes(statm) {
            self.shown.ram_mb = Some(megabytes(bytes));
        }
        if let Some(ticks) = parse_stat_ticks(stat) {
            if let Some((at, before)) = self.last {
                let wall = now.saturating_duration_since(at);
                self.shown.cpu_percent =
                    Some(cpu_percent(ticks.saturating_sub(before), wall, self.cpus));
            }
            self.last = Some((now, ticks));
        }
        self.shown
    }

    /// Liest `/proc/self` und misst.
    pub fn sample(&mut self) -> Sample {
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
        let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
        self.sample_texts(Instant::now(), &stat, &statm)
    }
}

/// Port der Oberfläche für CPU und RAM ([`rustdaw_ui::system_load::SystemLoad`]).
#[cfg(feature = "gui")]
#[derive(Default)]
pub struct UiSystemLoad {
    sampler: std::cell::RefCell<ProcSampler>,
}

#[cfg(feature = "gui")]
impl UiSystemLoad {
    /// Neuer Port.
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(feature = "gui")]
impl rustdaw_ui::system_load::SystemLoad for UiSystemLoad {
    fn read(&self) -> rustdaw_ui::system_load::LoadView {
        let s = self.sampler.borrow_mut().sample();
        rustdaw_ui::system_load::LoadView {
            cpu_percent: s.cpu_percent,
            ram_mb: s.ram_mb,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // utime = 250, stime = 50, Name mit Leerzeichen und Klammer.
    const STAT: &str = "1234 (rust (daw)) S 1 1234 1234 0 -1 4194560 1000 0 0 0 250 50 0 0 20 0 8 0 100 1000000 5000 18446744073709551615";
    const STATM: &str = "250000 25600 3000 100 0 40000 0";

    #[test]
    fn stat_ticks_are_utime_plus_stime() {
        assert_eq!(parse_stat_ticks(STAT), Some(300));
    }

    #[test]
    fn stat_garbage_is_none() {
        assert_eq!(parse_stat_ticks(""), None);
        assert_eq!(parse_stat_ticks("1 (x) S 1"), None);
    }

    #[test]
    fn statm_resident_is_second_field_in_pages() {
        assert_eq!(parse_statm_bytes(STATM), Some(25600 * 4096));
        assert_eq!(megabytes(25600 * 4096), 100);
        assert_eq!(parse_statm_bytes("1"), None);
    }

    #[test]
    fn cpu_count_from_cpuinfo() {
        assert_eq!(
            parse_cpu_count("processor\t: 0\nmodel\t: x\nprocessor\t: 1\n"),
            2
        );
    }

    #[test]
    fn cpu_percent_of_whole_machine() {
        // 1 s Rechenzeit in 1 s auf 4 Kernen sind 25 %.
        let p = cpu_percent(100, Duration::from_secs(1), 4);
        assert!((p - 25.0).abs() < 1e-3, "{p}");
        // Alle Kerne voll sind 100 %.
        assert!((cpu_percent(400, Duration::from_secs(1), 4) - 100.0).abs() < 1e-3);
        assert_eq!(cpu_percent(10, Duration::ZERO, 4), 0.0);
    }

    #[test]
    fn sampler_needs_two_samples_for_cpu() {
        let mut s = ProcSampler::new();
        s.cpus = 2;
        let t0 = Instant::now();
        let first = s.sample_texts(t0, STAT, STATM);
        assert_eq!(first.cpu_percent, None);
        assert_eq!(first.ram_mb, Some(100));
        // 50 weitere Takte (0,5 s) in 1 s auf 2 Kernen: 25 %.
        let later = STAT.replace(" 250 50 ", " 280 70 ");
        let second = s.sample_texts(t0 + Duration::from_secs(1), &later, STATM);
        assert!((second.cpu_percent.unwrap() - 25.0).abs() < 1e-3);
    }

    #[test]
    fn sampler_keeps_the_value_between_close_samples() {
        let mut s = ProcSampler::new();
        let t0 = Instant::now();
        s.sample_texts(t0, STAT, STATM);
        let again = s.sample_texts(t0 + Duration::from_millis(100), STAT, STATM);
        assert_eq!(again.cpu_percent, None);
    }
}
