//! Gets versions of the browsers onto this computer and off it (02 §5.5).
//!
//! What is installed is told by the receipts on the disk and what is half downloaded by the
//! files of the downloads, so nothing has to be remembered between two runs of the program.

pub(crate) mod download;
mod receipt;
mod signature;
mod unpack;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use hp_domain::engine::{EngineState, EngineVersion, InstallProblem};
use hp_domain::extension::compare_versions;
use hp_domain::profile::{EngineId, VersionId};
use hp_platform::files::{flush, patiently, remove};
use hp_platform::os::free_space;
use hp_platform::process::is_run_from;
use hp_platform::sync::lock;
use tokio::sync::{Semaphore, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::index::{EngineIndex, IndexEntry, IndexFile};
use crate::ours::{PART, STAGING, TRASH, is_download};
use crate::way_out::{Line, NoLine, WayOut};
use receipt::Receipt;
pub use receipt::is_installation;
use unpack::{Contents, Unpacked};

/// The folder of the browsers. With such an ending a Mac does not offer the programs inside when
/// somebody looks for a browser of their own.
pub const ENGINES: &str = if cfg!(target_os = "macos") {
    "engines.noindex"
} else {
    "engines"
};
/// Downloads at the same time: more would only share the line.
const DOWNLOADS: usize = 2;
/// Kept free on the disk after unpacking.
const RESERVE: u64 = 1024 * 1024 * 1024;
/// Progress is told this often.
const TELL_EVERY: Duration = Duration::from_millis(250);
/// An unfinished download nobody came back to.
const FORGOTTEN: Duration = Duration::from_hours(14 * 24);

/// Why an installation ended before its end.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Failure {
    #[error("stopped")]
    Stopped,
    #[error("no connection: {0}")]
    Network(String),
    #[error("no connection through the proxy: {0}")]
    Proxy(String),
    #[error("the server refused with {0}")]
    Refused(u16),
    #[error("this is not the file of the list")]
    WrongFile,
    #[error("the archive is not safe: {0}")]
    UnsafeArchive(&'static str),
    #[error("cannot read the archive: {0}")]
    Archive(#[from] zip::result::ZipError),
    #[error("{needed} bytes are needed")]
    NoSpace { needed: u64 },
    #[error("the files are not what was installed")]
    Damaged,
    #[error("a browser runs from the folder")]
    InUse,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Receipt(#[from] serde_json::Error),
    #[error("a task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
}

impl From<reqwest::Error> for Failure {
    fn from(error: reqwest::Error) -> Self {
        // The address is ours and is in the log already.
        let error = error.without_url();
        let mut text = error.to_string();
        let mut cause = std::error::Error::source(&error);
        while let Some(next) = cause {
            text = format!("{text}: {next}");
            cause = next.source();
        }
        Self::Network(text)
    }
}

impl From<NoLine> for Failure {
    fn from(NoLine { cause, is_proxied }: NoLine) -> Self {
        if is_proxied {
            Self::Proxy(cause)
        } else {
            Self::Network(cause)
        }
    }
}

impl Failure {
    /// The same failure, knowing which way the attempt went.
    pub(crate) fn along(self, line: &Line) -> Self {
        match self {
            Self::Network(cause) if line.is_proxied => Self::Proxy(cause),
            other => other,
        }
    }

    /// `None` when somebody wanted it to stop.
    pub(crate) fn problem(&self) -> Option<InstallProblem> {
        Some(match self {
            Self::Stopped => return None,
            Self::Network(_) => InstallProblem::Network,
            Self::Proxy(_) => InstallProblem::Proxy,
            Self::Refused(_) => InstallProblem::Refused,
            Self::WrongFile | Self::UnsafeArchive(_) | Self::Archive(_) => {
                InstallProblem::WrongFile
            }
            Self::NoSpace { needed } => InstallProblem::NoSpace { needed: *needed },
            Self::Damaged => InstallProblem::Damaged,
            Self::InUse => InstallProblem::InUse,
            Self::Io(_) | Self::Receipt(_) | Self::Task(_) => InstallProblem::Disk,
        })
    }

    /// What has been downloaded cannot be of use any more.
    fn spoils_the_download(&self) -> bool {
        matches!(
            self,
            Self::WrongFile | Self::UnsafeArchive(_) | Self::Archive(_)
        )
    }
}

/// Why a request was not taken up.
#[derive(Debug, thiserror::Error)]
pub enum PackagesError {
    #[error("there is no version {version} of {engine} for this computer")]
    Unknown {
        engine: EngineId,
        version: VersionId,
    },
    #[error("{engine} {version} is not installed")]
    NotInstalled {
        engine: EngineId,
        version: VersionId,
    },
    #[error("{engine} {version} is busy")]
    Busy {
        engine: EngineId,
        version: VersionId,
    },
    #[error("the program of {engine} {version} is not what was installed")]
    Damaged {
        engine: EngineId,
        version: VersionId,
    },
    #[error("the files of {engine} {version} are in use")]
    InUse {
        engine: EngineId,
        version: VersionId,
    },
}

type Key = (EngineId, VersionId);

/// What has happened to a version since the program started.
struct Job {
    state: EngineState,
    stop: CancellationToken,
    /// Delete the half of the file when it stops.
    discard: bool,
}

struct Inner {
    index: EngineIndex,
    engines: PathBuf,
    downloads: PathBuf,
    way_out: Arc<dyn WayOut>,
    slots: Semaphore,
    jobs: Mutex<HashMap<Key, Job>>,
    told: Mutex<Instant>,
    on_change: Box<dyn Fn() + Send + Sync>,
    ended: watch::Sender<()>,
}

/// A cheap handle; clones share one state. Its methods need a tokio runtime.
#[derive(Clone)]
pub struct Packages {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Packages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Packages").finish_non_exhaustive()
    }
}

impl Packages {
    /// `engines` holds the versions, `downloads` the archives on their way. `on_change` is
    /// called whenever [`Self::list`] would answer something else.
    pub fn new(
        index: EngineIndex,
        engines: PathBuf,
        downloads: PathBuf,
        way_out: Arc<dyn WayOut>,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                index,
                engines,
                downloads,
                way_out,
                slots: Semaphore::new(DOWNLOADS),
                jobs: Mutex::new(HashMap::new()),
                told: Mutex::new(Instant::now()),
                on_change: Box::new(on_change),
                ended: watch::Sender::new(()),
            }),
        }
    }

    #[must_use]
    pub fn index(&self) -> &EngineIndex {
        &self.inner.index
    }

    /// Every version that can be had or is there. The number of profiles is left at zero.
    /// Reads the disk.
    #[must_use]
    pub fn list(&self) -> Vec<EngineVersion> {
        let mut installed: BTreeMap<Key, Receipt> = receipt::installed(&self.inner.engines)
            .into_iter()
            .map(|(_, receipt)| ((receipt.engine.clone(), receipt.version.clone()), receipt))
            .collect();
        let mut versions: Vec<EngineVersion> = self
            .inner
            .index
            .entries()
            .iter()
            .filter_map(|entry| {
                let file = entry.file()?;
                let key = (entry.id.clone(), entry.version.clone());
                let receipt = installed.remove(&key);
                Some(EngineVersion {
                    engine: entry.id.clone(),
                    name: entry.name.clone(),
                    based_on: entry.based_on.clone(),
                    version: entry.version.clone(),
                    browser_version: entry.browser_version.clone(),
                    recommended: entry.recommended,
                    newer: self.newer(&entry.id, &entry.version),
                    source_url: entry.source_url.clone(),
                    license: entry.license.clone(),
                    download_size: file.size,
                    installed_size: file.unpacked_size,
                    profiles: 0,
                    state: self.state(&key, receipt.is_some(), file),
                })
            })
            .collect();
        // A version that has left the list still runs the profiles pinned to it.
        versions.extend(installed.into_iter().map(|(key, receipt)| EngineVersion {
            installed_size: receipt.size(),
            state: self.job_state(&key).unwrap_or(EngineState::Installed),
            newer: self.newer(&key.0, &key.1),
            engine: receipt.engine,
            name: receipt.name,
            based_on: receipt.based_on,
            version: receipt.version,
            browser_version: receipt.browser_version,
            recommended: false,
            source_url: receipt.source_url,
            license: receipt.license,
            download_size: 0,
            profiles: 0,
        }));
        versions
    }

    fn state(&self, key: &Key, installed: bool, file: &IndexFile) -> EngineState {
        if let Some(state) = self.job_state(key) {
            return state;
        }
        if installed {
            return EngineState::Installed;
        }
        match std::fs::metadata(self.part(key)) {
            Ok(part) if part.len() > 0 => EngineState::Paused {
                done: part.len().min(file.size),
            },
            _ => EngineState::Available,
        }
    }

    fn job_state(&self, key: &Key) -> Option<EngineState> {
        self.jobs().get(key).map(|job| job.state)
    }

    /// Whether something is going on with the version.
    #[must_use]
    pub fn is_busy(&self, engine: &EngineId, version: &VersionId) -> bool {
        let state = self.job_state(&(engine.clone(), version.clone()));
        state.is_some_and(EngineState::is_busy)
    }

    /// Hears of every end of the work with a version, a good or a bad one.
    #[must_use]
    pub fn ends(&self) -> watch::Receiver<()> {
        self.inner.ended.subscribe()
    }

    /// The program of an installed version, if it is the one that was installed. Reads the
    /// disk; asked before every start.
    pub fn trusted_executable(
        &self,
        engine: &EngineId,
        version: &VersionId,
    ) -> Result<PathBuf, PackagesError> {
        let key = (engine.clone(), version.clone());
        let receipt = self.receipt(&key).ok_or_else(|| not_installed(&key))?;
        let folder = self.folder(&key);
        let program = folder.join(&receipt.executable);
        let hash = unpack::hash_of(&program, &CancellationToken::new());
        match (hash, receipt.program()) {
            (Ok(hash), Some(expected)) if hash == expected.sha256 => Ok(program),
            _ => Err(PackagesError::Damaged {
                engine: key.0,
                version: key.1,
            }),
        }
    }

    /// The largest file of an installed version. Reads the disk.
    #[must_use]
    pub fn heaviest(&self, engine: &EngineId, version: &VersionId) -> Option<PathBuf> {
        let key = (engine.clone(), version.clone());
        let receipt = self.receipt(&key)?;
        let heaviest = receipt.files.iter().max_by_key(|file| file.size)?;
        Some(self.folder(&key).join(&heaviest.path))
    }

    /// Whether the program of an installed version is still there, and as long as it was. Only a
    /// look at the disk: [`Self::trusted_executable`] reads the whole file.
    #[must_use]
    pub fn is_in_place(&self, engine: &EngineId, version: &VersionId) -> bool {
        let key = (engine.clone(), version.clone());
        self.receipt(&key).is_some_and(|receipt| {
            let program = std::fs::metadata(self.folder(&key).join(&receipt.executable));
            let found = program.ok().map(|file| file.len());
            found.is_some() && found == receipt.program().map(|file| file.size)
        })
    }

    /// Whether the version can be brought or is there. Reads the disk.
    #[must_use]
    pub fn is_known(&self, engine: &EngineId, version: &VersionId) -> bool {
        let is_here = || self.receipt(&(engine.clone(), version.clone())).is_some();
        self.index().find(engine, version).is_some() || is_here()
    }

    /// Whether the version is gone from the list and newer than the one a profile would get in its
    /// place, so whoever has worked in it has to wait for a newer program.
    #[must_use]
    pub fn is_ahead(&self, engine: &EngineId, version: &VersionId) -> bool {
        let index = self.index();
        let is_newer = |entry: &IndexEntry| is_newer_browser(version, &entry.version);
        index.find(engine, version).is_none() && index.recommended(engine).is_some_and(is_newer)
    }

    /// The version new profiles get, for one that is pinned to an older one.
    #[must_use]
    pub fn newer(&self, engine: &EngineId, version: &VersionId) -> Option<VersionId> {
        let new = &self.index().recommended(engine)?.version;
        (new != version && !is_newer_browser(version, new)).then(|| new.clone())
    }

    /// The version for a profile that has none, or whose own one does not open here and has left
    /// the list, so that nobody can bring it any more. `None`: it can stay where it is, or has to.
    /// Reads the disk.
    #[must_use]
    pub fn successor(&self, engine: &EngineId, version: Option<&VersionId>) -> Option<VersionId> {
        let index = self.index();
        let is_good = |version| {
            index.find(engine, version).is_some()
                || self.trusted_executable(engine, version).is_ok()
        };
        if version.is_some_and(|version| is_good(version) || self.is_ahead(engine, version)) {
            return None;
        }
        Some(index.recommended(engine)?.version.clone())
    }

    /// The version of Chromium or Firefox inside an installed browser. Reads the disk.
    #[must_use]
    pub fn browser_version(&self, engine: &EngineId, version: &VersionId) -> Option<String> {
        let receipt = self.receipt(&(engine.clone(), version.clone()))?;
        Some(receipt.browser_version)
    }

    /// Puts a made-up version in place: a copy of `program` with a receipt.
    #[cfg(feature = "test-support")]
    pub fn pretend_installed(
        engines: &Path,
        engine: &EngineId,
        version: &str,
        program: &Path,
    ) -> std::io::Result<()> {
        let folder = engines.join(engine.as_str()).join(version);
        std::fs::create_dir_all(&folder)?;
        Self::pretend(&folder, engine, version, program, "browser.exe", None)
    }

    /// The same as programs of a Mac are: in a bundle, with one file that is larger than all others.
    #[cfg(feature = "test-support")]
    pub fn pretend_installed_in_bundle(
        engines: &Path,
        engine: &EngineId,
        version: &str,
        program: &Path,
    ) -> std::io::Result<()> {
        const HEAVY: &str = "Browser.app/Contents/Frameworks/Heavy";
        const DESCRIPTION: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>browser</string>
<key>CFBundleIconFile</key><string>app.icns</string></dict></plist>"#;
        let folder = engines.join(engine.as_str()).join(version);
        let contents = folder.join("Browser.app/Contents");
        for inside in ["Frameworks", "MacOS", "Resources"] {
            std::fs::create_dir_all(contents.join(inside))?;
        }
        std::fs::write(contents.join("Info.plist"), DESCRIPTION)?;
        std::fs::write(contents.join("Resources/app.icns"), "its own icon")?;
        let size = std::fs::metadata(program)?.len() + 1;
        std::fs::File::create(folder.join(HEAVY))?.set_len(size)?;
        let heavy = receipt::InstalledFile {
            path: HEAVY.to_owned(),
            size,
            sha256: String::new(),
        };
        let name = "Browser.app/Contents/MacOS/browser";
        Self::pretend(&folder, engine, version, program, name, Some(heavy))
    }

    /// Puts the `program` under this `name` into the `folder`, and a receipt.
    #[cfg(feature = "test-support")]
    fn pretend(
        folder: &Path,
        engine: &EngineId,
        version: &str,
        program: &Path,
        name: &str,
        other: Option<receipt::InstalledFile>,
    ) -> std::io::Result<()> {
        std::fs::copy(program, folder.join(name))?;
        let failed = |e: Failure| std::io::Error::other(e.to_string());
        let hash = unpack::hash_of(program, &CancellationToken::new()).map_err(failed)?;
        let text = |text: &str| text.to_owned();
        let program = receipt::InstalledFile {
            path: text(name),
            size: std::fs::metadata(program)?.len(),
            sha256: hash,
        };
        Receipt {
            engine: engine.clone(),
            name: text(engine.as_str()),
            based_on: text("Chromium"),
            version: text(version).try_into().map_err(std::io::Error::other)?,
            browser_version: text(version),
            license: text("MIT"),
            source_url: text("https://example.invalid"),
            executable: text(name),
            files: std::iter::once(program).chain(other).collect(),
            links: std::collections::BTreeMap::new(),
        }
        .write(folder)
        .map_err(failed)
    }

    /// Begins or goes on. Answers at once; asking for what is already going on is no error.
    pub fn install(&self, engine: &EngineId, version: &VersionId) -> Result<(), PackagesError> {
        let key = (engine.clone(), version.clone());
        let entry = self.inner.index.find(engine, version).cloned();
        let entry = entry.ok_or_else(|| unknown(&key))?;
        let Some(stop) = self.begin(&key, EngineState::Queued) else {
            return Ok(());
        };
        let this = self.clone();
        tokio::spawn(async move {
            let ended = this.bring(&key, &entry, &stop).await;
            this.end(&key, ended);
        });
        Ok(())
    }

    /// Stops a download; [`Self::install`] goes on from there.
    pub fn pause(&self, engine: &EngineId, version: &VersionId) {
        if let Some(job) = self.jobs().get(&(engine.clone(), version.clone())) {
            job.stop.cancel();
        }
    }

    /// Stops a download and forgets it.
    pub fn cancel(&self, engine: &EngineId, version: &VersionId) {
        let key = (engine.clone(), version.clone());
        let running = {
            let mut jobs = self.jobs();
            match jobs.get_mut(&key) {
                Some(job) if job.state.is_busy() => {
                    job.discard = true;
                    job.stop.cancel();
                    true
                }
                _ => {
                    jobs.remove(&key);
                    false
                }
            }
        };
        if !running {
            delete(&self.part(&key));
            self.tell();
        }
    }

    /// Compares the files with those that were installed.
    pub fn check(&self, engine: &EngineId, version: &VersionId) -> Result<(), PackagesError> {
        let key = (engine.clone(), version.clone());
        let receipt = self.receipt(&key).ok_or_else(|| not_installed(&key))?;
        let folder = self.folder(&key);
        let Some(stop) = self.begin(&key, EngineState::Checking) else {
            return Ok(());
        };
        let this = self.clone();
        tokio::spawn(async move {
            let checked = tokio::task::spawn_blocking(move || receipt.check(&folder, &stop)).await;
            this.end(&key, checked.unwrap_or_else(|e| Err(e.into())));
        });
        Ok(())
    }

    /// Whether anybody still needs the version is for the caller to know.
    pub async fn remove(
        &self,
        engine: &EngineId,
        version: &VersionId,
    ) -> Result<(), PackagesError> {
        let key = (engine.clone(), version.clone());
        if self.job_state(&key).is_some_and(EngineState::is_busy) {
            return Err(PackagesError::Busy {
                engine: key.0,
                version: key.1,
            });
        }
        if self.receipt(&key).is_none() {
            return Err(not_installed(&key));
        }
        let trash = self.beside(&key, TRASH);
        if let Err(e) = move_away(&self.folder(&key), &trash).await {
            let (engine, version) = key;
            tracing::info!(error = %e, %engine, %version, "a browser is in use");
            return Err(PackagesError::InUse { engine, version });
        }
        self.jobs().remove(&key);
        self.tell();
        tokio::task::spawn_blocking(move || delete(&trash));
        Ok(())
    }

    /// Deletes what an interrupted installation, removal or a forgotten download has left.
    /// Call once, before anything is installed. Works with the disk.
    pub fn tidy(&self) {
        for folder in receipt::leftovers(&self.inner.engines) {
            delete(&folder);
        }
        let parts = std::fs::read_dir(&self.inner.downloads);
        let parts = parts.into_iter().flatten().filter_map(Result::ok);
        for part in parts.filter(|part| part.file_name().to_str().is_some_and(is_download)) {
            let age = part
                .metadata()
                .and_then(|file| file.modified())
                .map(|changed| SystemTime::now().duration_since(changed));
            if matches!(age, Ok(Ok(age)) if age > FORGOTTEN) {
                delete(&part.path());
            }
        }
    }

    /// From an entry of the list to a folder with a receipt.
    async fn bring(
        &self,
        key: &Key,
        entry: &IndexEntry,
        stop: &CancellationToken,
    ) -> Result<(), Failure> {
        let file = entry.file().cloned().ok_or(Failure::WrongFile)?;
        // Before anybody waits for a download that could not be put in place.
        make_sure_not_run(&self.folder(key)).await?;
        let _slot = tokio::select! {
            slot = self.inner.slots.acquire() => slot.ok(),
            () = stop.cancelled() => return Err(Failure::Stopped),
        };
        let part = self.part(key);
        tokio::fs::create_dir_all(&self.inner.downloads).await?;
        let arrived = std::fs::metadata(&part).map_or(0, |part| part.len());
        make_sure_it_fits(
            &file,
            arrived,
            free_space(&self.inner.downloads),
            free_space(&self.inner.engines),
        )?;
        let this = self.clone();
        let about = key.clone();
        download::download(
            &*self.inner.way_out,
            &file.url,
            file.size,
            &part,
            stop,
            move |done| this.progress(&about, EngineState::Downloading { done }),
        )
        .await?;
        self.set(key, EngineState::Checking);
        let (archive, token) = (part.clone(), stop.clone());
        let hash = tokio::task::spawn_blocking(move || unpack::hash_of(&archive, &token)).await??;
        if hash != file.sha256 {
            return Err(Failure::WrongFile);
        }
        self.set(key, EngineState::Unpacking { done: 0 });
        let staging = self.beside(key, STAGING);
        let unpacked = {
            let (this, about, entry) = (self.clone(), key.clone(), entry.clone());
            let (part, staging, stop) = (part.clone(), staging.clone(), stop.clone());
            tokio::task::spawn_blocking(move || {
                put_together(&entry, &file, &part, &staging, &stop, |done| {
                    this.progress(&about, EngineState::Unpacking { done });
                })
            })
            .await?
        };
        let finished = match unpacked {
            Ok(()) => self.move_into_place(key, &staging).await,
            Err(e) => Err(e),
        };
        if finished.is_err() {
            tokio::task::spawn_blocking(move || delete(&staging)).await?;
        } else {
            delete(&part);
        }
        finished
    }

    /// The last step: until now there was no such version.
    async fn move_into_place(&self, key: &Key, staging: &Path) -> Result<(), Failure> {
        let folder = self.folder(key);
        // A damaged installation makes room for the new one.
        if folder.exists() {
            let trash = self.beside(key, TRASH);
            move_away(&folder, &trash).await?;
            tokio::task::spawn_blocking(move || delete(&trash));
        }
        rename(staging, &folder).await
    }

    /// `None` when something is going on with this version already.
    fn begin(&self, key: &Key, state: EngineState) -> Option<CancellationToken> {
        let stop = CancellationToken::new();
        {
            let mut jobs = self.jobs();
            if jobs.get(key).is_some_and(|job| job.state.is_busy()) {
                return None;
            }
            jobs.insert(
                key.clone(),
                Job {
                    state,
                    stop: stop.clone(),
                    discard: false,
                },
            );
        }
        self.tell();
        Some(stop)
    }

    fn end(&self, key: &Key, ended: Result<(), Failure>) {
        let (engine, version) = key;
        let problem = match &ended {
            Ok(()) => {
                tracing::info!(%engine, %version, "a browser is in order");
                None
            }
            Err(failure) => {
                tracing::warn!(%engine, %version, error = %failure, "a browser is not installed");
                failure.problem()
            }
        };
        let spoiled = ended.is_err_and(|failure| failure.spoils_the_download());
        {
            let mut jobs = self.jobs();
            let discard = jobs.get(key).is_some_and(|job| job.discard);
            if spoiled || discard {
                // Until the lock is given back nobody begins to download anew.
                delete(&self.part(key));
            }
            match problem.filter(|_| !discard) {
                // The disk tells the rest: installed, half downloaded or neither.
                None => {
                    jobs.remove(key);
                }
                Some(problem) => {
                    if let Some(job) = jobs.get_mut(key) {
                        job.state = EngineState::Failed(problem);
                    }
                }
            }
        }
        self.tell();
        self.inner.ended.send_replace(());
    }

    fn set(&self, key: &Key, state: EngineState) {
        if let Some(job) = self.jobs().get_mut(key) {
            job.state = state;
        }
        self.tell();
    }

    /// [`Self::set`] for what changes many times a second.
    fn progress(&self, key: &Key, state: EngineState) {
        if let Some(job) = self.jobs().get_mut(key) {
            job.state = state;
        }
        let since = lock(&self.inner.told).elapsed();
        if since >= TELL_EVERY {
            self.tell();
        }
    }

    fn tell(&self) {
        *lock(&self.inner.told) = Instant::now();
        (self.inner.on_change)();
    }

    fn jobs(&self) -> MutexGuard<'_, HashMap<Key, Job>> {
        lock(&self.inner.jobs)
    }

    fn folder(&self, (engine, version): &Key) -> PathBuf {
        let of_engine = self.inner.engines.join(engine.as_str());
        of_engine.join(version.as_str())
    }

    /// `None`: the version is not installed. A disk that does not tell `A` from `a` finds the
    /// folder of another one.
    fn receipt(&self, key: &Key) -> Option<Receipt> {
        let receipt = Receipt::read(&self.folder(key))?;
        ((&receipt.engine, &receipt.version) == (&key.0, &key.1)).then_some(receipt)
    }

    /// A folder on the same disk whose name says that it is not a version. Another one each time: some
    /// program may still hold the files of the last one.
    fn beside(&self, (engine, version): &Key, what: &str) -> PathBuf {
        let one = Uuid::new_v4().simple();
        self.inner
            .engines
            .join(engine.as_str())
            .join(format!("{what}{version}-{one}"))
    }

    fn part(&self, (engine, version): &Key) -> PathBuf {
        self.inner
            .downloads
            .join(format!("{engine}-{version}.zip{PART}"))
    }
}

