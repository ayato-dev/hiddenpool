//! The browsers HiddenPool drives: which versions there are, and how they get on this computer
//! (02 §5).

mod cookie_key;
mod foreign;
mod forget;
mod geo_files;
mod index;
mod launch;
mod left_behind;
mod made_again;
mod ours;
mod packages;
mod page;
mod tabs;
mod way_out;

pub use cookie_key::{bind_cookie_key, cookie_key};
pub use foreign::keep_only_data;
pub use forget::forget_extensions;
pub use geo_files::{GEO_SOURCE, GeoFiles, GeoPaths};
pub use index::{EngineIndex, IndexEntry, IndexError, IndexFile, PLATFORM, TOOLS};
pub use launch::{Hands, Launch, Network, refusal};
pub use left_behind::stays_behind;
pub use made_again::is_made_again;
pub use ours::{is_download, is_geo_file};
pub use packages::download::bring_program;
pub use packages::{ENGINES, Packages, PackagesError, is_installation};
pub use page::{Loaded, Page, load};
pub use tabs::{begins_anew, bring_tabs_back, keep_tabs};
pub use way_out::{Line, NoLine, Opening, WayOut};
