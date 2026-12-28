//! Saved proxies and chains.

use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::mem::discriminant;
use std::sync::Arc;

use hp_domain::profile::RouteName;
use hp_domain::route::tunnel::TunnelKeys;
use hp_domain::route::xray::ServerKeys;
use hp_domain::route::{
    CheckReport, FullWay, Hop, LONGEST_CHAIN, Listed, Password, PasswordState, Protocol, Proxy,
    RouteCard, Way,
};
use hp_domain::{RouteId, Secret};
use rusqlite::{Connection, OptionalExtension as _, Params, Row};

use super::seals::Keyring;
use super::transfer::PackedRoute;
use super::{bring, check_name_is_free, profiles, settings};
use crate::error::StoreError;
use crate::store::Store;
use crate::vault::{Place, VaultKey};

const TABLE: &str = "route";
const KEPT_CHECKS: u32 = 20;

/// The columns [`card`] reads, in its order.
const SELECT: &str = "SELECT id, name, kind, params, has_password, created_at, updated_at, \
     (SELECT COUNT(*) FROM profile WHERE route_id = route.id AND deleted_at IS NULL), \
     EXISTS (SELECT 1 FROM secret WHERE owner_kind = 'route' AND owner_id = route.id), \
     (SELECT json_group_array(hop_id) FROM (SELECT hop_id FROM route_hop \
      WHERE chain_id = route.id ORDER BY position)), \
     (SELECT report FROM route_check WHERE route_id = route.id \
      ORDER BY checked_at DESC, id DESC LIMIT 1), subscription_id, is_gone, \
     ignores_new_address \
     FROM route";

fn to_json(value: &impl serde::Serialize) -> Result<String, StoreError> {
    Ok(serde_json::to_string(value)?)
}

fn bad_row(reason: impl Display) -> StoreError {
    StoreError::bad_row(TABLE, reason)
}

fn card(row: &Row<'_>) -> Result<RouteCard, StoreError> {
    let (kind, params): (String, String) = (row.get(2)?, row.get(3)?);
    let way = match kind.as_str() {
        "direct" => Way::Direct,
        "proxy" => Way::Proxy(serde_json::from_str(&params)?),
        "chain" => Way::Chain {
            hops: serde_json::from_str(&row.get::<_, String>(9)?)?,
        },
        "tunnel" => Way::Tunnel(serde_json::from_str(&params)?),
        "xray" => Way::Xray(serde_json::from_str(&params)?),
        "tor" => Way::Tor(serde_json::from_str(&params)?),
        other => return Err(bad_row(format!("unknown kind {other}"))),
    };
    let password = match (row.get(4)?, row.get(8)?) {
        (false, _) => PasswordState::None,
        (true, true) => PasswordState::Set,
        (true, false) => PasswordState::Lost,
    };
    Ok(RouteCard {
        id: row.get::<_, String>(0)?.parse().map_err(bad_row)?,
        name: RouteName::new(&row.get::<_, String>(1)?).map_err(bad_row)?,
        way,
        password,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        profiles: row.get(7)?,
        last_check: row
            .get::<_, Option<String>>(10)?
            .and_then(|report| CheckReport::read(&report)),
        subscription: row
            .get::<_, Option<String>>(11)?
            .map(|id| id.parse())
            .transpose()
            .map_err(bad_row)?,
        is_gone: row.get(12)?,
        ignores_new_address: row.get(13)?,
    })
}

fn select(
    conn: &Connection,
    condition: &str,
    params: impl Params,
) -> Result<Vec<RouteCard>, StoreError> {
    let mut statement = conn.prepare_cached(&format!("{SELECT} {condition}"))?;
    let rows = statement.query_and_then(params, card)?;
    rows.collect()
}

pub(super) fn get(conn: &Connection, id: RouteId) -> Result<RouteCard, StoreError> {
    let found = select(conn, "WHERE id = ?1", [id.to_string()])?.pop();
    found.ok_or(StoreError::RouteNotFound(id))
}

fn password_of(id: &str) -> Place<'_> {
    Place {
        owner_kind: "route",
        owner_id: id,
        field: "password",
    }
}

