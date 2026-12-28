//! Subscriptions: added by hand, read again by themselves (03 §9.7).

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use hp_domain::command::subscriptions::{SubscriptionAdd, SubscriptionListOutput};
use hp_domain::event::CoreEvent;
use hp_domain::profile::RouteName;
use hp_domain::subscription::{Answer, FetchProblem, SubscriptionCard, USUAL_HOURS, address_of};
use hp_domain::{Clock, SubscriptionId};
use hp_engines::{Page, WayOut};
use hp_platform::sync::lock;
use hp_store::{Fetched, Store, Vault};
use tokio::sync::{Semaphore, broadcast};
use tokio::time::{MissedTickBehavior, interval};

use crate::bus::WeakCore;
use crate::error::CoreError;

/// How often somebody looks whether it is time.
const LOOK_EVERY: Duration = Duration::from_mins(10);
const AT_ONCE: usize = 2;
/// After a failure it is tried again sooner than usual.
const AFTER_FAILURE_MS: i64 = 60 * 60 * 1000;
const HOUR_MS: i64 = 60 * 60 * 1000;

struct Inner {
    store: Store,
    vault: Vault,
    way_out: Arc<dyn WayOut>,
    clock: Arc<dyn Clock>,
    events: broadcast::Sender<CoreEvent>,
    /// Hears which servers have other settings. Known a little after the start.
    core: OnceLock<WeakCore>,
    slots: Semaphore,
    refreshing: Mutex<HashSet<SubscriptionId>>,
}

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub(crate) struct SubscriptionsService {
    inner: Arc<Inner>,
}

impl SubscriptionsService {
    pub fn new(
        store: Store,
        vault: Vault,
        way_out: Arc<dyn WayOut>,
        clock: Arc<dyn Clock>,
        events: broadcast::Sender<CoreEvent>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                vault,
                way_out,
                clock,
                events,
                core: OnceLock::new(),
                slots: Semaphore::new(AT_ONCE),
                refreshing: Mutex::default(),
            }),
        }
    }

    pub async fn list(&self) -> Result<SubscriptionListOutput, CoreError> {
        // Before the cards: a refresh that ends in between must not look lost.
        let refreshing = self.refreshing().iter().copied().collect();
        Ok(SubscriptionListOutput {
            items: self.inner.store.subscriptions().list().await?,
            refreshing,
        })
    }

    /// Nothing is saved when the address cannot be read: the person is still there to look.
    pub async fn add(&self, request: SubscriptionAdd) -> Result<SubscriptionCard, CoreError> {
        let url = address_of(request.url.expose()).ok_or(FetchProblem::Address)?;
        let host = url.host_str().unwrap_or_default().to_owned();
        let page = Page::read(&*self.inner.way_out, url.as_str()).await?;
        let answer = understood(page).await?;
        let name = request
            .name
            .or_else(|| answer.name.as_deref().and_then(RouteName::shortened))
            .or_else(|| RouteName::shortened(&host))
            .ok_or(FetchProblem::Address)?;
        let key = self.inner.vault.key().await?;
        let subscriptions = self.inner.store.subscriptions();
        let fetched = fetched(answer, USUAL_HOURS);
        Ok(subscriptions
            .add(name, host, request.url, fetched, key)
            .await?)
    }

    pub async fn delete(&self, id: SubscriptionId) -> Result<(), CoreError> {
        Ok(self.inner.store.subscriptions().delete(id).await?)
    }

    /// Answers at once; the list tells the results.
    pub fn refresh(&self, ids: Vec<SubscriptionId>) {
        for id in ids {
            if !self.refreshing().insert(id) {
                continue;
            }
            let this = self.clone();
            tokio::spawn(async move {
                let slot = this.inner.slots.acquire().await;
                if let Err(error) = this.bring(id).await {
                    tracing::error!(%error, subscription = %id, "a subscription is not refreshed");
                }
                drop(slot);
                this.refreshing().remove(&id);
                this.tell();
            });
        }
        self.tell();
    }

    /// Refreshes whatever is due, as long as the program runs.
    pub fn keep_fresh(&self, core: WeakCore) {
        let _ = self.inner.core.set(core);
        let this = self.clone();
        tokio::spawn(async move {
            let mut ticks = interval(LOOK_EVERY);
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                match this.inner.store.subscriptions().list().await {
                    Ok(cards) => {
                        let now = this.inner.clock.now_ms();
                        let due = cards.iter().filter(|card| is_due(card, now));
                        let due: Vec<_> = due.map(|card| card.id).collect();
                        if !due.is_empty() {
                            this.refresh(due);
                        }
                    }
                    Err(error) => tracing::warn!(%error, "nobody knows what is due"),
                }
            }
        });
    }

    async fn bring(&self, id: SubscriptionId) -> Result<(), CoreError> {
        let rows = self.inner.store.subscriptions();
        let cards = rows.list().await?;
        // It may have been removed while it waited for its turn.
        let Some(card) = cards.into_iter().find(|card| card.id == id) else {
            return Ok(());
        };
        let page = async {
            // Whatever is wrong with the key, the person has to give the address again.
            let key = self.inner.vault.key().await;
            let key = key.map_err(|_| FetchProblem::AddressLost)?;
            let url = rows.address(id, Arc::clone(&key)).await.ok().flatten();
            let url = url.ok_or(FetchProblem::AddressLost)?;
            let page = Page::read(&*self.inner.way_out, url.expose()).await?;
            Ok((page, key))
        };
        let answer = match page.await {
            Ok((page, key)) => {
                // Should the program not outlive this answer, the next start does not begin
                // with it.
                rows.note_problem(id, FetchProblem::Nothing).await?;
                understood(page).await.map(|answer| (answer, key))
            }
            Err(problem) => Err(problem),
        };
        match answer {
            Ok((answer, key)) => {
                let fetched = fetched(answer, card.refresh_hours);
                let renewed = rows.refresh(id, fetched, key).await?;
                match self.inner.core.get().and_then(WeakCore::upgrade) {
                    Some(core) => core.follow_routes(&renewed).await,
                    None => Ok(()),
                }
            }
            Err(problem) => Ok(rows.note_problem(id, problem).await?),
        }
    }

    fn refreshing(&self) -> MutexGuard<'_, HashSet<SubscriptionId>> {
        lock(&self.inner.refreshing)
    }

    fn tell(&self) {
        let _ = self.inner.events.send(CoreEvent::RoutesChanged);
    }
}