/// `for_download`, `for_version`: what is free on the disks of the two folders, if somebody knows.
fn make_sure_it_fits(
    file: &IndexFile,
    arrived: u64,
    for_download: Option<u64>,
    for_version: Option<u64>,
) -> Result<(), Failure> {
    let archive = file.size.saturating_sub(arrived) + RESERVE;
    // Both folders are on one disk unless a link leads elsewhere; then a little more than necessary
    // is asked for.
    let whole = archive + file.unpacked_size;
    for (free, needed) in [(for_version, whole), (for_download, archive)] {
        if free.is_some_and(|free| free < needed) {
            return Err(Failure::NoSpace { needed });
        }
    }
    Ok(())
}

/// All or nothing. Fails while a program runs from the folder.
async fn move_away(folder: &Path, trash: &Path) -> Result<(), Failure> {
    make_sure_not_run(folder).await?;
    rename(folder, trash).await
}

async fn make_sure_not_run(folder: &Path) -> Result<(), Failure> {
    let folder = folder.to_path_buf();
    if tokio::task::spawn_blocking(move || is_run_from(&folder)).await? {
        return Err(Failure::InUse);
    }
    Ok(())
}

async fn rename(from: &Path, to: &Path) -> Result<(), Failure> {
    let (from, to) = (from.to_path_buf(), to.to_path_buf());
    let renames = move || patiently(|| std::fs::rename(&from, &to));
    Ok(tokio::task::spawn_blocking(renames).await??)
}