/// The same for the same server with the same login and password, whatever the protocol: a
/// list without protocols must find what a check has already told apart.
fn mark(way: &Way, password: &str, key: Option<&VaultKey>) -> Option<String> {
    let known = match way {
        Way::Proxy(proxy) => {
            let kind = match &proxy.protocol {
                Protocol::Shadowsocks { cipher } => cipher.name(),
                _ => "proxy",
            };
            format!("{kind} {} {}", proxy.address(), proxy.login)
        }
        Way::Tunnel(tunnel) => {
            let servers = tunnel.peers.iter();
            let servers =
                servers.map(|peer| format!("{} {}:{}", peer.public_key, peer.host, peer.port));
            format!("tunnel {}", servers.collect::<Vec<_>>().join(" "))
        }
        // Behind one address there may be several servers, told apart by any of the settings.
        Way::Xray(server) => format!("xray {}", serde_json::to_string(server).ok()?),
        Way::Direct | Way::Chain { .. } | Way::Tor(_) => return None,
    };
    if password.is_empty() {
        return Some(known);
    }
    key.map(|key| key.mark(&format!("{known}\n{password}")))
}

/// The saved route to the same server with the same secret.
pub(super) fn same(
    conn: &Connection,
    way: &Way,
    password: &str,
    key: Option<&VaultKey>,
) -> Result<Option<RouteId>, StoreError> {
    let Some(mark) = mark(way, password, key) else {
        return Ok(None);
    };
    let mut statement = conn.prepare_cached("SELECT id FROM route WHERE mark = ?1 LIMIT 1")?;
    let id = statement.query_row([mark], |row| row.get::<_, String>(0));
    id.optional()?
        .map(|id| id.parse().map_err(bad_row))
        .transpose()
}

/// Every way is looked at before it is written, wherever it comes from. `password`: `None` when
/// there is one, but it has stayed behind.
fn check_way(
    conn: &Connection,
    id: RouteId,
    way: &Way,
    password: Option<&str>,
) -> Result<(), StoreError> {
    match password {
        Some(password) => way.check(password)?,
        None => way.check_settings()?,
    }
    let hops = match way {
        Way::Direct => return Err(StoreError::RouteIsBuiltIn),
        Way::Chain { hops } => hops,
        Way::Proxy(_) | Way::Tunnel(_) | Way::Xray(_) | Way::Tor(_) => return Ok(()),
    };
    let distinct: HashSet<_> = hops.iter().collect();
    if !(2..=LONGEST_CHAIN).contains(&hops.len()) || distinct.len() != hops.len() {
        return Err(StoreError::BadChain);
    }
    for hop in hops {
        if *hop == id || !matches!(get(conn, *hop)?.way, Way::Proxy(_)) {
            return Err(StoreError::BadChain);
        }
    }
    Ok(())
}

/// Only a proxy can be a part of a chain, and has to stay one.
fn is_in_a_chain(conn: &Connection, id: RouteId) -> Result<bool, StoreError> {
    let mut statement = conn.prepare_cached("SELECT 1 FROM route_hop WHERE hop_id = ?1")?;
    Ok(statement.exists([id.to_string()])?)
}

/// Somebody who goes through a route.
pub(super) enum User {
    Profile,
    Chain(RouteId),
    /// For what the program itself downloads.
    Program,
}

/// Every route somebody goes through, once for each of them. Which way a locked profile goes
/// nobody knows.
pub(super) fn users(conn: &Connection, keys: &Keyring) -> Result<Vec<(RouteId, User)>, StoreError> {
    let read = |text: String| text.parse().map_err(bad_row);
    let mut users = Vec::new();
    let sql = "SELECT route_id FROM profile WHERE route_id IS NOT NULL";
    let mut statement = conn.prepare_cached(sql)?;
    for route in statement.query_map([], |row| row.get(0))? {
        users.push((read(route?)?, User::Profile));
    }
    for profile in profiles::unlocked(conn, keys)? {
        users.push((profile.route_id, User::Profile));
    }
    let mut statement = conn.prepare_cached("SELECT hop_id, chain_id FROM route_hop")?;
    for hop in statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
        let (hop, chain) = hop?;
        users.push((read(hop)?, User::Chain(read(chain)?)));
    }
    let program = settings::read(conn)?.network_app_route;
    users.extend(program.map(|route| (route, User::Program)));
    Ok(users)
}

/// What is written about a route besides its secret.
struct NewRow<'a> {
    id: RouteId,
    name: &'a RouteName,
    way: &'a Way,
    has_password: bool,
    mark: Option<String>,
}

/// The kind of a way and its settings, as they are written.
fn columns(way: &Way) -> Result<(&'static str, String), StoreError> {
    Ok(match way {
        Way::Direct => return Err(StoreError::RouteIsBuiltIn),
        Way::Proxy(proxy) => ("proxy", serde_json::to_string(proxy)?),
        Way::Chain { .. } => ("chain", "{}".to_owned()),
        Way::Tunnel(tunnel) => ("tunnel", serde_json::to_string(tunnel)?),
        Way::Xray(server) => ("xray", serde_json::to_string(server)?),
        Way::Tor(tor) => ("tor", serde_json::to_string(tor)?),
    })
}