async fn understood(page: Page) -> Result<Answer, FetchProblem> {
    let read =
        tokio::task::spawn_blocking(move || Answer::read(&page.body, |name| page.header(name)));
    read.await.unwrap_or(Err(FetchProblem::Nothing))
}

fn is_due(card: &SubscriptionCard, now: i64) -> bool {
    let usual = i64::from(card.refresh_hours) * HOUR_MS;
    let (last, pause) = match (card.problem, card.tried_at) {
        // Whatever is wrong with an answer that was read is no better in an hour.
        (Some(_), Some(tried)) if card.fetched_at != Some(tried) => {
            (tried, usual.min(AFTER_FAILURE_MS))
        }
        _ => (card.fetched_at.unwrap_or(0), usual),
    };
    // A clock that has gone back must not stop it for ever.
    now - last >= pause || now < last
}

fn fetched(answer: Answer, hours: u32) -> Fetched {
    let count = answer.unsupported;
    Fetched {
        refresh_hours: answer.refresh_hours.unwrap_or(hours),
        usage: answer.usage,
        servers: answer.servers,
        problem: (count > 0).then_some(FetchProblem::Unsupported { count }),
    }
}

#[cfg(test)]
mod tests {
    use hp_domain::subscription::Usage;

    use super::*;

    #[test]
    fn a_subscription_is_read_again_in_time() {
        let card = |fetched_at, tried_at, problem| SubscriptionCard {
            id: SubscriptionId::new(),
            name: RouteName::new("a").unwrap(),
            host: "sub.example".into(),
            refresh_hours: 12,
            fetched_at,
            tried_at,
            problem,
            usage: Usage::default(),
            routes: 1,
            gone: 0,
        };
        let day = 24 * HOUR_MS;
        let fine = card(Some(day), Some(day), None);
        assert!(!is_due(&fine, day + 11 * HOUR_MS));
        assert!(is_due(&fine, day + 12 * HOUR_MS));
        assert!(is_due(&fine, day - 1));
        let failed = card(Some(0), Some(day), Some(FetchProblem::Network));
        assert!(!is_due(&failed, day + HOUR_MS / 2));
        assert!(is_due(&failed, day + HOUR_MS));
        let read = card(
            Some(day),
            Some(day),
            Some(FetchProblem::Unsupported { count: 1 }),
        );
        assert!(!is_due(&read, day + 11 * HOUR_MS));
        assert!(is_due(&read, day + 12 * HOUR_MS));
    }
}
