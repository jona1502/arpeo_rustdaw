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
//! Der Scanner läuft in einer eigenen Prozessgruppe und mit minimaler Umgebung (nur `PATH`,
//! `HOME`, `USER`, Sprache und `XDG_*`, nichts von Tokens oder Sitzungsdaten der DAW). Nach dem
//! Ende und nach der Frist wird die ganze Gruppe beendet, damit keine Kinder eines Plugins übrig
//! bleiben. Wer sich per `setsid` aus der Gruppe löst, entgeht dem: Der Scanner selbst beendet
//! deshalb vor seinem Ende und beim Ablauf seines Wachhundes alle Nachkommen, auch verwaiste
//! (siehe [`crate::harden`]). Die DAW wartet dafür `GRACE` länger als die Frist, bevor sie den
//! Scanner mit `SIGKILL` beendet. Grenzen und Restrisiko stehen in [`crate::harden`].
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
/// Schonfrist nach der Frist, in der der Wachhund des Scanners aufräumen und mit Code 124 enden
/// kann, bevor die DAW die Gruppe mit `SIGKILL` beendet.
const GRACE: Duration = Duration::from_millis(500);
/// Exit Code des Wachhundes im Scanner, gilt als Fristüberschreitung.
const WATCHDOG_EXIT: i32 = 124;
/// Umgebungsvariablen, die der Scanner erbt. Alles andere (Tokens, Sitzungsdaten, `LD_*`) nicht.
const ENV_ALLOW: [&str; 8] = [
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "XDG_RUNTIME_DIR",
    "DISPLAY",
    "XAUTHORITY",
    "WAYLAND_DISPLAY",
];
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
    let spawn_error =
        |e: std::io::Error| ScanFailure::Spawn(format!("{}: {e}", command.program.display()));
    let temp = PrivateDir::new().map_err(spawn_error)?;
    let err_file = temp.create_err().map_err(spawn_error)?;
    let mut child = Command::new(&command.program)
        .args(&command.args)
        .env_clear()
        .envs(minimal_env())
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
    let waited = wait_until(&mut child, Instant::now() + timeout + GRACE);
    // In jedem Fall die ganze Gruppe beenden: nach der Frist den Scanner samt Kindern, nach dem
    // Ende übrig gebliebene Kinder. Eine leere Gruppe meldet nur einen Fehler, der egal ist.
    let _ = kill_process_group(group, Signal::KILL);
    let status = match waited {
        Waited::Exited(status) if status.code() == Some(WATCHDOG_EXIT) => {
            return Err(ScanFailure::Timeout(timeout));
        }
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

/// Die Umgebungsvariablen des Scanners, nur wenn gesetzt.
fn minimal_env() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| name.to_str().is_some_and(inherits))
        .collect()
}

/// Ob der Scanner diese Variable erbt: die aus [`ENV_ALLOW`], dazu `LC_*`, die Ordner aus `XDG_*`
/// und die von Wine und yabridge. Ohne die letzten startet ein Windows Plugin mit der falschen
/// Wine Umgebung oder gar nicht.
fn inherits(name: &str) -> bool {
    ENV_ALLOW.contains(&name)
        || ["LC_", "WINE", "YABRIDGE_"]
            .iter()
            .any(|p| name.starts_with(p))
        || matches!(
            name,
            "XDG_CONFIG_HOME"
                | "XDG_DATA_HOME"
                | "XDG_CACHE_HOME"
                | "XDG_DATA_DIRS"
                | "NIX_PROFILES"
        )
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

/// Privater Ordner eines Scans mit Ausgabe und stderr Datei. Der Ordner heißt unvorhersagbar,
/// wird mit `mkdir` (Modus 0700, scheitert wenn es den Namen schon gibt) angelegt und samt Inhalt
/// beim Ende des Scans gelöscht. Er liegt in `$XDG_RUNTIME_DIR` (nur für den Nutzer), sonst im
/// Temp Ordner. So kann kein anderer Nutzer Namen vorab anlegen, Symlinks setzen oder Ergebnisse
/// unterschieben.
struct PrivateDir {
    dir: PathBuf,
    out: PathBuf,
    err: PathBuf,
}

impl PrivateDir {
    fn new() -> std::io::Result<Self> {
        Self::new_in(&scan_base_dir())
    }

    fn new_in(base: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let mut last = std::io::Error::other("kein freier Name");
        for _ in 0..16 {
            let dir = base.join(format!(
                "arpeo-scan-{}-{:016x}",
                std::process::id(),
                random_u64()
            ));
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => {
                    return Ok(Self {
                        out: dir.join("out"),
                        err: dir.join("err"),
                        dir,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = e,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    /// Legt die stderr Datei neu an (`O_EXCL`, Modus 0600).
    fn create_err(&self) -> std::io::Result<File> {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.err)
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Wo die privaten Ordner liegen: `$XDG_RUNTIME_DIR`, wenn es ein absoluter Ordner des Nutzers
/// ist, sonst der Temp Ordner.
fn scan_base_dir() -> PathBuf {
    use std::os::unix::fs::MetadataExt;
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .filter(|dir| {
            std::fs::metadata(dir)
                .is_ok_and(|m| m.is_dir() && m.uid() == rustix::process::getuid().as_raw())
        })
        .unwrap_or_else(std::env::temp_dir)
}

/// 64 zufällige Bits vom Kernel. Fällt das aus, mischen Zeit und Zähler den Namen, ein
/// doppelter Name scheitert ohnehin am `mkdir`.
fn random_u64() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 8];
    if rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty()).is_ok() {
        return u64::from_le_bytes(bytes);
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    nanos ^ NEXT.fetch_add(1, Ordering::Relaxed).rotate_left(48)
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
    fn the_scanner_inherits_the_settings_of_wine_but_no_secrets() {
        for name in [
            "WINEPREFIX",
            "WINELOADER",
            "YABRIDGE_TEMP_DIR",
            "XAUTHORITY",
            "PATH",
            "LC_ALL",
        ] {
            assert!(inherits(name), "{name}");
        }
        for name in [
            "GITHUB_TOKEN",
            "LD_PRELOAD",
            "SSH_AUTH_SOCK",
            "XDG_SESSION_ID",
        ] {
            assert!(!inherits(name), "{name}");
        }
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
    fn private_dir_is_0700_files_are_0600_and_names_differ() {
        use std::os::unix::fs::PermissionsExt;
        let base = temp_dir("privdir");
        let a = PrivateDir::new_in(&base).unwrap();
        let b = PrivateDir::new_in(&base).unwrap();
        assert_ne!(a.dir, b.dir);
        assert!(a.dir.starts_with(&base));
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&a.dir), 0o700);
        let err = a.create_err().unwrap();
        drop(err);
        assert_eq!(mode(&a.err), 0o600);
        // O_EXCL: eine vorhandene Datei (oder ein untergeschobener Symlink) wird nie geöffnet.
        std::os::unix::fs::symlink("/etc/passwd", &b.err).unwrap();
        assert!(b.create_err().is_err());
        let dir = a.dir.clone();
        drop(a);
        assert!(!dir.exists(), "Ordner nach dem Scan nicht gelöscht");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn private_dir_in_a_missing_base_is_an_error() {
        assert!(PrivateDir::new_in(Path::new("/nirgends/da")).is_err());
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
