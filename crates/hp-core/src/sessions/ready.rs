//! Everything between the wish to open a profile and the start of its browser: whether it may
//! open at all, what sites will see, and the files the browser reads.

use std::ffi::OsStr;
use std::fmt::Display;
use std::io::ErrorKind;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hp_domain::extension::Family;
use hp_domain::identity::{Identity, Monitor, PhoneView, ReplaceReason};
use hp_domain::profile::{LaunchOptions, ProfileCard, ProfileKind, Startup};
use hp_domain::route::{Bare, CheckReport, Exit, Place, Point, Way};
use hp_domain::session::{LaunchProblem, OnMismatch, SealProblem};
use hp_domain::settings::DirectPolicy;
use hp_domain::{ProfileId, RouteId};
use hp_engines::{
    Hands, Launch, Network, PackagesError, bring_tabs_back, forget_extensions, keep_tabs,
};
use hp_extensions::{Foreign, Installed, by_hand, foreign_with_proxy, has_files, install};
use hp_platform::held::{holder, is_held, tells_of_holder};
use hp_platform::memory::{Keeper, NotCovered};
use hp_platform::process::{Process, SpawnSpec};
use hp_store::StoreError;
use uuid::Uuid;

use super::gate::{self, Accepted, Verdict};
use super::sealed::opening_problem;
use super::{Parts, Wishes};
use crate::checks::REMEMBERED_MS;
use crate::network::{Entrance, Passage};
use crate::seal::Hears;

/// A profile nothing stands in the way of.
pub struct Ready {
    /// The entrance it is going to have.
    listener_id: Uuid,
    /// Whether it goes through Tor, where other sites are.
    onion: bool,
    pub card: ProfileCard,
    pub identity: Identity,
    pub(super) program: Program,
    extensions: Vec<Installed>,
    pub surroundings: Surroundings,
    pub monitor: Option<Monitor>,
    /// Its data are from a moment ago, even if it leaves nothing behind otherwise.
    goes_on: bool,
    /// The way is not that of the profile, and the next start goes the own one again.
    is_astray: bool,
}

impl Ready {
    /// Of Chromium or Firefox inside.
    pub fn browser_version(&self) -> &str {
        &self.program.browser_version
    }
}

pub(super) struct Program {
    pub executable: PathBuf,
    browser_version: String,
}

/// How long the address of a way stays the same.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stays {
    /// An earlier check has seen another one.
    #[default]
    AWhile,
    /// Every check so far has seen the same one.
    Long,
    /// The next connection shows another one.
    OneConnection,
}

impl Surroundings {
    /// The address calls are told. What is told stays what it was at the start.
    pub fn told_to_calls(&self) -> Option<IpAddr> {
        self.exit.filter(|_| self.stays == Stays::Long)
    }

    /// Where the exit is.
    pub fn point(&self) -> Option<Point> {
        self.place.as_ref()?.point
    }
}

/// What sites will see of the way.
#[derive(Default)]
pub struct Surroundings {
    /// The address, when somebody has asked.
    pub exit: Option<IpAddr>,
    pub stays: Stays,
    /// The way is only a program that is switched on and off by hand.
    pub is_near: bool,
    /// Where that address is.
    pub place: Option<Place>,
    pub datagrams: bool,
    /// Its IPv6 comes out in another country.
    pub has_two_places: bool,
    /// How long an answer took, in milliseconds.
    pub latency: Option<u32>,
}

/// For what nobody has foreseen: the log knows more.
pub(super) fn internal<E: Display>(id: ProfileId) -> impl FnOnce(E) -> LaunchProblem {
    move |error| {
        tracing::error!(profile = %id, %error, "cannot get a profile ready");
        LaunchProblem::Internal
    }
}

