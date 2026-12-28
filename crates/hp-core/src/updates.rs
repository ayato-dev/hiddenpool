//! Newer versions of the program (08 §7): looked for once a day, taken only with the signature
//! of the author, and put in place when nobody needs this one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hp_domain::app_id::{GITHUB_REPO, UPDATE_KEYS};
use hp_domain::backup::CopyKind;
use hp_domain::engine::InstallProblem;
use hp_domain::event::CoreEvent;
use hp_domain::extension::compare_versions;
use hp_domain::subscription::FetchProblem;
use hp_domain::update::{NeededBy, Release, UpdateProblem, UpdateState};
use hp_domain::{Clock, settings::Settings};
use hp_engines::{PLATFORM, WayOut, bring_program, load};
use hp_platform::files::{make_executable, patiently, remove, remove_folder};
use hp_platform::sync::lock;
#[cfg(target_os = "macos")]
use hp_platform::{desktop::bundle_of, paths::is_writable};
use hp_store::Store;
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use tokio::sync::broadcast;
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;

use crate::again::again;
use crate::app_env::AppEnv;
use crate::error::CoreError;
use crate::settings::SettingsService;

const FIRST_LOOK_IN: Duration = Duration::from_mins(2);
const LOOK_EVERY: Duration = Duration::from_hours(24);
/// How often a version that is ready looks whether its turn has come.
const TURN_EVERY: Duration = Duration::from_secs(2);
/// Agents that go on without a browser do not keep a version away for longer.
const AGENTS_HAVE: Duration = Duration::from_mins(30);
/// Of the list, and of its signature.
const LARGEST: usize = 64 << 10;
/// The layout of the list this program understands.
const SCHEMA: u32 = 1;
const LIST: &str = "update-manifest.json";
const AGENT: &str = concat!("HiddenPool/", env!("CARGO_PKG_VERSION"));

/// Where newer versions come from, and whose signature they have.
#[derive(Debug, Clone)]
pub struct UpdateSource {
    pub address: String,
    pub keys: Vec<String>,
}

impl Default for UpdateSource {
    fn default() -> Self {
        Self {
            address: format!("https://github.com/{GITHUB_REPO}/releases/latest/download"),
            keys: UPDATE_KEYS.iter().map(ToString::to_string).collect(),
        }
    }
}

/// How this copy of the program has got here, and so how another one takes its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    #[cfg(windows)]
    Installed,
    /// Files that lie where somebody has put them: a folder on Windows, the program itself on a
    /// Mac, where it is a folder too.
    Portable,
}

impl Kind {
    /// `None`: it was built here, and nobody but its author replaces it.
    #[cfg(windows)]
    fn of(exe: &Path) -> Option<Self> {
        let is_beside = |name: &str| exe.with_file_name(name).is_file();
        if is_beside("portable.flag") {
            Some(Self::Portable)
        } else {
            is_beside("uninstall.exe").then_some(Self::Installed)
        }
    }

    /// `None`: it was built here, or it was started from the image it came in, where nothing
    /// can be replaced.
    #[cfg(target_os = "macos")]
    fn of(exe: &Path) -> Option<Self> {
        let program = bundle_of(exe)?;
        is_writable(program.parent()?).then_some(Self::Portable)
    }
}

/// A newer version on the disk, checked and ready to take the place of this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewVersion {
    /// This installer puts it in place.
    Installer(PathBuf),
    /// The files in this folder take the places of ours.
    Files(PathBuf),
}

/// What happens after the program has ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterQuit {
    /// It starts again.
    Restart,
    /// A newer version takes its place. It `starts`, unless the person has closed the program.
    Update { version: NewVersion, starts: bool },
    /// The program leaves this computer. On Windows its uninstaller does that.
    #[cfg(target_os = "macos")]
    Remove { with_data: bool },
}

