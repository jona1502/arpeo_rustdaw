//! Scanner Prozess: lädt genau eine Plugin Datei, schreibt ihre Plugins in eine Datei und endet.
//!
//! Aufruf `rustdaw-plugin-scan [--timeout-ms <ms>] --out <ausgabe> <datei.clap>`. Die Ausgabe ist
//! das Format aus `rustdaw_plugins::record` (Kopfzeile, Plugin Blöcke, `done`). Sie geht nie über
//! stdout, weil ein Plugin dort selbst schreiben darf.
//!
//! Exit Codes: 0 bei Erfolg, 2 wenn die Datei sich nicht laden lässt, 3 wenn die Ausgabe sich
//! nicht schreiben lässt, 64 bei falschem Aufruf, 124 wenn die Frist abläuft. Der Prozess endet
//! auch, wenn die DAW stirbt (`PR_SET_PDEATHSIG`) oder nach der Frist (Wachhund), falls die DAW
//! ihn nicht mehr beenden kann. Die DAW startet dieses Programm je Datei und sperrt die Datei
//! bei jedem Fehlschlag (ADR 0023).

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use rustdaw_plugins::clap_scan::scan_clap_file;
use rustdaw_plugins::record::encode_scan;

struct Args {
    timeout: Option<Duration>,
    out: PathBuf,
    plugin: PathBuf,
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Option<Args> {
    let mut timeout = None;
    let mut out = None;
    let mut plugin = None;
    while let Some(arg) = args.next() {
        if arg == "--timeout-ms" {
            let ms: u64 = args.next()?.to_str()?.parse().ok()?;
            timeout = Some(Duration::from_millis(ms));
        } else if arg == "--out" {
            out = Some(PathBuf::from(args.next()?));
        } else if plugin.is_none() {
            plugin = Some(PathBuf::from(arg));
        } else {
            return None;
        }
    }
    Some(Args {
        timeout,
        out: out?,
        plugin: plugin?,
    })
}

fn main() -> ExitCode {
    let Some(args) = parse_args(std::env::args_os().skip(1)) else {
        eprintln!("Aufruf: rustdaw-plugin-scan [--timeout-ms <ms>] --out <ausgabe> <datei.clap>");
        return ExitCode::from(64);
    };
    // Stirbt die DAW, soll kein Scanner übrig bleiben. Scheitert das, bleibt der Wachhund.
    let _ = rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL));
    if let Some(timeout) = args.timeout {
        std::thread::spawn(move || {
            std::thread::sleep(timeout);
            eprintln!("Frist abgelaufen");
            std::process::exit(124);
        });
    }
    // SAFETY: Dieses Programm ist der eigene Scanner Prozess, den `scan_clap_file` verlangt: es
    // lädt genau eine Datei, schreibt das Ergebnis und endet.
    match unsafe { scan_clap_file(&args.plugin) } {
        Ok(plugins) => {
            let written = std::fs::File::create(&args.out)
                .and_then(|mut file| file.write_all(encode_scan(&plugins).as_bytes()));
            match written {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("Ausgabe {} nicht schreibbar: {e}", args.out.display());
                    ExitCode::from(3)
                }
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
