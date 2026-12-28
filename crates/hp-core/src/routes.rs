//! Saved proxies: what their commands do (03 §9, 07 §4).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use hp_domain::command::routes::{
    ImportedLine, LineResult, Link, MAX_LINES, Reading, RouteCreate, RouteDelete, RouteImport,
    RouteImportOutput, RouteLink, RouteListOutput, RouteUpdate,
};
use hp_domain::command::{Ack, Caller};
use hp_domain::engine::EngineVersion;
use hp_domain::event::CoreEvent;
use hp_domain::geo::GeoBaseState;
use hp_domain::profile::RouteName;
use hp_domain::route::{
    Conf, FullWay, Hop, Line, Listed, PasswordState, Protocol, Proxy, ProxyProblem, RouteCard, Way,
    WayProblem, is_conf, link, parse_any, parse_conf, parse_line,
};
use hp_domain::session::LaunchProblem;
use hp_domain::{RouteId, Secret};
use hp_ipc::worker::FoundKind;
use hp_store::{NewRoute, RouteEdit, Store, StoreError, Vault, VaultKey};

use tokio::sync::broadcast;

use crate::error::CoreError;

/// A cheap handle; clones share one state.
#[derive(Debug, Clone)]
pub(crate) struct RoutesService {
    store: Store,
    vault: Vault,
    events: broadcast::Sender<CoreEvent>,
    system_proxy: fn() -> Option<String>,
}

impl RoutesService {
    pub fn new(
        store: Store,
        vault: Vault,
        events: broadcast::Sender<CoreEvent>,
        system_proxy: fn() -> Option<String>,
    ) -> Self {
        Self {
            store,
            vault,
            events,
            system_proxy,
        }
    }

    /// The key to the passwords, when there is something to do for it.
    async fn key(&self, is_needed: bool) -> Result<Option<Arc<VaultKey>>, StoreError> {
        Ok(if is_needed {
            Some(self.vault.key().await?)
        } else {
            None
        })
    }

    /// `checking`: the routes a check is at work on.
    pub async fn list(
        &self,
        checking: Vec<RouteId>,
        places: GeoBaseState,
        programs: Vec<EngineVersion>,
    ) -> Result<RouteListOutput, CoreError> {
        Ok(RouteListOutput {
            items: self.store.routes().list().await?,
            key: self.vault.state().await?,
            checking,
            places,
            programs,
        })
    }

    pub async fn create(
        &self,
        request: RouteCreate,
        caller: &Caller,
    ) -> Result<RouteCard, CoreError> {
        if let (Caller::Mcp { .. }, Way::Chain { hops }) = (caller, &request.way) {
            self.have_no_passwords(hops.iter().skip(1)).await?;
        }
        let key = self.key(!request.password.is_empty()).await?;
        let route = NewRoute {
            name: request.name,
            way: request.way,
            password: request.password,
        };
        let mut added = self.store.routes().add(vec![route], key, true).await?;
        added.pop().ok_or(CoreError::Invalid {
            field: "way",
            reason: "nothing_added",
        })
    }

    pub async fn update(
        &self,
        request: RouteUpdate,
        caller: &Caller,
    ) -> Result<RouteCard, CoreError> {
        let RouteUpdate {
            route_id,
            name,
            way,
            password,
            ignores_new_address,
        } = request;
        let before = self.store.routes().get(route_id).await?;
        let changed = way.as_ref().or(password.as_ref().map(|_| &before.way));
        // Their settings and keys fit only each other, so a part of them is never changed.
        if matches!(changed, Some(Way::Tunnel(_) | Way::Xray(_))) {
            return Err(CoreError::Invalid {
                field: "way",
                reason: "way_as_a_whole",
            });
        }
        let keeps = password.is_none() && before.password == PasswordState::Set;
        if let (Caller::Mcp { .. }, Some(way)) = (caller, &way) {
            if is_elsewhere(way, &before.way) {
                if keeps {
                    // Whoever does not know the password would only learn it there.
                    let missing = WayProblem::from(ProxyProblem::PasswordMissing);
                    return Err(StoreError::from(missing).into());
                }
                for chain in self.store.routes().chains_with(&[route_id]).await? {
                    if let Way::Chain { hops } = &chain.way {
                        let behind = hops.iter().skip_while(|hop| **hop != route_id).skip(1);
                        self.have_no_passwords(behind).await?;
                    }
                }
            }
            if let Way::Chain { hops } = way {
                self.have_no_passwords(hops.iter().skip(1)).await?;
            }
        }
        let is_new = password.as_ref().is_some_and(|new| !new.is_empty());
        let edit = RouteEdit {
            name,
            way,
            password,
            ignores_new_address,
        };
        let is_needed = edit.is_about_the_way() && (keeps || is_new);
        let key = self.key(is_needed).await?;
        Ok(self.store.routes().update(route_id, edit, key).await?)
    }

