//! Scanner Prozess: lädt genau eine Plugin Datei, schreibt ihre Plugins nach stdout und endet.
//!
//! Aufruf `rustdaw-plugin-scan <datei.clap>`. Die Ausgabe ist das Format aus
//! `rustdaw_plugins::record` (Kopfzeile, Plugin Blöcke, `done`). Exit Code 0 bei Erfolg, 2 wenn
//! die Datei sich nicht laden lässt, 64 bei falschem Aufruf. Die DAW startet dieses Programm je
//! Datei mit Frist und sperrt die Datei bei jedem Fehlschlag (ADR 0023).

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use rustdaw_plugins::clap_scan::scan_clap_file;
use rustdaw_plugins::record::encode_scan;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        eprintln!("Aufruf: rustdaw-plugin-scan <datei.clap>");
        return ExitCode::from(64);
    };
    let path = PathBuf::from(path);
    // SAFETY: Dieses Programm ist der eigene Scanner Prozess, den `scan_clap_file` verlangt: es
    // lädt genau eine Datei, schreibt das Ergebnis und endet.
    match unsafe { scan_clap_file(&path) } {
        Ok(plugins) => {
            let mut out = std::io::stdout().lock();
            if out
                .write_all(encode_scan(&plugins).as_bytes())
                .and_then(|()| out.flush())
                .is_err()
            {
                return ExitCode::from(2);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
