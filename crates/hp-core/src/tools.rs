//! Programs of others that some ways need (03 §12). They come by themselves as soon as the
//! first such way is saved.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use hp_domain::engine::{EngineState, EngineVersion, InstallProblem};
use hp_domain::profile::{EngineId, VersionId};
use hp_domain::route::RouteCard;
use hp_domain::session::LaunchProblem;
use hp_engines::Packages;

const LOOK_EVERY: Duration = Duration::from_millis(300);
/// Nobody waits for a download that does not move. It goes on by itself all the same.
const PATIENCE: Duration = Duration::from_secs(10);

/// A cheap handle; clones share one state.
#[derive(Debug, Clone)]
pub(crate) struct ToolsService {
    packages: Packages,
}

impl ToolsService {
    pub fn new(packages: Packages) -> Self {
        Self { packages }
    }

    /// The programs and what is happening to them. One that an antivirus has taken away is not
    /// here, whatever the rest of its folder says.
    pub async fn list(&self) -> Vec<EngineVersion> {
        let packages = self.packages.clone();
        let list = tokio::task::spawn_blocking(move || {
            let mut list = packages.list();
            for tool in &mut list {
                if tool.state == EngineState::Installed
                    && !packages.is_in_place(&tool.engine, &tool.version)
                {
                    tool.state = EngineState::Available;
                }
            }
            list
        });
        list.await.unwrap_or_default()
    }

    /// Deletes what an earlier version of HiddenPool went by. A program that still runs stays
    /// until the next time.
    pub async fn drop_old(&self) {
        for tool in self.list().await.iter().filter(|tool| !tool.recommended) {
            if let Err(error) = self.packages.remove(&tool.engine, &tool.version).await {
                tracing::info!(%error, "an old program stays");
            }
        }
    }

    /// Begins to bring the programs that these routes need and that are not here.
    pub async fn bring_for(&self, routes: &[RouteCard]) {
        let list = self.list().await;
        for tool in list.iter().filter(|tool| tool.recommended) {
            let is_needed = routes
                .iter()
                .any(|route| route.way.program().as_ref() == Some(&tool.engine));
            if is_needed && tool.state != EngineState::Installed {
                self.begin(&tool.engine, &tool.version);
            }
        }
    }

    /// Waits until the program is here. Asks for it first when nobody has.
    pub async fn ready(&self, program: Option<EngineId>) -> Result<(), LaunchProblem> {
        let Some(program) = program else {
            return Ok(());
        };
        let mut asked = false;
        let mut last = (EngineState::Available, Instant::now());
        loop {
            let list = self.list().await;
            let tool = list.iter().find(|t| t.engine == program && t.recommended);
            let tool = tool.ok_or(LaunchProblem::Internal)?;
            if tool.state != last.0 {
                last = (tool.state, Instant::now());
            }
            match tool.state {
                EngineState::Installed => return Ok(()),
                state if state.is_busy() && last.1.elapsed() < PATIENCE => {}
                EngineState::Failed(reason) if asked => {
                    return Err(LaunchProblem::NoProgram { reason });
                }
                _ if asked => {
                    let reason = InstallProblem::Network;
                    return Err(LaunchProblem::NoProgram { reason });
                }
                _ => {
                    self.begin(&tool.engine, &tool.version);
                    asked = true;
                }
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// The program itself, if it is what was installed. Any other is brought anew, but it is
    /// [`Self::ready`] that waits for it: the download may need the way that asks here.
    pub async fn path(&self, program: EngineId) -> Result<PathBuf, LaunchProblem> {
        let tool = self.packages.index().recommended(&program);
        let version = tool.ok_or(LaunchProblem::Internal)?.version.clone();
        let packages = self.packages.clone();
        let about = (program.clone(), version.clone());
        let found =
            tokio::task::spawn_blocking(move || packages.trusted_executable(&about.0, &about.1));
        let found = found.await.map_err(|_| LaunchProblem::Internal)?;
        found.map_err(|error| {
            tracing::error!(%error, "a program is not fit for use");
            self.begin(&program, &version);
            let reason = InstallProblem::Damaged;
            LaunchProblem::NoProgram { reason }
        })
    }

    fn begin(&self, program: &EngineId, version: &VersionId) {
        if let Err(error) = self.packages.install(program, version) {
            tracing::error!(%error, "a program cannot be brought");
        }
    }
}

#[cfg(all(test, feature = "test-support"))]
#[allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use hp_engines::{EngineIndex, Line, Opening, WayOut};
    use tokio_util::sync::CancellationToken;

    use super::*;

    struct Straight;

    impl WayOut for Straight {
        fn open(&self) -> Opening<'_> {
            Box::pin(async { Line::straight(CancellationToken::new()) })
        }
    }

    const PROGRAM: EngineId = EngineId::CAMOUCAT;

    /// The program in the version of the list and in an older one. Nobody answers where it could
    /// be downloaded.
    fn tools(folder: &Path) -> ToolsService {
        let program = folder.join("program");
        std::fs::write(&program, "program").unwrap();
        for version in ["157.0", "158.0"] {
            Packages::pretend_installed(folder, &PROGRAM, version, &program).unwrap();
        }
        let (index, downloads) = (EngineIndex::sample().unwrap(), folder.join("downloads"));
        let way = Arc::new(Straight);
        ToolsService::new(Packages::new(index, folder.into(), downloads, way, || {}))
    }

    async fn state(tools: &ToolsService) -> EngineState {
        let list = tools.list().await;
        let tool = list.iter().find(|t| t.engine == PROGRAM && t.recommended);
        tool.unwrap().state
    }

    #[tokio::test]
    async fn a_program_that_was_changed_is_brought_anew() {
        let folder = tempfile::tempdir().unwrap();
        let tools = tools(folder.path());
        let path = tools.path(PROGRAM).await.unwrap();
        assert_eq!(state(&tools).await, EngineState::Installed);
        std::fs::write(&path, "malware").unwrap();
        let damaged = LaunchProblem::NoProgram {
            reason: InstallProblem::Damaged,
        };
        assert_eq!(tools.path(PROGRAM).await, Err(damaged));
        assert_ne!(state(&tools).await, EngineState::Installed);
    }

    #[tokio::test]
    async fn a_program_that_was_taken_away_is_not_here() {
        let folder = tempfile::tempdir().unwrap();
        let tools = tools(folder.path());
        assert_eq!(tools.ready(Some(PROGRAM)).await, Ok(()));
        std::fs::remove_file(tools.path(PROGRAM).await.unwrap()).unwrap();
        assert_eq!(state(&tools).await, EngineState::Available);
    }

    #[tokio::test]
    async fn only_the_version_of_the_list_stays() {
        let folder = tempfile::tempdir().unwrap();
        let tools = tools(folder.path());
        tools.drop_old().await;
        let versions = folder.path().join(PROGRAM.as_str());
        assert!(!versions.join("157.0").exists());
        assert!(tools.path(PROGRAM).await.is_ok());
    }
}
