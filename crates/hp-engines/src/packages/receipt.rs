//! What an installed version consists of, written next to it (02 §5.4). The receipt is the
//! proof of an installation: a folder without one is not a version.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use hp_domain::profile::{EngineId, VersionId};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::{Failure, unpack};
use crate::ours::is_beside;

const NAME: &str = "install.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledFile {
    /// From the folder of the version, with `/`.
    #[serde(rename = "p")]
    pub path: String,
    #[serde(rename = "s")]
    pub size: u64,
    #[serde(rename = "h")]
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub engine: EngineId,
    pub name: String,
    pub based_on: String,
    pub version: VersionId,
    pub browser_version: String,
    pub license: String,
    pub source_url: String,
    /// The program, from the folder of the version.
    pub executable: String,
    pub files: Vec<InstalledFile>,
    /// Links to other files of the version, as programs for a Mac have them: where each is and
    /// what it says.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub links: BTreeMap<String, String>,
}

impl Receipt {
    pub fn write(&self, folder: &Path) -> Result<(), Failure> {
        fs::write(folder.join(NAME), serde_json::to_vec(self)?)?;
        Ok(())
    }

    /// `None` when the folder does not hold a finished installation.
    pub fn read(folder: &Path) -> Option<Self> {
        let json = fs::read(folder.join(NAME)).ok()?;
        serde_json::from_slice(&json)
            .inspect_err(|e| tracing::warn!(error = %e, "the receipt of a browser is damaged"))
            .ok()
    }

    /// The program as it was installed.
    pub fn program(&self) -> Option<&InstalledFile> {
        self.files.iter().find(|file| file.path == self.executable)
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// Compares every file with what was installed.
    pub fn check(&self, folder: &Path, stop: &CancellationToken) -> Result<(), Failure> {
        for file in &self.files {
            let path = folder.join(&file.path);
            let same_size = fs::metadata(&path).is_ok_and(|found| found.len() == file.size);
            if !same_size || unpack::hash_of(&path, stop)? != file.sha256 {
                tracing::warn!(file = file.path, "a file of a browser is not what it was");
                return Err(Failure::Damaged);
            }
        }
        for (link, target) in &self.links {
            if fs::read_link(folder.join(link)).ok().as_deref() != Some(Path::new(target)) {
                tracing::warn!(link, "a link of a browser is not what it was");
                return Err(Failure::Damaged);
            }
        }
        Ok(())
    }
}

/// The finished installations below `root`, which has a folder for each engine.
pub fn installed(root: &Path) -> Vec<(PathBuf, Receipt)> {
    folders(root)
        .flat_map(|engine| folders(&engine).collect::<Vec<_>>())
        .filter(|folder| !is_temporary(folder))
        .filter_map(|folder| {
            let receipt = Receipt::read(&folder)?;
            Some((folder, receipt))
        })
        .collect()
}

/// Folders of an installation or a removal that did not finish.
pub fn leftovers(root: &Path) -> Vec<PathBuf> {
    folders(root)
        .flat_map(|engine| folders(&engine).collect::<Vec<_>>())
        .filter(|folder| is_temporary(folder))
        .collect()
}

/// Whether an installation has made the folder, finished or not, and not the person.
#[must_use]
pub fn is_installation(folder: &Path) -> bool {
    is_temporary(folder) || folder.join(NAME).is_file()
}

fn is_temporary(folder: &Path) -> bool {
    let name = folder.file_name().and_then(OsStr::to_str);
    name.is_some_and(is_beside)
}

fn folders(root: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
}
