//! Scanner Prozess: lädt genau eine Plugin Datei, schreibt ihre Plugins in eine Datei und endet.
//!
//! Aufruf `rustdaw-plugin-scan [--timeout-ms <ms>] --out <ausgabe> <plugin>`, das Plugin ist eine
//! `*.clap` Datei oder ein `*.lv2` oder `*.vst3` Ordner. Die Ausgabe ist
//! das Format aus `rustdaw_plugins::record` (Kopfzeile, Plugin Blöcke, `done`). Sie geht nie über
//! stdout, weil ein Plugin dort selbst schreiben darf.
//!
//! Exit Codes: 0 bei Erfolg, 2 wenn die Datei sich nicht laden lässt, 3 wenn die Ausgabe sich
//! nicht schreiben lässt, 64 bei falschem Aufruf, 124 wenn die Frist abläuft. Der Prozess endet
//! auch, wenn die DAW stirbt (`PR_SET_PDEATHSIG`) oder nach der Frist (Wachhund), falls die DAW
//! ihn nicht mehr beenden kann. Vor dem Laden setzt er `no_new_privs`, Grenzen für CPU Zeit,
//! Dateigröße, Adressraum und offene Dateien und wird Subreaper. Vor jedem Ende, auch dem des
//! Wachhundes, beendet er alle Nachkommen des Plugins, auch per `setsid` gelöste (siehe
//! `rustdaw_plugins::harden`). Die DAW startet dieses Programm je Datei und sperrt die Datei
//! bei jedem Fehlschlag (ADR 0023).

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use rustdaw_plugins::clap_scan::scan_clap_file;
use rustdaw_plugins::record::encode_scan;
use rustdaw_plugins::{PluginFormat, lv2, vst3};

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

pub fn main() -> ExitCode {
    let code = run();
    rustdaw_plugins::harden::kill_descendants();
    code
}

fn run() -> ExitCode {
    let Some(args) = parse_args(std::env::args_os().skip(1)) else {
        eprintln!("Aufruf: rustdaw-plugin-scan [--timeout-ms <ms>] --out <ausgabe> <plugin>");
        return ExitCode::from(64);
    };
    // Stirbt die DAW, soll kein Scanner übrig bleiben. Scheitert das, bleibt der Wachhund.
    let _ = rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL));
    for step in rustdaw_plugins::harden::harden_scanner(args.timeout) {
        eprintln!("Härtung {step} fehlgeschlagen");
    }
    if let Some(timeout) = args.timeout {
        std::thread::spawn(move || {
            std::thread::sleep(timeout);
            eprintln!("Frist abgelaufen");
            rustdaw_plugins::harden::kill_descendants();
            std::process::exit(124);
        });
    }
    let scanned = match PluginFormat::of(&args.plugin) {
        // SAFETY: Dieses Programm ist der eigene Scanner Prozess, den `scan_clap_file` verlangt:
        // es lädt genau eine Datei, schreibt das Ergebnis und endet.
        PluginFormat::Clap => unsafe { scan_clap_file(&args.plugin) },
        PluginFormat::Lv2 => lv2::scan_bundle(&args.plugin),
        // SAFETY: Wie bei CLAP.
        PluginFormat::Vst3 => unsafe { vst3::scan_bundle(&args.plugin) },
    };
    match scanned {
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
