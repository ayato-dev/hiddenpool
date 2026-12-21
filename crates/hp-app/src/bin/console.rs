//! `hiddenpool` for terminals: see `hp_app::run_in_console`.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    hp_app::run_in_console()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}
