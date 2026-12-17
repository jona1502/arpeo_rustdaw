//! Der echte Scanner Prozess `rustdaw-plugin-scan` hinter `run_scan` und `refresh`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rustdaw_plugins::cache::ScanCache;
use rustdaw_plugins::catalog::refresh;
use rustdaw_plugins::discover::{default_clap_search_paths, find_clap_files};
use rustdaw_plugins::scanner::{DEFAULT_TIMEOUT, ScanCommand, ScanFailure, run_scan};

fn scanner() -> ScanCommand {
    ScanCommand::new(env!("CARGO_BIN_EXE_rustdaw-plugin-scan"))
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rustdaw-scanbin-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_file_that_is_no_clap_fails_with_code_2_and_gets_blocked() {
    let dir = temp_dir("fake");
    let fake = dir.join("fake.clap");
    std::fs::write(&fake, b"kein ELF").unwrap();
    let got = run_scan(&scanner(), &fake, Duration::from_secs(10));
    assert!(
        matches!(got, Err(ScanFailure::Exited { code: Some(2), .. })),
        "{got:?}"
    );
    let mut cache = ScanCache::new();
    let report = refresh(&mut cache, std::slice::from_ref(&fake), |p| {
        run_scan(&scanner(), p, Duration::from_secs(10))
    });
    assert_eq!(report.newly_blocked.len(), 1);
    assert_eq!(cache.blocked()[0].0, fake);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "implemented in next commit"]
fn wrong_usage_is_exit_code_64() {
    for args in [
        &[][..],
        &["/p/x.clap"],
        &["--out", "/tmp/x"],
        &["--timeout-ms", "abc", "--out", "/tmp/x", "/p/x.clap"],
        &["--out", "/tmp/x", "/p/a.clap", "/p/b.clap"],
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_rustdaw-plugin-scan"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(64), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}

/// Scannt die installierten CLAP Plugins dieses Rechners. Hängt vom Rechner ab, daher nur von
/// Hand: `cargo test -p rustdaw-plugins --test scan_bin -- --ignored --nocapture`.
#[test]
#[ignore = "hängt von installierten CLAP Plugins ab"]
fn scans_the_installed_clap_plugins() {
    let files = find_clap_files(&default_clap_search_paths());
    let mut cache = ScanCache::new();
    let report = refresh(&mut cache, &files, |p: &Path| {
        run_scan(&scanner(), p, DEFAULT_TIMEOUT)
    });
    for info in cache.plugins() {
        println!(
            "{:?} {} {} {:?}",
            info.kind(),
            info.id,
            info.name,
            info.path
        );
    }
    for (path, reason) in cache.blocked() {
        println!("gesperrt {path:?}: {reason}");
    }
    println!("{report:?}");
    assert_eq!(report.scanned, files.len());
}
