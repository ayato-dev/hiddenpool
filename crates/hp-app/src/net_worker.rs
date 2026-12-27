//! The network process of one route (03 §2): this program under another task. Everything about
//! the route comes through the standard input.

use std::process::ExitCode;

use hp_net::worker::{self, WorkerExit};

use crate::app::LOG_ENV;
use crate::logging;

/// Its work is waiting; hundreds of these may run at once.
const THREADS: usize = 2;

pub fn run() -> ExitCode {
    // First of all: passwords are about to appear in the memory.
    let wer = hp_platform::dumps::no_heap_in_reports();
    let files = hp_platform::files::open_as_many_as_allowed();
    let init = match worker::read_init(std::io::stdin()) {
        Ok(init) => init,
        Err(error) => {
            crate::output::err(&format!("a network process was told nothing: {error}"));
            return ExitCode::from(WorkerExit::BadInit as u8);
        }
    };
    let env = std::env::var(LOG_ENV).ok();
    let log = logging::init_worker(&init.logs, &init.route_id.to_string(), env.as_deref());
    if let Err(error) = &log {
        crate::output::err(&format!("a network process has no log: {error:#}"));
    }
    if let Err(error) = wer {
        tracing::warn!(%error, "crash reports may include the process heap");
    }
    if let Err(error) = files {
        tracing::warn!(%error, "only a few files can be open at once");
    }
    tracing::info!(worker = %init.worker_id, "the network is up");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(THREADS)
        .thread_name("hp-net")
        .enable_all()
        .build();
    let exit = match runtime {
        Ok(runtime) => runtime.block_on(worker::run(init)),
        Err(error) => {
            tracing::error!(%error, "cannot start the runtime");
            WorkerExit::BadInit
        }
    };
    tracing::info!(?exit, "the network is down");
    ExitCode::from(exit as u8)
}
