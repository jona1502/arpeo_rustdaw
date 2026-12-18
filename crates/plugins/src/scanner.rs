//! Eltern Seite des Scans: startet den Scanner Prozess für eine Datei und wartet mit Frist.
//!
//! Der Scanner ist ein eigenes Programm (`rustdaw-plugin-scan`, siehe ADR 0023), damit ein
//! Plugin, das beim Laden abstürzt oder hängt, nur diesen Prozess mitnimmt.
//!
//! Aufruf: `<program> <args…> --timeout-ms <ms> --out <ausgabe> <plugin datei>`. Das Ergebnis
//! kommt nie über stdout, sondern über die Datei `--out`, damit ein Plugin, das selbst nach
//! stdout schreibt, es nicht verfälscht. stdout geht ins Leere, stderr in eine zweite Datei für
//! die Fehlermeldung. Es gibt also keine Rohre, die Kinder des Scanners offen halten könnten.
//!
//! Der Scanner läuft in einer eigenen Prozessgruppe. Nach dem Ende und nach der Frist wird die
//! ganze Gruppe beendet, damit keine Kinder eines Plugins übrig bleiben.
//!
//! Ein vollständiges Ergebnis (Kopfzeile bis `done`) gilt auch dann, wenn der Scanner danach
//! abstürzt, etwa beim Aufräumen des Plugins. Sonst sind Absturz, Signal, Exit Code ungleich 0,
//! Fristüberschreitung und unlesbare Ausgabe ein [`ScanFailure`].
//! Läuft nie im Audio Thread und blockiert bis zur Frist, gehört also in einen Hintergrund Thread.

use std::ffi::OsString;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::info::PluginInfo;
use crate::record::decode_scan;

/// Name des Scanner Programms.
pub const SCANNER_BIN: &str = "rustdaw-plugin-scan";

/// Standard Frist je Plugin Datei.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// Höchstens so viele Bytes der Ausgabe werden gelesen, mehr ist unlesbar.
const MAX_OUT: u64 = 4 << 20;
/// Höchstens so viele Bytes von stderr werden für die Meldung behalten.
const MAX_STDERR: u64 = 16 << 10;
/// Abstand der Prüfungen, ob der Prozess fertig ist.
const POLL: Duration = Duration::from_millis(5);

/// Wie der Scanner gestartet wird. Frist, Ausgabe Datei und der Pfad der Plugin Datei kommen
/// als letzte Argumente dazu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanCommand {
    /// Das Programm.
    pub program: PathBuf,
    /// Argumente vor den angehängten.
    pub args: Vec<OsString>,
}

impl ScanCommand {
    /// Das Programm ohne weitere Argumente.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
        }
    }

    /// Der Scanner zum laufenden Programm: der erste vorhandene aus [`scanner_candidates`],
    /// sonst nur der Name, dann sucht das System über `PATH`. In der Entwicklung liegt er nach
    /// `cargo build -p rustdaw-plugins` (oder `cargo build` im Workspace) in `target/<profil>`.
    pub fn locate() -> Self {
        std::env::current_exe()
            .ok()
            .and_then(|exe| scanner_candidates(&exe).into_iter().find(|p| p.is_file()))
            .map_or_else(|| Self::new(SCANNER_BIN), Self::new)
    }
}

/// Orte, an denen der Scanner zu `exe` liegen kann, in dieser Reihenfolge: im selben Ordner
/// (installiert, `target/debug/gui`) und, wenn `exe` in `deps` oder `examples` liegt (Tests und
/// Beispiele von Cargo), einen Ordner höher.
pub fn scanner_candidates(exe: &Path) -> Vec<PathBuf> {
    bin_candidates(exe, SCANNER_BIN)
}

/// Orte, an denen das Hilfsprogramm `name` zu `exe` liegen kann, wie bei
/// [`scanner_candidates`].
pub fn bin_candidates(exe: &Path, name: &str) -> Vec<PathBuf> {
    let Some(dir) = exe.parent() else {
        return Vec::new();
    };
    let mut out = vec![dir.join(name)];
    let in_cargo_subdir = matches!(
        dir.file_name().and_then(|n| n.to_str()),
        Some("deps" | "examples")
    );
    if in_cargo_subdir && let Some(up) = dir.parent() {
        out.push(up.join(name));
    }
    out
}

