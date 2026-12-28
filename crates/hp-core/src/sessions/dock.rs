//! Open profiles in the Dock. macOS shows a program as its bundle says, so while a profile is open its
//! browser runs from a copy of the installed one with the name and the icon of the profile. macOS keeps
//! the icon and the name of every program it has shown, so private profiles go without. No profile fails
//! for its icon: whatever does not work, the installed browser starts with its own.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hp_domain::ProfileId;
use hp_domain::profile::ProfileCard;
use hp_domain::session::LaunchProblem;
use hp_platform::PlatformError;
use hp_platform::bundle::{can_clone, clone_as, leave_out_of_backups};
use hp_platform::desktop::bundle_of;
use hp_platform::files::remove_folder;
use hp_platform::process::running_from;
use hp_platform::sync::lock;
use uuid::Uuid;

use super::opening::Opened;
use super::ready::Ready;
use super::{SessionsService, Wishes};
use crate::app_env::{OPEN, is_browser_copy};

/// When the browsers of so many profiles have not worked from their copies, nobody gets one any more
/// until the next start of the program.
const ENOUGH: usize = 2;

/// Knows where the copies are, each in a folder with the id of its profile. A profile finds its place in
/// the Dock again, because the path is the same every time.
#[derive(Debug)]
pub struct Dock {
    folder: PathBuf,
    /// The profiles whose browsers have not worked from their copies.
    failed: Mutex<HashSet<ProfileId>>,
}

impl Dock {
    /// `components`: the folder of the browsers, as files are shared only on one disk. Deletes what a
    /// crash has left, so no profile may be on its way yet.
    pub fn new(components: &Path) -> Self {
        let folder = components.join(OPEN);
        clear_away(left_in(&folder));
        Self {
            folder,
            failed: Mutex::default(),
        }
    }

    /// The copy a browser that has outlived the program runs from.
    pub fn found(&self, id: ProfileId) -> Option<PathBuf> {
        Some(self.of(id)).filter(|folder| folder.exists())
    }

    fn of(&self, id: ProfileId) -> PathBuf {
        self.folder.join(id.to_string())
    }

    fn is_trusted_with(&self, id: ProfileId) -> bool {
        let failed = lock(&self.failed);
        failed.len() < ENOUGH && !failed.contains(&id)
    }

    fn fails(&self, id: ProfileId) {
        lock(&self.failed).insert(id);
    }
}

/// Makes the copy in the `folder`, and answers with the program in it.
fn dress(
    folder: &Path,
    card: &ProfileCard,
    icns: &[u8],
    program: &Path,
    heaviest: &Path,
) -> Result<PathBuf, PlatformError> {
    let app = bundle_of(program).ok_or_else(|| PlatformError::Os {
        call: "bundle",
        message: "the browser has none".to_owned(),
    })?;
    if folder.exists() {
        clear_away([folder.to_path_buf()]);
    }
    std::fs::create_dir_all(folder)?;
    if let Some(all) = folder.parent() {
        // Every copy would take the room of a whole browser there.
        leave_out_of_backups(all)?;
    }
    let copy = clone_as(&app, folder, card.name.as_str(), icns, heaviest);
    let inside = program.strip_prefix(&app).map_err(std::io::Error::other)?;
    copy.map(|copy| copy.join(inside))
        .inspect_err(|_| clear_away([folder.to_path_buf()]))
}

/// The copies nobody runs from.
fn left_in(folder: &Path) -> Vec<PathBuf> {
    let running: Vec<_> = running_from(folder).map(|one| one.program).collect();
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let copies = entries.filter(|entry| {
        let name = entry.file_name();
        let is_run = |program: &PathBuf| program.iter().any(|part| part == name);
        name.to_str().is_some_and(is_browser_copy) && !running.iter().any(is_run)
    });
    copies.map(|entry| entry.path()).collect()
}

