//! Die Typen von [`crate::scanner`], die auf jedem System gleich sind.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Name des Scanner Programms.
pub const SCANNER_BIN: &str = "rustdaw-plugin-scan";

/// Standard Frist je Plugin Datei.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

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
