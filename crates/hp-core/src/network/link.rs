//! A network process and our connection to it.

use std::ffi::OsString;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hp_domain::RouteId;
use hp_domain::route::{CheckReport, FullWay, HopProblem, SiteAnswer};
use hp_ipc::rpc::MAX_IN_FLIGHT;
use hp_ipc::server::{HELLO, parse_params, to_value};
use hp_ipc::worker::{
    AttachHolder, HEALTH, Hello, Holder, LISTENER_ATTACH_HOLDER, LISTENER_CLOSE, LISTENER_OPEN,
    LISTENER_SHUT, LONGEST_FRAME, ListenerClose, ListenerOpen, ListenerOpened, ListenerShut,
    ListenerState, Listeners, MAJOR, ROUTE_CHECK, ROUTE_FAILED, ROUTE_START, RouteCheck,
    RouteStart, RouteStarted, SHUTDOWN, SITES_VISIT, STATE_DUMP, SitesVisit, WorkerInit,
};
use hp_ipc::{IpcError, RpcClient, RpcRequest};
use hp_platform::PlatformError;
use hp_platform::pipe::{ClientEnd, PipeClient, pipe_name};
use hp_platform::process::{
    Process, SpawnError, SpawnSpec, environment_without, hear, spawn_with_input,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, sleep};
use uuid::Uuid;

use super::Home;
use crate::run_state::WorkerRecord;

const STARTS_IN: Duration = Duration::from_secs(10);
const LOOK_EVERY: Duration = Duration::from_millis(20);
const ANSWERS_IN: Duration = Duration::from_secs(2);
/// Opening an exact port may take a while: its last owner has just ended.
const OPENS_IN: Duration = Duration::from_secs(10);
/// Two talks with every proxy of a chain that nobody knows yet.
/// Tor may look for its bridges for as long as this.
const BEGINS_IN: Duration = Duration::from_secs(300);
pub const CHECKS_IN: Duration = Duration::from_secs(32);

