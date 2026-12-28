//! Disposable profiles whose data are only in the memory of the computer (09 §8). A Mac can do
//! that itself. On Windows it takes a driver of others, which comes as the programs of ways do, but
//! only when the person has asked for it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hp_domain::engine::InstallProblem;
use hp_domain::memory::InMemory;
use hp_domain::profile::EngineId;
use hp_domain::session::LaunchProblem;
use hp_platform::memory::{Keeper, NotCovered, cover, install_driver, offer};
use hp_platform::process::{SpawnSpec, environment_without};
use tokio::sync::Mutex;

use crate::app_env::AppEnv;
use crate::error::CoreError;
use crate::tools::ToolsService;

/// A cheap handle; clones share one state.
#[derive(Debug, Clone)]
pub(crate) struct MemoryService {
    /// The program that becomes the process with the files.
    program: PathBuf,
    /// Where the profiles are.
    profiles: PathBuf,
    tools: ToolsService,
    /// Windows installs one thing at a time.
    installing: Arc<Mutex<()>>,
    /// It has installed the driver, and begins to use it only after a restart.
    awaits_restart: Arc<AtomicBool>,
}

impl MemoryService {
    pub fn new(env: &AppEnv, tools: ToolsService) -> Self {
        Self {
            program: env.exe.clone(),
            profiles: env.roots.profiles.clone(),
            tools,
            installing: Arc::default(),
            awaits_restart: Arc::default(),
        }
    }

    pub async fn status(&self) -> Result<InMemory, CoreError> {
        let profiles = self.profiles.clone();
        let status = tokio::task::spawn_blocking(move || offer(&profiles)).await?;
        let is_needed = matches!(status, InMemory::NeedsDriver | InMemory::OldDriver);
        Ok(
            if is_needed && self.awaits_restart.load(Ordering::Relaxed) {
                InMemory::NeedsRestart
            } else {
                status
            },
        )
    }

    /// Lays memory over the empty `folder` of a profile. `None`: nobody has to look after the files,
    /// because the system does, or because they are on the disk.
    pub async fn cover(&self, folder: &Path) -> Result<Option<Keeper>, NotCovered> {
        let keeper = SpawnSpec {
            program: self.program.clone(),
            args: vec!["memfs".into(), "--folder".into(), OsString::from(folder)],
            env: environment_without(|_| false),
        };
        cover(folder, keeper).await
    }

    /// Brings the driver and lets Windows install it. Tells how it is with it now: the person may have
    /// said no, and an old one that was in use goes only with a restart.
    pub async fn install_driver(&self) -> Result<InMemory, CoreError> {
        const DRIVER: EngineId = EngineId::WINFSP;
        let _alone = self.installing.lock().await;
        let status = self.status().await?;
        if !matches!(status, InMemory::NeedsDriver | InMemory::OldDriver) {
            return Ok(status);
        }
        let no_driver = |problem| match problem {
            LaunchProblem::NoProgram { reason } => CoreError::Driver(reason),
            _ => CoreError::Driver(InstallProblem::Damaged),
        };
        self.tools.ready(Some(DRIVER)).await.map_err(no_driver)?;
        let installer = self.tools.path(DRIVER).await.map_err(no_driver)?;
        let sum = self.tools.sum(&DRIVER).unwrap_or_default();
        let installed =
            tokio::task::spawn_blocking(move || install_driver(&installer, &sum)).await?;
        self.tools.forget(&DRIVER).await;
        let awaits_restart = installed.map_err(|error| {
            tracing::error!(%error, "the driver is not installed");
            CoreError::Driver(InstallProblem::Damaged)
        })?;
        self.awaits_restart.store(awaits_restart, Ordering::Relaxed);
        self.status().await
    }
}
