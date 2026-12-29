//! The way of a profile to the network: a `SOCKS5` entrance on this computer, the rules about
//! destinations, and the proxies behind it.
//!
//! There is no second way out. A failure is told to the browser, never worked around: the only
//! code that opens connections is behind [`Dialer`], and only [`Route`] holds one (03 §7).

mod address;
pub mod check;
mod dial;
mod entrance;
mod here;
mod names;
mod policy;
mod port;
mod program;
mod route;
mod slip;
mod target;
mod tls;
mod tunnel;
pub mod worker;
#[cfg(feature = "test-support")]
pub mod world;

pub use dial::{Dialer, System};
pub use entrance::{Counts, Entrance, Limits, Look, Opening};
pub use here::straight;
pub use policy::allows;
pub use route::{BadHop, Explored, Route, Straight, Stream, Unexplored};
pub use slip::{Slips, Trick};
pub use target::Target;