impl Parts {
    /// Everything that may stand in the way of a start, the quickest first.
    pub(super) async fn make_ready(
        &self,
        id: ProfileId,
        wishes: &Wishes,
        hears: Hears,
    ) -> Result<Ready, LaunchProblem> {
        let mut card = self.store.profiles().get(id).await.map_err(internal(id))?;
        if card.is_locked() {
            return Err(LaunchProblem::Locked);
        }
        let way = wishes.way.unwrap_or(card.route_id);
        let is_astray = way != card.route_id;
        card.route_id = way;
        if wishes.goes_on {
            card.launch.startup = Startup::RestoreLast;
        }
        self.may_open(&card, wishes).await?;
        let program = self.program(&card, wishes).await?;
        let (identity, monitor) = self.fit_to_computer(&card, wishes).await?;
        if identity.engine() != card.engine {
            // Told in the words of another browser, it would not even hear of its proxy.
            return Err(internal(id)("the fingerprint is for another browser"));
        }
        let way = self.store.routes().get(card.route_id).await;
        let way = way.map_err(|error| match error {
            // While a profile is locked nobody knows that it needs the proxy.
            StoreError::RouteNotFound(_) => LaunchProblem::NoRoute,
            error => internal(id)(error),
        });
        let onion = matches!(way?.way, Way::Tor(_));
        let mut ready = Ready {
            listener_id: Uuid::new_v4(),
            onion,
            card,
            identity,
            program,
            extensions: Vec::new(),
            surroundings: Surroundings::default(),
            monitor,
            goes_on: wishes.goes_on,
            is_astray,
        };
        let (surroundings, verdict) = self.look_around(&ready, wishes).await?;
        ready.surroundings = surroundings;
        self.settle(&mut ready, verdict, wishes).await?;
        if wishes.purpose.has_data() {
            // The longest comes last: nothing else may keep the profile from opening then.
            let opened = self.seals.open(id, hears).await;
            opened.map_err(opening_problem)?;
        }
        ready.extensions = self.extensions(&ready.card, &ready.program, wishes).await?;
        Ok(ready)
    }

    /// Without a proxy sites see the address of this computer.
    pub(super) async fn may_open(
        &self,
        card: &ProfileCard,
        wishes: &Wishes,
    ) -> Result<(), LaunchProblem> {
        let is_direct = card.route_id == RouteId::DIRECT;
        if !is_direct && !wishes.allow_bare {
            return Ok(());
        }
        let is_allowed = !is_direct || wishes.allow_direct || card.skip_direct_prompt;
        match self.settings.view().await.db.launch_direct_policy {
            DirectPolicy::Deny => Err(LaunchProblem::DirectForbidden),
            DirectPolicy::Ask if wishes.purpose.is_seen() && !is_allowed => {
                Err(LaunchProblem::DirectAsks)
            }
            DirectPolicy::Ask | DirectPolicy::Allow => Ok(()),
        }
    }

    /// Refuses a way behind which sites see this computer, or may see it, until the person has
    /// said yes to that: `allow_bare`.
    pub(super) async fn make_sure_it_hides(
        &self,
        report: &CheckReport,
        allow_bare: bool,
    ) -> Result<(), LaunchProblem> {
        let place = report.place.clone();
        let is_sure = match report.bare {
            _ if allow_bare => return Ok(()),
            Bare::Yes => true,
            Bare::Perhaps if self.may_be_here(place.as_ref()).await => false,
            Bare::Perhaps | Bare::Vouched | Bare::No => return Ok(()),
        };
        Err(LaunchProblem::Bare { is_sure, place })
    }

    /// Whether this computer may be in the `place`: as its own address tells when anybody knows it,
    /// and otherwise as far as its settings do.
    pub(super) async fn may_be_here(&self, place: Option<&Place>) -> bool {
        let own = self.checks.own_address(REMEMBERED_MS).await;
        if let Some((own, place)) = own.and_then(|own| own.place).zip(place) {
            return own.country == place.country;
        }
        let here = self.profiles.here().await.ok().flatten();
        place
            .zip(here)
            .is_none_or(|(place, (language, time_zone))| {
                hp_fingerprint::may_be_at(place, &language, &time_zone)
            })
    }

