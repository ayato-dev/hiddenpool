//! The door for agents (06 §3, §7): the Model Context Protocol over HTTP on this computer, and
//! over a channel of the program for those that start it themselves. Every tool is a command of
//! the program; whether an agent may have it, and what the person is asked, decides the
//! [`Host`].

mod answer;
mod bridge;
mod http;
mod pipe;
mod server;
mod tools;

use hp_domain::agent::{Area, PortProblem, Rights};
use hp_domain::command::CommandName;
use hp_platform::net::listen_on_loopback;
use hp_platform::pipe::PipeServer;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

pub use bridge::{BridgeError, bridge};

/// Every key begins so: people and programs that look for lost secrets know what it is.
pub const KEY_PREFIX: &str = "hpmcp_";

/// An agent that has shown its key: the hash of the key. Every call looks it up again, so a key
/// that has been taken back opens nothing, even for those who are inside already.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guest(pub [u8; 32]);

impl std::fmt::Debug for Guest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Guest").finish_non_exhaustive()
    }
}

/// Why an agent does not get what it wants, in words for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: String,
    pub message: String,
}

/// Whether sites have a word in the answer of the command: whoever has written a page, and
/// whoever has set a cookie.
fn is_told_by_sites(name: CommandName) -> bool {
    let cookies = [CommandName::CookieList, CommandName::CookieExport];
    is_about_a_page(name) || cookies.contains(&name)
}

/// Whether the command does something on a page or tells what is there.
fn is_about_a_page(name: CommandName) -> bool {
    let pages = [Area::ReadPages, Area::UsePages, Area::Scripts];
    name.area().is_some_and(|area| pages.contains(&area))
}

/// The program behind the door.
pub trait Host: Clone + Send + Sync + 'static {
    /// Whoever has this key.
    fn with_key(&self, key: &str) -> impl Future<Output = Option<Guest>> + Send;

    /// How much it may do now. `None`: it has been shown out.
    fn rights(&self, guest: Guest) -> impl Future<Output = Option<Rights>> + Send;

    /// Does a command for an agent, or asks the person first.
    fn call(
        &self,
        guest: Guest,
        name: CommandName,
        params: Value,
    ) -> impl Future<Output = Result<Value, Refusal>> + Send;
}

/// The open door. It closes when this value is gone.
#[derive(Debug)]
pub struct Door {
    stop: CancellationToken,
    tasks: TaskTracker,
    /// Why nobody can come in by the address.
    pub problem: Option<PortProblem>,
}

impl Drop for Door {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Door {
    /// Listens to `port` of this computer and to the channel `pipe`. `None`: neither works.
    /// Must be called inside a runtime.
    pub fn open<H: Host>(host: H, port: u16, pipe: &str, version: &str) -> Option<Self> {
        let (stop, tasks) = (CancellationToken::new(), TaskTracker::new());
        let channel = PipeServer::bind(pipe);
        if let Err(error) = &channel {
            tracing::warn!(%error, "programs that start us themselves cannot come in");
        }
        // Nobody from another computer, and no other program instead of us: it would get the keys.
        let listener = listen_on_loopback(port).and_then(TcpListener::from_std);
        let problem = listener.as_ref().err().map(|error| {
            tracing::warn!(port, %error, "the port of agents cannot be opened");
            port_problem(error)
        });
        if channel.is_err() && problem.is_some() {
            return None;
        }
        let version = version.to_owned();
        if let Ok(channel) = channel {
            let work = pipe::serve(
                host.clone(),
                channel,
                version.clone(),
                stop.clone(),
                tasks.clone(),
            );
            tasks.spawn(work);
        }
        if let Ok(listener) = listener {
            let work = http::serve(host, listener, version, stop.clone(), tasks.clone());
            tasks.spawn(work);
        }
        Some(Self {
            stop,
            tasks,
            problem,
        })
    }

    /// Whatever agents are doing is broken off, and the port is free afterwards.
    pub async fn close(self) {
        self.stop.cancel();
        self.tasks.close();
        self.tasks.wait().await;
    }
}

fn port_problem(error: &std::io::Error) -> PortProblem {
    /// `WSAEACCES`: Windows has reserved the port.
    const RESERVED: i32 = 10013;
    match error.kind() {
        std::io::ErrorKind::AddrInUse => PortProblem::Taken,
        _ if error.raw_os_error() == Some(RESERVED) => PortProblem::Reserved,
        _ => PortProblem::Other,
    }
}
