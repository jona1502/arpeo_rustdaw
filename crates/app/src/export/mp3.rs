//! MP3 über ein Programm auf dem Rechner (ADR 0054): `lame`, sonst `ffmpeg`.
//!
//! Die Encoder stehen unter der LGPL, Arpeo linkt deshalb keinen und liefert keinen mit. Das
//! Programm läuft als eigener Prozess und bekommt den Ton über seine Standardeingabe als rohe
//! 24 Bit Samples. Nur den Namen der Zieldatei erfährt es, als ein Argument und nie über eine
//! Shell. Wer [`Encoder::encode`] verlässt, hinterlässt keinen laufenden Prozess.

use std::ffi::{OsStr, OsString};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use rustdaw_io::AudioBuffer;

/// So oft schaut das Warten nach Abbruch und Ende.
const POLL: Duration = Duration::from_millis(20);
/// So lange wartet es nach dem Ende noch auf den Rest der Fehlermeldung.
const LAST_WORDS: Duration = Duration::from_millis(500);
/// So viele Bytes einer Fehlermeldung bleiben, die letzten.
const MESSAGE_BYTES: usize = 4_096;
/// So viele Zeichen davon sieht der Nutzer.
const MESSAGE_CHARS: usize = 300;
/// Frames je Stück auf dem Weg ins Programm.
const CHUNK: usize = 4_096;
/// Dieser Anteil der erwarteten Größe muss da sein, sonst gilt die Datei als abgeschnitten.
const MIN_SIZE: f64 = 0.95;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Lame,
    Ffmpeg,
}

/// Ein gefundenes Programm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoder {
    program: PathBuf,
    kind: Kind,
}

impl Encoder {
    /// Sucht in den Ordnern von `path` (wie `PATH`) erst `lame`, dann `ffmpeg`.
    pub fn find(path: &OsStr) -> Option<Self> {
        [("lame", Kind::Lame), ("ffmpeg", Kind::Ffmpeg)]
            .into_iter()
            .find_map(|(name, kind)| {
                let program = std::env::split_paths(path)
                    // Ein leerer Eintrag hieße: der aktuelle Ordner.
                    .filter(|dir| dir.is_absolute())
                    .map(|dir| dir.join(name))
                    .find(|p| is_program(p))?;
                Some(Self { program, kind })
            })
    }

    fn name(&self) -> &'static str {
        match self.kind {
            Kind::Lame => "lame",
            Kind::Ffmpeg => "ffmpeg",
        }
    }

    fn command(&self, rate: u32, kbit: u32, out: &Path) -> Command {
        let mut command = Command::new(&self.program);
        match self.kind {
            Kind::Lame => {
                let khz = format!("{}", f64::from(rate) / 1_000.0);
                command
                    .args(["--silent", "-r", "--signed", "--little-endian"])
                    .args(["--bitwidth", "24", "-m", "j", "-q", "2", "--cbr"])
                    // Von selbst senkte es bei kleinen Bitraten die Abtastrate.
                    .args(["-s", &khz, "--resample", &khz])
                    .args(["-b", &kbit.to_string(), "-"])
                    .arg(out);
            }
            Kind::Ffmpeg => {
                // Ohne den Vorsatz läse ffmpeg einen Doppelpunkt im Namen als Protokoll.
                let mut target = OsString::from("file:");
                target.push(out);
                command
                    .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
                    .args(["-f", "s24le", "-ar", &rate.to_string(), "-ac", "2"])
                    .args(["-i", "pipe:0", "-c:a", "libmp3lame"])
                    .args(["-b:a", &format!("{kbit}k"), "-f", "mp3"])
                    .arg(target);
            }
        }
        command
            .env("LC_ALL", "C")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        command
    }

    /// Schreibt `buffer` als MP3 mit `kbit` kbit/s nach `out`. `report` bekommt den Fortschritt
    /// von 0 bis 1, `false` bricht ab. Nach einem Fehler kann eine halbe Datei da liegen, die
    /// räumt [`super::files::Parts`] weg.
    pub fn encode(
        &self,
        buffer: &AudioBuffer,
        kbit: u32,
        out: &Path,
        report: &dyn Fn(f32) -> bool,
    ) -> Result<(), String> {
        let name = self.name();
        let out = std::path::absolute(out).map_err(|e| e.to_string())?;
        let child = self
            .command(buffer.sample_rate, kbit, &out)
            .spawn()
            .map_err(|e| format!("{name} startet nicht: {e}"))?;
        let mut child = Running(child);
        let stdin = child.0.stdin.take();
        let errors = child.0.stderr.take().map(last_words);
        let frames = buffer.left.len().min(buffer.right.len());
        let sent = AtomicUsize::new(0);
        let status = std::thread::scope(|scope| {
            // Liest das Programm nicht weiter, hängt nur dieser Thread. Er endet mit ihm.
            if let Some(stdin) = stdin {
                scope.spawn(|| feed(stdin, buffer, &sent));
            }
            loop {
                let done = sent.load(Ordering::Relaxed) as f32 / frames.max(1) as f32;
                // Das Ende meldet erst der Erfolg.
                if !report(done.min(0.99)) {
                    child.stop();
                    return Err("Abgebrochen".to_owned());
                }
                match child.0.try_wait() {
                    Ok(Some(status)) => return Ok(status),
                    Ok(None) => std::thread::sleep(POLL),
                    Err(e) => {
                        child.stop();
                        return Err(format!("{name}: {e}"));
                    }
                }
            }
        })?;
        let expected =
            frames as f64 / f64::from(buffer.sample_rate.max(1)) * f64::from(kbit) * 125.0;
        let size = std::fs::metadata(&out).map_or(0, |m| m.len());
        let failed = if !status.success() {
            let words = errors.and_then(|e| e.recv_timeout(LAST_WORDS).ok());
            Some(message(&words.unwrap_or_default()))
        } else if (size as f64) < expected * MIN_SIZE {
            Some("Datei unvollständig".to_owned())
        } else {
            // Was die Platte erst beim Wegschreiben ablehnt, soll nicht als fertig gelten.
            let synced = std::fs::File::open(&out).and_then(|f| f.sync_all());
            synced.err().map(|e| e.to_string())
        };
        match failed {
            None => {
                report(1.0);
                Ok(())
            }
            Some(why) if why.contains("No space left") || is_full(&out) => {
                Err("Auf der Platte ist kein Platz mehr".to_owned())
            }
            Some(why) => Err(format!("{name}: {why}")),
        }
    }
}

