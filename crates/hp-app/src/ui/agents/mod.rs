//! The section "Agents" (07 §7): programs that work with the profiles themselves.

mod add;
pub mod asks;
mod connect;
mod details;
mod journal;
mod programs;
mod screen;
mod store;
#[cfg(all(test, feature = "test-support"))]
mod tests;
mod words;

pub use connect::lead_again;
#[cfg(feature = "test-support")]
pub use connect::pretend_new_key;
pub use screen::{AgentsScreen, stop_all};
pub use store::{AgentsStore, take_the_notice_back};