/// The signed list of what is to be had.
#[derive(Debug, Deserialize)]
struct List {
    schema: u32,
    product: String,
    version: String,
    notes_url: String,
    /// By system. Another one has packages of its own, so only what is for this one is read.
    artifacts: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct Packages {
    #[cfg(windows)]
    installer: Package,
    portable: Package,
}

#[derive(Debug, Clone, Deserialize)]
struct Package {
    name: String,
    url: String,
    size: u64,
    sha256: String,
}

/// A version that was found, with the way to it.
#[derive(Debug, Clone)]
struct Found {
    release: Release,
    package: Package,
}

pub(crate) struct UpdateParts {
    pub store: Store,
    pub settings: SettingsService,
    pub way_out: Arc<dyn WayOut>,
    pub clock: Arc<dyn Clock>,
    pub events: broadcast::Sender<CoreEvent>,
    pub source: UpdateSource,
    pub env: Arc<AppEnv>,
}

struct Inner {
    parts: UpdateParts,
    kind: Option<Kind>,
    state: Mutex<UpdateState>,
    found: Mutex<Option<Found>>,
    /// Waits for its turn.
    ready: Mutex<Option<NewVersion>>,
    /// Breaks off the wait for the turn of a version.
    stop: Mutex<CancellationToken>,
}

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub(crate) struct UpdatesService(Arc<Inner>);

/// Newer versions are looked for as long as this lives. Whoever has asked may not wait for the
/// end, and then all is as it was before.
struct Look<'a> {
    service: &'a UpdatesService,
    /// What is told afterwards.
    after: UpdateState,
}

impl<'a> Look<'a> {
    /// `None`: there is something else to do now.
    fn begin(service: &'a UpdatesService) -> Option<Self> {
        let after = {
            let mut state = lock(&service.0.state);
            let is_busy = matches!(
                *state,
                UpdateState::Off
                    | UpdateState::Checking
                    | UpdateState::Downloading { .. }
                    | UpdateState::Waiting { .. }
            );
            (!is_busy).then(|| std::mem::replace(&mut *state, UpdateState::Checking))?
        };
        service.tell();
        Some(Self { service, after })
    }
}

impl Drop for Look<'_> {
    fn drop(&mut self) {
        self.service.set(self.after.clone());
    }
}

fn of_fetch(problem: FetchProblem) -> UpdateProblem {
    match problem {
        FetchProblem::Proxy => UpdateProblem::Proxy,
        _ => UpdateProblem::Network,
    }
}

fn of_install(problem: InstallProblem) -> UpdateProblem {
    match problem {
        InstallProblem::Network | InstallProblem::Refused => UpdateProblem::Network,
        InstallProblem::Proxy => UpdateProblem::Proxy,
        InstallProblem::WrongFile | InstallProblem::Damaged => UpdateProblem::Damaged,
        InstallProblem::NoSpace { .. } | InstallProblem::Disk => UpdateProblem::Disk,
    }
}

impl UpdatesService {
    pub fn new(parts: UpdateParts) -> Self {
        let kind = Kind::of(&parts.env.exe).filter(|_| !parts.source.keys.is_empty());
        let state = if kind.is_some() {
            UpdateState::Unknown
        } else {
            UpdateState::Off
        };
        Self(Arc::new(Inner {
            parts,
            kind,
            state: Mutex::new(state),
            found: Mutex::default(),
            ready: Mutex::default(),
            stop: Mutex::default(),
        }))
    }

    pub fn state(&self) -> UpdateState {
        lock(&self.0.state).clone()
    }

    fn set(&self, state: UpdateState) {
        *lock(&self.0.state) = state;
        self.tell();
    }

    fn tell(&self) {
        // No subscriber is not an error: events are for whoever listens.
        let _ = self.0.parts.events.send(CoreEvent::UpdateChanged);
    }

    /// Looks for newer versions from time to time, unless the person does not want it.
    pub fn keep_looking(&self) {
        if self.0.kind.is_none() {
            return;
        }
        // What this version has come from. An installer that still runs goes at the next start.
        drop_versions(&self.folder());
        let (this, clock) = (self.clone(), Arc::clone(&self.0.parts.clock));
        let look = move || {
            let this = this.clone();
            async move {
                let settings = this.0.parts.settings.view().await.db;
                settings.updates_auto_check && this.look(&settings, false).await
            }
        };
        tokio::spawn(again(clock, FIRST_LOOK_IN, LOOK_EVERY, look));
    }

    /// The person asks, so a version they have skipped is told about as well.
    pub async fn check(&self) -> UpdateState {
        let settings = self.0.parts.settings.view().await.db;
        self.look(&settings, true).await;
        self.state()
    }

