//! The folders with the data of the browsers. All of it is blocking work with the disk.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use hp_domain::ProfileId;

use crate::app_env::folder_size;

/// Holds the folders on their way out, next to the profiles: moving there is a rename.
const PURGE: &str = ".purge";
/// The ending of the folder with the archives of a profile.
const SEALED: &str = ".sealed";

#[derive(Debug, Clone)]
pub(crate) struct ProfileFolders {
    root: PathBuf,
}

impl ProfileFolders {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn path(&self, id: ProfileId) -> PathBuf {
        self.root.join(id.to_string())
    }

    /// The archives of a profile with a password.
    pub fn archives(&self, id: ProfileId) -> PathBuf {
        self.root.join(format!("{id}{SEALED}"))
    }

    pub fn archive(&self, id: ProfileId, generation: u64, ending: &str) -> PathBuf {
        self.archives(id).join(format!("{generation}.{ending}"))
    }

    /// Where an archive is unpacked: at its place a folder is always whole.
    pub fn opening(&self, id: ProfileId) -> PathBuf {
        self.root.join(format!("{id}.opening"))
    }

    /// Everything of the profile: where it lies, and where it goes on its way out.
    fn places(&self, id: ProfileId) -> [(PathBuf, PathBuf); 2] {
        let purge = self.root.join(PURGE);
        [
            (self.path(id), purge.join(id.to_string())),
            (self.archives(id), purge.join(format!("{id}{SEALED}"))),
        ]
    }

    /// Takes a folder away from its place at once and deletes it after that.
    pub fn throw_away(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(self.root.join(PURGE))?;
        let aside = self.temporary();
        std::fs::rename(folder, &aside)?;
        delete_folder(&aside);
        Ok(())
    }

    /// A folder for a browser nobody keeps. What a crash leaves of it goes at the next start.
    pub fn temporary(&self) -> PathBuf {
        let name = format!("check-{}", uuid::Uuid::new_v4().simple());
        self.root.join(PURGE).join(name)
    }

    pub fn size(&self, ids: &[ProfileId]) -> u64 {
        let folders = ids
            .iter()
            .flat_map(|id| [self.path(*id), self.archives(*id)]);
        folders.map(|folder| folder_size(&folder, &[])).sum()
    }

    /// Moves the folders out of the way. Answers with the profiles that have no folder at its
    /// place any more; a folder in use stays where it is.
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
        ids.into_iter()
            .filter(|id| self.places(*id).into_iter().all(is_gone))
            .collect()
    }

    pub fn put_back(&self, ids: &[ProfileId]) {
        for (id, (place, aside)) in ids
            .iter()
            .flat_map(|id| self.places(*id).map(|at| (id, at)))
        {
            if aside.exists()
                && let Err(e) = std::fs::rename(&aside, place)
            {
                tracing::error!(profile = %id, error = %e, "cannot put the data of a profile back");
            }
        }
    }

    /// What cannot be deleted now is deleted by [`Self::tidy`] at the next start.
    pub fn delete_set_aside(&self, ids: &[ProfileId]) {
        for (_, aside) in ids.iter().flat_map(|id| self.places(*id)) {
            delete_folder(&aside);
        }
    }

    pub fn tidy(&self, known: &HashSet<ProfileId>) {
        let Ok(entries) = std::fs::read_dir(self.root.join(PURGE)) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let name = name.to_str().map(|name| name.trim_end_matches(SEALED));
            let id: Option<ProfileId> = name.and_then(|name| name.parse().ok());
            match id {
                Some(id) if known.contains(&id) => self.put_back(&[id]),
                _ => delete_folder(&entry.path()),
            }
        }
    }
}

fn delete_folder(path: &Path) {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            tracing::warn!(error = %e, "the data of a deleted profile stays until the next start");
        }
        _ => {}
    }
}
