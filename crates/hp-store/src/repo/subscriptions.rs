//! Subscriptions and the routes that came with them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use hp_domain::profile::RouteName;
use hp_domain::route::{Listed, Password, Way};
use hp_domain::subscription::{FetchProblem, SubscriptionCard, Usage};
use hp_domain::{RouteId, Secret, SubscriptionId};
use rusqlite::{Connection, Row};

use super::routes::{self, NewRoute};
use crate::error::StoreError;
use crate::store::Store;
use crate::vault::{Place, VaultKey};

const TABLE: &str = "subscription";

/// The columns [`card`] reads, in its order.
const SELECT: &str = "SELECT id, name, host, refresh_hours, fetched_at, tried_at, problem, usage, \
     (SELECT COUNT(*) FROM route WHERE subscription_id = subscription.id), \
     (SELECT COUNT(*) FROM route WHERE subscription_id = subscription.id AND is_gone = 1) \
     FROM subscription";

fn bad_row(reason: impl std::fmt::Display) -> StoreError {
    StoreError::bad_row(TABLE, reason)
}

fn card(row: &Row<'_>) -> Result<SubscriptionCard, StoreError> {
    let problem: Option<String> = row.get(6)?;
    Ok(SubscriptionCard {
        id: row.get::<_, String>(0)?.parse().map_err(bad_row)?,
        name: RouteName::new(&row.get::<_, String>(1)?).map_err(bad_row)?,
        host: row.get(2)?,
        refresh_hours: row.get(3)?,
        fetched_at: row.get(4)?,
        tried_at: row.get(5)?,
        problem: problem
            .map(|text| serde_json::from_str(&text))
            .transpose()?,
        usage: serde_json::from_str(&row.get::<_, String>(7)?)?,
        routes: row.get(8)?,
        gone: row.get(9)?,
    })
}

fn get(conn: &Connection, id: SubscriptionId) -> Result<SubscriptionCard, StoreError> {
    let mut statement = conn.prepare_cached(&format!("{SELECT} WHERE id = ?1"))?;
    let mut rows = statement.query_and_then([id.to_string()], card)?;
    rows.next()
        .unwrap_or(Err(StoreError::SubscriptionNotFound(id)))
}

fn address_of(id: &str) -> Place<'_> {
    Place {
        owner_kind: "subscription",
        owner_id: id,
        field: "url",
    }
}

/// What a subscription has just answered.
#[derive(Debug, Clone)]
pub struct Fetched {
    pub refresh_hours: u32,
    pub usage: Usage,
    pub servers: Vec<Listed>,
    /// What is wrong with the rest of the answer.
    pub problem: Option<FetchProblem>,
}

#[derive(Debug, Clone)]
pub struct SubscriptionsRepo {
    store: Store,
}