fn write_row(conn: &Connection, row: &NewRow<'_>, now: i64) -> Result<(), StoreError> {
    let (kind, params) = columns(row.way)?;
    let id = row.id.to_string();
    conn.prepare_cached(
        "INSERT INTO route (id, name, name_key, kind, params, has_password, mark, created_at, \
         updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8) \
         ON CONFLICT(id) DO UPDATE SET name = ?2, name_key = ?3, kind = ?4, params = ?5, \
         has_password = ?6, mark = ?7, updated_at = ?8",
    )?
    .execute((
        &id,
        row.name.as_str(),
        row.name.key(),
        kind,
        params,
        row.has_password,
        &row.mark,
        now,
    ))?;
    conn.prepare_cached("DELETE FROM route_hop WHERE chain_id = ?1")?
        .execute([&id])?;
    if let Way::Chain { hops } = row.way {
        for (position, hop) in hops.iter().enumerate() {
            conn.prepare_cached("INSERT INTO route_hop VALUES (?1, ?2, ?3)")?
                .execute((&id, i64::try_from(position).unwrap_or(0), hop.to_string()))?;
        }
    }
    Ok(())
}

/// A proxy to add. Without a name it is called after its address.
#[derive(Debug, Clone)]
pub struct NewRoute {
    pub name: Option<RouteName>,
    pub way: Way,
    pub password: Password,
}

/// What to change; a missing part stays as it is.
#[derive(Debug, Clone, Default)]
pub struct RouteEdit {
    pub name: Option<RouteName>,
    pub way: Option<Way>,
    /// An empty one takes the password away.
    pub password: Option<Password>,
    pub ignores_new_address: Option<bool>,
}

impl RouteEdit {
    /// Whether what the route is called, where it leads or its secret changes. Only then its key
    /// is needed.
    #[must_use]
    pub fn is_about_the_way(&self) -> bool {
        self.name.is_some() || self.way.is_some() || self.password.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct RoutesRepo {
    store: Store,
}

impl RoutesRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    /// Every route with the direct one, in no particular order.
    pub async fn list(&self) -> Result<Vec<RouteCard>, StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .read(move |conn| {
                let mut cards = select(conn, "", [])?;
                // The table does not tell which way a profile with a password goes.
                for profile in profiles::unlocked(conn, &keys)? {
                    let mut ways = cards.iter_mut();
                    if let Some(way) = ways.find(|way| way.id == profile.route_id)
                        && profile.deleted_at.is_none()
                    {
                        way.profiles += 1;
                    }
                }
                Ok(cards)
            })
            .await
    }

    pub async fn get(&self, id: RouteId) -> Result<RouteCard, StoreError> {
        self.store.read(move |conn| get(conn, id)).await
    }

    pub async fn ids(&self) -> Result<HashSet<RouteId>, StoreError> {
        self.store
            .read(|conn| {
                let mut statement = conn.prepare_cached("SELECT id FROM route")?;
                let ids = statement.query_map([], |row| row.get::<_, String>(0))?;
                ids.map(|id| id?.parse().map_err(bad_row)).collect()
            })
            .await
    }

    /// One route of every kind there is, to tell what they need.
    pub async fn one_of_each_kind(&self) -> Result<Vec<RouteCard>, StoreError> {
        let first = "WHERE id IN (SELECT MIN(id) FROM route GROUP BY kind)";
        self.store.read(move |conn| select(conn, first, [])).await
    }

    /// The chains any of these proxies is a part of.
    pub async fn chains_with(&self, hops: &[RouteId]) -> Result<Vec<RouteCard>, StoreError> {
        let hops = serde_json::to_string(hops)?;
        let theirs = "WHERE id IN (SELECT chain_id FROM route_hop \
             WHERE hop_id IN (SELECT value FROM json_each(?1)))";
        self.store
            .read(move |conn| select(conn, theirs, [hops]))
            .await
    }