/// Warum ein Scan fehlschlug.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanFailure {
    /// Der Prozess ließ sich nicht starten. Das liegt am Scanner, nicht am Plugin, und sperrt
    /// die Datei deshalb nicht (siehe `catalog::refresh`).
    Spawn(String),
    /// Der Prozess war nach der Frist nicht fertig und wurde beendet.
    Timeout(Duration),
    /// Warten auf den Prozess schlug fehl, er wurde beendet.
    Wait(String),
    /// Der Prozess endete mit Exit Code ungleich 0 oder durch ein Signal, ohne vollständiges
    /// Ergebnis.
    Exited {
        /// Exit Code, `None` bei einem Signal.
        code: Option<i32>,
        /// Signal, etwa 11 für einen Speicherzugriffsfehler.
        signal: Option<i32>,
        /// Anfang von stderr.
        stderr: String,
    },
    /// Der Prozess endete sauber, aber die Ausgabe fehlte oder ließ sich nicht lesen.
    Garbage(String),
}

impl fmt::Display for ScanFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(e) => write!(f, "Scanner nicht startbar: {e}"),
            Self::Timeout(t) => write!(f, "Zeitüberschreitung nach {} s", t.as_secs_f32()),
            Self::Wait(e) => write!(f, "Warten auf den Scanner fehlgeschlagen: {e}"),
            Self::Exited {
                code: Some(code),
                stderr,
                ..
            } => write!(f, "Scanner endete mit Code {code}: {}", stderr.trim()),
            Self::Exited {
                signal: Some(signal),
                ..
            } => write!(f, "Scanner abgestürzt mit Signal {signal}"),
            Self::Exited { .. } => write!(f, "Scanner abgebrochen"),
            Self::Garbage(e) => write!(f, "unlesbare Ausgabe: {e}"),
        }
    }
}

impl std::error::Error for ScanFailure {}

/// Scannt `file` mit `command` und wartet höchstens `timeout`. Die Plugins tragen danach den
/// Pfad `file` und das Format, das der Scanner meldet.
pub fn run_scan(
    command: &ScanCommand,
    file: &Path,
    timeout: Duration,
) -> Result<Vec<PluginInfo>, ScanFailure> {
    let temp = TempPair::new();
    let spawn_error =
        |e: std::io::Error| ScanFailure::Spawn(format!("{}: {e}", command.program.display()));
    let err_file = File::create(&temp.err).map_err(spawn_error)?;
    let mut child = Command::new(&command.program)
        .args(&command.args)
        .arg("--timeout-ms")
        .arg(timeout.as_millis().to_string())
        .arg("--out")
        .arg(&temp.out)
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(err_file))
        .process_group(0)
        .spawn()
        .map_err(spawn_error)?;
    // Mit `process_group(0)` ist die Gruppe die PID des Scanners.
    let group = Pid::from_child(&child);
    let waited = wait_until(&mut child, Instant::now() + timeout);
    // In jedem Fall die ganze Gruppe beenden: nach der Frist den Scanner samt Kindern, nach dem
    // Ende übrig gebliebene Kinder. Eine leere Gruppe meldet nur einen Fehler, der egal ist.
    let _ = kill_process_group(group, Signal::KILL);
    let status = match waited {
        Waited::Exited(status) => status,
        Waited::Timeout => {
            let _ = child.wait();
            return Err(ScanFailure::Timeout(timeout));
        }
        Waited::Error(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ScanFailure::Wait(e));
        }
    };
    let decoded = read_capped(&temp.out, MAX_OUT)
        .ok_or_else(|| "keine Ausgabe".to_owned())
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "kein UTF-8".to_owned()))
        .and_then(|text| decode_scan(&text));
    match decoded {
        Ok(mut plugins) => {
            for info in &mut plugins {
                info.path = file.to_path_buf();
            }
            Ok(plugins)
        }
        Err(_) if !status.success() => {
            use std::os::unix::process::ExitStatusExt;
            let stderr = read_capped(&temp.err, MAX_STDERR).unwrap_or_default();
            Err(ScanFailure::Exited {
                code: status.code(),
                signal: status.signal(),
                stderr: String::from_utf8_lossy(&stderr).into_owned(),
            })
        }
        Err(e) => Err(ScanFailure::Garbage(e)),
    }
}

enum Waited {
    Exited(ExitStatus),
    Timeout,
    Error(String),
}

fn wait_until(child: &mut Child, deadline: Instant) -> Waited {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Waited::Exited(status),
            Ok(None) => {}
            Err(e) => return Waited::Error(e.to_string()),
        }
        let now = Instant::now();
        if now >= deadline {
            return Waited::Timeout;
        }
        std::thread::sleep(POLL.min(deadline - now));
    }
}