/// Unpacks the archive, looks at the program and writes the receipt.
fn put_together(
    entry: &IndexEntry,
    file: &IndexFile,
    archive: &Path,
    staging: &Path,
    stop: &CancellationToken,
    on_progress: impl Fn(u64),
) -> Result<(), Failure> {
    std::fs::create_dir_all(staging)?;
    let executable = Path::new(&file.archive_root).join(&file.executable);
    let name = executable.to_string_lossy().replace('\\', "/");
    let expected = Contents {
        entries: file.entries,
        bytes: file.unpacked_size,
        program: &name,
    };
    let Unpacked { mut files, links } =
        unpack::unpack(archive, staging, expected, stop, on_progress)?;
    let unpacked = files.iter_mut().find(|file| file.path == name);
    let unpacked = unpacked.ok_or(Failure::WrongFile)?;
    let expected = file.executable_sha256.as_ref();
    if expected.is_some_and(|expected| *expected != unpacked.sha256) {
        return Err(Failure::WrongFile);
    }
    // Read from the disk again: an antivirus may have taken it away in the meantime.
    if unpack::hash_of(&staging.join(&executable), stop)? != unpacked.sha256 {
        return Err(Failure::Damaged);
    }
    if cfg!(target_os = "macos") {
        let program = staging.join(&executable);
        let mut bytes = std::fs::read(&program)?;
        if signature::put_right(&mut bytes) {
            std::fs::write(&program, bytes)?;
            unpacked.sha256 = unpack::hash_of(&program, stop)?;
        }
    }
    Receipt {
        engine: entry.id.clone(),
        name: entry.name.clone(),
        based_on: entry.based_on.clone(),
        version: entry.version.clone(),
        browser_version: entry.browser_version.clone(),
        license: entry.license.clone(),
        source_url: entry.source_url.clone(),
        executable: name,
        files,
        links,
    }
    .write(staging)?;
    // From here on the version counts by its name alone.
    Ok(flush(staging)?)
}