    /// Adds all of them or none, under the names a person has typed. `key` is needed for
    /// passwords only.
    pub async fn add(
        &self,
        routes: Vec<NewRoute>,
        key: Option<Arc<VaultKey>>,
    ) -> Result<Vec<RouteCard>, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                let ids = insert(conn, routes, key.as_deref(), true, now)?;
                ids.into_iter().map(|id| get(conn, id)).collect()
            })
            .await
    }

    /// Takes in what a list or a file has brought, all of it or nothing: `new` routes, whose names
    /// get a number when they are taken, and other settings for the `known` ones. Answers with
    /// the new ones.
    pub async fn import(
        &self,
        new: Vec<NewRoute>,
        known: Vec<(RouteId, Listed)>,
        key: Option<Arc<VaultKey>>,
    ) -> Result<Vec<RouteId>, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write_bulk(move |conn| {
                for (id, listed) in &known {
                    let key = key.as_deref().ok_or(StoreError::VaultKeyMissing)?;
                    replace(conn, *id, listed, key, now)?;
                    leave_subscription(conn, *id)?;
                }
                insert(conn, new, key.as_deref(), false, now)
            })
            .await
    }

    pub async fn update(
        &self,
        id: RouteId,
        edit: RouteEdit,
        key: Option<Arc<VaultKey>>,
    ) -> Result<RouteCard, StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                let before = get(conn, id)?;
                if before.is_built_in() {
                    return Err(StoreError::RouteIsBuiltIn);
                }
                if let Some(ignores) = edit.ignores_new_address {
                    conn.prepare_cached(
                        "UPDATE route SET ignores_new_address = ?2, updated_at = ?3 WHERE id = ?1",
                    )?
                    .execute((id.to_string(), ignores, now))?;
                }
                if !edit.is_about_the_way() {
                    return get(conn, id);
                }
                let name = edit.name.unwrap_or(before.name);
                check_name_is_free(conn, TABLE, (name.as_str(), &name.key()), &id.to_string())?;
                let is_another = edit.way.as_ref().is_some_and(|way| *way != before.way);
                let way = edit.way.unwrap_or_else(|| before.way.clone());
                // The keys of a VPN are no password for a proxy: a secret goes with the kind of
                // way it was given for.
                let is_same_kind = discriminant(&way) == discriminant(&before.way);
                if !is_same_kind && is_in_a_chain(conn, id)? {
                    return Err(StoreError::BadChain);
                }
                let new = match edit.password {
                    None if !is_same_kind => Some(Password::default()),
                    new => new,
                };
                let text = id.to_string();
                let kept = match key.as_deref() {
                    Some(key) if new.is_none() => key.take(conn, password_of(&text))?,
                    _ => None,
                };
                let password = match (&new, before.password) {
                    (Some(new), _) => Some(new.expose()),
                    (None, PasswordState::None) => Some(""),
                    (None, _) => kept.as_ref().map(|kept| kept.expose().as_str()),
                };
                if is_another || new.is_some() {
                    check_way(conn, id, &way, password)?;
                }
                match &new {
                    Some(new) if new.is_empty() => forget_password(conn, &text)?,
                    Some(new) => {
                        let key = key.as_deref().ok_or(StoreError::VaultKeyMissing)?;
                        key.put(conn, password_of(&text), new.expose(), now)?;
                    }
                    None => {}
                }
                let row = NewRow {
                    id,
                    name: &name,
                    way: &way,
                    has_password: password.is_none_or(|password| !password.is_empty()),
                    mark: password.and_then(|password| mark(&way, password, key.as_deref())),
                };
                write_row(conn, &row, now)?;
                if new.is_some() || is_another {
                    forget_checks(conn, id)?;
                    leave_subscription(conn, id)?;
                }
                get(conn, id)
            })
            .await
    }

    /// What is still known of the checks of a route, the latest first.
    pub async fn checks(&self, id: RouteId) -> Result<Vec<CheckReport>, StoreError> {
        self.store
            .read(move |conn| {
                let mut statement = conn.prepare_cached(
                    "SELECT report FROM route_check WHERE route_id = ?1 \
                     ORDER BY checked_at DESC, id DESC",
                )?;
                let reports = statement.query_map([id.to_string()], |row| row.get(0))?;
                let reports = reports.collect::<Result<Vec<String>, _>>()?;
                let reports = reports
                    .iter()
                    .filter_map(|report| CheckReport::read(report));
                Ok(reports.collect())
            })
            .await
    }

    /// Keeps the result of a check, the latest few of every route.
    pub async fn note_check(&self, id: RouteId, report: CheckReport) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                // The route may be gone since the check began.
                get(conn, id)?;
                let (route, report) = (id.to_string(), (report.checked_at, to_json(&report)?));
                // From before the clock was set back. They would stay the latest until then.
                conn.prepare_cached(
                    "DELETE FROM route_check WHERE route_id = ?1 AND checked_at > ?2",
                )?
                .execute((&route, now))?;
                conn.prepare_cached(
                    "INSERT INTO route_check (route_id, checked_at, report) VALUES (?1, ?2, ?3)",
                )?
                .execute((&route, report.0, report.1))?;
                conn.prepare_cached(
                    "DELETE FROM route_check WHERE route_id = ?1 AND id NOT IN \
                     (SELECT id FROM route_check WHERE route_id = ?1 \
                      ORDER BY checked_at DESC, id DESC LIMIT ?2)",
                )?
                .execute((&route, KEPT_CHECKS))?;
                Ok(())
            })
            .await
    }

    /// Writes down what a proxy without a kind turned out to be. Its checks stay true.
    pub async fn note_kind(&self, id: RouteId, kind: Protocol) -> Result<(), StoreError> {
        let now = self.store.now_ms();
        self.store
            .write(move |conn| {
                if let Way::Proxy(mut proxy) = get(conn, id)?.way
                    && proxy.protocol == Protocol::Unknown
                {
                    proxy.protocol = kind;
                    conn.prepare_cached(
                        "UPDATE route SET params = ?2, updated_at = ?3 WHERE id = ?1",
                    )?
                    .execute((id.to_string(), to_json(&proxy)?, now))?;
                }
                Ok(())
            })
            .await
    }

    /// Removes routes; their profiles go `to` instead. Without it a route in use stays, and
    /// nothing is removed.
    pub async fn delete(
        &self,
        ids: Vec<RouteId>,
        to: Option<RouteId>,
    ) -> Result<usize, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        let ids: HashSet<RouteId> = ids.into_iter().collect();
        self.store
            .write_bulk(move |conn| {
                if ids.contains(&RouteId::DIRECT) || to.is_some_and(|to| ids.contains(&to)) {
                    return Err(StoreError::RouteIsBuiltIn);
                }
                let list = serde_json::to_string(&ids)?;
                let in_list = "(SELECT value FROM json_each(?1))";
                if let Some(to) = to {
                    get(conn, to)?;
                    let sql = format!(
                        "UPDATE profile SET route_id = ?2, updated_at = ?3 \
                         WHERE route_id IN {in_list}"
                    );
                    conn.execute(&sql, (&list, to.to_string(), now))?;
                    let mut sealed = profiles::unlocked(conn, &keys)?;
                    sealed.retain(|profile| ids.contains(&profile.route_id));
                    for mut profile in sealed {
                        profile.route_id = to;
                        profiles::write_card(conn, &keys, &profile, now)?;
                    }
                }
                let (mut profiles, mut chains) = (0, HashSet::new());
                for (route, user) in users(conn, &keys)? {
                    if !ids.contains(&route) {
                        continue;
                    }
                    match user {
                        User::Program => return Err(StoreError::ProgramGoesThrough),
                        User::Profile => profiles += 1,
                        User::Chain(chain) => {
                            chains.insert(chain);
                        }
                    }
                }
                let chains = chains.difference(&ids).count();
                if profiles + chains > 0 {
                    return Err(StoreError::RouteInUse { profiles, chains });
                }
                // Chains first: they hold on to their proxies.
                let mut removed = 0;
                for which in ["kind = 'chain'", "kind <> 'direct'"] {
                    let sql = format!("DELETE FROM route WHERE id IN {in_list} AND {which}");
                    removed += conn.execute(&sql, [&list])?;
                }
                Ok(removed)
            })
            .await
    }

    /// A route with its secrets.
    pub async fn full_way(
        &self,
        id: RouteId,
        key: Option<Arc<VaultKey>>,
    ) -> Result<FullWay, StoreError> {
        self.store
            .read(move |conn| {
                let password = |card: &RouteCard| match card.password {
                    PasswordState::None => Ok(Secret::new(String::new())),
                    PasswordState::Lost => Err(StoreError::PasswordLost(card.id)),
                    PasswordState::Set => {
                        let key = key.as_deref().ok_or(StoreError::VaultKeyMissing)?;
                        let kept = key.take(conn, password_of(&card.id.to_string()))?;
                        kept.ok_or(StoreError::PasswordLost(card.id))
                    }
                };
                // An earlier version has taken ways out of files without a look at them, and no
                // program may be told what is not checked.
                let card = get(conn, id)?;
                let ids = match card.way {
                    Way::Direct => Vec::new(),
                    Way::Proxy(_) => vec![id],
                    Way::Chain { hops } => hops,
                    Way::Tunnel(ref tunnel) => {
                        card.way.check_settings()?;
                        let keys = TunnelKeys::read(password(&card)?.expose(), tunnel.peers.len());
                        let keys = keys.map_err(|_| StoreError::PasswordLost(id))?;
                        return Ok(FullWay::Tunnel(Box::new(tunnel.clone()), keys));
                    }
                    Way::Xray(ref server) => {
                        let password = password(&card)?;
                        card.way.check(password.expose())?;
                        let keys = ServerKeys::read(password.expose());
                        return Ok(FullWay::Xray(server.clone(), keys));
                    }
                    Way::Tor(ref tor) => {
                        let password = password(&card)?;
                        card.way.check(password.expose())?;
                        let bridges = Password::new(password.expose().clone());
                        return Ok(FullWay::Tor(tor.clone(), bridges));
                    }
                };
                let hop = |id: &RouteId| {
                    let card = get(conn, *id)?;
                    let password = password(&card)?;
                    let Way::Proxy(proxy) = card.way else {
                        return Err(StoreError::BadChain);
                    };
                    Ok(Hop { proxy, password })
                };
                let hops = ids.iter().map(hop).collect::<Result<_, StoreError>>()?;
                Ok(FullWay::Proxies(hops))
            })
            .await
    }

    /// Which of these are saved already, by their place in the list.
    pub async fn known(
        &self,
        ways: Vec<(Way, Password)>,
        key: Option<Arc<VaultKey>>,
    ) -> Result<HashMap<usize, RouteId>, StoreError> {
        self.store
            .read(move |conn| {
                let mut known = HashMap::new();
                for (index, (way, password)) in ways.iter().enumerate() {
                    let id = same(conn, way, password.expose(), key.as_deref())?;
                    known.extend(id.map(|id| (index, id)));
                }
                Ok(known)
            })
            .await
    }
}