    /// Answers whether there is anything to tell.
    async fn look(&self, settings: &Settings, is_asked: bool) -> bool {
        let Some(mut look) = Look::begin(self) else {
            return false;
        };
        look.after = match self.find().await {
            Ok(Some(found)) => {
                let is_skipped =
                    settings.updates_skipped_version.as_ref() == Some(&found.release.version);
                if is_skipped && !is_asked {
                    self.fresh()
                } else {
                    let release = found.release.clone();
                    *lock(&self.0.found) = Some(found);
                    UpdateState::Available { release }
                }
            }
            Ok(None) => self.fresh(),
            // Nobody has asked, and there will be other times.
            Err(UpdateProblem::Network | UpdateProblem::Proxy) if !is_asked => return false,
            Err(problem) => UpdateState::Failed {
                problem,
                release: None,
            },
        };
        true
    }

    fn fresh(&self) -> UpdateState {
        UpdateState::Fresh {
            checked_at: self.0.parts.clock.now_ms(),
        }
    }

    async fn load(&self, url: &str) -> Result<Vec<u8>, UpdateProblem> {
        let loaded = load(&*self.0.parts.way_out, url, AGENT, LARGEST).await;
        Ok(loaded.map_err(of_fetch)?.body)
    }

    async fn find(&self) -> Result<Option<Found>, UpdateProblem> {
        let parts = &self.0.parts;
        let address = format!("{}/{LIST}", parts.source.address);
        let list = self.load(&address).await?;
        let beside = format!("{address}.minisig");
        let signature = self.load(&beside).await?;
        check_signature(&list, &signature, &parts.source.keys)?;
        let senseless = |error: serde_json::Error| {
            tracing::warn!(%error, "the list of versions makes no sense");
            UpdateProblem::Damaged
        };
        let list: List = serde_json::from_slice(&list).map_err(senseless)?;
        if list.schema != SCHEMA || list.product != "hiddenpool" {
            return Err(UpdateProblem::Damaged);
        }
        // An old list with a good signature changes nothing.
        if !compare_versions(&list.version, parts.env.version).is_gt() {
            return Ok(None);
        }
        let packages = list.artifacts.get(PLATFORM);
        let packages = packages.ok_or(UpdateProblem::NoPackage)?;
        let packages = Packages::deserialize(packages).map_err(senseless)?;
        let package = match self.0.kind {
            #[cfg(windows)]
            Some(Kind::Installed) => packages.installer,
            _ => packages.portable,
        };
        Ok(Some(Found {
            release: Release {
                version: list.version,
                notes: list.notes_url,
                size: package.size,
            },
            package,
        }))
    }