/// An older browser may damage what a newer one has written.
fn is_newer_browser(one: &VersionId, other: &VersionId) -> bool {
    // The rest tells which build of the browser it is.
    let [one, other] = [one, other].map(|version| {
        let version = version.as_str();
        let build = version.split_once('-');
        build.map_or(version, |(browser, _)| browser)
    });
    compare_versions(one, other).is_gt()
}

fn unknown((engine, version): &Key) -> PackagesError {
    PackagesError::Unknown {
        engine: engine.clone(),
        version: version.clone(),
    }
}

fn not_installed((engine, version): &Key) -> PackagesError {
    PackagesError::NotInstalled {
        engine: engine.clone(),
        version: version.clone(),
    }
}

/// What cannot be deleted now is deleted by [`Packages::tidy`] at the next start.
fn delete(path: &Path) {
    if let Err(error) = remove(path) {
        tracing::warn!(%error, "something of a browser is not deleted");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_disks_need_room() {
        let index = EngineIndex::sample().unwrap();
        let file = index.entries()[0].file().unwrap();
        let (archive, whole) = (
            file.size + RESERVE,
            file.size + file.unpacked_size + RESERVE,
        );
        let lacks = |arrived, for_download, for_version| match make_sure_it_fits(
            file,
            arrived,
            for_download,
            for_version,
        ) {
            Err(Failure::NoSpace { needed }) => Some(needed),
            _ => None,
        };
        assert_eq!(lacks(0, Some(archive), Some(whole)), None);
        assert_eq!(lacks(0, Some(archive), Some(whole - 1)), Some(whole));
        assert_eq!(lacks(0, Some(archive - 1), Some(whole)), Some(archive));
        assert_eq!(lacks(1, Some(archive - 1), Some(whole - 1)), None);
        assert_eq!(lacks(0, None, None), None);
    }
}