/// Höchstens `max` Bytes der Datei, `None` wenn sie fehlt oder größer ist.
fn read_capped(path: &Path, max: u64) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    File::open(path)
        .ok()?
        .take(max + 1)
        .read_to_end(&mut buf)
        .ok()?;
    (buf.len() as u64 <= max).then_some(buf)
}

/// Ausgabe und stderr Datei eines Scans im Temp Ordner, eindeutig je Prozess und Aufruf. Sie
/// werden beim Ende des Scans gelöscht.
struct TempPair {
    out: PathBuf,
    err: PathBuf,
}

impl TempPair {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("arpeo-scan-{}-{n}", std::process::id()));
        let with = |ext: &str| {
            let mut path = base.clone().into_os_string();
            path.push(ext);
            PathBuf::from(path)
        };
        let pair = Self {
            out: with(".out"),
            err: with(".err"),
        };
        // Reste eines früheren Prozesses mit derselben PID dürfen nicht als Ergebnis gelten.
        let _ = std::fs::remove_file(&pair.out);
        pair
    }
}

impl Drop for TempPair {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.out);
        let _ = std::fs::remove_file(&self.err);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discover::tests::temp_dir;
    use crate::info::sample;
    use crate::record::encode_scan;

    /// Ein falscher Scanner: `sh -c <script>`. Im Skript stehen `$out` (Ausgabe Datei) und
    /// `$file` (Plugin Datei) bereit, `$2` ist die Frist in Millisekunden.
    fn fake(script: &str) -> ScanCommand {
        ScanCommand {
            program: PathBuf::from("/bin/sh"),
            args: vec![
                "-c".into(),
                format!("out=\"$4\"; file=\"$5\"; {script}").into(),
                "fake-scan".into(),
            ],
        }
    }

    const FILE: &str = "/p/x.clap";

    fn good_text() -> String {
        encode_scan(&[sample("com.a", &["audio-effect"])])
    }

    fn want() -> Vec<PluginInfo> {
        let mut want = sample("com.a", &["audio-effect"]);
        want.path = PathBuf::from(FILE);
        vec![want]
    }

    /// Ob der Prozess `pid` weg ist (oder nur noch als Zombie auf sein Abholen wartet).
    fn gone(pid: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                Err(_) => return true,
                Ok(stat)
                    if stat
                        .rsplit(')')
                        .next()
                        .is_some_and(|r| r.trim_start().starts_with('Z')) =>
                {
                    return true;
                }
                Ok(_) if Instant::now() >= deadline => return false,
                Ok(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    #[test]
    fn good_output_is_read_and_gets_the_scanned_path() {
        let cmd = fake(&format!("printf '%s' '{}' > \"$out\"", good_text()));
        let got = run_scan(&cmd, Path::new(FILE), Duration::from_secs(10));
        assert_eq!(got, Ok(want()));
    }

    #[test]
    fn timeout_output_file_and_plugin_file_are_passed() {
        let cmd = fake(&format!(
            "[ \"$1\" = --timeout-ms ] && [ \"$2\" = 7000 ] && [ \"$3\" = --out ] && \
             [ \"$file\" = {FILE} ] && printf 'rustdaw-plugin-scan 1\\ndone\\n' > \"$out\""
        ));
        assert_eq!(
            run_scan(&cmd, Path::new(FILE), Duration::from_secs(7)),
            Ok(vec![])
        );
    }

    #[test]
    fn plugin_noise_on_stdout_and_stderr_does_not_corrupt_the_result() {
        let cmd = fake(&format!(
            "echo 'plugin sagt hallo'; echo 'done'; echo laut >&2; printf '%s' '{}' > \"$out\"",
            good_text()
        ));
        assert_eq!(
            run_scan(&cmd, Path::new(FILE), Duration::from_secs(10)),
            Ok(want())
        );
    }

    #[test]
    fn a_complete_result_counts_even_if_the_scanner_crashes_afterwards() {
        let cmd = fake(&format!(
            "printf '%s' '{}' > \"$out\"; kill -SEGV $$",
            good_text()
        ));
        assert_eq!(
            run_scan(&cmd, Path::new(FILE), Duration::from_secs(10)),
            Ok(want())
        );
    }

    #[test]
    fn a_child_left_behind_neither_blocks_nor_survives() {
        let dir = temp_dir("leftover");
        let pid_file = dir.join("pid");
        let cmd = fake(&format!(
            "sleep 30 & echo $! > '{}'; printf '%s' '{}' > \"$out\"",
            pid_file.display(),
            good_text()
        ));
        let start = Instant::now();
        assert_eq!(
            run_scan(&cmd, Path::new(FILE), Duration::from_secs(10)),
            Ok(want())
        );
        assert!(start.elapsed() < Duration::from_secs(5));
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        assert!(gone(pid.trim()), "Kind {pid} lebt noch");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_zero_exit_is_a_failure_with_stderr() {
        let cmd = fake("echo 'kein CLAP' >&2; exit 3");
        let got = run_scan(&cmd, Path::new(FILE), Duration::from_secs(10));
        match got {
            Err(ScanFailure::Exited {
                code: Some(3),
                stderr,
                ..
            }) => assert!(stderr.contains("kein CLAP")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_crash_by_signal_is_a_failure() {
        let cmd = fake("kill -SEGV $$");
        let got = run_scan(&cmd, Path::new(FILE), Duration::from_secs(10));
        assert!(
            matches!(
                got,
                Err(ScanFailure::Exited {
                    signal: Some(11),
                    ..
                })
            ),
            "{got:?}"
        );
    }

    #[test]
    fn a_hanging_scanner_and_its_children_are_killed_after_the_timeout() {
        let dir = temp_dir("hang");
        let pid_file = dir.join("pid");
        let cmd = fake(&format!(
            "sleep 30 & echo $! > '{}'; exec sleep 30",
            pid_file.display()
        ));
        let start = Instant::now();
        let got = run_scan(&cmd, Path::new(FILE), Duration::from_millis(300));
        assert_eq!(got, Err(ScanFailure::Timeout(Duration::from_millis(300))));
        assert!(start.elapsed() < Duration::from_secs(5));
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        assert!(gone(pid.trim()), "Kind {pid} lebt noch");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn output_files_live_in_a_private_directory() {
        let dir = temp_dir("private");
        let side = dir.join("mode");
        let cmd = fake(&format!(
            "stat -c %a \"$(dirname \"$out\")\" > '{}'; printf '%s' '{}' > \"$out\"",
            side.display(),
            good_text()
        ));
        assert_eq!(
            run_scan(&cmd, Path::new(FILE), Duration::from_secs(10)),
            Ok(want())
        );
        assert_eq!(std::fs::read_to_string(&side).unwrap().trim(), "700");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_scanner_gets_a_minimal_environment() {
        let dir = temp_dir("env");
        let side = dir.join("env");
        let cmd = fake(&format!(
            "env > '{}'; printf '%s' '{}' > \"$out\"",
            side.display(),
            good_text()
        ));
        assert_eq!(
            run_scan(&cmd, Path::new(FILE), Duration::from_secs(10)),
            Ok(want())
        );
        let env = std::fs::read_to_string(&side).unwrap();
        let names: Vec<&str> = env.lines().filter_map(|l| l.split('=').next()).collect();
        assert!(
            !names.iter().any(|n| n.starts_with("CARGO")),
            "Umgebung nicht bereinigt: {names:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_scanner_watchdog_exit_is_a_timeout() {
        let cmd = fake("exit 124");
        assert_eq!(
            run_scan(&cmd, Path::new(FILE), Duration::from_secs(2)),
            Err(ScanFailure::Timeout(Duration::from_secs(2)))
        );
    }

    #[test]
    fn garbage_or_truncated_output_is_a_failure() {
        for script in [
            "echo hallo > \"$out\"",
            "printf 'rustdaw-plugin-scan 1\\nplugin\\nid=a\\n' > \"$out\"",
            "head -c 64 /dev/urandom > \"$out\"",
            "true",
        ] {
            let got = run_scan(&fake(script), Path::new(FILE), Duration::from_secs(10));
            assert!(
                matches!(got, Err(ScanFailure::Garbage(_))),
                "{script}: {got:?}"
            );
        }
    }

    #[test]
    fn a_missing_program_is_a_spawn_failure() {
        let cmd = ScanCommand::new("/nirgends/rustdaw-plugin-scan");
        let got = run_scan(&cmd, Path::new(FILE), Duration::from_secs(1));
        assert!(matches!(got, Err(ScanFailure::Spawn(_))), "{got:?}");
    }

    #[test]
    fn scanner_candidates_cover_install_and_cargo_layouts() {
        assert_eq!(
            scanner_candidates(Path::new("/usr/bin/gui")),
            [PathBuf::from("/usr/bin/rustdaw-plugin-scan")]
        );
        assert_eq!(
            scanner_candidates(Path::new("/w/target/debug/deps/rustdaw_app-1234")),
            [
                PathBuf::from("/w/target/debug/deps/rustdaw-plugin-scan"),
                PathBuf::from("/w/target/debug/rustdaw-plugin-scan"),
            ]
        );
        assert!(scanner_candidates(Path::new("/")).is_empty());
    }
}
