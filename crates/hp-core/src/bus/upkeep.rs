//! What the core does by itself, whether anybody asks or not.

use std::sync::Weak;
use std::time::Duration;

use hp_domain::backup::{Copy, CopyKind};
use hp_domain::event::CoreEvent;

use super::{Core, Inner};

/// Empties the bin of what has lain there longer than the settings allow (08 §5). Ends with
/// the core.
pub(super) async fn keep_trash_tidy(core: Weak<Inner>) {
    const FIRST: Duration = Duration::from_secs(60);
    const EVERY: Duration = Duration::from_hours(6);
    let mut pause = FIRST;
    loop {
        tokio::time::sleep(pause).await;
        pause = EVERY;
        let Some(core) = core.upgrade().map(|inner| Core { inner }) else {
            return;
        };
        let profiles = &core.inner.profiles;
        if let Err(e) = profiles.tidy_folders().await {
            tracing::warn!(error = %e, "cannot tidy the folders of deleted profiles");
        }
        let Some(days) = core.inner.settings.view().await.db.trash_retention_days else {
            continue;
        };
        match profiles.purge_older_than(days).await {
            Ok(purged) if purged.count > 0 => {
                tracing::info!(count = purged.count, "expired profiles left the bin");
                core.publish(CoreEvent::ProfilesChanged {
                    revision: profiles.bump(),
                });
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "cannot empty the bin"),
        }
    }
}

/// This may be another version of the program than the last time, with other browsers.
pub(super) async fn leave_withdrawn(core: Weak<Inner>) {
    let Some(core) = core.upgrade().map(|inner| Core { inner }) else {
        return;
    };
    match core.inner.engines.leave_withdrawn().await {
        Ok(true) => core.publish_profiles(),
        Ok(false) => {}
        Err(error) => tracing::error!(%error, "profiles stay with browsers nobody can bring"),
    }
}

/// Copies the database once a day, if the person has not switched it off (08 §2.11). Ends with
/// the core.
pub(super) async fn keep_copies(core: Weak<Inner>) {
    const EVERY: Duration = Duration::from_hours(1);
    const DAY_MS: i64 = 24 * 60 * 60 * 1000;
    /// With less than this on the disk the last bytes are for something else.
    const SPARE: u64 = 200 << 20;
    let mut pause = Duration::from_mins(1);
    loop {
        tokio::time::sleep(pause).await;
        pause = EVERY;
        let Some(inner) = core.upgrade() else {
            return;
        };
        if !inner.settings.view().await.db.backup_daily {
            continue;
        }
        let data = &inner.env.roots.data;
        let copies = hp_store::copies(data);
        let last = copies.iter().find(|copy| copy.kind == CopyKind::Daily);
        let is_old = |copy: &Copy| inner.clock.now_ms() - copy.created_at >= DAY_MS;
        if !last.is_none_or(is_old) {
            continue;
        }
        if hp_platform::os::free_space(data).is_some_and(|free| free < SPARE) {
            tracing::warn!("no room for the daily copy of the database");
            continue;
        }
        if let Err(error) = inner.store.back_up(data, CopyKind::Daily).await {
            tracing::error!(%error, "no daily copy of the database");
        }
    }
}

impl Core {
    pub(super) fn tidy_ways(&self) {
        let (store, network) = (self.inner.store.clone(), self.inner.network.clone());
        tokio::spawn(async move {
            if let Ok(cards) = store.routes().list().await {
                let routes = cards.iter().map(|card| card.id).collect();
                let tidied = tokio::task::spawn_blocking(move || network.tidy(&routes)).await;
                if let Err(error) = tidied {
                    tracing::warn!(%error, "what deleted routes have left is not tidied");
                }
            }
        });
    }

    /// Brings what the saved ways need, in the background.
    pub(super) fn bring_programs(&self) {
        let (store, tools) = (self.inner.store.clone(), self.inner.tools.clone());
        tokio::spawn(async move {
            match store.routes().list().await {
                Ok(cards) => tools.bring_for(&cards).await,
                Err(error) => tracing::warn!(%error, "nobody knows what the ways need"),
            }
        });
    }
}
