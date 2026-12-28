//! Where the exits of proxies are: the base of addresses and its way onto this computer.

use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hp_domain::Clock;
use hp_domain::geo::GeoBaseState;
use hp_domain::route::Place;
use hp_engines::{GeoFiles, GeoPaths};
use hp_fingerprint::{GeoBase, GeoError};
use hp_platform::mapped::MappedFile;
use hp_platform::sync::lock;
use tokio::time::sleep;

use crate::again::is_due;

/// An old base serves well: a newer one is asked for no more often than this.
const ASK_AGAIN: Duration = Duration::from_hours(12);
const LOOK_EVERY: Duration = Duration::from_millis(300);

/// There is no base to ask yet.
#[derive(Debug)]
pub(crate) struct NoBase;

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub(crate) struct Places {
    files: GeoFiles,
    clock: Arc<dyn Clock>,
    /// When, by the clock on the wall.
    asked: Arc<Mutex<Option<i64>>>,
}

impl Places {
    pub fn new(files: GeoFiles, clock: Arc<dyn Clock>) -> Self {
        Self {
            files,
            clock,
            asked: Arc::default(),
        }
    }

    pub fn state(&self) -> GeoBaseState {
        self.files.state()
    }

    /// Whether it is time to ask for a base: there is none, or it was not asked for lately.
    pub fn is_wanted(&self) -> bool {
        let is_here = matches!(self.state(), GeoBaseState::Ready { .. });
        let now = self.clock.now_ms();
        let mut asked = lock(&self.asked);
        let is_wanted = !is_here || asked.is_none_or(|asked| is_due(asked, ASK_AGAIN, now));
        if is_wanted {
            *asked = Some(now);
        }
        is_wanted
    }

    /// Gets the newest base and tells whether it is another one than before.
    pub async fn bring(&self) -> bool {
        let before = self.state();
        self.load().await;
        let after = self.state();
        matches!(after, GeoBaseState::Ready { .. }) && after != before
    }

    /// Waits for the base that is on its way and tells whether it has come.
    pub async fn wait(&self) -> bool {
        self.load().await;
        while matches!(self.state(), GeoBaseState::Downloading { .. }) {
            sleep(LOOK_EVERY).await;
        }
        matches!(self.state(), GeoBaseState::Ready { .. })
    }

    /// Goes on to its end even if nobody waits any more.
    async fn load(&self) {
        let (files, now) = (self.files.clone(), self.clock.now_ms());
        let loaded = tokio::spawn(async move { files.bring(now, is_good).await }).await;
        if let Err(error) = loaded {
            tracing::error!(%error, "the base of places was not loaded");
        }
    }

    /// Opens the base for every question, so that a new one can take its place at any time.
    pub async fn find(&self, ip: IpAddr) -> Result<Option<Place>, NoBase> {
        let files = self.files.clone();
        let looked = tokio::task::spawn_blocking(move || {
            let paths = files.paths().ok_or(NoBase)?;
            open(&paths).map(|base| base.find(ip)).map_err(|error| {
                tracing::error!(%error, "the base of places cannot be read");
                NoBase
            })
        });
        looked.await.unwrap_or(Err(NoBase))
    }
}

#[derive(Debug, thiserror::Error)]
enum OpenError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Geo(#[from] GeoError),
}

fn open(paths: &GeoPaths) -> Result<GeoBase<MappedFile>, OpenError> {
    let cities = MappedFile::open(&paths.cities)?;
    let networks = MappedFile::open(&paths.networks)?;
    Ok(GeoBase::new(cities, networks)?)
}

fn is_good(paths: &GeoPaths) -> bool {
    match open(paths) {
        Ok(_) => true,
        Err(error) => {
            tracing::error!(%error, "a base of places is not good");
            false
        }
    }
}