/// Adds all of them. `exact`: a person has typed the names, and none of them may be taken.
pub(super) fn insert(
    conn: &Connection,
    routes: Vec<NewRoute>,
    key: Option<&VaultKey>,
    exact: bool,
    now: i64,
) -> Result<Vec<RouteId>, StoreError> {
    let mut names = Names::here(conn)?;
    let mut added = Vec::new();
    for route in routes {
        let id = RouteId::new();
        check_way(conn, id, &route.way, Some(route.password.expose()))?;
        let (name, is_typed) = match route.name {
            Some(name) => (name, exact),
            None => (own_name(&route.way)?, false),
        };
        let name = if is_typed {
            check_name_is_free(conn, TABLE, (name.as_str(), &name.key()), &id.to_string())?;
            names.taken.insert(name.key());
            name
        } else {
            names.free(name)
        };
        let row = NewRow {
            id,
            name: &name,
            way: &route.way,
            has_password: !route.password.is_empty(),
            mark: mark(&route.way, route.password.expose(), key),
        };
        write_row(conn, &row, now)?;
        if !route.password.is_empty() {
            let key = key.ok_or(StoreError::VaultKeyMissing)?;
            key.put(
                conn,
                password_of(&id.to_string()),
                route.password.expose(),
                now,
            )?;
        }
        added.push(id);
    }
    Ok(added)
}