    pub(super) async fn program(
        &self,
        card: &ProfileCard,
        wishes: &Wishes,
    ) -> Result<Program, LaunchProblem> {
        let packages = self.engines.packages.clone();
        let folder = self.folders.path(card.id);
        let engine = card.engine.clone();
        let version = card
            .engine_version
            .clone()
            .ok_or(LaunchProblem::NotInstalled)?;
        let has_data = wishes.purpose.has_data();
        let found = tokio::task::spawn_blocking(move || {
            let executable = packages.trusted_executable(&engine, &version);
            let executable = executable.map_err(|e| match e {
                // Neither can it be brought, nor made again.
                _ if packages.is_ahead(&engine, &version) => LaunchProblem::NewerBrowser,
                PackagesError::NotInstalled { .. } => LaunchProblem::NotInstalled,
                _ => LaunchProblem::Damaged,
            })?;
            if has_data && is_taken(&folder, &executable) {
                return Err(LaunchProblem::InUse);
            }
            let inside = packages.browser_version(&engine, &version);
            Ok(Program {
                executable,
                browser_version: inside.unwrap_or_else(|| version.to_string()),
            })
        });
        found.await.map_err(internal(card.id))?
    }

    /// The extensions of the profile. A check goes without them: they open pages of their own.
    async fn extensions(
        &self,
        card: &ProfileCard,
        program: &Program,
        wishes: &Wishes,
    ) -> Result<Vec<Installed>, LaunchProblem> {
        if !wishes.purpose.has_data() {
            return Ok(Vec::new());
        }
        let ours = self.extensions.of_profile(card, &program.browser_version);
        let ours = ours.await.map_err(internal(card.id))?;
        let (ours, names): (Vec<_>, Vec<_>) = ours.into_iter().unzip();
        let (folder, remove) = (self.folders.path(card.id), wishes.remove_foreign);
        let family = Family::of(&card.engine);
        let id = card.id;
        let deleted = self.extensions.deleted().await.map_err(internal(id))?;
        let looked = tokio::task::spawn_blocking(move || {
            if let Err(error) = forget_deleted(&folder, family, deleted) {
                // Something holds them, and the next start tries again.
                tracing::warn!(%error, "the data of a deleted extension stay for now");
            }
            let mut named = ours.iter().zip(names);
            if let Some((_, name)) = named.find(|(one, _)| !has_files(&folder, family, one)) {
                return Err(LaunchProblem::NoExtension { name });
            }
            let foreign = foreign_with_proxy(&folder, family, &ours);
            let foreign = foreign.map_err(|error| of_files(id, &error))?;
            if foreign.is_empty() {
                return Ok(ours);
            }
            if !remove {
                let names = foreign.into_iter().map(|foreign| foreign.name).collect();
                return Err(LaunchProblem::ForeignExtensions { names });
            }
            let removed = foreign.iter().try_for_each(Foreign::remove);
            removed.map_err(|error| of_files(id, &error))?;
            Ok(ours)
        });
        looked.await.map_err(internal(id))?
    }

    /// The fingerprint within what this computer has, and the real monitor.
    async fn fit_to_computer(
        &self,
        card: &ProfileCard,
        wishes: &Wishes,
    ) -> Result<(Identity, Option<Monitor>), LaunchProblem> {
        let id = card.id;
        let is_new_each_time = card.has_new_fingerprint_each_time();
        if is_new_each_time && wishes.purpose.is_seen() && !wishes.goes_on {
            // Each start is another device, and a disposable profile begins from nothing too.
            let renewed = self.profiles.regenerate(vec![id]).await;
            renewed.map_err(internal(id))?;
        }
        let identities = self.store.identities();
        let (stored, _) = identities.get(id).await.map_err(internal(id))?;
        let computer = self.profiles.read_computer().await.map_err(internal(id))?;
        // Sites have not seen a new profile yet, so it has nothing to lose.
        let is_new = card.last_launch_at.is_none();
        let identity = hp_fingerprint::covered(stored.clone(), &computer, is_new);
        let changes = hp_fingerprint::outgrown(&identity, &computer);
        let is_other = is_new && identity != stored;
        if changes.is_empty() && !is_other {
            return Ok((identity, computer.monitor));
        }
        if !is_new && wishes.on_computer_change != OnMismatch::Fit {
            if !wishes.purpose.is_seen() {
                return Ok((identity, computer.monitor));
            }
            return Err(LaunchProblem::Computer { changes });
        }
        let fitted = hp_fingerprint::grown_into(&identity, &computer);
        if wishes.purpose.is_seen() {
            let replaced = identities.replace(id, fitted.clone(), ReplaceReason::Computer);
            replaced.await.map_err(internal(id))?;
        }
        Ok((fitted, computer.monitor))
    }

