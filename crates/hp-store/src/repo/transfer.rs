//! Profiles on their way to another computer (08 §4): everything the database knows of them, and
//! how it settles in where a part of it is there already.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use hp_domain::command::transfer::FilePart;
use hp_domain::extension::{Chosen, ExtensionCard, ExtensionSet};
use hp_domain::identity::IdentitySeed;
use hp_domain::profile::{Group, Note, ProfileCard, RouteName, Stage};
use hp_domain::route::{Password, Way};
use hp_domain::{ExtensionId, ExtensionSetId, GroupId, ProfileId, RouteId, StageId};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::extensions::{self, Stored};
use super::seals::{self, Hidden, Keyring, PackedSeal};
use super::{identities, labels, profiles, routes};
use crate::error::StoreError;
use crate::store::Store;
use crate::vault::VaultKey;

/// Everything that some profiles need, as it lies in a file.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Luggage {
    pub groups: Vec<Group>,
    pub stages: Vec<Stage>,
    /// The proxies of a chain come before it.
    pub routes: Vec<PackedRoute>,
    pub extensions: Vec<PackedExtension>,
    pub sets: Vec<ExtensionSet>,
    pub profiles: Vec<PackedProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackedRoute {
    pub id: RouteId,
    pub name: RouteName,
    pub way: Way,
    pub has_password: bool,
    /// Empty in a file without a password, though there is one.
    #[serde(default, with = "in_the_open")]
    pub password: Password,
}