    /// Brings the version that was found. `needed_by` tells who needs this program now, and `end`
    /// ends it with what follows.
    pub fn install<F: Future<Output = Option<NeededBy>> + Send + 'static>(
        &self,
        needed_by: impl Fn() -> F + Send + Sync + 'static,
        end: impl FnOnce(AfterQuit) + Send + 'static,
    ) {
        let Some(found) = lock(&self.0.found).clone() else {
            return;
        };
        let is_ready = |state: &UpdateState| {
            matches!(
                state,
                UpdateState::Available { .. } | UpdateState::Failed { .. }
            )
        };
        if !is_ready(&self.state()) {
            return;
        }
        let stop = CancellationToken::new();
        *lock(&self.0.stop) = stop.clone();
        let release = found.release.clone();
        self.set(UpdateState::Downloading {
            release: release.clone(),
        });
        let this = self.clone();
        tokio::spawn(async move {
            let work = async {
                let version = this.bring(&found).await?;
                *lock(&this.0.ready) = Some(version);
                let tell = |needed_by| {
                    let release = release.clone();
                    this.set(UpdateState::Waiting { release, needed_by });
                };
                until_its_turn(needed_by, tell, || this.copy_the_data()).await;
                Ok(())
            };
            let ended = tokio::select! {
                () = stop.cancelled() => None,
                ended = work => Some(ended),
            };
            let ready = lock(&this.0.ready).take();
            match ended {
                None => this.set(UpdateState::Available { release }),
                Some(Err(problem)) => {
                    let release = Some(release);
                    this.set(UpdateState::Failed { problem, release });
                }
                Some(Ok(())) => {
                    if let Some(version) = ready {
                        end(AfterQuit::Update {
                            version,
                            starts: true,
                        });
                    }
                }
            }
        });
    }

    /// The version that waits for its turn, when the program ends before that.
    pub async fn take_ready(&self) -> Option<NewVersion> {
        let ready = lock(&self.0.ready).take()?;
        self.copy_the_data().await;
        Some(ready)
    }

    async fn copy_the_data(&self) {
        let parts = &self.0.parts;
        let folder = &parts.env.roots.data;
        let copied = parts.store.back_up(folder, CopyKind::PreUpdate).await;
        if let Err(error) = copied {
            tracing::error!(%error, "no copy of the database before a new version");
        }
    }

    /// Whoever has changed their mind may still get it later.
    pub async fn cancel(&self, skip: bool) -> Result<(), CoreError> {
        lock(&self.0.stop).cancel();
        let version = lock(&self.0.found)
            .as_ref()
            .map(|found| found.release.version.clone());
        if skip && let Some(version) = version {
            let skipped = serde_json::json!({ "updates.skipped_version": version });
            let settings = hp_domain::command::settings::SettingsGeneralSet {
                db: Some(skipped),
                file: None,
            };
            self.0.parts.settings.set(settings).await?;
            self.set(self.fresh());
        }
        Ok(())
    }

    /// Where a newer version waits for its turn.
    fn folder(&self) -> PathBuf {
        self.0.parts.env.roots.data.join("updates")
    }

    /// The package on the disk, checked and ready to take the place of this program.
    async fn bring(&self, found: &Found) -> Result<NewVersion, UpdateProblem> {
        let Found { release, package } = found;
        // None of them becomes a path of its own.
        let is_good = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        let is_plain = package.name.starts_with(|c: char| c != '.' && is_good(c))
            && package.name.chars().all(is_good);
        let is_hash = package.sha256.chars().all(|c| c.is_ascii_hexdigit());
        if !is_plain || !is_hash || !is_version(&release.version) {
            return Err(UpdateProblem::Damaged);
        }
        let (parts, Package { url, size, .. }) = (&self.0.parts, package);
        let downloads = parts.env.downloads();
        let brought = bring_program(&*parts.way_out, url, *size, &package.sha256, &downloads);
        let brought = brought.await.map_err(of_install)?;
        let (folder, kind) = (self.folder(), self.0.kind);
        let (name, version) = (package.name.clone(), release.version.clone());
        let put = move || {
            // Older ones are not needed any more.
            drop_versions(&folder);
            let folder = folder.join(version);
            std::fs::create_dir_all(&folder)?;
            if kind == Some(Kind::Portable) {
                unpack(&brought, &folder)?;
                patiently(|| remove(&brought))?;
                return Ok(NewVersion::Files(folder));
            }
            let installer = folder.join(name);
            patiently(|| std::fs::rename(&brought, &installer))?;
            Ok(NewVersion::Installer(installer))
        };
        let put = tokio::task::spawn_blocking(put).await;
        let put = put.map_err(std::io::Error::other).flatten();
        put.map_err(|error: std::io::Error| {
            tracing::error!(%error, "a new version is not put on the disk");
            UpdateProblem::Disk
        })
    }
}

/// Waits until nobody needs this program, and copies the data then. `tell` hears who needs it.
async fn until_its_turn<N, C>(
    needed_by: impl Fn() -> N,
    tell: impl Fn(Option<NeededBy>),
    copy: impl Fn() -> C,
) where
    N: Future<Output = Option<NeededBy>>,
    C: Future<Output = ()>,
{
    let mut since = Instant::now();
    let (mut told, mut is_copied) = (None, false);
    loop {
        let needed_by = needed_by().await;
        if needed_by == Some(NeededBy::Browsers) {
            since = Instant::now();
        }
        let needed_by =
            needed_by.filter(|by| *by != NeededBy::Agents || since.elapsed() < AGENTS_HAVE);
        if told.replace(needed_by) != Some(needed_by) {
            tell(needed_by);
        }
        if needed_by.is_some() {
            is_copied = false;
            sleep(TURN_EVERY).await;
        } else if is_copied {
            return;
        } else {
            // That may take long, and somebody may need the program again.
            copy().await;
            is_copied = true;
        }
    }
}

