//! The base that tells where an address is: DB-IP Lite, two files a month (03 §8.5).

use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Read as _, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use flate2::bufread::GzDecoder;
use hp_domain::clock::format_utc_date;
use hp_domain::engine::InstallProblem;
use hp_domain::geo::GeoBaseState;
use hp_platform::files::patiently;
use reqwest::StatusCode;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::ours::{BASES, PART, is_geo_file};
use crate::packages::Failure;
use crate::packages::download::download;
use crate::way_out::WayOut;

/// Where the base comes from.
pub const GEO_SOURCE: &str = "https://download.db-ip.com/free";
/// No base of this kind comes near: whatever is longer is not one.
const LARGEST: u64 = 1024 * 1024 * 1024;
/// Told about the progress no more often than after so many bytes.
const STEP: u64 = 1024 * 1024;

/// The two files of one month.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeoPaths {
    pub cities: PathBuf,
    pub networks: PathBuf,
    /// `2026-12`.
    pub month: String,
}

struct Inner {
    way_out: Arc<dyn WayOut>,
    source: String,
    folder: PathBuf,
    downloads: PathBuf,
    state: watch::Sender<GeoBaseState>,
    changed: Box<dyn Fn() + Send + Sync>,
}

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub struct GeoFiles {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for GeoFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeoFiles").finish_non_exhaustive()
    }
}

impl GeoFiles {
    /// `changed` is called whenever [`Self::state`] is another one.
    /// `source` is [`GEO_SOURCE`] outside the tests.
    pub fn from_source(
        source: &str,
        folder: PathBuf,
        downloads: PathBuf,
        way_out: Arc<dyn WayOut>,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let state = newest(&folder).map_or(GeoBaseState::Missing, |paths| GeoBaseState::Ready {
            month: paths.month,
        });
        Self {
            inner: Arc::new(Inner {
                way_out,
                source: source.to_owned(),
                folder,
                downloads,
                state: watch::Sender::new(state),
                changed: Box::new(changed),
            }),
        }
    }

    #[must_use]
    pub fn state(&self) -> GeoBaseState {
        self.inner.state.borrow().clone()
    }

    /// The state as soon as no base is on its way.
    pub async fn arrived(&self) -> GeoBaseState {
        let mut state = self.inner.state.subscribe();
        let is_there = |state: &GeoBaseState| !matches!(state, GeoBaseState::Downloading { .. });
        let arrived = state.wait_for(is_there).await;
        arrived.map_or(GeoBaseState::Missing, |state| state.clone())
    }

    /// The newest files that are here. Looks at the disk.
    #[must_use]
    pub fn paths(&self) -> Option<GeoPaths> {
        newest(&self.inner.folder)
    }

    /// Brings the base of the month of `now_ms`, or of the one before while it is not out yet.
    /// `is_good` looks at the files before they are used. Does nothing when a good base is here
    /// or on its way.
    pub async fn bring(&self, now_ms: i64, is_good: fn(&GeoPaths) -> bool) {
        let months = months(now_ms);
        let folder = self.inner.folder.clone();
        let here = tokio::task::spawn_blocking(move || newest(&folder).filter(is_good));
        let here = here.await.ok().flatten().map(|paths| paths.month);
        if here.as_ref() == Some(&months[0]) {
            return;
        }
        let begins = self.inner.state.send_if_modified(|state| {
            let begins = !matches!(state, GeoBaseState::Downloading { .. });
            if begins {
                *state = GeoBaseState::Downloading { done: 0, total: 0 };
            }
            begins
        });
        if !begins {
            return;
        }
        (self.inner.changed)();
        let brought = self.bring_one_of(&months, here.as_deref(), is_good).await;
        let state = match (brought, here) {
            (Ok(month), _) => GeoBaseState::Ready { month },
            // The older one goes on serving.
            (Err(failure), Some(month)) => {
                tracing::warn!(%failure, "the base of places was not updated");
                GeoBaseState::Ready { month }
            }
            (Err(failure), None) => {
                tracing::error!(%failure, "there is no base of places");
                let problem = failure.problem().unwrap_or(InstallProblem::Network);
                GeoBaseState::Failed { problem }
            }
        };
        self.set(state);
    }

