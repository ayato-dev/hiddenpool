//! Agents (06 §4–§6): the door they come in by, what each of them may do, the questions to the
//! person, and the journal.

mod asks;
mod words;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hp_domain::agent::{
    AgentCard, Allowed, Ask, Consent, Door, JournalEntry, Remember, Rights, Rule, Wish,
};
use hp_domain::command::agents::{
    AgentAnswer, AgentCreate, AgentJournal, AgentListOutput, AgentUpdate, NewKey,
};
use hp_domain::command::settings::SettingsGeneralSet;
use hp_domain::command::{Caller, Command, CommandBus as _, CommandName, Envelope, Reply};
use hp_domain::event::CoreEvent;
use hp_domain::id::RequestId;
use hp_domain::{AgentId, AskId, Clock, ErrorCode, ProfileId};
use hp_mcp::{Guest, Host, KEY_PREFIX, Refusal};
use hp_platform::sync::lock;
use hp_store::{KeyMark, Store};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::sync::broadcast;

use crate::app_env::AppEnv;
use crate::bus::{Core, WeakCore};
use crate::error::{CoreError, command_error};
use crate::settings::SettingsService;
use asks::{Asks, Mark, Told};

const KEY_BYTES: usize = 32;
const HINT: usize = 4;
const MOST_AGENTS: usize = 50;
/// An agent thinks between two calls. One that is silent for longer has done its work.
const THINKS_FOR: Duration = Duration::from_mins(2);

struct Inner {
    store: Store,
    clock: Arc<dyn Clock>,
    events: broadcast::Sender<CoreEvent>,
    pipe: String,
    version: &'static str,
    /// What the program is called for others that start it, and where its data are.
    program: String,
    data_dir: Option<String>,
    /// Does what agents ask for. Known a little after the start.
    core: OnceLock<WeakCore>,
    asks: Asks,
    state: Mutex<(Door, u16)>,
    open: tokio::sync::Mutex<Option<(hp_mcp::Door, u16)>>,
    calls: Mutex<Calls>,
}

/// Those of all agents.
#[derive(Clone, Copy, Default)]
struct Calls {
    at_work: usize,
    last_end: Option<Instant>,
}

fn tell(events: &broadcast::Sender<CoreEvent>) {
    // No subscriber is not an error: events are for whoever listens.
    let _ = events.send(CoreEvent::AgentsChanged);
}

/// The program for the standard streams. On Windows the other one is without a console.
fn for_streams(exe: &Path) -> PathBuf {
    let console = exe.with_file_name("hiddenpool-console.exe");
    if cfg!(windows) && console.exists() {
        console
    } else {
        exe.to_path_buf()
    }
}

/// A cheap handle; clones share one state.
#[derive(Clone)]
pub struct AgentsService {
    inner: Arc<Inner>,
}

impl AgentsService {
    pub fn new(
        store: Store,
        clock: Arc<dyn Clock>,
        events: broadcast::Sender<CoreEvent>,
        env: &AppEnv,
        instance: &str,
    ) -> Self {
        let program = for_streams(&env.exe);
        let folder = env.roots.mode.chosen_folder(&env.roots.data);
        Self {
            inner: Arc::new(Inner {
                store,
                clock,
                events,
                pipe: hp_platform::pipe::pipe_name(instance, "mcp"),
                version: env.version,
                program: program.display().to_string(),
                data_dir: folder.map(|folder| folder.display().to_string()),
                core: OnceLock::new(),
                asks: Asks::default(),
                state: Mutex::new((Door::Closed, 0)),
                open: tokio::sync::Mutex::default(),
                calls: Mutex::default(),
            }),
        }
    }

    /// From now on agents can be let in.
    pub fn serve(&self, core: WeakCore) {
        let _ = self.inner.core.set(core);
    }

    fn core(&self) -> Option<Core> {
        self.inner.core.get().and_then(WeakCore::upgrade)
    }

    fn tell(&self) {
        tell(&self.inner.events);
    }

