//! Folders whose files are only in the memory of the computer. Nothing of them was ever on the
//! disk, so nothing can be found there later.

#[cfg(target_os = "macos")]
pub use mac::{Keeper, cover, install_driver, offer};

use crate::PlatformError;
use crate::process::SpawnError;
pub use crate::sys::system::ram::uncover;
#[cfg(windows)]
pub use crate::sys::windows::ram::{
    ASSURED, KIND, Keeper, Locked, cover, install_driver, is_scarce, offer,
};

/// Why there is no memory over a folder.
#[derive(Debug, thiserror::Error)]
pub enum NotCovered {
    #[error("the computer has no memory to spare")]
    Scarce,
    #[error(transparent)]
    Failed(#[from] SpawnError),
}

impl From<PlatformError> for NotCovered {
    fn from(error: PlatformError) -> Self {
        Self::Failed(error.into())
    }
}

/// The system itself keeps the files, so no process of ours can take them along.
#[cfg(target_os = "macos")]
mod mac {
    use std::convert::Infallible;
    use std::path::Path;

    use hp_domain::memory::InMemory;

    use super::NotCovered;
    use crate::PlatformError;
    use crate::process::SpawnSpec;
    use crate::sys::system::ram;

    /// See the same on Windows.
    #[derive(Debug)]
    pub struct Keeper(Infallible);

    impl Keeper {
        pub fn over(_folder: &Path) -> impl Future<Output = Option<Self>> + use<> {
            std::future::ready(None)
        }

        #[allow(clippy::unused_async, reason = "on Windows it waits")]
        pub async fn gone(&self) {
            match self.0 {}
        }

        #[must_use]
        pub fn is_gone(&self) -> bool {
            match self.0 {}
        }

        pub fn end(&self) -> Result<(), PlatformError> {
            match self.0 {}
        }
    }

    /// Whether the files of folders in this one can be kept in memory.
    #[must_use]
    pub fn offer(_parent: &Path) -> InMemory {
        InMemory::Yes
    }

    /// There is none, and [`offer`] never asks for it.
    pub fn install_driver(_installer: &Path, _sum: &str) -> Result<bool, PlatformError> {
        Ok(false)
    }

    /// Lays memory over the empty `folder`.
    pub async fn cover(folder: &Path, _keeper: SpawnSpec) -> Result<Option<Keeper>, NotCovered> {
        let folder = folder.to_path_buf();
        let laid = tokio::task::spawn_blocking(move || ram::cover(&folder)).await;
        let laid = laid.map_err(|error| PlatformError::Os {
            call: "ram::cover",
            message: error.to_string(),
        })?;
        // There is no other reason why the system would refuse it.
        laid.map(|()| None).map_err(|error| {
            tracing::error!(%error, "a folder does not get its memory");
            NotCovered::Scarce
        })
    }
}
