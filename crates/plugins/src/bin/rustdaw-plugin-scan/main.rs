//! Scanner Prozess, siehe `linux.rs`. Anderswo gibt es ihn noch nicht (ADR 0078).

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("rustdaw-plugin-scan läuft bisher nur unter Linux");
    std::process::ExitCode::FAILURE
}