    fn state(&self) -> MutexGuard<'_, (Door, u16)> {
        lock(&self.inner.state)
    }

    /// Opens or closes the door, as the settings say.
    pub async fn follow(&self, settings: &SettingsService) {
        let mut open = self.inner.open.lock().await;
        // Read when nobody else is at the door: of two changes the later one counts.
        let settings = settings.view().await.db;
        let port = settings.mcp_port;
        if std::mem::replace(&mut self.state().1, port) != port {
            self.tell();
        }
        let is_right = match &*open {
            // One that did not get its port tries again.
            Some((door, at)) => settings.mcp_enabled && *at == port && door.problem.is_none(),
            None => !settings.mcp_enabled,
        };
        if is_right && !matches!(self.state().0, Door::Failed) {
            return;
        }
        if let Some((door, _)) = open.take() {
            self.show_out(None);
            door.close().await;
        }
        let state = if settings.mcp_enabled {
            let Inner { pipe, version, .. } = &*self.inner;
            match hp_mcp::Door::open(self.clone(), port, pipe, version) {
                Some(door) => {
                    let problem = door.problem;
                    *open = Some((door, port));
                    Door::Open { problem }
                }
                None => Door::Failed,
            }
        } else {
            Door::Closed
        };
        self.state().0 = state;
        drop(open);
        self.tell();
    }

    /// Nobody works any more when the program ends.
    pub async fn wind_up(&self) {
        if let Some((door, _)) = self.inner.open.lock().await.take() {
            self.show_out(None);
            door.close().await;
        }
    }

    /// Nobody answers an agent, or any of them, and pages they work with are free again. What else
    /// they have begun goes on to its end, but its answer is not for them any more.
    fn show_out(&self, agent: Option<AgentId>) {
        self.inner.asks.forget(agent);
        if let Some(core) = self.core() {
            core.dismiss_agents(agent);
        }
    }

    /// Whether an agent is in the middle of something, though no browser may be open.
    pub fn are_at_work(&self) -> bool {
        let is_open = matches!(self.state().0, Door::Open { .. });
        let Calls { at_work, last_end } = *lock(&self.inner.calls);
        let thinks = last_end.is_some_and(|end| end.elapsed() < THINKS_FOR);
        is_open && (at_work > 0 || thinks || !self.inner.asks.open().is_empty())
    }

    pub async fn list(&self) -> Result<AgentListOutput, CoreError> {
        let (door, port) = self.state().clone();
        Ok(AgentListOutput {
            door,
            port,
            program: self.inner.program.clone(),
            data_dir: self.inner.data_dir.clone(),
            agents: self.inner.store.agents().list().await?,
            asks: self.inner.asks.open(),
        })
    }

    /// Lets an agent in. The door opens for the first one by itself.
    pub async fn create(&self, request: AgentCreate) -> Result<NewKey, CoreError> {
        let agents = self.inner.store.agents();
        let known = agents.list().await?.len();
        if known >= MOST_AGENTS {
            return Err(CoreError::Invalid {
                field: "name",
                reason: "too_many_agents",
            });
        }
        let (key, mark) = new_key()?;
        let agent = agents.create(request.name, request.rights, mark).await?;
        if known == 0
            && let Some(core) = self.core()
        {
            let on = SettingsGeneralSet {
                db: Some(json!({ "mcp.enabled": true })),
                file: None,
            };
            // The person sees that the door is closed and can open it.
            if let Err(error) = core.dispatch_ours(on.into()).await {
                tracing::warn!(%error, "the door stays closed");
            }
        }
        self.tell();
        Ok(NewKey { agent, key })
    }

    pub async fn update(&self, request: AgentUpdate) -> Result<AgentCard, CoreError> {
        let AgentUpdate {
            agent_id,
            rights,
            forget,
        } = request;
        let agents = self.inner.store.agents();
        let old = agents.get(agent_id).await?.rights;
        let card = agents.update(agent_id, rights, forget).await?;
        // It may be in the middle of what it may not do any more.
        if card.rights.takes_away_from(&old) {
            self.show_out(Some(agent_id));
        }
        self.tell();
        Ok(card)
    }

    pub async fn renew(&self, id: AgentId) -> Result<NewKey, CoreError> {
        let (key, mark) = new_key()?;
        let agent = self.inner.store.agents().renew(id, mark).await?;
        self.show_out(Some(id));
        self.tell();
        Ok(NewKey { agent, key })
    }

    pub async fn delete(&self, id: AgentId) -> Result<(), CoreError> {
        self.inner.store.agents().delete(id).await?;
        self.show_out(Some(id));
        self.tell();
        Ok(())
    }

    pub async fn answer(&self, request: AgentAnswer) -> Result<(), CoreError> {
        let AgentAnswer {
            ask_id,
            is_allowed,
            remember,
        } = request;
        let ask = self.inner.asks.answer(ask_id, is_allowed);
        let ask = ask.ok_or(CoreError::Invalid {
            field: "ask_id",
            reason: "ask_gone",
        })?;
        let profiles = match remember {
            Remember::No => None,
            Remember::Profiles => Some(Some(ask.profile_ids)),
            Remember::Everywhere => Some(None),
        };
        if let Some(profiles) = profiles.filter(|_| is_allowed && ask.can_remember) {
            let agents = self.inner.store.agents();
            agents.allow(ask.agent_id, ask.command, profiles).await?;
        }
        self.tell();
        Ok(())
    }

    pub async fn journal(&self, request: AgentJournal) -> Result<Vec<JournalEntry>, CoreError> {
        const MOST: u32 = 500;
        let AgentJournal {
            agent_id,
            before,
            limit,
        } = request;
        let journal = self.inner.store.agents();
        Ok(journal.journal(agent_id, before, limit.min(MOST)).await?)
    }

    pub async fn clear_journal(&self) -> Result<(), CoreError> {
        self.inner.store.agents().clear_journal().await?;
        self.tell();
        Ok(())
    }

    /// Whoever has this key now.
    async fn agent(&self, guest: Guest) -> Result<AgentCard, Refusal> {
        let agent = self.inner.store.agents().with_key(guest.0).await;
        let agent = agent.map_err(|error| words::refusal(&command_error(&error)))?;
        agent.ok_or_else(|| refused(SHOWN_OUT))
    }

    /// Does what an agent asks for, if it may.
    async fn decide(&self, core: Core, command: Command, mut call: Call) -> Result<Value, Refusal> {
        let caller = Caller::Mcp {
            agent_id: call.agent.id,
            name: call.agent.name.to_string(),
        };
        let Some(wish) = core.wish(&command).await else {
            return Err(call.stop(ErrorCode::NotAllowed, NOT_FOR_YOU));
        };
        let rule = call.agent.rights.rule_for(&wish);
        if rule == Rule::Deny {
            return Err(call.stop(ErrorCode::NotAllowed, FORBIDDEN));
        }
        call.site = core.site_of(&command, &caller).await;
        if rule == Rule::Ask {
            let wanted = wish.to_string();
            if is_allowed(&call, &wanted) {
                call.consent = Some(Consent::Remembered);
            } else {
                if let Some((what, names)) = core.names_in(&command).await {
                    call.params[what] = json!(names);
                }
                self.ask(wanted, &mut call).await?;
                // The word was for what the person has seen.
                let wanted_now = core.wish(&command).await;
                if !wanted_now.is_some_and(|now| wish.covers(&now)) {
                    return Err(call.stop(ErrorCode::ConfirmationRequired, CHANGED));
                }
                if core.site_of(&command, &caller).await != call.site {
                    return Err(call.stop(ErrorCode::PageProblem, MOVED));
                }
            }
        }
        let name = command.name();
        let envelope = Envelope {
            request_id: RequestId::new(),
            caller,
            command,
            confirmed: true,
        };
        let work = self.clone().carry_out(core, envelope, wish, call);
        // What is done to a page can be broken off at any moment.
        if name.meta().read_only || name.is_about_a_page() {
            return work.await;
        }
        // A change goes on to its end: half of it would be saved, and nobody told.
        let done = tokio::spawn(work).await;
        done.unwrap_or_else(|error| Err(words::refusal(&command_error(&CoreError::from(error)))))
    }

    /// Does the command. The answer is only for an agent that may still have it: the person may
    /// have changed their mind meanwhile.
    async fn carry_out(
        self,
        core: Core,
        envelope: Envelope,
        wish: Wish,
        mut call: Call,
    ) -> Result<Value, Refusal> {
        let done = core.dispatch(envelope).await;
        call.error = done.as_ref().err().map(|error| error.code);
        if let Ok(Reply::Done(value)) = &done {
            // They may be of those that leave nothing behind.
            call.profile_ids.extend(words::made(call.name, value));
        }
        let refusal = match self.agent(call.guest).await {
            Ok(agent) if agent.rights.rule_for(&wish) == Rule::Deny => Some(refused(FORBIDDEN)),
            Ok(_) => None,
            Err(refusal) => Some(refusal),
        };
        if let Some(refusal) = refusal {
            // Nobody has got what was read. Whatever has been changed stays changed.
            if call.name.meta().read_only || call.name == CommandName::CookieExport {
                call.error = Some(ErrorCode::NotAllowed);
            }
            return Err(refusal);
        }
        match done {
            Ok(Reply::Done(value)) => Ok(value),
            Ok(Reply::Started(operation)) => Ok(json!({ "op_id": operation.op_id })),
            Err(error) => Err(words::refusal(&error)),
        }
    }

    async fn ask(&self, command: String, call: &mut Call) -> Result<(), Refusal> {
        let now = self.inner.clock.now_ms();
        let lives = i64::try_from(asks::LIVES.as_millis()).unwrap_or(i64::MAX);
        let ask = Ask {
            id: AskId::new(),
            agent_id: call.agent.id,
            agent: call.agent.name.clone(),
            command,
            profile_ids: call.profile_ids.clone(),
            site: call.site.clone(),
            params: call.params.clone(),
            asked_at: now,
            until: now + lives,
            can_remember: call.name.can_be_remembered(),
            is_again: false,
        };
        // Without the service itself: a question may outlive everything else.
        let events = self.inner.events.clone();
        let changed = move || tell(&events);
        let told = self.inner.asks.ask(ask, call.mark, changed).await;
        if told != Told::Yes {
            call.error = Some(ErrorCode::ConfirmationRequired);
        }
        call.consent = Some(match told {
            Told::Yes => Consent::Given,
            Told::No => Consent::Refused,
            Told::NotYet | Told::TooLate | Told::TooMany => Consent::Unanswered,
        });
        match told {
            Told::Yes => Ok(()),
            Told::No => Err(refused(SAID_NO)),
            Told::NotYet => Err(refused(ASK_AGAIN)),
            Told::TooLate => Err(refused(NOBODY)),
            Told::TooMany => Err(refused(TOO_MANY)),
        }
    }
}

