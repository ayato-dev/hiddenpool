//! The folders with the data of the browsers. All of it is blocking work with the disk.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hp_domain::ProfileId;
use tokio::sync::{Mutex, OwnedMutexGuard};
use uuid::Uuid;

use crate::app_env::folder_size;

/// Holds the folders on their way out and in, next to the profiles: moving there is a rename.
const PURGE: &str = ".purge";
/// The ending of the folder with the archives of a profile.
const SEALED: &str = ".sealed";
/// The ending of the folder where an archive is unpacked.
const OPENING: &str = ".opening";
/// How the names of temporary folders begin. Whatever else lies beside them waits only to be
/// deleted.
const TEMPORARY: &str = "check-";

#[derive(Debug, Clone)]
pub(crate) struct ProfileFolders {
    root: PathBuf,
    moving: Arc<Mutex<()>>,
}

impl ProfileFolders {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            moving: Arc::default(),
        }
    }

    /// For whoever moves folders of profiles in or out of `.purge`: tidying must not put back what a
    /// purge has just set aside, nor delete what is about to become a profile.
    pub async fn alone(&self) -> OwnedMutexGuard<()> {
        Arc::clone(&self.moving).lock_owned().await
    }

    pub fn path(&self, id: ProfileId) -> PathBuf {
        self.root.join(id.to_string())
    }

    /// Where everything lies that is not at its place: on its way out, or on its way in until the
    /// database knows of the profile. [`Self::put_back`] ends that.
    pub fn aside(&self) -> Self {
        Self {
            root: self.root.join(PURGE),
            moving: Arc::clone(&self.moving),
        }
    }

    /// The archives of a profile with a password.
    pub fn archives(&self, id: ProfileId) -> PathBuf {
        self.root.join(format!("{id}{SEALED}"))
    }

    pub fn archive(&self, id: ProfileId, generation: u64, ending: &str) -> PathBuf {
        self.archives(id).join(format!("{generation}.{ending}"))
    }

    /// The profiles with archives, whatever the database knows of them.
    pub fn with_archives(&self) -> Vec<ProfileId> {
        let entries = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten();
        let id = |name: &str| name.strip_suffix(SEALED)?.parse().ok();
        entries
            .filter_map(|entry| id(entry.file_name().to_str()?))
            .collect()
    }

    /// Where an archive is unpacked: at its place a folder is always whole.
    pub fn opening(&self, id: ProfileId) -> PathBuf {
        self.root.join(format!("{id}{OPENING}"))
    }

    /// Everything of the profile: its place, and where it lies when it is not there.
    fn places(&self, id: ProfileId) -> [(PathBuf, PathBuf); 3] {
        let purge = self.root.join(PURGE);
        ["", SEALED, OPENING].map(|ending| {
            let name = format!("{id}{ending}");
            (self.root.join(&name), purge.join(name))
        })
    }

    /// Takes a folder away from its place at once and deletes it after that.
    pub fn throw_away(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(self.root.join(PURGE))?;
        let aside = self.root.join(PURGE).join(Uuid::new_v4().to_string());
        std::fs::rename(folder, &aside)?;
        delete_folder(&aside);
        Ok(())
    }

    /// A folder for work whose files nobody keeps. What a crash leaves of it goes at the next
    /// start.
    pub fn temporary(&self) -> PathBuf {
        let name = format!("{TEMPORARY}{}", Uuid::new_v4().simple());
        self.root.join(PURGE).join(name)
    }

    /// The temporary folders there are now. Before anybody has asked for one, they are what a
    /// crash has left.
    pub fn all_temporary(&self) -> Vec<PathBuf> {
        let folders = self.on_their_way_out();
        folders.filter(|folder| is_temporary(folder)).collect()
    }

    fn on_their_way_out(&self) -> impl Iterator<Item = PathBuf> + use<> {
        let entries = std::fs::read_dir(self.root.join(PURGE));
        let entries = entries.into_iter().flatten().flatten();
        entries.map(|entry| entry.path())
    }

    pub fn size(&self, ids: &[ProfileId]) -> u64 {
        let folders = ids.iter().flat_map(|id| self.places(*id));
        folders.map(|(place, _)| folder_size(&place, &[])).sum()
    }

    /// Moves the folders out of the way. Answers with the profiles that have no folder at its
    /// place any more; one with a folder in use stays as it is.
    pub fn set_aside(&self, ids: Vec<ProfileId>) -> Vec<ProfileId> {
        if let Err(e) = std::fs::create_dir_all(self.root.join(PURGE)) {
            tracing::warn!(error = %e, "cannot create the folder for deleted profiles");
        }
        let is_gone = |(place, aside): (PathBuf, PathBuf)| match std::fs::rename(&place, aside) {
            Ok(()) => true,
            Err(e) if e.kind() == ErrorKind::NotFound && !place.exists() => true,
            Err(e) => {
                tracing::info!(error = %e, "the data of a profile is in use");
                false
            }
        };
        let is_set_aside = |id: &ProfileId| {
            let is_set_aside = self.places(*id).into_iter().all(is_gone);
            if !is_set_aside {
                self.put_back(&[*id]);
            }
            is_set_aside
        };
        ids.into_iter().filter(is_set_aside).collect()
    }

    /// Whether all of it is at its place now.
    pub fn put_back(&self, ids: &[ProfileId]) -> bool {
        let mut is_back = true;
        for (id, (place, aside)) in ids
            .iter()
            .flat_map(|id| self.places(*id).map(|at| (id, at)))
        {
            if aside.exists()
                && let Err(e) = std::fs::rename(&aside, place)
            {
                tracing::error!(profile = %id, error = %e, "cannot put the data of a profile back");
                is_back = false;
            }
        }
        is_back
    }

    pub fn is_aside(&self, id: ProfileId) -> bool {
        self.places(id).iter().any(|(_, aside)| aside.exists())
    }

    /// What cannot be deleted now is deleted by [`Self::tidy`] at the next start.
    pub fn delete_set_aside(&self, ids: &[ProfileId]) {
        for (_, aside) in ids.iter().flat_map(|id| self.places(*id)) {
            delete_folder(&aside);
        }
    }

    /// Somebody may be at work in the temporary folders, so they stay.
    pub fn tidy(&self, known: &HashSet<ProfileId>) {
        for folder in self.on_their_way_out().filter(|it| !is_temporary(it)) {
            match profile_of(&folder) {
                Some(id) if known.contains(&id) => {
                    self.put_back(&[id]);
                }
                _ => delete_folder(&folder),
            }
        }
    }
}