    /// An agent never sees a password, but could read it in a proxy of its own that stands
    /// before the one the password is for. `behind`: the proxies of a chain it would be so with.
    async fn have_no_passwords(
        &self,
        behind: impl Iterator<Item = &RouteId>,
    ) -> Result<(), CoreError> {
        for hop in behind {
            if self.store.routes().get(*hop).await?.password != PasswordState::None {
                return Err(CoreError::PasswordBehind);
            }
        }
        Ok(())
    }

    pub async fn delete(&self, request: RouteDelete) -> Result<usize, CoreError> {
        let RouteDelete {
            route_ids,
            reassign_to,
        } = request;
        Ok(self.store.routes().delete(route_ids, reassign_to).await?)
    }

    pub async fn import(&self, request: RouteImport) -> Result<RouteImportOutput, CoreError> {
        let mut found = Found::default();
        let text = request.text.expose();
        if is_conf(text) {
            found.take_file(text, request.name_prefix.as_ref());
        } else {
            let protocol = request.protocol.unwrap_or(Protocol::Unknown);
            let lines = parse_any(text, &protocol, MAX_LINES).ok_or(CoreError::Invalid {
                field: "text",
                reason: "too_many_lines",
            })?;
            for (number, line) in lines {
                found.take(number, line, request.unclear);
            }
        }
        let has_passwords = found
            .new
            .iter()
            .any(|(_, listed)| !listed.password.is_empty());
        let key = self.key(has_passwords).await?;
        let asked = found
            .new
            .iter()
            .map(|(_, l)| (l.way.clone(), l.password.clone()));
        let known = self
            .store
            .routes()
            .known(asked.collect(), key.clone())
            .await?;
        let cards = self.store.routes().list().await?;
        let saved: HashMap<RouteId, &RouteCard> =
            cards.iter().map(|card| (card.id, card)).collect();

        let (mut to_add, mut to_renew) = (Vec::new(), Vec::new());
        for (index, (line, listed)) in found.new.into_iter().enumerate() {
            let Some(card) = known.get(&index).and_then(|id| saved.get(id)) else {
                to_add.push((line, listed));
                continue;
            };
            let (route_id, name) = (card.id, card.name.clone());
            // The keys are the same, and a server knows one address for a key: two ways with it
            // would throw each other out.
            let has_changed = matches!(listed.way, Way::Tunnel(_)) && listed.way != card.way;
            found.lines[line].result = if has_changed {
                to_renew.push((route_id, listed));
                LineResult::Renewed { route_id, name }
            } else {
                LineResult::Known { route_id, name }
            };
        }
        if !request.dry_run && !to_renew.is_empty() {
            self.store.routes().renew(to_renew, key.clone()).await?;
        }
        if !request.dry_run && !to_add.is_empty() {
            let taken = cards.iter().map(|card| card.name.key()).collect();
            let mut names = Names::new(request.name_prefix, taken);
            let routes = to_add.iter().map(|(_, listed)| NewRoute {
                name: listed
                    .name
                    .as_deref()
                    .and_then(RouteName::shortened)
                    .or_else(|| names.next()),
                way: listed.way.clone(),
                password: listed.password.clone(),
            });
            let added = self
                .store
                .routes()
                .add(routes.collect(), key, false)
                .await?;
            for ((line, _), card) in to_add.iter().zip(added) {
                if let LineResult::New { route_id, .. } = &mut found.lines[*line].result {
                    *route_id = Some(card.id);
                }
            }
        }
        Ok(RouteImportOutput { lines: found.lines })
    }