    /// Where the profile goes online from, and whether its fingerprint agrees with it.
    async fn look_around(
        &self,
        ready: &Ready,
        wishes: &Wishes,
    ) -> Result<(Surroundings, Verdict), LaunchProblem> {
        let Ready { card, identity, .. } = ready;
        let accepted = self.store.profiles().accepted_place(card.id).await;
        let accepted: Option<Accepted> = accepted
            .map_err(internal(card.id))?
            .and_then(|accepted| serde_json::from_str(&accepted).ok());
        let accepted = accepted.as_ref();
        let wish = match wishes.on_mismatch {
            // The address is another one at every start. Whoever chose Tor knows it.
            OnMismatch::Ask if ready.onion => OnMismatch::Fit,
            wish => wish,
        };
        let is_direct = card.route_id == RouteId::DIRECT;
        let way = self.store.routes().get(card.route_id).await;
        let way = way.map_err(internal(card.id))?.way;
        let is_near = self.checks.is_near(&way).await;
        let (route_id, listener_id) = (card.route_id, ready.listener_id);
        let report = self
            .checks
            .for_launch(route_id, listener_id, wishes.allow_bare);
        let report = report.await;
        // Those nobody could check are not let through, and neither are those from another
        // address: a site would see both, and that of this computer past its VPN may be one.
        let datagrams = report.as_ref().is_ok_and(CheckReport::carries_datagrams);
        let seen = async {
            let report = report?;
            self.make_sure_it_hides(&report, wishes.allow_bare).await?;
            let place = gate::place_of(&report, &self.places).await?;
            Ok::<_, LaunchProblem>((report, place))
        };
        let (surroundings, verdict) = match seen.await {
            Ok((report, place)) => {
                let verdict = gate::judge(card, identity, &place, accepted, wish);
                let surroundings = Surroundings {
                    exit: report.ip(),
                    stays: match &report.exit {
                        Exit::Changing { .. } => Stays::OneConnection,
                        _ if self.checks.keeps_its_address(card.route_id).await => Stays::Long,
                        _ => Stays::AWhile,
                    },
                    is_near,
                    place: Some(place),
                    datagrams,
                    has_two_places: report.ipv6_country.is_some(),
                    latency: report.latency_ms,
                };
                (surroundings, verdict)
            }
            // Nobody tells where this computer goes online from. Its own clock knows it well
            // enough, unless there is a VPN.
            Err(problem) if is_direct && !self.checks.is_hidden() => {
                tracing::warn!(
                    problem = problem.name(),
                    "the place of this computer is taken from its own clock"
                );
                let here = self.profiles.here().await.map_err(internal(card.id))?;
                let verdict = gate::judge_by_clock(card, identity, here, accepted, wish);
                let surroundings = Surroundings {
                    is_near,
                    datagrams,
                    ..Surroundings::default()
                };
                (surroundings, verdict)
            }
            Err(problem) => return Err(problem),
        };
        match verdict {
            // A check tells what sites see, whatever they make of it.
            Err(LaunchProblem::Geo(_)) if !wishes.purpose.is_seen() => {
                Ok((surroundings, Verdict::Agrees))
            }
            verdict => Ok((surroundings, verdict?)),
        }
    }