/// Why there is no connection to a network process.
#[derive(Debug, thiserror::Error)]
pub enum NoLink {
    #[error(transparent)]
    Start(#[from] SpawnError),
    #[error("the network process ended with code {0}")]
    Ended(u32),
    #[error("the network process does not answer")]
    Silent,
    #[error(transparent)]
    Platform(#[from] PlatformError),
    #[error(transparent)]
    Ipc(#[from] IpcError),
    #[error("cannot write the start of a network process: {0}")]
    Init(#[from] serde_json::Error),
}

/// Why a route did not start.
#[derive(Debug)]
pub enum NotBegun {
    Proxy(HopProblem),
    Impossible(String),
}

#[derive(Debug)]
pub struct Link {
    pub process: Process,
    client: Arc<RpcClient<ClientEnd>>,
    /// Checks take long and come all at once when a way breaks off. They leave room for the rest.
    checks: Arc<Semaphore>,
}

pub type Told = UnboundedReceiver<RpcRequest>;

impl Link {
    /// Starts a new process. It goes on without us.
    pub async fn start(
        home: &Home,
        (route_id, way_id): (RouteId, Uuid),
        way: FullWay,
        program: Option<PathBuf>,
        is_filtered: bool,
    ) -> Result<(Self, Told, WorkerRecord), NoLink> {
        let system_proxy = match &way {
            FullWay::Proxies(hops) if route_id == RouteId::DIRECT => {
                hops.first().map(|hop| hop.proxy.clone())
            }
            _ => None,
        };
        let worker_id = Uuid::new_v4();
        let init = WorkerInit {
            major: MAJOR,
            worker_id,
            route_id,
            pipe_name: pipe_name(&home.instance, &format!("w-{}", worker_id.simple())),
            session_key: format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
            logs: home.logs.clone(),
            way,
            program,
            folder: home.tor.join(route_id.to_string()),
            is_filtered,
        };
        let spec = SpawnSpec {
            program: home.program.clone(),
            // For whoever looks at the list of processes; the process itself reads its input.
            args: ["net-worker", "--route", &route_id.to_string()]
                .map(OsString::from)
                .into(),
            env: environment_without(|_| false),
        };
        let child = spawn_with_input(spec, true, init.expose_for_bootstrap()?).await?;
        // It prints only when it falls over.
        tokio::spawn(hear(child.output, |line| {
            tracing::error!(line, "a network process says");
        }));
        let record = WorkerRecord {
            route_id,
            process: child.process.identity().clone(),
            pipe_name: init.pipe_name,
            session_key: init.session_key,
            way_id,
            is_old: false,
            system_proxy,
        };
        let (link, told) = Self::connect(child.process, &record).await?;
        Ok((link, told, record))
    }

    /// The process an earlier start of the program has left, if it still works.
    pub async fn find(record: &WorkerRecord) -> Option<(Self, Told)> {
        let process = record.process.find()?;
        match Self::connect(process, record).await {
            Ok(found) => Some(found),
            Err(error) => {
                tracing::warn!(%error, route = %record.route_id, "an old network process is lost");
                if let Some(process) = record.process.find() {
                    let _ = process.terminate();
                }
                None
            }
        }
    }

    async fn connect(process: Process, record: &WorkerRecord) -> Result<(Self, Told), NoLink> {
        let deadline = Instant::now() + STARTS_IN;
        let pipe = loop {
            match PipeClient::connect(&record.pipe_name, ANSWERS_IN).await {
                Ok(pipe) => break pipe,
                Err(PlatformError::PipeNotFound) => {}
                Err(error) => return Err(error.into()),
            }
            if let Some(code) = process.exit_code() {
                return Err(NoLink::Ended(code));
            }
            if Instant::now() >= deadline {
                let _ = process.terminate();
                return Err(NoLink::Silent);
            }
            sleep(LOOK_EVERY).await;
        };
        let (client, told) = RpcClient::with_notices(pipe, LONGEST_FRAME);
        let link = Self {
            process,
            client: Arc::new(client),
            checks: Arc::new(Semaphore::new(MAX_IN_FLIGHT / 2)),
        };
        let hello = Hello::current(&record.session_key);
        link.ask::<Value>(HELLO, &hello, ANSWERS_IN).await?;
        Ok((link, told))
    }

    async fn ask<T: DeserializeOwned>(
        &self,
        method: &str,
        params: &impl Serialize,
        patience: Duration,
    ) -> Result<T, IpcError> {
        let params = to_value(params).map_err(IpcError::Rpc)?;
        let answer = self.client.call(method, params, patience).await?;
        parse_params(answer).map_err(IpcError::Rpc)
    }

    /// Asks the proxies of an unknown kind what they are. Tells which one is to blame when the
    /// route cannot start.
    pub async fn begin(&self, avoid_ports: Vec<u16>) -> Result<RouteStarted, NotBegun> {
        let wanted = RouteStart { avoid_ports };
        match self
            .ask::<RouteStarted>(ROUTE_START, &wanted, BEGINS_IN)
            .await
        {
            Ok(started) => Ok(started),
            Err(IpcError::Rpc(error)) if error.code == ROUTE_FAILED => {
                let problem = error
                    .data
                    .and_then(|data| serde_json::from_value(data).ok());
                Err(problem.map_or(NotBegun::Impossible(error.message), NotBegun::Proxy))
            }
            Err(error) => Err(NotBegun::Impossible(error.to_string())),
        }
    }

    /// A check goes on while the link does other things.
    pub fn check(
        &self,
        wanted: RouteCheck,
    ) -> impl Future<Output = Result<CheckReport, IpcError>> + Send + 'static {
        let (client, checks) = (Arc::clone(&self.client), Arc::clone(&self.checks));
        async move {
            // Nobody closes it.
            let _turn = checks.acquire().await;
            let params = to_value(&wanted).map_err(IpcError::Rpc)?;
            let answer = client.call(ROUTE_CHECK, params, CHECKS_IN).await?;
            parse_params(answer).map_err(IpcError::Rpc)
        }
    }

    /// Which of these sites open.
    pub fn visit(
        &self,
        wanted: SitesVisit,
    ) -> impl Future<Output = Result<Vec<SiteAnswer>, IpcError>> + Send + 'static {
        let client = Arc::clone(&self.client);
        async move {
            let params = to_value(&wanted).map_err(IpcError::Rpc)?;
            let answer = client.call(SITES_VISIT, params, CHECKS_IN).await?;
            parse_params(answer).map_err(IpcError::Rpc)
        }
    }

    pub async fn open(&self, wanted: &ListenerOpen) -> Result<u16, IpcError> {
        let opened: ListenerOpened = self.ask(LISTENER_OPEN, wanted, OPENS_IN).await?;
        Ok(opened.port)
    }

    /// The entrance closes together with `holder` from now on.
    pub async fn hold(&self, listener_id: Uuid, holder: Holder) -> Result<(), IpcError> {
        let params = AttachHolder {
            listener_id,
            holder,
        };
        self.ask::<Value>(LISTENER_ATTACH_HOLDER, &params, ANSWERS_IN)
            .await
            .map(|_| ())
    }

    pub async fn close(&self, listener_id: Uuid) -> Result<(), IpcError> {
        let params = ListenerClose { listener_id };
        self.ask::<Value>(LISTENER_CLOSE, &params, ANSWERS_IN)
            .await
            .map(|_| ())
    }

    /// `approved`: see [`ListenerShut`].
    pub async fn shut(
        &self,
        listener_id: Uuid,
        is_shut: bool,
        approved: Option<IpAddr>,
    ) -> Result<(), IpcError> {
        let params = ListenerShut {
            listener_id,
            is_shut,
            approved,
        };
        self.ask::<Value>(LISTENER_SHUT, &params, ANSWERS_IN)
            .await
            .map(|_| ())
    }

    pub async fn listeners(&self) -> Result<Vec<ListenerState>, IpcError> {
        let answer: Listeners = self.ask(STATE_DUMP, &Value::Null, ANSWERS_IN).await?;
        Ok(answer.listeners)
    }

    pub async fn is_healthy(&self) -> bool {
        self.ask::<Value>(HEALTH, &Value::Null, ANSWERS_IN)
            .await
            .is_ok()
    }

    pub async fn shut_down(self) {
        let asked = self.ask::<Value>(SHUTDOWN, &Value::Null, ANSWERS_IN).await;
        if asked.is_err() {
            let _ = self.process.terminate();
        }
    }
}