/// The routes that are needed, the proxies of a chain before it. Without the `key` they go
/// without their passwords.
pub(super) fn pack(
    conn: &Connection,
    is_needed: impl Fn(RouteId) -> bool,
    key: Option<&VaultKey>,
) -> Result<Vec<PackedRoute>, StoreError> {
    let mut packed = Vec::new();
    for card in select(conn, "ORDER BY kind = 'chain'", [])? {
        if card.is_built_in() || !is_needed(card.id) {
            continue;
        }
        let password = match key.filter(|_| card.password == PasswordState::Set) {
            Some(key) => key.take(conn, password_of(&card.id.to_string()))?,
            None => None,
        };
        packed.push(PackedRoute {
            id: card.id,
            name: card.name,
            way: card.way,
            has_password: card.password != PasswordState::None,
            password: password.map_or_default(|kept| Password::new(kept.expose().clone())),
        });
    }
    Ok(packed)
}

/// The same route, if it is here: by its id, or the same server with the same password.
pub(super) fn find(
    conn: &Connection,
    packed: &PackedRoute,
    key: Option<&VaultKey>,
) -> Result<Option<RouteId>, StoreError> {
    let id = packed.id.to_string();
    if profiles::exists(conn, TABLE, id)? {
        return Ok(Some(packed.id));
    }
    let is_lost = packed.has_password && packed.password.is_empty();
    if !is_lost {
        return same(conn, &packed.way, packed.password.expose(), key);
    }
    // Its password has stayed behind: whatever has the same settings will do.
    let (kind, params) = columns(&packed.way)?;
    let found = conn
        .prepare_cached("SELECT id FROM route WHERE kind = ?1 AND params = ?2 LIMIT 1")?
        .query_row((kind, params), |row| row.get::<_, String>(0))
        .optional()?
        .filter(|_| kind != "chain");
    found.map(|id| id.parse().map_err(bad_row)).transpose()
}

