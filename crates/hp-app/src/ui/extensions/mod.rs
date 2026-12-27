//! The section "Extensions" (07 §5).

mod add;
mod choice;
mod details;
mod ready;
mod screen;
mod sets;
mod store;
#[cfg(all(test, feature = "test-support"))]
mod tests;
pub mod words;

#[cfg(feature = "test-support")]
pub use choice::{Gift, give};
pub use choice::{for_new, for_profiles, summary};
pub use screen::ExtensionsScreen;
pub use store::{Changed, ExtensionsStore};
