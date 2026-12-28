//! Open profiles in the Dock. macOS shows a program as its bundle says, so while a profile is open its
//! browser runs from a copy of the installed one with the name and the icon of the profile. macOS keeps
//! the icon and the name of every program it has shown, so private profiles go without. No profile fails
//! for its icon: whatever does not work, the installed browser starts with its own.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use hp_domain::ProfileId;
use hp_domain::profile::ProfileCard;
use hp_domain::session::LaunchProblem;
use hp_platform::PlatformError;
use hp_platform::bundle::{clone_as, leave_out_of_backups};
use hp_platform::desktop::bundle_of;
use hp_platform::files::remove_folder;
use hp_platform::process::{is_run_from, running_from};
use uuid::Uuid;

use super::browser::{HELPERS_LEAVE_IN, LOOK_EVERY};
use super::opening::{Opened, STOPPED};
use super::ready::Ready;
use super::{SessionsService, Wishes};
use crate::app_env::OPEN;

/// Holds the copies, each in a folder with the id of its profile. A profile finds its place in the Dock
/// again, because the path is the same every time.
#[derive(Debug, Clone)]
pub struct Dock {
    folder: PathBuf,
    /// Browsers do not work from copies on this Mac.
    is_given_up: Arc<AtomicBool>,
}

impl Dock {
    /// `components`: the folder of the browsers, as files are shared only on one disk. Deletes what a
    /// crash has left, so no profile may be on its way yet.
    pub fn new(components: &Path) -> Self {
        let dock = Self {
            folder: components.join(OPEN),
            is_given_up: Arc::default(),
        };
        dock.tidy();
        dock
    }

    fn of(&self, id: ProfileId) -> PathBuf {
        self.folder.join(id.to_string())
    }

    /// Makes the copy, and answers with the program in it.
    fn dress(
        &self,
        card: &ProfileCard,
        icns: &[u8],
        program: &Path,
        heaviest: &Path,
    ) -> Result<PathBuf, PlatformError> {
        let app = bundle_of(program).ok_or_else(|| PlatformError::Os {
            call: "bundle",
            message: "the browser has none".to_owned(),
        })?;
        std::fs::create_dir_all(&self.folder)?;
        // Every copy would take the room of a whole browser there.
        leave_out_of_backups(&self.folder)?;
        let folder = self.of(card.id);
        remove_folder(&folder)?;
        std::fs::create_dir(&folder)?;
        let copy = clone_as(&app, &folder, card.name.as_str(), icns, heaviest);
        let inside = program.strip_prefix(&app).map_err(std::io::Error::other)?;
        copy.map(|copy| copy.join(inside))
            .inspect_err(|_| delete(&folder))
    }

    /// Without the copy a browser that still runs cannot open pages any more. The one that writes down
    /// the crashes of Chromium leaves a moment after it.
    fn undress(&self, id: ProfileId) {
        let (folder, since) = (self.of(id), Instant::now());
        while folder.exists() {
            if !is_run_from(&folder) {
                return delete(&folder);
            }
            if since.elapsed() > HELPERS_LEAVE_IN {
                tracing::warn!(profile = %id, "somebody still works from a copy of a browser");
                return;
            }
            std::thread::sleep(LOOK_EVERY);
        }
    }

    fn tidy(&self) {
        let running: Vec<_> = running_from(&self.folder).collect();
        let is_left = |folder: &PathBuf| {
            let id = folder.file_name();
            let is_of_it = |part| Some(part) == id;
            let mut programs = running.iter().map(|one| &one.program);
            !programs.any(|program| program.iter().any(is_of_it))
        };
        let entries = std::fs::read_dir(&self.folder).into_iter().flatten();
        let left = entries.flatten().map(|entry| entry.path()).filter(is_left);
        // The places are free at once, and the rest is done in the background.
        let aside = left.filter_map(|folder| {
            let aside = folder.with_extension(Uuid::new_v4().to_string());
            std::fs::rename(folder, &aside).ok().map(|()| aside)
        });
        let aside: Vec<_> = aside.collect();
        if !aside.is_empty() {
            tokio::task::spawn_blocking(move || aside.iter().for_each(|folder| delete(folder)));
        }
    }
}

fn delete(folder: &Path) {
    if let Err(error) = remove_folder(folder) {
        tracing::warn!(%error, "a copy of a browser stays until the next start");
    }
}

impl SessionsService {
    /// From now on the browser is started from its copy.
    pub(super) async fn put_into_dock(&self, mut ready: Ready) -> Ready {
        let (dock, parts) = (self.inner.dock.clone(), &self.inner.parts);
        let is_given_up = dock.is_given_up.load(Ordering::Relaxed);
        if is_given_up || parts.are_unseen || ready.card.is_private() {
            return ready;
        }
        let packages = parts.engines.packages.clone();
        let (card, installed) = (ready.card.clone(), ready.program.executable.clone());
        let draw = parts.draw_icon;
        let dressed = tokio::task::spawn_blocking(move || {
            let icns = draw(&card)?;
            let heaviest = packages.heaviest(&card.engine, card.engine_version.as_ref()?)?;
            Some(dock.dress(&card, &icns, &installed, &heaviest))
        });
        let id = ready.card.id;
        match dressed.await {
            Ok(Some(Ok(program))) => ready.program.executable = program,
            Ok(Some(Err(error))) => {
                tracing::warn!(profile = %id, %error, "a browser keeps its own icon");
            }
            Ok(None) => {}
            Err(error) => tracing::error!(profile = %id, %error, "an icon is not drawn"),
        }
        ready
    }

    /// A browser that does not open from its copy is started again without one. If it opens now, nobody
    /// waits for a copy any more until the next start of the program.
    pub(super) async fn or_without_copy(
        &self,
        id: ProfileId,
        opened: Result<Opened, LaunchProblem>,
        wishes: &Wishes,
    ) -> Result<Opened, LaunchProblem> {
        let dock = &self.inner.dock;
        match opened {
            Err(problem) if problem != STOPPED && dock.of(id).exists() => {
                tracing::warn!(profile = %id, problem = problem.name(), "a copy of a browser fails");
                dock.is_given_up.store(true, Ordering::Relaxed);
                let opened = self.bring_up(id, wishes).await;
                dock.is_given_up.store(opened.is_ok(), Ordering::Relaxed);
                opened
            }
            opened => opened,
        }
    }

    /// The browser of the profile has ended.
    pub(super) async fn take_from_dock(&self, id: ProfileId) {
        let dock = self.inner.dock.clone();
        if let Err(error) = tokio::task::spawn_blocking(move || dock.undress(id)).await {
            tracing::error!(profile = %id, %error, "a copy of a browser is not deleted");
        }
    }
}