    pub async fn link(&self, request: RouteLink) -> Result<Link, CoreError> {
        let card = self.store.routes().get(request.route_id).await?;
        let full = if request.with_password {
            Some(self.with_secrets(card.id).await?)
        } else {
            None
        };
        let name = card.name.as_str();
        let link = match &card.way {
            Way::Proxy(proxy) => {
                let hop = full.as_ref().and_then(|way| way.proxies().first());
                link(name, proxy, hop.map(|hop| hop.password.expose().as_str()))
            }
            Way::Xray(server) => {
                let keys = match &full {
                    Some(FullWay::Xray(_, keys)) => Some(keys),
                    _ => None,
                };
                server.link(name, keys)
            }
            Way::Direct | Way::Chain { .. } | Way::Tunnel(_) | Way::Tor(_) => {
                return Err(CoreError::Invalid {
                    field: "route_id",
                    reason: "no_link",
                });
            }
        };
        Ok(Link { link })
    }

    pub async fn forget_passwords(&self) -> Result<(), CoreError> {
        Ok(self.vault.reset().await?)
    }

    /// Asks the system for the key to the passwords, even if it has refused before.
    pub async fn ask_for_the_key(&self) -> Result<Ack, CoreError> {
        match self.vault.key().await {
            // That it is gone is an answer too: the list tells of it and of the way on.
            Ok(_) | Err(StoreError::VaultKeyMissing) => Ok(Ack {}),
            Err(error) => Err(error.into()),
        }
    }

    /// The proxy every program of this computer is asked to use: some VPN programs work so.
    /// Without a proxy of its own a profile goes where they go.
    pub fn system_proxy(&self) -> Option<Proxy> {
        read_system_proxy(&(self.system_proxy)()?)
    }

    /// A route with its secrets.
    pub async fn full_way(&self, id: RouteId) -> Result<FullWay, LaunchProblem> {
        if id == RouteId::DIRECT {
            let hop = self.system_proxy().map(|proxy| Hop {
                proxy,
                password: Secret::new(String::new()),
            });
            return Ok(FullWay::Proxies(hop.into_iter().collect()));
        }
        self.with_secrets(id).await.map_err(|error| {
            tracing::error!(%error, route = %id, "a route cannot be read");
            match error {
                StoreError::PasswordLost(_)
                | StoreError::VaultKeyMissing
                | StoreError::Crypto(_) => LaunchProblem::PasswordLost,
                StoreError::Keychain(_) => LaunchProblem::KeyRefused,
                _ => LaunchProblem::Internal,
            }
        })
    }

    /// The keychain is asked for the key only when there is a password to read.
    async fn with_secrets(&self, id: RouteId) -> Result<FullWay, StoreError> {
        let rows = self.store.routes();
        match rows.full_way(id, None).await {
            Err(StoreError::VaultKeyMissing) => {
                let key = self.vault.key().await?;
                rows.full_way(id, Some(key)).await
            }
            way => way,
        }
    }

    /// Writes down what the proxies of a route without a kind turned out to be.
    pub async fn note_kinds(&self, id: RouteId, found: Vec<FoundKind>) {
        if found.is_empty() {
            return;
        }
        let rows = self.store.routes();
        let noted = async {
            let hops = match rows.get(id).await?.way {
                Way::Chain { hops } => hops,
                _ => vec![id],
            };
            for FoundKind { hop, kind } in found {
                if let Some(id) = hops.get(hop) {
                    rows.note_kind(*id, kind).await?;
                }
            }
            Ok::<_, StoreError>(())
        };
        if let Err(error) = noted.await {
            tracing::warn!(%error, route = %id, "the kind of a proxy is not written down");
        }
        let _ = self.events.send(CoreEvent::RoutesChanged);
    }

    /// These routes and the chains they are a part of.
    pub async fn affected(&self, ids: &[RouteId]) -> Result<HashSet<RouteId>, CoreError> {
        let chains = self.store.routes().chains_with(ids).await?;
        let chains = chains.into_iter().map(|chain| chain.id);
        Ok(ids.iter().copied().chain(chains).collect())
    }
}

/// `127.0.0.1:7890` or `http=127.0.0.1:7890;https=127.0.0.1:7890;socks=127.0.0.1:7891`.
fn read_system_proxy(text: &str) -> Option<Proxy> {
    let entries = || text.split(';').map(str::trim);
    let named =
        |name: &str| entries().find_map(|entry| entry.strip_prefix(name)?.strip_prefix('='));
    let plain = || entries().find(|entry| !entry.is_empty() && !entry.contains('='));
    let (address, protocol) = match named("https").or_else(plain).or_else(|| named("http")) {
        Some(address) => (address, Protocol::Http),
        // The fourth version or the fifth: it has to be asked.
        None => (named("socks")?, Protocol::Unknown),
    };
    let address = address.split_once("://").map_or(address, |(_, rest)| rest);
    match parse_line(address.trim_end_matches('/'), &protocol) {
        Line::Proxy(listed) => Some(listed.proxy),
        _ => None,
    }
}