/// One call of an agent. The journal gets it when it is over, whatever has come of it, and
/// even when the agent has not waited for the end.
struct Call {
    service: AgentsService,
    guest: Guest,
    agent: AgentCard,
    name: CommandName,
    at: i64,
    profile_ids: Vec<ProfileId>,
    site: Option<String>,
    params: Value,
    /// Of everything it has brought, with what is left out of `params`.
    mark: Mark,
    consent: Option<Consent>,
    /// Until it is over: that it was broken off.
    error: Option<ErrorCode>,
}

impl Call {
    fn stop(&mut self, error: ErrorCode, words: Words) -> Refusal {
        self.error = Some(error);
        refused(words)
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let service = self.service.clone();
        let mut calls = lock(&service.inner.calls);
        calls.at_work -= 1;
        calls.last_end = Some(Instant::now());
        drop(calls);
        let entry = JournalEntry {
            id: 0,
            at: self.at,
            agent_id: Some(self.agent.id),
            agent: self.agent.name.to_string(),
            command: self.name.as_str().to_owned(),
            profile_ids: std::mem::take(&mut self.profile_ids),
            site: self.site.take(),
            params: words::short(&self.params),
            consent: self.consent,
            error: self.error,
            took_ms: service.inner.clock.now_ms() - self.at,
        };
        tokio::spawn(async move {
            if let Err(error) = service.inner.store.agents().note(entry).await {
                tracing::error!(%error, "the journal of agents cannot be written");
            }
            service.tell();
        });
    }
}

