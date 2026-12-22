//! What is remembered on the disk about open browsers (01 §8.1): after a crash of HiddenPool
//! they go on, and the next start finds them by this file.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use hp_domain::ProfileId;
use hp_platform::process::Identity;
use serde::{Deserialize, Serialize};

const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub profile_id: ProfileId,
    pub process: Identity,
    pub since: i64,
}

#[derive(Serialize, Deserialize)]
struct Document {
    format: u32,
    sessions: Vec<Record>,
}

#[derive(Debug)]
pub struct RecordFile(PathBuf);

impl RecordFile {
    pub fn new(data: &Path) -> Self {
        Self(data.join("run").join("state.json"))
    }

    /// Nothing is remembered when the file is missing or damaged.
    pub fn read(&self) -> Vec<Record> {
        let bytes = match std::fs::read(&self.0) {
            Ok(bytes) => bytes,
            Err(e) => {
                if e.kind() != ErrorKind::NotFound {
                    tracing::warn!(error = %e, "cannot read which profiles were open");
                }
                return Vec::new();
            }
        };
        if let Ok(Document {
            format: FORMAT,
            sessions,
        }) = serde_json::from_slice(&bytes)
        {
            return sessions;
        }
        tracing::warn!("the file with the open profiles is damaged");
        Vec::new()
    }

    /// Replaces the file at once.
    pub fn write(&self, sessions: Vec<Record>) -> std::io::Result<()> {
        if let Some(folder) = self.0.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let document = Document {
            format: FORMAT,
            sessions,
        };
        let new = self.0.with_extension("json.new");
        std::fs::write(&new, serde_json::to_vec(&document)?)?;
        std::fs::rename(new, &self.0)
    }
}