/// Whether a folder with a newer version may be called so: all three numbers are there. Anything else
/// is of the person, who may have chosen where all this lies.
#[must_use]
pub fn is_version(name: &str) -> bool {
    let is_number = |part: &str| part.parse::<u32>().is_ok();
    name.split('.').count() == 3 && name.split('.').all(is_number)
}

fn drop_versions(folder: &Path) {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    for entry in entries {
        if entry.file_name().to_str().is_some_and(is_version) {
            let _ = remove_folder(&entry.path());
        }
    }
    // It stays when something else is in it.
    let _ = std::fs::remove_dir(folder);
}

fn check_signature(list: &[u8], signature: &[u8], keys: &[String]) -> Result<(), UpdateProblem> {
    let signature = std::str::from_utf8(signature).ok();
    let signature = signature.and_then(|text| Signature::decode(text).ok());
    let signature = signature.ok_or(UpdateProblem::Signature)?;
    let fits = |key: &String| {
        let key = PublicKey::from_base64(key);
        // The old way of signing is not good enough.
        key.is_ok_and(|key| key.verify(list, &signature, false).is_ok())
    };
    let is_ours = keys.iter().any(fits);
    is_ours.then_some(()).ok_or(UpdateProblem::Signature)
}

/// The files of a package without the one folder they lie in. What is signed may be trusted, and
/// still nothing gets out of `into`.
fn unpack(package: &Path, into: &Path) -> std::io::Result<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(package)?)?;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        let path = file.enclosed_name();
        let path = path.ok_or_else(|| std::io::Error::other("a bad name in a package"))?;
        let inside: PathBuf = path.components().skip(1).collect();
        if inside.as_os_str().is_empty() || file.is_dir() {
            continue;
        }
        let path = into.join(inside);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::io::copy(&mut file, &mut std::fs::File::create(&path)?)?;
        if file.unix_mode().is_some_and(|mode| mode & 0o111 != 0) {
            make_executable(&path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// How long a version waits, and how often the data are copied for it.
    async fn waited(needed_by: impl Fn(Duration) -> Option<NeededBy>) -> (Duration, usize) {
        let (since, copies) = (Instant::now(), Cell::new(0));
        let needed_by = || std::future::ready(needed_by(since.elapsed()));
        let copy = || async {
            sleep(Duration::from_secs(5)).await;
            copies.set(copies.get() + 1);
        };
        until_its_turn(needed_by, |_| {}, copy).await;
        (since.elapsed(), copies.get())
    }

    #[tokio::test(start_paused = true)]
    async fn an_agent_that_never_stops_does_not_keep_a_version_away_for_good() {
        // It has worked in a browser first, and nobody hurries it then.
        let worked = Duration::from_hours(5);
        let needed_by = |now| {
            if now < worked {
                NeededBy::Browsers
            } else {
                NeededBy::Agents
            }
        };
        let (waited, copies) = waited(|now| Some(needed_by(now))).await;
        let turn = worked + AGENTS_HAVE;
        assert!(waited + TURN_EVERY > turn && copies == 1, "{waited:?}");
        assert!(waited < turn + Duration::from_secs(10), "{waited:?}");
    }

    /// The person opens a profile while the data are copied.
    #[tokio::test(start_paused = true)]
    async fn a_browser_that_opens_at_the_last_moment_is_waited_for() {
        let open = Duration::from_secs(3)..Duration::from_hours(9);
        let opens = |now| open.contains(&now).then_some(NeededBy::Browsers);
        let (waited, copies) = waited(opens).await;
        assert!(waited > open.end && copies == 2, "{waited:?} {copies}");
    }

    #[test]
    fn only_versions_of_the_program_are_dropped() {
        let folder = tempfile::tempdir().unwrap();
        let names = ["0.2.2", "2024", "2024.12", "1.2.3-notes", "drivers"];
        for name in names {
            std::fs::create_dir(folder.path().join(name)).unwrap();
        }
        drop_versions(folder.path());
        let is_there = names.map(|name| folder.path().join(name).exists());
        assert_eq!(is_there, [false, true, true, true, true]);
    }
}