    async fn bring_one_of(
        &self,
        months: &[String; 2],
        here: Option<&str>,
        is_good: fn(&GeoPaths) -> bool,
    ) -> Result<String, Failure> {
        let mut last = Failure::Refused(StatusCode::NOT_FOUND.as_u16());
        for month in months {
            if here == Some(month) {
                return Ok(month.clone());
            }
            match self.bring_month(month, is_good).await {
                Ok(()) => return Ok(month.clone()),
                Err(Failure::Refused(code)) => last = Failure::Refused(code),
                Err(failure) => return Err(failure),
            }
        }
        Err(last)
    }

    async fn bring_month(
        &self,
        month: &str,
        is_good: fn(&GeoPaths) -> bool,
    ) -> Result<(), Failure> {
        let inner = &self.inner;
        tokio::fs::create_dir_all(&inner.folder).await?;
        tokio::fs::create_dir_all(&inner.downloads).await?;
        let mut files = Vec::new();
        for kind in BASES {
            let url = format!("{}/{kind}-{month}.mmdb.gz", inner.source);
            files.push((kind, self.size(&url).await?, url));
        }
        let total: u64 = files.iter().map(|(_, size, _)| size).sum();
        let mut before = 0;
        for (kind, size, url) in &files {
            let part = inner
                .downloads
                .join(format!("{kind}-{month}.mmdb.gz{PART}"));
            let told = AtomicU64::new(0);
            let on_progress = |done: u64| {
                if done == *size || done >= told.load(Ordering::Relaxed) + STEP {
                    told.store(done, Ordering::Relaxed);
                    let done = before + done;
                    self.set(GeoBaseState::Downloading { done, total });
                }
            };
            let never = CancellationToken::new();
            download(&*inner.way_out, url, *size, &part, &never, on_progress).await?;
            before += size;
            let new = new_file(&inner.folder, kind, month);
            tokio::task::spawn_blocking(move || {
                let unpacked = unpack(&part, &new);
                // Kept only while it may be of use: a broken file must not be gone on with.
                let _ = std::fs::remove_file(&part);
                unpacked
            })
            .await??;
        }
        let (folder, month) = (inner.folder.clone(), month.to_owned());
        tokio::task::spawn_blocking(move || put_in_place(&folder, &month, is_good)).await?
    }

    async fn size(&self, url: &str) -> Result<u64, Failure> {
        let line = self.inner.way_out.open().await?;
        let answer = line.client.head(url).send().await;
        let answer = answer.map_err(|error| Failure::from(error).along(&line))?;
        if !answer.status().is_success() {
            return Err(Failure::Refused(answer.status().as_u16()));
        }
        let length = answer.headers().get(reqwest::header::CONTENT_LENGTH);
        let length = length.and_then(|length| length.to_str().ok()?.parse().ok());
        length
            .filter(|length| (1..LARGEST).contains(length))
            .ok_or(Failure::WrongFile)
    }

    fn set(&self, state: GeoBaseState) {
        self.inner.state.send_replace(state);
        (self.inner.changed)();
    }
}

/// This month and the one before it.
fn months(now_ms: i64) -> [String; 2] {
    let month = |ms| format_utc_date(ms)[..7].to_owned();
    let this = month(now_ms);
    let day: i64 = format_utc_date(now_ms)[8..].parse().unwrap_or(1);
    [this, month(now_ms - day * 24 * 60 * 60 * 1000)]
}

fn file(folder: &Path, kind: &str, month: &str) -> PathBuf {
    folder.join(format!("{kind}-{month}.mmdb"))
}

fn new_file(folder: &Path, kind: &str, month: &str) -> PathBuf {
    folder.join(format!("{kind}-{month}.mmdb.new"))
}

fn paths(folder: &Path, month: &str, name: fn(&Path, &str, &str) -> PathBuf) -> GeoPaths {
    let [cities, networks] = BASES.map(|kind| name(folder, kind, month));
    GeoPaths {
        cities,
        networks,
        month: month.to_owned(),
    }
}

