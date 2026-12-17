//! Eltern Seite des Scans: startet den Scanner Prozess für eine Datei und wartet mit Frist.
//!
//! Der Scanner ist ein eigenes Programm (`rustdaw-plugin-scan`, siehe ADR 0023), damit ein
//! Plugin, das beim Laden abstürzt oder hängt, nur diesen Prozess mitnimmt. Absturz, Signal,
//! Exit Code ungleich 0, Fristüberschreitung und unlesbare Ausgabe sind ein [`ScanFailure`].
//! Läuft nie im Audio Thread und blockiert bis zur Frist, gehört also in einen Hintergrund Thread.

use std::ffi::OsString;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::info::PluginInfo;
use crate::record::decode_scan;

/// Name des Scanner Programms.
pub const SCANNER_BIN: &str = "rustdaw-plugin-scan";

/// Standard Frist je Plugin Datei.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// Höchstens so viele Bytes der Ausgabe werden gelesen, der Rest verworfen.
const MAX_STDOUT: u64 = 4 << 20;
/// Höchstens so viele Bytes von stderr werden für die Meldung behalten.
const MAX_STDERR: u64 = 16 << 10;
/// Abstand der Prüfungen, ob der Prozess fertig ist.
const POLL: Duration = Duration::from_millis(5);

/// Wie der Scanner gestartet wird. Der Pfad der Plugin Datei kommt als letztes Argument dazu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanCommand {
    /// Das Programm.
    pub program: PathBuf,
    /// Argumente vor dem Pfad.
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

    /// Der Scanner neben dem laufenden Programm, also im selben Ordner wie `gui` oder `daw`.
    pub fn next_to_current_exe() -> std::io::Result<Self> {
        let exe = std::env::current_exe()?;
        let dir = exe
            .parent()
            .ok_or_else(|| std::io::Error::other("Programm ohne Ordner"))?;
        Ok(Self::new(dir.join(SCANNER_BIN)))
    }
}

/// Orte, an denen der Scanner zu `exe` liegen kann, in dieser Reihenfolge: im selben Ordner
/// (installiert, `target/debug/gui`) und, wenn `exe` in `deps` oder `examples` liegt (Tests und
/// Beispiele von Cargo), einen Ordner höher.
pub fn scanner_candidates(exe: &Path) -> Vec<PathBuf> {
    let _ = exe;
    Vec::new()
}

/// Warum ein Scan fehlschlug.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanFailure {
    /// Der Prozess ließ sich nicht starten.
    Spawn(String),
    /// Der Prozess war nach der Frist nicht fertig und wurde beendet.
    Timeout(Duration),
    /// Warten auf den Prozess schlug fehl, er wurde beendet.
    Wait(String),
    /// Der Prozess endete mit Exit Code ungleich 0 oder durch ein Signal.
    Exited {
        /// Exit Code, `None` bei einem Signal.
        code: Option<i32>,
        /// Signal, etwa 11 für einen Speicherzugriffsfehler.
        signal: Option<i32>,
        /// Ende von stderr.
        stderr: String,
    },
    /// Der Prozess endete sauber, aber die Ausgabe ließ sich nicht lesen.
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
    let mut child = Command::new(&command.program)
        .args(&command.args)
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ScanFailure::Spawn(format!("{}: {e}", command.program.display())))?;
    // Beide Rohre werden nebenher geleert, sonst bliebe ein gesprächiges Plugin beim Schreiben
    // hängen und liefe in die Frist.
    let stdout = child.stdout.take().map(|s| drain(s, MAX_STDOUT));
    let stderr = child.stderr.take().map(|s| drain(s, MAX_STDERR));
    let Some(status) = wait_until(&mut child, Instant::now() + timeout) else {
        let _ = child.kill();
        let _ = child.wait();
        // Die Lese Threads werden nicht abgewartet: hat der Scanner Kinder gestartet, die die
        // Rohre erben, enden sie erst mit diesen.
        return Err(ScanFailure::Timeout(timeout));
    };
    let out = join(stdout);
    let err = join(stderr);
    if !status.success() {
        use std::os::unix::process::ExitStatusExt;
        return Err(ScanFailure::Exited {
            code: status.code(),
            signal: status.signal(),
            stderr: String::from_utf8_lossy(&err).into_owned(),
        });
    }
    let text = String::from_utf8(out).map_err(|_| ScanFailure::Garbage("kein UTF-8".into()))?;
    let mut plugins = decode_scan(&text).map_err(ScanFailure::Garbage)?;
    for info in &mut plugins {
        info.path = file.to_path_buf();
    }
    Ok(plugins)
}

fn wait_until(child: &mut Child, deadline: Instant) -> Option<ExitStatus> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(_) => return None,
        }
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        std::thread::sleep(POLL.min(deadline - now));
    }
}

fn drain(pipe: impl Read + Send + 'static, max: u64) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut pipe = pipe;
        let _ = pipe.by_ref().take(max).read_to_end(&mut buf);
        // Den Rest verwerfen, damit der Prozess nicht beim Schreiben hängt.
        let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        buf
    })
}

fn join(handle: Option<JoinHandle<Vec<u8>>>) -> Vec<u8> {
    handle.and_then(|h| h.join().ok()).unwrap_or_default()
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
    #[ignore = "implemented in next commit"]
    fn good_output_is_read_and_gets_the_scanned_path() {
        let cmd = fake(&format!("printf '%s' '{}' > \"$out\"", good_text()));
        let got = run_scan(&cmd, Path::new(FILE), Duration::from_secs(10));
        assert_eq!(got, Ok(want()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