/// Takes the route in, unless the same one is here. `here`: where the proxies of a chain are now.
pub(super) fn settle(
    conn: &Connection,
    packed: &PackedRoute,
    here: &HashMap<RouteId, RouteId>,
    names: &mut Names,
    key: Option<&VaultKey>,
    now: i64,
) -> Result<RouteId, StoreError> {
    if let Some(known) = find(conn, packed, key)? {
        return Ok(known);
    }
    let way = match &packed.way {
        Way::Chain { hops } => Way::Chain {
            hops: hops
                .iter()
                .map(|hop| here.get(hop).copied().unwrap_or(*hop))
                .collect(),
        },
        way => way.clone(),
    };
    let password = packed.password.expose();
    let is_lost = packed.has_password && packed.password.is_empty();
    check_way(conn, packed.id, &way, (!is_lost).then_some(password))?;
    let row = NewRow {
        id: packed.id,
        name: &names.free(packed.name.clone()),
        way: &way,
        has_password: packed.has_password,
        mark: mark(&way, password, key).filter(|_| !is_lost),
    };
    write_row(conn, &row, now)?;
    if !packed.password.is_empty() {
        let key = key.ok_or(StoreError::VaultKeyMissing)?;
        key.put(conn, password_of(&packed.id.to_string()), password, now)?;
    }
    Ok(packed.id)
}

/// The password of a route that has just come from another database of this computer: both are
/// encrypted with the same key.
pub(super) fn bring_password(
    from: &Connection,
    into: &Connection,
    id: RouteId,
) -> Result<(), StoreError> {
    let read = "SELECT * FROM secret WHERE owner_kind = 'route' AND owner_id = ?1";
    let insert = "INSERT INTO secret VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
    bring(from.prepare(read)?, [id.to_string()], into.prepare(insert)?)
}

/// A route of a subscription, as far as it is needed to find it in the next answer.
pub(super) struct Kept {
    pub id: RouteId,
    pub name: RouteName,
    pub server: String,
}

/// Which server a way leads to, whatever its settings are. Never written down: it has the
/// secret in it.
pub(super) fn server_of(way: &Way, password: &str) -> String {
    let server = match way {
        Way::Proxy(proxy) => format!("{} {}", proxy.address(), proxy.login),
        Way::Xray(server) => {
            let speech = discriminant(&server.speech);
            format!("{speech:?} {}", server.address())
        }
        Way::Tunnel(tunnel) => {
            let peers = tunnel.peers.iter().map(|peer| peer.public_key.to_string());
            peers.collect::<Vec<_>>().join(" ")
        }
        Way::Direct | Way::Chain { .. } | Way::Tor(_) => String::new(),
    };
    format!("{server}\n{password}")
}

pub(super) fn of_subscription(
    conn: &Connection,
    id: &str,
    key: &VaultKey,
) -> Result<Vec<Kept>, StoreError> {
    let cards = select(conn, "WHERE subscription_id = ?1", [id])?;
    let kept = cards.into_iter().map(|card| {
        // A lost password makes it another server, and the new one comes with its own.
        let password = key.take(conn, password_of(&card.id.to_string())).ok();
        let password = password
            .flatten()
            .map_or_default(|kept| kept.expose().clone());
        Kept {
            id: card.id,
            server: server_of(&card.way, &password),
            name: card.name,
        }
    });
    Ok(kept.collect())
}