fn newest(folder: &Path) -> Option<GeoPaths> {
    let months = std::fs::read_dir(folder).ok()?.filter_map(|entry| {
        let name = entry.ok()?.file_name().into_string().ok()?;
        let month = name.strip_prefix(BASES[0])?.strip_prefix('-')?;
        Some(month.strip_suffix(".mmdb")?.to_owned())
    });
    let month = months.max()?;
    Some(paths(folder, &month, file)).filter(|paths| paths.networks.is_file())
}

fn unpack(packed: &Path, to: &Path) -> Result<(), Failure> {
    let mut to = BufWriter::new(File::create(to)?);
    unpack_into(BufReader::new(File::open(packed)?), &mut to)?;
    to.flush()?;
    to.into_inner()
        .map_err(std::io::IntoInnerError::into_error)?
        .sync_all()?;
    Ok(())
}

fn unpack_into(packed: impl BufRead, to: &mut impl Write) -> Result<(), Failure> {
    let mut from = GzDecoder::new(packed).take(LARGEST);
    let copied = std::io::copy(&mut from, to).map_err(|error| match error.kind() {
        // It is no archive, or not a whole one. Everything else is about the disk.
        ErrorKind::InvalidInput | ErrorKind::UnexpectedEof => Failure::WrongFile,
        _ => error.into(),
    })?;
    if copied == LARGEST {
        return Err(Failure::WrongFile);
    }
    Ok(())
}

fn put_in_place(folder: &Path, month: &str, is_good: fn(&GeoPaths) -> bool) -> Result<(), Failure> {
    let new = paths(folder, month, new_file);
    if !is_good(&new) {
        for path in [&new.cities, &new.networks] {
            let _ = std::fs::remove_file(path);
        }
        return Err(Failure::WrongFile);
    }
    let place = paths(folder, month, file);
    // The cities come last: the base is here as soon as they are.
    patiently(|| std::fs::rename(&new.networks, &place.networks))?;
    patiently(|| std::fs::rename(&new.cities, &place.cities))?;
    for entry in std::fs::read_dir(folder)?.filter_map(Result::ok) {
        let path = entry.path();
        let is_ours = entry.file_name().to_str().is_some_and(is_geo_file);
        if is_ours && path != place.cities && path != place.networks {
            // An older one may be open; the next update tries again.
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_month_before_january_is_december() {
        let day = 24 * 60 * 60 * 1000;
        // 2026-12-22 and 2027-01-31.
        assert_eq!(months(1_797_897_600_000), ["2026-12", "2026-11"]);
        assert_eq!(months(1_797_897_600_000 + 40 * day), ["2027-01", "2026-12"]);
    }

    #[test]
    fn a_full_disk_is_not_a_wrong_file() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(ErrorKind::StorageFull.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut packed = Vec::new();
        let mut packer = flate2::read::GzEncoder::new(&b"places"[..], flate2::Compression::fast());
        packer.read_to_end(&mut packed).unwrap();
        let problem = |packed: &[u8], to: &mut dyn Write| {
            let mut to = to;
            let failure = unpack_into(packed, &mut to).err()?;
            failure.problem()
        };
        assert_eq!(problem(&packed, &mut Vec::new()), None);
        assert_eq!(problem(&packed, &mut Full), Some(InstallProblem::Disk));
        for wrong in [&packed[..packed.len() - 9], b"<html>not here</html>"] {
            let problem = problem(wrong, &mut Vec::new());
            assert_eq!(problem, Some(InstallProblem::WrongFile));
        }
    }

    #[test]
    fn only_a_whole_base_counts() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(newest(dir.path()), None);
        let write = |name: &str| std::fs::write(dir.path().join(name), b"x").unwrap();
        write("dbip-city-lite-2026-11.mmdb");
        assert_eq!(newest(dir.path()), None);
        write("dbip-asn-lite-2026-11.mmdb");
        write("dbip-city-lite-2026-12.mmdb.new");
        assert_eq!(newest(dir.path()).unwrap().month, "2026-11");
    }
}
