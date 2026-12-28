//! For the tests: `keeper <folder> <patience in milliseconds>` is what the program itself is for
//! such a folder.
#![allow(clippy::print_stderr, reason = "a program for tests")]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    use std::path::PathBuf;
    use std::time::Duration;

    let mut args = std::env::args_os().skip(1);
    let folder = args.next().map(PathBuf::from);
    let patience = args.next().and_then(|text| text.to_str()?.parse().ok());
    let (Some(folder), Some(patience)) = (folder, patience) else {
        return ExitCode::from(2);
    };
    match hp_memfs::keep(&folder, Duration::from_millis(patience)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    ExitCode::FAILURE
}