/// Eine Datei, die sich ausführen lässt.
fn is_program(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    let runs = {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let runs = true;
    meta.is_file() && runs
}

/// Der laufende Prozess. Fällt er weg, ist er beendet und abgeholt.
struct Running(Child);

impl Running {
    fn stop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Schickt alle Samples, begrenzt auf den Bereich wie beim WAV. Ein Fehler heißt, dass das
/// Programm aufgehört hat, den Grund nennt es selbst.
fn feed(stdin: ChildStdin, buffer: &AudioBuffer, sent: &AtomicUsize) {
    let mut out = BufWriter::with_capacity(CHUNK * 6, stdin);
    let pairs = buffer.left.chunks(CHUNK).zip(buffer.right.chunks(CHUNK));
    for (left, right) in pairs {
        for (l, r) in left.iter().zip(right) {
            let [a, b] = [l, r].map(|&s| bits24(s));
            if out
                .write_all(&[a[0], a[1], a[2], b[0], b[1], b[2]])
                .is_err()
            {
                return;
            }
        }
        sent.fetch_add(left.len(), Ordering::Relaxed);
    }
    let _ = out.flush();
}

/// Ein Sample als 24 Bit, kleinstes Byte zuerst. NaN wird Stille.
fn bits24(sample: f32) -> [u8; 3] {
    let value = (f64::from(sample).clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
    let [a, b, c, _] = value.to_le_bytes();
    [a, b, c]
}

/// Liest die Fehlerausgabe bis zum Ende mit und schickt dann ihre letzten Bytes. Ein eigener
/// Thread, denn eine volle Leitung hielte das Programm an.
fn last_words(mut from: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buf = [0; 1_024];
        loop {
            match from.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    kept.extend_from_slice(&buf[..n]);
                    let over = kept.len().saturating_sub(MESSAGE_BYTES);
                    kept.drain(..over);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = tx.send(kept);
    });
    rx
}

/// Die letzten Zeilen des Programms in einer, ohne Steuerzeichen.
fn message(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.split(['\n', '\r']).map(str::trim).collect();
    let text = lines
        .into_iter()
        // `lame` warnt bei rohen Samples immer vor seiner eigenen Bibliothek.
        .filter(|l| !l.is_empty() && !l.starts_with("WARNING: libsndfile"))
        .filter(|l| !l.starts_with("Compile without libsndfile"))
        .collect::<Vec<_>>()
        .join(" ");
    let chars: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
    if chars.is_empty() {
        return "ist ohne Meldung gescheitert".to_owned();
    }
    chars[chars.len().saturating_sub(MESSAGE_CHARS)..]
        .iter()
        .collect()
}

/// Ob neben `out` kein Platz mehr ist: die Programme sagen das nicht immer.
fn is_full(out: &Path) -> bool {
    let mut probe = out.as_os_str().to_owned();
    probe.push(".tmp");
    let probe = PathBuf::from(probe);
    let written = std::fs::write(&probe, vec![1u8; 1 << 20]);
    let _ = std::fs::remove_file(&probe);
    written.is_err_and(|e| {
        matches!(
            e.kind(),
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
        )
    })
}

#[cfg(all(test, unix))]
#[path = "mp3_tests.rs"]
mod tests;