    /// Does what the gate has decided, or only pretends to where no site sees the profile.
    async fn settle(
        &self,
        ready: &mut Ready,
        verdict: Verdict,
        wishes: &Wishes,
    ) -> Result<(), LaunchProblem> {
        let id = ready.card.id;
        match verdict {
            Verdict::Agrees => {}
            Verdict::Fit(geo) => {
                // Astray, the next start goes its own way again, with what the profile had.
                if wishes.purpose.is_seen() && !ready.is_astray {
                    let fitted = self.store.identities().fit(id, geo.clone()).await;
                    fitted.map_err(internal(id))?;
                }
                ready.identity.geo = Some(geo);
            }
            // An agent answers for this start only: the person has not seen the question.
            Verdict::Accept(_) if !wishes.purpose.is_seen() || !wishes.is_of_person => {}
            Verdict::Accept(place) => {
                let place = serde_json::to_string(&place).map_err(internal(id))?;
                let noted = self.store.profiles().accept_place(id, place).await;
                noted.map_err(internal(id))?;
            }
        }
        Ok(())
    }

    /// The port of the profile into its network. The program behind it may take long to start.
    pub(super) async fn entrance(&self, ready: &Ready) -> Result<Entrance, LaunchProblem> {
        let Ready {
            card, surroundings, ..
        } = ready;
        let passage = Passage {
            datagrams: surroundings.datagrams,
            ipv6: !surroundings.has_two_places,
            approved: surroundings.exit,
        };
        let network = &self.network;
        network
            .open(card.route_id, ready.listener_id, passage)
            .await
    }

    /// A profile that leaves nothing behind begins with an empty folder: in memory, where the
    /// system has such folders.
    async fn begin_anew(
        &self,
        id: ProfileId,
        folder: &Path,
    ) -> Result<Option<Keeper>, LaunchProblem> {
        let (folders, place) = (self.folders.clone(), folder.to_path_buf());
        let begun = tokio::task::spawn_blocking(move || {
            folders.begin_anew(&place).map_err(|error| {
                tracing::error!(profile = %id, %error, "cannot begin a profile anew");
                if place.exists() {
                    LaunchProblem::NotErased
                } else {
                    LaunchProblem::Disk
                }
            })
        });
        begun.await.map_err(internal(id))??;
        self.memory.cover(folder).await.map_err(|error| {
            tracing::error!(profile = %id, %error, "cannot put a profile into memory");
            match error {
                NotCovered::Scarce => LaunchProblem::NoMemory,
                NotCovered::Failed(_) => LaunchProblem::DriverFailed,
            }
        })
    }

    /// Writes what the browser reads and tells how to start it, and how long its window may
    /// take. [`Hands::Ours`]: with nothing of the profile but its fingerprint and its way.
    pub(super) async fn prepare(
        &self,
        ready: Ready,
        folder: PathBuf,
        entrance: &Entrance,
        hands: Hands,
    ) -> Result<Prepared, LaunchProblem> {
        let id = ready.card.id;
        // The folder of a check is new, and nothing of the profile gets into it.
        let is_own = hands != Hands::Ours;
        // Files in memory may have gone since, and nothing of them comes on the disk instead.
        let has_files = ready.goes_on && folder.exists();
        let keeper = if is_own && ready.card.kind == ProfileKind::Disposable && !has_files {
            self.begin_anew(id, &folder).await?
        } else {
            Keeper::over(&folder).await
        };
        let point = ready.surroundings.point();
        let network = Network {
            port: entrance.record.port,
            datagrams: entrance.record.datagrams,
            exit: ready.surroundings.told_to_calls(),
            closed_ports: self.network.ports(),
            onion: ready.onion,
            point: point.map(|point| hp_fingerprint::around(point, &ready.identity.seed)),
            latency: ready.surroundings.latency,
        };
        let are_unseen = self.are_unseen;
        let prepared = tokio::task::spawn_blocking(move || {
            let card = &ready.card;
            let family = Family::of(&card.engine);
            bring_tabs_back(&folder, family)?;
            if hands == Hands::Ours {
                keep_tabs(&folder, family)?;
            }
            let extensions = install(&folder, family, &ready.extensions)?;
            let nothing = LaunchOptions::default();
            let launch = Launch {
                executable: &ready.program.executable,
                version: &ready.program.browser_version,
                folder: &folder,
                identity: &ready.identity,
                options: if hands == Hands::Ours {
                    &nothing
                } else {
                    &card.launch
                },
                network: &network,
                monitor: ready.monitor,
                label: card.name.as_str(),
                hands,
                is_unseen: hands == Hands::Ours || are_unseen,
                extensions: &extensions,
            };
            let mut spec = launch.prepare()?;
            if card.is_private() {
                keep_inside(&mut spec, &folder)?;
            }
            Ok::<_, std::io::Error>(Prepared {
                spec,
                keeper,
                patience: launch.patience(),
                has_channel: launch.has_channel(),
                phone: launch.phone().map(|view| (view, launch.pages_of_phone())),
            })
        });
        let prepared = prepared.await.map_err(internal(id))?;
        prepared.map_err(|error| of_files(id, &error))
    }
}

