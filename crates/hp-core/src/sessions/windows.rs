//! Which processes have windows. The system tells it of the whole computer at once, however few one
//! asks about, so all the browsers share one answer.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use hp_platform::process::owners_of_windows;
use tokio::sync::Mutex;
use tokio::time::Instant;

type Owners = Arc<HashSet<u32>>;

/// A cheap handle; clones share the answer.
#[derive(Debug, Clone)]
pub struct Windows {
    ask: fn() -> HashSet<u32>,
    last: Arc<Mutex<Option<(Instant, Owners)>>>,
}

impl Default for Windows {
    fn default() -> Self {
        Self::told_by(owners_of_windows)
    }
}

impl Windows {
    fn told_by(ask: fn() -> HashSet<u32>) -> Self {
        Self {
            ask,
            last: Arc::default(),
        }
    }

    /// Whether one of the processes has a window, or had one within this time.
    pub async fn are_of(&self, processes: &[u32], within: Duration) -> bool {
        let owners = self.owners(within).await;
        processes.iter().any(|pid| owners.contains(pid))
    }

    async fn owners(&self, within: Duration) -> Owners {
        let mut last = self.last.lock().await;
        if let Some((at, owners)) = &*last
            && at.elapsed() < within
        {
            return Arc::clone(owners);
        }
        let asked = tokio::task::spawn_blocking(self.ask).await;
        let owners = Owners::new(asked.unwrap_or_else(|error| {
            tracing::error!(%error, "nobody knows whose windows there are");
            HashSet::new()
        }));
        *last = Some((Instant::now(), Arc::clone(&owners)));
        owners
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn the_system_is_asked_once_for_all_browsers() {
        const SECOND: Duration = Duration::from_secs(1);
        static ASKED: AtomicU32 = AtomicU32::new(0);
        let windows = Windows::told_by(|| HashSet::from([ASKED.fetch_add(1, Ordering::Relaxed)]));
        let all = (0..50).map(|browser| {
            let windows = windows.clone();
            async move {
                // They have not opened at the same moment.
                tokio::time::sleep(SECOND / 50 * browser).await;
                windows.are_of(&[browser], SECOND).await
            }
        });
        let have = futures::future::join_all(all).await;
        assert_eq!(have.iter().filter(|has| **has).count(), 1);
        assert!(windows.are_of(&[7, 0], SECOND).await);
        assert!(!windows.are_of(&[1], SECOND).await);
        // Whoever cannot wait gets a newer answer.
        assert!(windows.are_of(&[1], SECOND / 4).await);
        assert_eq!(ASKED.load(Ordering::Relaxed), 2);
    }
}
