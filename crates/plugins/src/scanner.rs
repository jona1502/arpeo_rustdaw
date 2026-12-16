//! Eltern Seite des Scans: startet den Scanner Prozess für eine Datei und wartet mit Frist.
//!
//! Der Scanner ist ein eigenes Programm (`rustdaw-plugin-scan`, siehe ADR 0023), damit ein
//! Plugin, das beim Laden abstürzt oder hängt, nur diesen Prozess mitnimmt. Absturz, Signal,
//! Exit Code ungleich 0, Fristüberschreitung und unlesbare Ausgabe sind ein [`ScanFailure`].
//! Läuft nie im Audio Thread und blockiert bis zur Frist, gehört also in einen Hintergrund Thread.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::info::PluginInfo;

/// Name des Scanner Programms.
pub const SCANNER_BIN: &str = "rustdaw-plugin-scan";

/// Standard Frist je Plugin Datei.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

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

/// Warum ein Scan fehlschlug.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanFailure {
    /// Der Prozess ließ sich nicht starten.
    Spawn(String),
    /// Der Prozess war nach der Frist nicht fertig und wurde beendet.
    Timeout(Duration),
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
    let _ = (command, file, timeout);
    Err(ScanFailure::Spawn("noch nicht umgesetzt".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::sample;
    use crate::record::encode_scan;
    use std::time::Instant;

    /// Ein falscher Scanner: `sh -c <script>`, der Pfad kommt als `$1` an.
    fn fake(script: &str) -> ScanCommand {
        ScanCommand {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), script.into(), "fake-scan".into()],
        }
    }

    const FILE: &str = "/p/x.clap";

    #[test]
    #[ignore = "implemented in next commit"]
    fn good_output_is_read_and_gets_the_scanned_path() {
        let text = encode_scan(&[sample("com.a", &["audio-effect"])]);
        let cmd = fake(&format!("printf '%s' '{text}'"));
        let got = run_scan(&cmd, Path::new(FILE), Duration::from_secs(10)).unwrap();
        let mut want = sample("com.a", &["audio-effect"]);
        want.path = PathBuf::from(FILE);
        assert_eq!(got, vec![want]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_file_is_passed_as_last_argument() {
        let cmd = fake(&format!(
            "[ \"$1\" = {FILE} ] && printf 'rustdaw-plugin-scan 1\\ndone\\n'"
        ));
        assert_eq!(
            run_scan(&cmd, Path::new(FILE), Duration::from_secs(10)),
            Ok(vec![])
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    fn a_hanging_scanner_is_killed_after_the_timeout() {
        let cmd = fake("exec sleep 30");
        let start = Instant::now();
        let got = run_scan(&cmd, Path::new(FILE), Duration::from_millis(200));
        assert_eq!(got, Err(ScanFailure::Timeout(Duration::from_millis(200))));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn garbage_or_truncated_output_is_a_failure() {
        for script in [
            "echo hallo",
            "printf 'rustdaw-plugin-scan 1\\nplugin\\nid=a\\n'",
            "head -c 64 /dev/urandom",
        ] {
            let got = run_scan(&fake(script), Path::new(FILE), Duration::from_secs(10));
            assert!(
                matches!(got, Err(ScanFailure::Garbage(_))),
                "{script}: {got:?}"
            );
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_missing_program_is_a_spawn_failure() {
        let cmd = ScanCommand::new("/nirgends/rustdaw-plugin-scan");
        let got = run_scan(&cmd, Path::new(FILE), Duration::from_secs(1));
        assert!(matches!(got, Err(ScanFailure::Spawn(_))), "{got:?}");
    }
}