/// The same server with the settings it has now. It keeps the name the person knows. Answers
/// whether the settings are others than before.
pub(super) fn replace(
    conn: &Connection,
    id: RouteId,
    new: &Listed,
    key: &VaultKey,
    now: i64,
) -> Result<bool, StoreError> {
    let before = get(conn, id)?;
    if before.is_gone {
        conn.prepare_cached("UPDATE route SET is_gone = 0 WHERE id = ?1")?
            .execute([id.to_string()])?;
    }
    let is_same = match (&before.way, &new.way) {
        // The list does not name the kind, and a check has found it out since.
        (Way::Proxy(known), Way::Proxy(told)) if told.protocol == Protocol::Unknown => {
            let protocol = known.protocol.clone();
            *known
                == Proxy {
                    protocol,
                    ..told.clone()
                }
        }
        (known, told) => known == told,
    };
    if is_same {
        return Ok(false);
    }
    check_way(conn, id, &new.way, Some(new.password.expose()))?;
    let row = NewRow {
        id,
        name: &before.name,
        way: &new.way,
        has_password: !new.password.is_empty(),
        mark: mark(&new.way, new.password.expose(), Some(key)),
    };
    write_row(conn, &row, now)?;
    forget_checks(conn, id)?;
    Ok(true)
}

/// What a person has changed is not for the subscription to change back.
fn leave_subscription(conn: &Connection, id: RouteId) -> Result<(), StoreError> {
    let sql = "UPDATE route SET subscription_id = NULL, is_gone = 0 WHERE id = ?1";
    conn.prepare_cached(sql)?.execute([id.to_string()])?;
    Ok(())
}

/// The checks of a route, and of the chains it is a part of, tell nothing any more.
fn forget_checks(conn: &Connection, id: RouteId) -> Result<(), StoreError> {
    let sql = "DELETE FROM route_check WHERE route_id = ?1 \
         OR route_id IN (SELECT chain_id FROM route_hop WHERE hop_id = ?1)";
    conn.prepare_cached(sql)?.execute([id.to_string()])?;
    Ok(())
}

fn forget_password(conn: &Connection, id: &str) -> Result<(), StoreError> {
    let sql = "DELETE FROM secret WHERE owner_kind = 'route' AND owner_id = ?1";
    conn.prepare_cached(sql)?.execute([id])?;
    Ok(())
}

/// Gives names to many routes at once: whole lists come without any, or with one for all.
pub(super) struct Names {
    taken: HashSet<String>,
    /// The last number a name was given.
    last: HashMap<String, usize>,
}

impl Names {
    pub fn here(conn: &Connection) -> Result<Self, StoreError> {
        let mut statement = conn.prepare_cached("SELECT name_key FROM route")?;
        let taken = statement.query_map([], |row| row.get(0))?;
        Ok(Self {
            taken: taken.collect::<Result<_, _>>()?,
            last: HashMap::new(),
        })
    }

    /// The name itself, or with a number after it when it is taken.
    fn free(&mut self, name: RouteName) -> RouteName {
        if self.taken.insert(name.key()) {
            return name;
        }
        // A long name loses its end to the number, so all that begin alike share their numbers.
        let last = self.last.entry(name.numbered(usize::MAX).key());
        let last = last.or_insert(1);
        loop {
            *last += 1;
            let numbered = name.numbered(*last);
            if self.taken.insert(numbered.key()) {
                return numbered;
            }
        }
    }
}

/// The address; a chain has to be named by the person.
fn own_name(way: &Way) -> Result<RouteName, StoreError> {
    let address = match way {
        Way::Proxy(proxy) => proxy.address(),
        Way::Tunnel(tunnel) => {
            let first = tunnel.peers.first();
            first.map_or_default(|peer| peer.host.to_string())
        }
        Way::Xray(server) => server.address(),
        Way::Tor(_) => "Tor".to_owned(),
        Way::Direct | Way::Chain { .. } => return Err(StoreError::BadChain),
    };
    let short: String = address.chars().take(RouteName::MAX_CHARS).collect();
    RouteName::new(&short).map_err(bad_row)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_long_list_of_equal_names_is_numbered_at_once() {
        let since = Instant::now();
        let name = |text: &str| RouteName::new(text).unwrap();
        let mut names = Names {
            taken: HashSet::from(["de 3".to_owned()]),
            last: HashMap::new(),
        };
        let given = [(); 4].map(|()| names.free(name("DE")).to_string());
        assert_eq!(given, ["DE", "DE 2", "DE 4", "DE 5"]);
        for _ in 0..50_000 {
            names.free(name("gate.example.com:7000"));
        }
        // Different names, but not with a longer number after them.
        for number in 0..24_000 {
            let last = char::from_u32(0x4e00 + number / 12).unwrap();
            let long = name(&format!("{}{last}{}", "a".repeat(97), number % 12));
            names.free(long.clone());
            names.free(long);
        }
        assert_eq!(names.taken.len(), 98_005);
        assert!(since.elapsed().as_secs() < 10, "{:?}", since.elapsed());
    }
}