/// Whether both are proxies, and not at the same place.
fn is_elsewhere(way: &Way, other: &Way) -> bool {
    match (way, other) {
        (Way::Proxy(proxy), Way::Proxy(other)) => proxy.address() != other.address(),
        _ => false,
    }
}

/// A list sorted into what is new in it and what is not.
#[derive(Default)]
struct Found {
    lines: Vec<ImportedLine>,
    /// The place in `lines` and what is there.
    new: Vec<(usize, Listed)>,
    seen: HashMap<String, usize>,
}

impl Found {
    fn take_file(&mut self, text: &str, name: Option<&RouteName>) {
        let result = match parse_conf(text) {
            Err(problem) => LineResult::BadFile(problem),
            Ok(Conf { tunnel, keys }) => self.add(Listed {
                way: Way::Tunnel(tunnel),
                name: name.map(ToString::to_string),
                password: keys,
            }),
        };
        self.lines.push(ImportedLine { line: 1, result });
    }

    fn add(&mut self, listed: Listed) -> LineResult {
        let result = LineResult::New {
            way: listed.way.clone(),
            name: listed.name.clone(),
            has_password: !listed.password.is_empty(),
            route_id: None,
        };
        self.new.push((self.lines.len(), listed));
        result
    }

    fn take(&mut self, number: usize, line: Line, unclear: Option<Reading>) {
        let listed = match (line, unclear) {
            (Line::Other(listed), _) => Ok(listed),
            (Line::Proxy(listed), _) => Ok(listed.into()),
            (Line::Unclear { address_first, .. }, Some(Reading::AddressFirst)) => {
                Ok(address_first.into())
            }
            (Line::Unclear { login_first, .. }, Some(Reading::LoginFirst)) => {
                Ok(login_first.into())
            }
            (Line::Unclear { .. }, None) => Err(LineResult::Unclear),
            (Line::Bad(problem), _) => Err(LineResult::Bad(problem)),
        };
        let result = listed.map_or_else(
            |other| other,
            |listed| {
                let same = match &listed.way {
                    // Without the protocol: it is the same server all the same.
                    Way::Proxy(proxy) => format!("{} {}", proxy.address(), proxy.login),
                    other => format!("{other:?}"),
                };
                let same = format!("{same}\n{}", listed.password.expose());
                if let Some(first) = self.seen.get(&same) {
                    return LineResult::Repeated { of_line: *first };
                }
                self.seen.insert(same, number);
                self.add(listed)
            },
        );
        self.lines.push(ImportedLine {
            line: number,
            result,
        });
    }
}

/// `prefix 1`, `prefix 2` and so on, past the names that are there.
struct Names {
    prefix: Option<RouteName>,
    taken: HashSet<String>,
    number: usize,
}

impl Names {
    fn new(prefix: Option<RouteName>, taken: HashSet<String>) -> Self {
        Self {
            prefix,
            taken,
            number: 0,
        }
    }

    fn next(&mut self) -> Option<RouteName> {
        let prefix = self.prefix.as_ref()?;
        loop {
            self.number += 1;
            let name = prefix.numbered(self.number);
            if !self.taken.contains(&name.key()) {
                return Some(name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_proxy_of_the_system_is_read_in_every_form() {
        for (text, wanted) in [
            ("127.0.0.1:7890", Some(("127.0.0.1:7890", Protocol::Http))),
            (
                "http=127.0.0.1:1;https=127.0.0.1:2;socks=127.0.0.1:3",
                Some(("127.0.0.1:2", Protocol::Http)),
            ),
            (
                "http://proxy.corp:80/",
                Some(("proxy.corp:80", Protocol::Http)),
            ),
            (
                "socks=127.0.0.1:3",
                Some(("127.0.0.1:3", Protocol::Unknown)),
            ),
            ("", None),
            ("ftp=127.0.0.1:3", None),
        ] {
            let read = read_system_proxy(text).map(|proxy| (proxy.address(), proxy.protocol));
            let wanted = wanted.map(|(address, protocol)| (address.to_owned(), protocol));
            assert_eq!(read, wanted, "{text}");
        }
    }
}
