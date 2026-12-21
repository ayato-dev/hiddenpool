//! `hiddenpool`: the application and its command line client.
// A window program: started from Explorer it must not flash a console. The command line goes
// through `hiddenpool-console` (01 §7.8). Debug builds keep the console for the log.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    hp_app::run()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    use std::io::Write;

    let _ = writeln!(std::io::stderr(), "HiddenPool runs on Windows only.");
    std::process::ExitCode::FAILURE
}