/// The places are free at once, and what was there is deleted in the background. Nobody waits for the
/// program that writes down the crashes of Chromium: it leaves a moment after its browser and needs
/// nothing from there any more.
fn clear_away(copies: impl IntoIterator<Item = PathBuf>) {
    let aside = copies.into_iter().map(|folder| {
        let aside = folder.with_extension(Uuid::new_v4().to_string());
        std::fs::rename(folder, &aside).map(|()| aside)
    });
    let aside: Vec<_> = aside.collect();
    if aside.is_empty() {
        return;
    }
    tokio::task::spawn_blocking(move || {
        for folder in aside {
            if let Err(error) = folder.and_then(|folder| remove_folder(&folder)) {
                tracing::warn!(%error, "a copy of a browser stays until the next start");
            }
        }
    });
}

impl SessionsService {
    /// From now on the browser is started from its copy.
    pub(super) async fn put_into_dock(&self, mut ready: Ready, wishes: &Wishes) -> Ready {
        let (id, parts) = (ready.card.id, &self.inner.parts);
        let is_wanted = !wishes.as_installed && !parts.are_unseen && !ready.card.is_private();
        if !is_wanted || !can_clone() || !self.inner.dock.is_trusted_with(id) {
            return ready;
        }
        let packages = parts.engines.packages.clone();
        let (card, installed) = (ready.card.clone(), ready.program.executable.clone());
        let (draw, folder) = (parts.draw_icon, self.inner.dock.of(id));
        let place = folder.clone();
        let dressed = tokio::task::spawn_blocking(move || {
            let icns = draw(&card)?;
            let heaviest = packages.heaviest(&card.engine, card.engine_version.as_ref()?)?;
            Some(dress(&place, &card, &icns, &installed, &heaviest))
        });
        match dressed.await {
            Ok(Some(Ok(program))) => {
                ready.program.executable = program;
                if let Some(entry) = self.entries().get_mut(&id) {
                    entry.copy = Some(folder);
                }
            }
            Ok(Some(Err(error))) => {
                tracing::warn!(profile = %id, %error, "a browser keeps its own icon");
            }
            Ok(None) => {}
            Err(error) => tracing::error!(profile = %id, %error, "an icon is not drawn"),
        }
        ready
    }

    /// The browser of the profile has ended. Tells whether it has run from a copy.
    pub(super) fn take_from_dock(&self, id: ProfileId) -> bool {
        let mut entries = self.entries();
        let copy = entries.get_mut(&id).and_then(|entry| entry.copy.take());
        drop(entries);
        copy.map(|folder| clear_away([folder])).is_some()
    }

    /// The browser neither shows a window nor ends. Nobody waits for that twice: should it be the copy,
    /// the next start of the profile goes without one.
    pub(super) fn waits_in_vain(&self, id: ProfileId) {
        if self.entries().get(&id).is_some_and(|it| it.copy.is_some()) {
            self.inner.dock.fails(id);
        }
    }

    /// A browser that cannot be started from its copy, or falls over in it, is started again as it is
    /// installed.
    pub(super) async fn or_as_installed(
        &self,
        id: ProfileId,
        opened: Result<Opened, LaunchProblem>,
        wishes: &Wishes,
    ) -> Result<Opened, LaunchProblem> {
        let problem = match opened {
            Err(problem) if self.take_from_dock(id) => problem,
            opened => return opened,
        };
        let may_be_the_copy = matches!(
            problem,
            LaunchProblem::Damaged
                | LaunchProblem::Blocked
                | LaunchProblem::Crashed { .. }
                | LaunchProblem::Internal
        );
        if !may_be_the_copy {
            return Err(problem);
        }
        tracing::warn!(profile = %id, problem = problem.name(), "a copy of a browser fails");
        let wishes = Wishes {
            as_installed: true,
            ..wishes.clone()
        };
        let opened = self.bring_up(id, &wishes).await;
        if opened.is_ok() {
            self.inner.dock.fails(id);
        }
        opened
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_profile_without_luck_does_not_take_the_icons_from_the_others() {
        let dock = Dock {
            folder: PathBuf::new(),
            failed: Mutex::default(),
        };
        let [first, second, third] = [(); 3].map(|()| ProfileId::new());
        let trusted = || [first, second, third].map(|id| dock.is_trusted_with(id));
        assert_eq!(trusted(), [true; 3]);
        for _ in 0..2 {
            dock.fails(first);
            assert_eq!(trusted(), [false, true, true]);
        }
        dock.fails(second);
        assert_eq!(trusted(), [false; 3]);
    }
}
