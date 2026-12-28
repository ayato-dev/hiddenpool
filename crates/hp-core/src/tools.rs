//! Programs of others that some ways need (03 §12). They come by themselves as soon as the
//! first such way is saved.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use hp_domain::engine::{EngineState, EngineVersion, InstallProblem};
use hp_domain::extension::compare_versions;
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

    /// Deletes what an earlier version of HiddenPool went by, once the one of the list is here. A
    /// program that still runs stays until the next time.
    pub async fn drop_old(&self) {
        let list = self.list().await;
        let is_replaced = |old: &EngineVersion| {
            let mut new = list.iter().filter(|new| new.recommended);
            new.any(|new| new.engine == old.engine && new.state == EngineState::Installed)
        };
        for tool in list.iter().filter(|t| !t.recommended && is_replaced(t)) {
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

    /// Something that belongs to the program is gone. What is left works as well as it can until
    /// the program is here once more.
    pub fn bring_anew(&self, program: &EngineId) {
        if let Some(new) = self.packages.index().recommended(program) {
            self.begin(program, &new.version);
        }
    }

    /// Waits until the program is here, in the version of the list or in one before it. Asks for it
    /// first when nobody has.
    pub async fn ready(&self, program: Option<EngineId>) -> Result<(), LaunchProblem> {
        let Some(program) = program else {
            return Ok(());
        };
        let (mut asked, mut has_looked) = (false, false);
        let mut last = (EngineState::Available, Instant::now());
        loop {
            let list = self.list().await;
            let tool = list.iter().find(|t| t.engine == program && t.recommended);
            let tool = tool.ok_or(LaunchProblem::Internal)?;
            if tool.state != last.0 {
                last = (tool.state, Instant::now());
            }
            // Reads whole programs, so once is enough: only the new one can come while this waits.
            let is_here = tool.state == EngineState::Installed
                || !has_looked && self.fit(&program).await.is_some();
            if is_here {
                return Ok(());
            }
            has_looked = true;
            match tool.state {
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

    /// The SHA-256 of the program itself, as the list of programs tells it.
    pub fn sum(&self, program: &EngineId) -> Option<String> {
        let tool = self.packages.index().recommended(program)?;
        tool.file()?.executable_sha256.clone()
    }

    /// Deletes a program that has done all it was here for.
    pub async fn forget(&self, program: &EngineId) {
        let tool = self.packages.index().recommended(program);
        if let Some(tool) = tool
            && let Err(error) = self.packages.remove(program, &tool.version).await
        {
            tracing::warn!(%error, "a program stays although nobody needs it");
        }
    }

    /// The program itself, if it is what was installed. Any other is brought anew, but it is
    /// [`Self::ready`] that waits for it: the download may need the way that asks here. Until the
    /// version of the list is here, the one before it does its work.
    pub async fn path(&self, program: EngineId) -> Result<PathBuf, LaunchProblem> {
        let new = self.packages.index().recommended(&program);
        let new = &new.ok_or(LaunchProblem::Internal)?.version;
        let found = self.fit(&program).await;
        if found.as_ref().is_none_or(|(version, _)| version != new) {
            self.begin(&program, new);
        }
        let reason = InstallProblem::Damaged;
        let (_, path) = found.ok_or(LaunchProblem::NoProgram { reason })?;
        Ok(path)
    }

    /// The version of the list, or the newest one before it, whichever is what was installed.
    async fn fit(&self, program: &EngineId) -> Option<(VersionId, PathBuf)> {
        let (packages, program) = (self.packages.clone(), program.clone());
        let look = move || {
            let mut tools = packages.list();
            tools.retain(|tool| tool.engine == program);
            tools.sort_by(|a, b| {
                let newest = compare_versions(b.version.as_str(), a.version.as_str());
                b.recommended.cmp(&a.recommended).then(newest)
            });
            tools.into_iter().find_map(|tool| {
                let path = packages.trusted_executable(&program, &tool.version);
                let path = path.inspect_err(|error| {
                    tracing::error!(%error, "a program is not fit for use");
                });
                Some((tool.version, path.ok()?))
            })
        };
        tokio::task::spawn_blocking(look).await.ok().flatten()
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

    /// The version of the list.
    const NEW: &str = "158.0";
    const OLD: &str = "157.0";

    /// The program in these versions. Nobody answers where it could be downloaded.
    fn tools(folder: &Path, versions: &[&str]) -> ToolsService {
        let program = folder.join("program");
        std::fs::write(&program, "program").unwrap();
        for version in versions {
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
        let tools = tools(folder.path(), &[NEW]);
        let path = tools.path(PROGRAM).await.unwrap();
        assert_eq!(state(&tools).await, EngineState::Installed);
        std::fs::write(&path, "malware").unwrap();
        let damaged = LaunchProblem::NoProgram {
            reason: InstallProblem::Damaged,
        };
        assert_eq!(tools.path(PROGRAM).await, Err(damaged));
        assert_ne!(state(&tools).await, EngineState::Installed);
        // Whoever asks again waits for the new one, though this one is as long as it was.
        let ready = tokio::time::timeout(2 * LOOK_EVERY, tools.ready(Some(PROGRAM)));
        assert_ne!(ready.await, Ok(Ok(())));
    }

    #[tokio::test]
    async fn a_program_that_was_taken_away_is_not_here() {
        let folder = tempfile::tempdir().unwrap();
        let tools = tools(folder.path(), &[OLD, NEW]);
        assert_eq!(tools.ready(Some(PROGRAM)).await, Ok(()));
        std::fs::remove_file(tools.path(PROGRAM).await.unwrap()).unwrap();
        assert_eq!(state(&tools).await, EngineState::Available);
    }

    #[tokio::test]
    async fn a_program_works_while_it_is_brought_anew() {
        let folder = tempfile::tempdir().unwrap();
        let tools = tools(folder.path(), &[NEW]);
        tools.bring_anew(&PROGRAM);
        assert_ne!(state(&tools).await, EngineState::Installed);
        assert_eq!(tools.ready(Some(PROGRAM)).await, Ok(()));
        assert!(tools.path(PROGRAM).await.is_ok());
    }

    #[tokio::test]
    async fn only_the_version_of_the_list_stays() {
        let folder = tempfile::tempdir().unwrap();
        let tools = tools(folder.path(), &[OLD, NEW]);
        tools.drop_old().await;
        let versions = folder.path().join(PROGRAM.as_str());
        assert!(!versions.join(OLD).exists());
        assert!(tools.path(PROGRAM).await.is_ok());
    }

    /// It may be the very one the new version is downloaded through.
    #[tokio::test]
    async fn an_old_program_works_until_the_new_one_is_here() {
        let folder = tempfile::tempdir().unwrap();
        let tools = tools(folder.path(), &[OLD]);
        tools.drop_old().await;
        assert_eq!(tools.ready(Some(PROGRAM)).await, Ok(()));
        let path = tools.path(PROGRAM).await.unwrap();
        assert!(path.starts_with(folder.path().join(PROGRAM.as_str()).join(OLD)));
        // The new one is on its way.
        assert_ne!(state(&tools).await, EngineState::Available);
    }
}
