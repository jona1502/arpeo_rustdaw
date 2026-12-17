//! Plugin Prozess: lädt genau eine Plugin Instanz und verarbeitet Audio aus geteiltem Speicher.
//!
//! Aufruf `rustdaw-plugin-host --plugin <datei.clap> --id <plugin id> --sample-rate <hz>
//! --shm-fd <n> --control-fd <n>`. Die beiden Deskriptoren erbt der Prozess von der DAW
//! (`rustdaw_plugins::client`), siehe `rustdaw_plugins::plugin_host` und ADR 0023.
//!
//! Exit Codes: 0 nach `shutdown` oder geschlossenem Steuerkanal, 2 wenn der Start scheitert,
//! 64 bei falschem Aufruf. Der Prozess endet auch, wenn die DAW stirbt (`PR_SET_PDEATHSIG`, von
//! der DAW vor dem `exec` gesetzt).

use std::process::ExitCode;

use rustdaw_plugins::plugin_host::{parse_args, run};

fn main() -> ExitCode {
    let Some(args) = parse_args(std::env::args_os().skip(1)) else {
        eprintln!(
            "Aufruf: rustdaw-plugin-host --plugin <datei.clap> --id <id> --sample-rate <hz> \
             --shm-fd <n> --control-fd <n>"
        );
        return ExitCode::from(64);
    };
    // SAFETY: Dieses Programm ist der eigene Host Prozess, den `run` verlangt. Die Deskriptoren
    // hat die DAW für genau diesen Prozess vererbt, niemand sonst hier besitzt sie.
    unsafe { run(args) }
}