/// A password writes itself as a mark; only here it goes out as it is, into a file that is
/// encrypted.
mod in_the_open {
    use hp_domain::route::Password;
    use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer};

    pub fn serialize<S: Serializer>(password: &Password, into: S) -> Result<S::Ok, S::Error> {
        password.expose().serialize(into)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Password, D::Error> {
        String::deserialize(from).map(Password::new)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackedExtension {
    pub card: ExtensionCard,
    /// Where its files are.
    pub folder: Uuid,
}

/// Everything a profile names: its group and stage, its proxy with those before it, its
/// extensions and their sets.
fn needs(conn: &Connection, card: &ProfileCard) -> Result<Vec<Uuid>, StoreError> {
    let Chosen {
        sets,
        added,
        removed,
    } = &card.extensions;
    let mut needs = vec![card.route_id.0];
    if let Way::Chain { hops } = routes::get(conn, card.route_id)?.way {
        needs.extend(hops.iter().map(|id| id.0));
    }
    needs.extend(card.group_id.map(|id| id.0));
    needs.extend(card.stage_id.map(|id| id.0));
    needs.extend(sets.iter().map(|id| id.0));
    needs.extend(added.iter().chain(removed).map(|id| id.0));
    Ok(needs)
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PackedProfile {
    /// The ids of everything it cannot do without.
    needs: Vec<Uuid>,
    inside: Inside,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Inside {
    Open(Box<Hidden>),
    /// It has a password of its own and stays as it is.
    Sealed(Box<PackedSeal>),
}

impl PackedProfile {
    /// Of a sealed profile only what lies in the open.
    #[must_use]
    pub fn card(&self) -> &ProfileCard {
        match &self.inside {
            Inside::Open(hidden) => &hidden.card,
            Inside::Sealed(sealed) => &sealed.card,
        }
    }

    /// `None` for a sealed one.
    fn open(&mut self) -> Option<&mut Hidden> {
        match &mut self.inside {
            Inside::Open(hidden) => Some(hidden),
            Inside::Sealed(_) => None,
        }
    }

    /// The sealed part. `None`: the profile has no password.
    #[must_use]
    pub fn sealed(&self) -> Option<&PackedSeal> {
        match &self.inside {
            Inside::Open(_) => None,
            Inside::Sealed(sealed) => Some(sealed),
        }
    }

    /// See [`Self::sealed`].
    pub fn sealed_mut(&mut self) -> Option<&mut PackedSeal> {
        match &mut self.inside {
            Inside::Open(_) => None,
            Inside::Sealed(sealed) => Some(sealed),
        }
    }

    /// The archive of a sealed profile does not go along.
    pub fn leave_data(&mut self) {
        if let Inside::Sealed(sealed) = &mut self.inside {
            sealed.written = <_>::default();
        }
    }

    fn has_labels(&self) -> bool {
        let card = self.card();
        let is_grouped = card.group_id.is_some() || card.stage_id.is_some();
        is_grouped || card.pinned || !card.tags.is_empty() || !card.note.as_str().is_empty()
    }
}

impl Luggage {
    /// Leaves everything out that only the other profiles need.
    pub fn keep_only(&mut self, ids: &HashSet<ProfileId>) {
        self.profiles
            .retain(|profile| ids.contains(&profile.card().id));
        let needs = self.profiles.iter().flat_map(|profile| &profile.needs);
        let mut needs: HashSet<Uuid> = needs.copied().collect();
        self.sets.retain(|set| needs.contains(&set.id.0));
        let of_sets = self.sets.iter().flat_map(|set| &set.extensions);
        needs.extend(of_sets.map(|id| id.0));
        self.extensions
            .retain(|extension| needs.contains(&extension.card.id.0));
        self.groups.retain(|group| needs.contains(&group.id.0));
        self.stages.retain(|stage| needs.contains(&stage.id.0));
        self.routes.retain(|route| needs.contains(&route.id.0));
    }

    /// Which parts there are besides the data of the browsers and their downloads, which lie
    /// outside of it.
    #[must_use]
    pub fn parts(&self) -> BTreeSet<FilePart> {
        let parts = [
            (FilePart::Proxies, !self.routes.is_empty()),
            (FilePart::Extensions, !self.extensions.is_empty()),
            (
                FilePart::Labels,
                self.profiles.iter().any(PackedProfile::has_labels),
            ),
        ];
        let there = parts.into_iter().filter(|(_, is_there)| *is_there);
        there.map(|(part, _)| part).collect()
    }

    /// Takes a part out, as if the profiles had never had it. What the password of a profile
    /// hides stays there: of a proxy that is no more than its id.
    pub fn leave(&mut self, part: FilePart) {
        let profiles = self.profiles.iter_mut();
        match part {
            FilePart::BrowserData => profiles.for_each(PackedProfile::leave_data),
            // They lie with the data, outside of this.
            FilePart::Downloads => {}
            FilePart::Proxies => {
                self.routes.clear();
                for hidden in profiles.filter_map(PackedProfile::open) {
                    hidden.card.route_id = RouteId::DIRECT;
                    // Both tell where the proxy was.
                    (hidden.accepted_place, hidden.checked) = (None, None);
                }
            }
            FilePart::Extensions => {
                self.extensions.clear();
                self.sets.clear();
                for hidden in profiles.filter_map(PackedProfile::open) {
                    hidden.card.extensions = Chosen::default();
                }
            }
            FilePart::Labels => {
                self.groups.clear();
                self.stages.clear();
                for profile in profiles {
                    let card = match &mut profile.inside {
                        Inside::Open(hidden) => &mut hidden.card,
                        Inside::Sealed(sealed) => &mut sealed.card,
                    };
                    (card.group_id, card.stage_id, card.pinned) = (None, None, false);
                    card.note = Note::default();
                    card.tags.clear();
                }
            }
        }
    }
}

/// What of a luggage is here already.
#[derive(Debug, Default)]
pub struct Known {
    /// By their ids or by their fingerprints, and whether they are in the bin.
    pub profiles: HashMap<ProfileId, bool>,
    pub routes: HashSet<RouteId>,
    pub extensions: HashSet<ExtensionId>,
}

/// Where the things of the luggage are now.
#[derive(Default, Serialize, Deserialize)]
struct Settled {
    groups: HashMap<GroupId, GroupId>,
    stages: HashMap<StageId, StageId>,
    routes: HashMap<RouteId, RouteId>,
    sets: HashMap<ExtensionSetId, ExtensionSetId>,
    extensions: HashMap<ExtensionId, ExtensionId>,
}

fn all_of<T: Copy + Eq + Hash>(ids: &[T], here: &HashMap<T, T>) -> Vec<T> {
    ids.iter().filter_map(|id| here.get(id).copied()).collect()
}

#[derive(Debug, Clone)]
pub struct TransferRepo {
    store: Store,
}

impl TransferRepo {
    pub(crate) fn new(store: Store) -> Self {
        Self { store }
    }

    /// Everything the profiles need. Without `secrets` the proxies go without their passwords,
    /// and nobody learns what a profile with a password uses.
    pub async fn pack(
        &self,
        ids: Vec<ProfileId>,
        secrets: Option<Arc<VaultKey>>,
    ) -> Result<Luggage, StoreError> {
        let keys = self.store.keys().clone();
        self.store
            .read(move |conn| {
                let mut luggage = Luggage::default();
                for card in profiles::existing(conn, &keys, &ids)? {
                    luggage
                        .profiles
                        .push(pack_one(conn, &keys, &card, secrets.is_some())?);
                }
                let needs = luggage.profiles.iter().flat_map(|profile| &profile.needs);
                let needs: HashSet<Uuid> = needs.copied().collect();
                let is_needed = |id: RouteId| needs.contains(&id.0);
                luggage.routes = routes::pack(conn, is_needed, secrets.as_deref())?;
                luggage.groups = labels::groups(conn)?;
                luggage.stages = labels::stages(conn)?;
                luggage.sets = extensions::sets(conn)?;
                luggage.extensions = extensions::all(conn)?
                    .into_iter()
                    .map(
                        |Stored {
                             mut card, folder, ..
                         }| {
                            // Another computer looks for newer versions by itself.
                            (card.waiting, card.problem) = (None, None);
                            PackedExtension { card, folder }
                        },
                    )
                    .collect();
                let all = luggage.profiles.iter().map(|profile| profile.card().id);
                luggage.keep_only(&all.collect());
                Ok(luggage)
            })
            .await
    }

    /// Without the `key` a proxy with a password looks like a new one.
    pub async fn known(
        &self,
        luggage: &Luggage,
        key: Option<Arc<VaultKey>>,
    ) -> Result<Known, StoreError> {
        let keys = self.store.keys().clone();
        let fingerprints: Vec<_> = luggage
            .profiles
            .iter()
            .map(|profile| {
                let seed = match &profile.inside {
                    Inside::Open(hidden) => Some(hidden.identity.seed),
                    Inside::Sealed(_) => None,
                };
                (profile.card().id, seed)
            })
            .collect();
        let packed = luggage.routes.clone();
        let extensions = luggage.extensions.clone();
        self.store
            .read(move |conn| {
                let mut known = Known::default();
                let mut hidden = Vec::new();
                for card in profiles::unlocked(conn, &keys)? {
                    let seed = identities::read(conn, &keys, card.id)?.seed;
                    hidden.push((Some(seed), card.deleted_at.is_some()));
                }
                for (id, seed) in fingerprints {
                    let same = hidden
                        .iter()
                        .filter(|(own, _)| seed.is_some() && *own == seed);
                    let same = same.map(|(_, is_in_bin)| *is_in_bin);
                    // Of several the person can use the one outside the bin.
                    let is_in_bin = same.chain(place_of(conn, id, seed)?).min();
                    known.profiles.extend(is_in_bin.map(|it| (id, it)));
                }
                for route in &packed {
                    if routes::find(conn, route, key.as_deref())?.is_some() {
                        known.routes.insert(route.id);
                    }
                }
                for extension in &extensions {
                    if extensions::find(conn, &extension.card)?.is_some() {
                        known.extensions.insert(extension.card.id);
                    }
                }
                Ok(known)
            })
            .await
    }

    /// Takes everything in or nothing. The files are in their places already: those of the
    /// profiles, and those of `extensions`, which are new here.
    ///
    /// The `own` proxies are given out in turn instead of those of the luggage, and with an own
    /// group none of the others is used.
    pub async fn unpack(
        &self,
        luggage: Luggage,
        new: Vec<Stored>,
        key: Option<Arc<VaultKey>>,
        own: (Vec<RouteId>, Option<GroupId>),
    ) -> Result<Vec<ProfileId>, StoreError> {
        let (now, keys) = (self.store.now_ms(), self.store.keys().clone());
        self.store
            .write_bulk(move |conn| {
                let here = settle(conn, &luggage, new, key.as_deref(), now)?;
                let names_here = serde_json::to_string(&here)?;
                let (own_routes, own_group) = own;
                let mut own_routes = own_routes.into_iter().cycle();
                let mut added = Vec::new();
                for profile in luggage.profiles {
                    let id = profile.card().id;
                    if profiles::exists(conn, "profile", id.to_string())? {
                        return Err(StoreError::bad_row("profile", "it is here already"));
                    }
                    match profile.inside {
                        Inside::Open(hidden) => {
                            let mut hidden = at_home(*hidden, &here)?;
                            let card = &mut hidden.card;
                            card.route_id = own_routes.next().unwrap_or(card.route_id);
                            card.group_id = own_group.or(card.group_id);
                            profiles::check_links(conn, card, None)?;
                            profiles::insert_open_part(conn, card)?;
                            let place = hidden.accepted_place.as_deref();
                            let changed = hidden.card.updated_at;
                            profiles::fill_open_columns(conn, &keys, &hidden.card, place, changed)?;
                            identities::fill(conn, id, &hidden, now)?;
                        }
                        Inside::Sealed(mut sealed) => {
                            let group = sealed.card.group_id;
                            let group = group.and_then(|id| here.groups.get(&id).copied());
                            sealed.card.group_id = own_group.or(group);
                            profiles::check_links(conn, &sealed.card, None)?;
                            profiles::insert_open_part(conn, &sealed.card)?;
                            seals::insert_packed(conn, *sealed, &names_here)?;
                        }
                    }
                    added.push(id);
                }
                // One of them may have been deleted for good before.
                profiles::forget_deleted(conn, &added)?;
                Ok(added)
            })
            .await
    }
}

fn pack_one(
    conn: &Connection,
    keys: &Keyring,
    card: &ProfileCard,
    has_secrets: bool,
) -> Result<PackedProfile, StoreError> {
    if card.seal.is_none() {
        let hidden = seals::collect(conn, keys, card.id)?;
        return Ok(PackedProfile {
            needs: needs(conn, card)?,
            inside: Inside::Open(Box::new(hidden)),
        });
    }
    let told = if has_secrets && !card.is_locked() {
        needs(conn, card)
    } else {
        Err(StoreError::Locked(card.id))
    };
    let sealed = seals::pack(conn, card)?;
    Ok(PackedProfile {
        needs: match told {
            Ok(needs) => needs,
            // Nobody has said what it needs, or its proxy has been deleted meanwhile.
            Err(StoreError::Locked(_) | StoreError::RouteNotFound(_)) => {
                needs(conn, &card.concealed())?
            }
            Err(other) => return Err(other),
        },
        inside: Inside::Sealed(Box::new(sealed)),
    })
}

/// Finds a place for everything besides the profiles.
fn settle(
    conn: &Connection,
    luggage: &Luggage,
    new: Vec<Stored>,
    key: Option<&VaultKey>,
    now: i64,
) -> Result<Settled, StoreError> {
    let mut here = Settled::default();
    for group in &luggage.groups {
        let id = labels::settle_group(conn, group, now)?;
        here.groups.insert(group.id, id);
    }
    for stage in &luggage.stages {
        // There may be too many of them already.
        if let Some(id) = labels::settle_stage(conn, stage, now)? {
            here.stages.insert(stage.id, id);
        }
    }
    let mut names = routes::Names::here(conn)?;
    for route in &luggage.routes {
        let id = routes::settle(conn, route, &here.routes, &mut names, key, now)?;
        here.routes.insert(route.id, id);
    }
    for extension in new {
        extensions::write(conn, &extension)?;
    }
    for PackedExtension { card, .. } in &luggage.extensions {
        if let Some(id) = extensions::find(conn, card)? {
            here.extensions.insert(card.id, id);
        }
    }
    for set in &luggage.sets {
        let set = ExtensionSet {
            extensions: all_of(&set.extensions, &here.extensions),
            ..set.clone()
        };
        let id = extensions::settle_set(conn, &set, now)?;
        here.sets.insert(set.id, id);
    }
    Ok(here)
}

/// A profile goes from one database of this computer into another, and its proxy goes along unless it
/// is there. Answers with the way it goes there.
pub(super) fn bring_way(
    from: &Connection,
    into: &Connection,
    card: &ProfileCard,
) -> Result<RouteId, StoreError> {
    let needs = needs(from, card)?;
    let mut names = routes::Names::here(into)?;
    let mut there = HashMap::new();
    for route in routes::pack(from, |id| needs.contains(&id.0), None)? {
        let is_there = profiles::exists(into, "route", route.id.to_string())?;
        let id = routes::settle(into, &route, &there, &mut names, None, card.updated_at)?;
        if id == route.id && !is_there {
            routes::bring_password(from, into, id)?;
        }
        there.insert(route.id, id);
    }
    // Nobody packs the direct way: it has the same id everywhere.
    let way = there.get(&card.route_id).copied();
    Ok(way.unwrap_or(card.route_id))
}

/// Whether the profile with this id or with this fingerprint is in the bin. `None`: there is none.
fn place_of(
    conn: &Connection,
    id: ProfileId,
    seed: Option<IdentitySeed>,
) -> Result<Option<bool>, StoreError> {
    let sql = "SELECT MIN(deleted_at IS NOT NULL) FROM profile WHERE id = ?1 \
               OR id IN (SELECT profile_id FROM identity WHERE seed = ?2)";
    let of = (id.to_string(), seed.map(IdentitySeed::to_hex));
    Ok(conn.prepare_cached(sql)?.query_row(of, |row| row.get(0))?)
}

/// The profile with everything it names as it is called here.
fn at_home(hidden: Hidden, here: &Settled) -> Result<Hidden, StoreError> {
    let card = hidden.card;
    let route_id = if card.route_id == RouteId::DIRECT {
        RouteId::DIRECT
    } else {
        let route = here.routes.get(&card.route_id).copied();
        route.ok_or(StoreError::RouteNotFound(card.route_id))?
    };
    let Chosen {
        sets,
        added,
        removed,
    } = &card.extensions;
    let card = ProfileCard {
        group_id: card.group_id.and_then(|id| here.groups.get(&id).copied()),
        stage_id: card.stage_id.and_then(|id| here.stages.get(&id).copied()),
        route_id,
        extensions: Chosen {
            sets: all_of(sets, &here.sets),
            added: all_of(added, &here.extensions),
            removed: all_of(removed, &here.extensions),
        },
        tags: profiles::distinct(Some(card.id), card.tags)?,
        launch: card.launch.within_limits(),
        // Whether sites may see the address of this computer is asked anew.
        skip_direct_prompt: false,
        // Somebody else's file silences no warning here.
        ignores_new_address: false,
        deleted_at: None,
        seal: None,
        ..card
    };
    Ok(Hidden {
        card,
        // Nobody has looked yet what sites see of the profile here.
        checked: None,
        accepted_place: None,
        ..hidden
    })
}

/// The same for a profile with a password. Nobody could tell what it names before somebody has given
/// that, so what is not in `here` may be there under its old id.
pub(super) fn at_home_at_last(hidden: Hidden, here: &str) -> Result<Hidden, StoreError> {
    let mut here: Settled = serde_json::from_str(here)?;
    let card = &hidden.card;
    here.routes.entry(card.route_id).or_insert(card.route_id);
    if let Some(id) = card.stage_id {
        here.stages.entry(id).or_insert(id);
    }
    let chosen = &card.extensions;
    for id in &chosen.sets {
        here.sets.entry(*id).or_insert(*id);
    }
    for id in chosen.added.iter().chain(&chosen.removed) {
        here.extensions.entry(*id).or_insert(*id);
    }
    at_home(hidden, &here)
}
