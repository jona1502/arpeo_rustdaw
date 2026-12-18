//! Härtung des Scanner Prozesses, Kind Seite (ADR 0023). Keine Sandbox, nur Grenzen und
//! Aufräumen, damit ein hängendes oder wild gewordenes Plugin dem Nutzer wenig anhaben kann.
//!
//! * `PR_SET_NO_NEW_PRIVS`: weder der Scanner noch seine Kinder erlangen über setuid Programme
//!   mehr Rechte.
//! * Grenzen (`setrlimit`, weich und hart, damit das Plugin sie nicht anheben kann):
//!   CPU Zeit (Frist plus Reserve), Größe jeder geschriebenen Datei (auch stderr), keine Core
//!   Dateien, Adressraum, offene Dateien.
//! * `PR_SET_CHILD_SUBREAPER`: Kinder, die ihren Elternprozess überleben (doppelter `fork`), werden
//!   dem Scanner zugeordnet statt `init`. Nur so findet [`kill_descendants`] sie.
//! * [`kill_descendants`]: beendet vor dem Ende des Scanners alle Nachkommen, auch solche, die sich
//!   per `setsid` aus Prozessgruppe und Sitzung gelöst haben. Die Prozessgruppe, die die DAW
//!   beendet, erreicht sie nicht.
//!
//! Restrisiko: Wird der Scanner von außen mit `SIGKILL` beendet, ohne dass er aufräumen kann (die
//! DAW tut das erst nach einer Schonfrist, siehe `scanner`), bleibt ein per `setsid` gelöster
//! Nachkomme übrig. Ein Plugin kann außerdem weiterhin Dateien des Nutzers lesen und schreiben,
//! das Netz nutzen und Prozesse des Nutzers stören. Dagegen helfen nur cgroups (ein Scope je
//! Scan, `systemd-run --user --scope`) und Namespaces, Landlock oder seccomp, siehe ADR 0023.

use std::collections::BTreeSet;
use std::time::Duration;

use rustix::process::{
    Pid, Resource, Rlimit, Signal, WaitOptions, getpid, getrlimit, kill_process,
    set_child_subreaper, setrlimit, wait,
};

/// Reserve auf die Frist, damit der Wachhund vor der CPU Grenze greift.
const CPU_MARGIN_SECS: u64 = 5;
/// CPU Zeit ohne Frist.
const CPU_DEFAULT_SECS: u64 = 120;
/// Größte Datei, die der Scanner schreiben darf (Ausgabe höchstens 4 MiB, stderr gedeckelt).
const MAX_FILE_BYTES: u64 = 64 << 20;
/// Größter Adressraum. Großzügig, denn Plugins mit GUI Bibliotheken bilden viel ab.
const MAX_ADDRESS_SPACE: u64 = 8 << 30;
/// Höchste Zahl offener Dateien.
const MAX_OPEN_FILES: u64 = 1024;

/// Sekunden CPU Zeit, die der Scanner höchstens bekommt: die Frist aufgerundet plus Reserve.
pub fn cpu_limit_secs(timeout: Option<Duration>) -> u64 {
    timeout.map_or(CPU_DEFAULT_SECS, |t| {
        t.as_secs() + u64::from(t.subsec_nanos() > 0) + CPU_MARGIN_SECS
    })
}

/// Setzt `no_new_privs`, die Grenzen und den Subreaper für diesen Prozess. Ein Schritt, der
/// fehlschlägt, bricht den Scan nicht ab. Der Name steht im Ergebnis, damit der Aufrufer ihn
/// melden kann.
pub fn harden_scanner(timeout: Option<Duration>) -> Vec<&'static str> {
    let mut failed = Vec::new();
    let mut check = |name: &'static str, ok: bool| {
        if !ok {
            failed.push(name);
        }
    };
    check(
        "no_new_privs",
        rustix::thread::set_no_new_privs(true).is_ok(),
    );
    check("subreaper", set_child_subreaper(Some(getpid())).is_ok());
    check("RLIMIT_CPU", lower(Resource::Cpu, cpu_limit_secs(timeout)));
    check("RLIMIT_FSIZE", lower(Resource::Fsize, MAX_FILE_BYTES));
    check("RLIMIT_CORE", lower(Resource::Core, 0));
    check("RLIMIT_AS", lower(Resource::As, MAX_ADDRESS_SPACE));
    check("RLIMIT_NOFILE", lower(Resource::Nofile, MAX_OPEN_FILES));
    failed
}

/// Senkt weiche und harte Grenze auf höchstens `wanted`, nie nach oben.
fn lower(resource: Resource, wanted: u64) -> bool {
    let old = getrlimit(resource);
    let cap = |v: Option<u64>| Some(v.map_or(wanted, |v| v.min(wanted)));
    setrlimit(
        resource,
        Rlimit {
            current: cap(old.current),
            maximum: cap(old.maximum),
        },
    )
    .is_ok()
}

/// Beendet alle Nachkommen dieses Prozesses mit `SIGKILL` und sammelt ihre Reste ein. Wiederholt
/// sich, bis keine mehr da sind (höchstens etwa eine halbe Sekunde), denn ein beendeter Prozess
/// reicht seine Kinder an den Subreaper weiter. Kinder, die schon reparentet wurden, findet es nur
/// nach [`harden_scanner`].
pub fn kill_descendants() {
    for _ in 0..50 {
        let mut all = BTreeSet::new();
        let mut todo = children_of_process("self");
        while let Some(pid) = todo.pop() {
            if all.insert(pid) {
                todo.extend(children_of_process(&pid.to_string()));
            }
        }
        if all.is_empty() {
            return;
        }
        for pid in all {
            if let Some(pid) = Pid::from_raw(pid) {
                let _ = kill_process(pid, Signal::KILL);
            }
        }
        // Sammelt beendete Kinder ein, sonst blieben sie als Zombies in der Liste.
        while let Ok(Some(_)) = wait(WaitOptions::NOHANG) {}
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Kinder aller Threads des Prozesses `who` (`self` oder eine PID) laut `/proc`.
fn children_of_process(who: &str) -> Vec<i32> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{who}/task")) else {
        return Vec::new();
    };
    tasks
        .filter_map(Result::ok)
        .filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok())
        .flat_map(|list| {
            list.split_whitespace()
                .filter_map(|p| p.parse().ok())
                .collect::<Vec<i32>>()
        })
        .collect()
}
