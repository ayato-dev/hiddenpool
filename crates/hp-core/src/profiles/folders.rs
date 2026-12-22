//! The folders with the data of the browsers. All of it is blocking work with the disk.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use hp_domain::ProfileId;

use crate::app_env::folder_size;

/// Holds the folders on their way out, next to the profiles: moving there is a rename.
const PURGE: &str = ".purge";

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

    fn aside(&self, id: ProfileId) -> PathBuf {
        self.root.join(PURGE).join(id.to_string())
    }

    /// A folder for a browser nobody keeps. What a crash leaves of it goes at the next start.
    pub fn temporary(&self) -> PathBuf {
        let name = format!("check-{}", uuid::Uuid::new_v4().simple());
        self.root.join(PURGE).join(name)
    }

    pub fn size(&self, ids: &[ProfileId]) -> u64 {
        ids.iter().map(|id| folder_size(&self.path(*id), &[])).sum()
    }

    /// Moves the folders out of the way. Answers with the profiles that have no folder at its
    /// place any more; a folder in use stays where it is.
    pub fn set_aside(&self, ids: Vec<ProfileId>) -> Vec<ProfileId> {
        if let Err(e) = std::fs::create_dir_all(self.root.join(PURGE)) {
            tracing::warn!(error = %e, "cannot create the folder for deleted profiles");
        }
        ids.into_iter()
            .filter(|id| match std::fs::rename(self.path(*id), self.aside(*id)) {
                Ok(()) => true,
                Err(e) if e.kind() == ErrorKind::NotFound && !self.path(*id).exists() => true,
                Err(e) => {
                    tracing::info!(profile = %id, error = %e, "the data of a profile is in use");
                    false
                }
            })
            .collect()
    }

    pub fn put_back(&self, ids: &[ProfileId]) {
        for id in ids {
            let aside = self.aside(*id);
            if aside.exists()
                && let Err(e) = std::fs::rename(&aside, self.path(*id))
            {
                tracing::error!(profile = %id, error = %e, "cannot put the data of a profile back");
            }
        }
    }

    /// What cannot be deleted now is deleted by [`Self::tidy`] at the next start.
    pub fn delete_set_aside(&self, ids: &[ProfileId]) {
        for id in ids {
            delete_folder(&self.aside(*id));
        }
    }

    pub fn tidy(&self, known: &HashSet<ProfileId>) {
        let Ok(entries) = std::fs::read_dir(self.root.join(PURGE)) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let id: Option<ProfileId> = entry.file_name().to_str().and_then(|n| n.parse().ok());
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