fn is_temporary(folder: &Path) -> bool {
    let name = folder.file_name().and_then(OsStr::to_str);
    name.is_some_and(|name| name.starts_with(TEMPORARY))
}

/// Whose folder it is, whatever its ending.
fn profile_of(folder: &Path) -> Option<ProfileId> {
    let name = folder.file_name()?.to_str()?;
    name.split('.').next()?.parse().ok()
}

pub(super) fn delete_folder(path: &Path) {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            tracing::warn!(error = %e, "the data of a deleted profile stays until the next start");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(folder: &Path) {
        std::fs::create_dir_all(folder.join("browser")).unwrap();
    }

    #[test]
    fn work_that_goes_on_is_not_tidied_away() {
        let root = tempfile::tempdir().unwrap();
        let folders = ProfileFolders::new(root.path().to_path_buf());
        let (known, gone) = (ProfileId::new(), ProfileId::new());
        for place in [folders.path(known), folders.opening(known)] {
            make(&place);
        }
        for (_, aside) in folders.places(gone) {
            make(&aside);
        }
        assert_eq!(folders.set_aside(vec![known]), [known]);
        let work = folders.temporary();
        make(&work);
        folders.tidy(&HashSet::from([known]));
        assert!(folders.path(known).exists() && folders.opening(known).exists());
        let left: Vec<_> = folders.on_their_way_out().collect();
        assert_eq!(left, [work]);
        assert_eq!(folders.all_temporary(), left);
    }

    #[test]
    fn a_profile_is_set_aside_as_a_whole_or_not_at_all() {
        let root = tempfile::tempdir().unwrap();
        let folders = ProfileFolders::new(root.path().to_path_buf());
        let id = ProfileId::new();
        make(&folders.path(id));
        make(&folders.archives(id));
        // Something is in the way of the second one.
        let [_, (_, in_the_way), _] = folders.places(id);
        make(&in_the_way);
        assert_eq!(folders.set_aside(vec![id]), []);
        assert!(folders.path(id).exists() && folders.archives(id).exists());
    }
}
