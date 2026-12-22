//! The browsers HiddenPool drives: which versions there are, and how they get on this computer
//! (02 §5).

mod index;
mod packages;

pub use index::{EngineIndex, IndexEntry, IndexError, IndexFile};
pub use packages::{Packages, PackagesError};