type Words = (&'static str, &'static str);
const NOT_FOR_YOU: Words = (
    "NOT_ALLOWED",
    "Only the person can do this, in the window of HiddenPool.",
);
const FORBIDDEN: Words = (
    "NOT_ALLOWED",
    "The person has forbidden you this. They can change that in HiddenPool, on the page of agents.",
);
const SHOWN_OUT: Words = (
    "NOT_ALLOWED",
    "HiddenPool does not know your key any more. The person can give you a new one.",
);
const STOPPED: Words = ("CANCELLED", "HiddenPool is closing.");
const MOVED: Words = (
    "PAGE_CHANGED",
    "The page is on another site now than the one the person has said yes to. Look at it again.",
);
const CHANGED: Words = (
    "NEEDS_CONSENT",
    "It would do something else now than what the person has said yes to. Make the same call again \
     to ask them about it.",
);
const SAID_NO: Words = (
    "CONSENT_REFUSED",
    "The person has said no. Do not try another way around: ask them what they want.",
);
const ASK_AGAIN: Words = (
    "NEEDS_CONSENT",
    "The person has not answered in HiddenPool yet. Make the same call again to go on waiting.",
);
const NOBODY: Words = (
    "CONSENT_EXPIRED",
    "Nobody has answered. Tell the person what you need before you call again.",
);
const TOO_MANY: Words = (
    "TOO_MANY_QUESTIONS",
    "The person has too many questions of yours already. Wait for the answers.",
);