impl SubscriptionsRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    pub async fn list(&self) -> Result<Vec<SubscriptionCard>, StoreError> {
        self.store
            .read(|conn| {
                let mut statement =
                    conn.prepare_cached(&format!("{SELECT} ORDER BY created_at"))?;
                let rows = statement.query_and_then([], card)?;
                rows.collect()
            })
            .await
    }

    /// The whole address. `None`: it cannot be read any more.
    pub async fn address(
        &self,
        id: SubscriptionId,
        key: Arc<VaultKey>,
    ) -> Result<Option<Secret<String>>, StoreError> {
        let read = move |conn: &Connection| key.take(conn, address_of(&id.to_string()));
        self.store.read(read).await
    }

    pub async fn add(
        &self,
        name: RouteName,
        host: String,
        address: Password,
        fetched: Fetched,
        key: Arc<VaultKey>,
    ) -> Result<SubscriptionCard, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                let id = SubscriptionId::new();
                let text = id.to_string();
                conn.execute(
                    "INSERT INTO subscription (id, name, host, refresh_hours, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    (&text, name.as_str(), &host, fetched.refresh_hours, now),
                )?;
                key.put(conn, address_of(&text), address.expose(), now)?;
                take(conn, id, fetched, &key, now)?;
                get(conn, id)
            })
            .await
    }

    /// The servers are what the subscription says now. Routes keep their ids, so the profiles
    /// stay on them; those it does not name any more are only marked. Answers with those that
    /// have other settings now.
    pub async fn refresh(
        &self,
        id: SubscriptionId,
        fetched: Fetched,
        key: Arc<VaultKey>,
    ) -> Result<Vec<RouteId>, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                get(conn, id)?;
                let renewed = take(conn, id, fetched, &key, now)?;
                Ok(renewed)
            })
            .await
    }

    /// The servers that are there stay as they are.
    pub async fn note_problem(
        &self,
        id: SubscriptionId,
        problem: FetchProblem,
    ) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let problem = serde_json::to_string(&problem)?;
                conn.execute(
                    "UPDATE subscription SET problem = ?2, tried_at = ?3 WHERE id = ?1",
                    (id.to_string(), problem, now),
                )?;
                Ok(())
            })
            .await
    }

    /// Removes the servers nobody uses together with it. The others belong to the person now.
    pub async fn delete(&self, id: SubscriptionId) -> Result<(), StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .write_bulk(move |conn| {
                get(conn, id)?;
                let id = id.to_string();
                let used = routes::users(conn, &keys)?.into_iter();
                let used: HashSet<RouteId> = used.map(|(route, _)| route).collect();
                conn.execute(
                    "DELETE FROM route WHERE subscription_id = ?1 \
                     AND id NOT IN (SELECT value FROM json_each(?2))",
                    (&id, serde_json::to_string(&used)?),
                )?;
                conn.execute(
                    "UPDATE route SET is_gone = 0 WHERE subscription_id = ?1",
                    [&id],
                )?;
                conn.execute("DELETE FROM subscription WHERE id = ?1", [&id])?;
                Ok(())
            })
            .await
    }
}

/// Fits what has come to what is there. Answers with the routes that have other settings now.
fn take(
    conn: &Connection,
    id: SubscriptionId,
    fetched: Fetched,
    key: &VaultKey,
    now: i64,
) -> Result<Vec<RouteId>, StoreError> {
    let text = id.to_string();
    // The same server under the same name first, then under any: a provider renames them, and
    // one address may hide several.
    let mut here: HashMap<String, Vec<routes::Kept>> = HashMap::new();
    for kept in routes::of_subscription(conn, &text, key)? {
        here.entry(kept.server.clone()).or_default().push(kept);
    }
    let (mut new, mut renewed) = (Vec::new(), Vec::new());
    for listed in fetched.servers {
        let same = here.get_mut(&routes::server_of(&listed.way, listed.password.expose()));
        let found = same.and_then(|same| {
            let by_name = same
                .iter()
                .position(|kept| Some(kept.name.as_str()) == listed.name.as_deref());
            let place = by_name.or_else(|| (!same.is_empty()).then_some(0))?;
            Some(same.remove(place))
        });
        match found {
            Some(kept) => {
                if routes::replace(conn, kept.id, &listed, key, now)? {
                    renewed.push(kept.id);
                }
            }
            // The person has saved this VPN as well, and its keys are for one way only.
            None if matches!(listed.way, Way::Tunnel(_))
                && routes::same(conn, &listed.way, listed.password.expose(), Some(key))?
                    .is_some() => {}
            None => new.push(listed),
        }
    }
    let gone = here.into_values().flatten().map(|kept| kept.id.to_string());
    for route in gone {
        conn.prepare_cached("UPDATE route SET is_gone = 1 WHERE id = ?1")?
            .execute([route])?;
    }
    let new = new.into_iter().map(|listed| NewRoute {
        name: listed.name.as_deref().and_then(RouteName::shortened),
        way: listed.way,
        password: listed.password,
    });
    for route in routes::insert(conn, new.collect(), Some(key), false, now)? {
        conn.prepare_cached("UPDATE route SET subscription_id = ?2 WHERE id = ?1")?
            .execute((route.to_string(), &text))?;
    }
    let problem = fetched
        .problem
        .map(|problem| serde_json::to_string(&problem));
    conn.execute(
        "UPDATE subscription SET refresh_hours = ?2, usage = ?3, fetched_at = ?4, tried_at = ?4, \
         problem = ?5 WHERE id = ?1",
        (
            &text,
            fetched.refresh_hours,
            serde_json::to_string(&fetched.usage)?,
            now,
            problem.transpose()?,
        ),
    )?;
    Ok(renewed)
}
