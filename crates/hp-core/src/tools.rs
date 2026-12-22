//! Programs of others that some ways need (03 §12). They come by themselves as soon as the
//! first such way is saved.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use hp_domain::engine::{EngineState, EngineVersion, InstallProblem};
use hp_domain::profile::EngineId;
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

    /// The programs and what is happening to them.
    pub async fn list(&self) -> Vec<EngineVersion> {
        let packages = self.packages.clone();
        let list = tokio::task::spawn_blocking(move || packages.list()).await;
        list.unwrap_or_default()
    }

    /// Begins to bring the programs that these routes need and that are not here.
    pub async fn bring_for(&self, routes: &[RouteCard]) {
        let list = self.list().await;
        for tool in list.iter().filter(|tool| tool.recommended) {
            let is_needed = routes
                .iter()
                .any(|route| route.way.program().as_ref() == Some(&tool.engine));
            if is_needed && tool.state != EngineState::Installed {
                self.begin(tool);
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
                    self.begin(tool);
                    asked = true;
                }
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// The program itself, if it is what was installed.
    pub async fn path(&self, program: EngineId) -> Result<PathBuf, LaunchProblem> {
        let packages = self.packages.clone();
        let found = tokio::task::spawn_blocking(move || {
            let tool = packages.index().recommended(&program);
            tool.map(|tool| packages.trusted_executable(&program, &tool.version))
        });
        match found.await {
            Ok(Some(Ok(path))) => Ok(path),
            Ok(Some(Err(error))) => {
                tracing::error!(%error, "a program is not fit for use");
                let reason = InstallProblem::Damaged;
                Err(LaunchProblem::NoProgram { reason })
            }
            _ => Err(LaunchProblem::Internal),
        }
    }

    fn begin(&self, tool: &EngineVersion) {
        if let Err(error) = self.packages.install(&tool.engine, &tool.version) {
            tracing::error!(%error, "a program cannot be brought");
        }
    }
}
