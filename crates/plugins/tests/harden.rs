//! Härtung des Scanner Prozesses: Grenzen und Aufräumen verwaister Nachkommen.
//!
//! `kill_descendants` und `harden_scanner` wirken auf den ganzen Prozess. Die Tests starten sich
//! deshalb selbst als Kindprozess neu (`HARDEN_HELPER=<modus>`) und lesen dessen Ausgabe.
#![cfg(target_os = "linux")]

use std::process::Command;
use std::time::{Duration, Instant};

use rustdaw_plugins::harden::{cpu_limit_secs, harden_scanner, kill_descendants};
use rustix::process::{Resource, getrlimit};

/// Startet dieses Test Programm erneut und lässt nur `helper_entry` im Modus `mode` laufen.
fn run_helper(mode: &str) -> String {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "helper_entry", "--nocapture", "--test-threads=1"])
        .env("HARDEN_HELPER", mode)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "Helfer {mode}: {:?} {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Wert hinter `key=` in der Ausgabe des Helfers.
fn field<'a>(out: &'a str, key: &str) -> &'a str {
    out.lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("{key} fehlt in {out:?}"))
}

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

/// Kindprozess: tut je nach `HARDEN_HELPER` etwas und gibt `schlüssel=wert` Zeilen aus. Läuft in
/// der normalen Testsuite ohne Variable als leerer Test.
#[test]
fn helper_entry() {
    let Ok(mode) = std::env::var("HARDEN_HELPER") else {
        return;
    };
    // Der Test Läufer hängt "test helper_entry ... " ohne Zeilenumbruch davor.
    println!();
    match mode.as_str() {
        "descendants" => {
            assert!(harden_scanner(Some(Duration::from_secs(10))).is_empty());
            // `setsid` löst den Enkel aus Gruppe und Sitzung, die Shell endet sofort: der Enkel
            // ist verwaist und gehört dank Subreaper nun diesem Prozess.
            let out = Command::new("sh")
                .args(["-c", "setsid sleep 30 >/dev/null 2>&1 </dev/null & echo $!"])
                .output()
                .unwrap();
            let pid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            std::thread::sleep(Duration::from_millis(200));
            kill_descendants();
            println!("pid={pid}");
        }
        "limits" => {
            assert!(harden_scanner(Some(Duration::from_secs(10))).is_empty());
            let fsize = getrlimit(Resource::Fsize);
            let cpu = getrlimit(Resource::Cpu);
            let core = getrlimit(Resource::Core);
            let address = getrlimit(Resource::As);
            println!("fsize={:?}/{:?}", fsize.current, fsize.maximum);
            println!("cpu={:?}/{:?}", cpu.current, cpu.maximum);
            println!("core={:?}/{:?}", core.current, core.maximum);
            println!("as={:?}", address.maximum);
            println!("nnp={}", rustix::thread::no_new_privs().unwrap());
        }
        other => panic!("unbekannter Modus {other}"),
    }
}

#[test]
fn orphaned_setsid_grandchild_is_killed() {
    let out = run_helper("descendants");
    let pid = field(&out, "pid");
    assert!(!pid.is_empty());
    assert!(gone(pid), "Enkel {pid} lebt noch");
}

#[test]
fn limits_and_no_new_privs_are_set() {
    let out = run_helper("limits");
    assert_eq!(field(&out, "fsize"), "Some(67108864)/Some(67108864)");
    assert_eq!(field(&out, "core"), "Some(0)/Some(0)");
    let secs = cpu_limit_secs(Some(Duration::from_secs(10)));
    assert_eq!(field(&out, "cpu"), format!("Some({secs})/Some({secs})"));
    assert_eq!(field(&out, "as"), "Some(8589934592)");
    assert_eq!(field(&out, "nnp"), "true");
}

#[test]
fn cpu_limit_follows_the_timeout_with_a_margin() {
    assert_eq!(cpu_limit_secs(Some(Duration::from_secs(15))), 20);
    assert_eq!(cpu_limit_secs(Some(Duration::from_millis(1500))), 7);
    assert_eq!(cpu_limit_secs(None), 120);
}
