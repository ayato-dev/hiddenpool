//! The process that keeps the files of a disposable profile in memory (09 §8): this program under
//! another task.

use std::path::Path;
use std::process::ExitCode;

use crate::app::LOG_ENV;
use crate::logging;

pub fn run(folder: &Path) -> ExitCode {
    // First of all: what the profile keeps is about to appear in the memory.
    let wer = hp_platform::dumps::no_heap_in_reports();
    // It has no log of its own, which would tell when the profile was open. The program puts what
    // it says into the common one.
    logging::init_spoken(std::env::var(LOG_ENV).ok().as_deref());
    if let Err(error) = wer {
        tracing::warn!(%error, "crash reports may include the process heap");
    }
    hp_platform::process::end_after_others();
    match hp_memfs::keep(folder, hp_memfs::PATIENCE) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "a folder does not get its memory");
            ExitCode::FAILURE
        }
    }
}