/// Why the files of a profile can be neither read nor written.
fn of_files(id: ProfileId, error: &std::io::Error) -> LaunchProblem {
    tracing::error!(profile = %id, %error, "the files of a profile are not ready");
    if error.kind() == ErrorKind::PermissionDenied || tells_of_holder(error) {
        return LaunchProblem::NotOpened(SealProblem::Busy);
    }
    LaunchProblem::Disk
}

/// A browser that can be started.
pub(super) struct Prepared {
    pub spec: SpawnSpec,
    /// See [`Browser::started`](super::browser::Browser::started).
    pub keeper: Option<Keeper>,
    /// How long its window may take.
    pub patience: Duration,
    pub has_channel: bool,
    /// It passes for a phone: how its pages lie, and what to open in them.
    pub phone: Option<(PhoneView, Vec<String>)>,
}

/// Deletes from the profile what the `deleted` extensions have kept there, except for those that the
/// person has put into this browser by hand.
fn forget_deleted(profile: &Path, family: Family, mut deleted: Vec<String>) -> std::io::Result<()> {
    if deleted.is_empty() {
        return Ok(());
    }
    let by_hand = by_hand(profile, family)?;
    deleted.retain(|id| !by_hand.contains_key(id));
    forget_extensions(profile, family, &deleted)
}

/// What the browser throws down while it runs goes away with the rest of its data. Chromium on a Mac
/// asks the system for the place and goes on throwing it there.
fn keep_inside(spec: &mut SpawnSpec, folder: &Path) -> std::io::Result<()> {
    let place = folder.join("tmp");
    std::fs::create_dir_all(&place)?;
    // The first two on Windows, the last one on a Mac.
    let names = ["TMP", "TEMP", "TMPDIR"];
    let is_ours = |name: &OsStr| names.iter().any(|ours| name.eq_ignore_ascii_case(ours));
    spec.env.retain(|(name, _)| !is_ours(name));
    let ours = names.map(|name| (name.into(), place.clone().into()));
    spec.env.extend(ours);
    Ok(())
}

/// Whether a browser we do not follow works with the data of the profile. It would take our
/// command line for its own or ask the person a question.
pub(super) fn is_taken(folder: &Path, executable: &Path) -> bool {
    // Of Chromium and Firefox on Windows.
    let mut files = ["lockfile", "parent.lock"].iter();
    files.any(|name| is_held(&folder.join("browser").join(name)))
        || who_has_taken(folder, executable).is_some()
}

/// The browser that works with the data of the profile, on a Mac: Windows tells only that there is
/// one.
pub(super) fn who_has_taken(folder: &Path, executable: &Path) -> Option<Process> {
    let folder = folder.join("browser");
    singleton(&folder, executable).or_else(|| Process::open(holder(&folder.join(".parentlock"))?))
}

/// On a Mac Chromium leaves a link there: to nowhere, but with its process in the name, as
/// `computer-123`. One that has crashed leaves it as well, and the number may have gone to another
/// program since.
fn singleton(folder: &Path, executable: &Path) -> Option<Process> {
    let link = std::fs::read_link(folder.join("SingletonLock")).ok()?;
    let (_, pid) = link.to_str()?.rsplit_once('-')?;
    let process = Process::open(pid.parse().ok()?)?;
    (process.identity().program.file_name() == executable.file_name()).then_some(process)
}