fn refused((code, message): Words) -> Refusal {
    Refusal {
        code: code.to_owned(),
        message: message.to_owned(),
    }
}

/// Whether the person has said yes for always, with every profile the call is about.
fn is_allowed(call: &Call, wish: &str) -> bool {
    let has = |profile_id| {
        call.agent.allowed.contains(&Allowed {
            command: wish.to_owned(),
            profile_id,
        })
    };
    let ids = &call.profile_ids;
    // Earlier versions have remembered more.
    call.name.can_be_remembered()
        && (has(None) || (!ids.is_empty() && ids.iter().all(|id| has(Some(*id)))))
}

fn mark(key: &str) -> KeyMark {
    let hint = key.len().saturating_sub(HINT);
    KeyMark {
        hash: Sha256::digest(key.as_bytes()).into(),
        hint: key[hint..].to_owned(),
    }
}

fn new_key() -> Result<(String, KeyMark), CoreError> {
    let mut bytes = [0; KEY_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| CoreError::NoRandomness)?;
    let key = format!("{KEY_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes));
    let mark = mark(&key);
    Ok((key, mark))
}

impl Host for AgentsService {
    async fn with_key(&self, key: &str) -> Option<Guest> {
        if !key.is_ascii() || !key.starts_with(KEY_PREFIX) {
            return None;
        }
        let guest = Guest(mark(key).hash);
        self.rights(guest).await.map(|_| guest)
    }

    async fn rights(&self, guest: Guest) -> Option<Rights> {
        match self.inner.store.agents().with_key(guest.0).await {
            Ok(agent) => agent.map(|agent| agent.rights),
            Err(error) => {
                tracing::error!(%error, "nobody can tell whose key it is");
                None
            }
        }
    }

    async fn call(
        &self,
        guest: Guest,
        name: CommandName,
        mut params: Value,
    ) -> Result<Value, Refusal> {
        let agent = self.agent(guest).await?;
        let core = self.core().ok_or_else(|| refused(STOPPED))?;
        // The same call may come again with its parameters in another order.
        params.sort_all_objects();
        let mut call = Call {
            service: self.clone(),
            guest,
            agent,
            name,
            at: self.inner.clock.now_ms(),
            profile_ids: Vec::new(),
            site: None,
            params: Value::Null,
            mark: Sha256::digest(params.to_string()).into(),
            consent: None,
            error: Some(ErrorCode::Cancelled),
        };
        lock(&self.inner.calls).at_work += 1;
        let command = async {
            let command = Command::from_json(name.as_str(), params, &Caller::System)?;
            core.settle(command).await
        };
        match command.await {
            Ok(command) => {
                call.profile_ids = words::profiles(&command);
                call.params = words::shown(&command);
                self.decide(core, command, call).await
            }
            Err(error) => {
                call.error = Some(error.code);
                Err(words::refusal(&error))
            }
        }
    }
}
