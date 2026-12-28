//! Programs of others next to the network process: Xray and Tor (03 §5.7, §5.8). A profile still
//! comes in at our own entrance; the program is one more proxy behind it, on this computer and
//! only for us.

pub mod tor;
pub mod xray;

use std::ffi::OsString;
use std::io;
use std::num::NonZeroU16;
use std::path::Path;
use std::time::Duration;

use hp_domain::Secret;
use hp_domain::host::Host;
use hp_domain::route::{Hop, NetProblem, Protocol, Proxy};
use hp_platform::pipe::ServerEnd;
use hp_platform::process::{
    Job, Process, SpawnError, SpawnSpec, environment_without, spawn_with_input,
};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};
use uuid::Uuid;

use crate::Stream;
use crate::port::listen_beside;
use crate::route::greet;

/// An antivirus looks at a new program for a while.
const READY_IN: Duration = Duration::from_secs(30);
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// A program may have opened its port and be busy with other things.
const LETS_IN: Duration = Duration::from_secs(2);
/// Somebody may take a port between the moment we choose it and the moment the program opens it.
const PORTS: usize = 3;
const LINE: u64 = 4096;
/// All that a program needs of our environment. The proxies written there are not for it.
const ENVIRONMENT: [&str; 4] = ["SYSTEMROOT", "TEMP", "TMP", "TMPDIR"];

/// Where the program is to listen, and what it is to ask for.
#[derive(Debug, Clone)]
pub struct Door {
    pub port: NonZeroU16,
    pub login: String,
    pub password: String,
}

/// What a program is started with.
pub struct Start {
    pub args: Vec<OsString>,
    /// Goes into its standard input, where nobody else can read it.
    pub input: Secret<Vec<u8>>,
    pub ready: Ready,
}

/// When a program has done what it does before work.
#[derive(Debug, Clone, Copy)]
pub enum Ready {
    /// As soon as it lets us in.
    LetsIn,
    /// When it has said these words.
    Says {
        words: &'static str,
        within: Duration,
    },
}

/// Why a program cannot be told what to do.
#[derive(Debug, thiserror::Error)]
pub enum Untold {
    #[error("the name of its folder has letters it cannot read")]
    Folder,
    #[error("the bridges that come with it cannot be read: {0}")]
    Bridges(#[from] io::Error),
    #[error("the program that speaks to the bridges is not here")]
    NoTransport,
}

/// Ends together with this value, and with the network process.
#[derive(Debug)]
pub struct Program {
    process: Process,
    _job: Job,
}

impl Program {
    /// Starts the program and waits until it listens, on none of the ports in `avoid`. The hop
    /// is the proxy it has become.
    pub async fn start(
        path: &Path,
        avoid: &[u16],
        with: impl Fn(&Door) -> Result<Start, Untold>,
    ) -> Result<(Self, Hop), NetProblem> {
        for _ in 0..PORTS {
            let door = Door::new(avoid).map_err(|error| {
                tracing::error!(%error, "there is no port for a program");
                NetProblem::ProgramFailed
            })?;
            let start = with(&door).map_err(|error| {
                tracing::error!(%error, "a program cannot be told what to do");
                match error {
                    Untold::NoTransport => NetProblem::TransportMissing,
                    Untold::Folder | Untold::Bridges(_) => NetProblem::ProgramFailed,
                }
            })?;
            let Start { args, input, ready } = start;
            let spec = SpawnSpec {
                program: path.to_owned(),
                args,
                env: environment_without(|name| !ENVIRONMENT.contains(&name)),
            };
            let child = spawn_with_input(spec, false, input).await;
            let child = child.map_err(|error| {
                tracing::error!(%error, "a program does not start");
                match error {
                    SpawnError::NotFound => NetProblem::ProgramMissing,
                    SpawnError::Blocked => NetProblem::ProgramBlocked,
                    SpawnError::Other(_) => NetProblem::ProgramFailed,
                }
            })?;
            let (words, said) = match ready {
                Ready::LetsIn => (None, watch::Sender::new(true)),
                Ready::Says { words, .. } => (Some(words), watch::Sender::new(false)),
            };
            let mut is_said = said.subscribe();
            tokio::spawn(listen_to(child.output, words, said));
            let program = Self {
                process: child.process,
                _job: child.job,
            };
            if !program.is_ready(&door).await {
                continue;
            }
            if let Ready::Says { within, .. } = ready {
                let said = timeout(within, is_said.wait_for(|is_said| *is_said)).await;
                if !matches!(said, Ok(Ok(_))) {
                    return Err(NetProblem::TorSilent);
                }
            }
            return Ok((program, door.into_hop()));
        }
        Err(NetProblem::ProgramFailed)
    }

    pub fn has_ended(&self) -> bool {
        self.process.exit_code().is_some()
    }

    /// `false`: it has ended, or it does not let us in.
    async fn is_ready(&self, door: &Door) -> bool {
        let deadline = Instant::now() + READY_IN;
        while Instant::now() < deadline {
            if let Some(code) = self.process.exit_code() {
                tracing::error!(code, "a program has ended at once");
                return false;
            }
            if door.opens().await {
                return true;
            }
            sleep(LOOK_EVERY).await;
        }
        tracing::error!("a program does not get ready");
        false
    }
}

impl Door {
    /// A port that is free now.
    fn new(avoid: &[u16]) -> io::Result<Self> {
        let free = listen_beside(avoid)?.local_addr()?.port();
        let secret = || Uuid::new_v4().simple().to_string();
        Ok(Self {
            port: free.try_into().map_err(io::Error::other)?,
            login: secret(),
            password: secret(),
        })
    }

    async fn opens(&self) -> bool {
        // Windows thinks for half a second about a port nobody listens at.
        let connecting = TcpStream::connect(("127.0.0.1", self.port.get()));
        let Ok(Ok(stream)) = timeout(LOOK_EVERY, connecting).await else {
            return false;
        };
        let mut stream: Stream = Box::new(stream);
        let greeting = greet(&mut stream, (&self.login, &self.password));
        matches!(timeout(LETS_IN, greeting).await, Ok(Ok(())))
    }

    fn into_hop(self) -> Hop {
        Hop {
            proxy: Proxy {
                protocol: Protocol::Socks5,
                host: Host::Ip([127, 0, 0, 1].into()),
                port: self.port,
                login: self.login,
            },
            password: Secret::new(self.password),
        }
    }
}

/// A program whose words nobody reads stops at the first one that does not fit. They tell what
/// sites are visited, so only a log for finding mistakes has them.
async fn listen_to(output: ServerEnd, words: Option<&str>, said: watch::Sender<bool>) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    // On Windows a pipe whose writers are gone ends with an error.
    while let Ok(1..) = (&mut output).take(LINE).read_until(b'\n', &mut line).await {
        let text = String::from_utf8_lossy(&line);
        tracing::debug!(line = text.trim_end(), "a program says");
        if words.is_some_and(|words| text.contains(words)) {
            said.send_replace(true);
        }
        line.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn a_program_that_is_silent_at_its_door_does_not_let_in() {
        let silent = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let door = Door {
            port: silent.local_addr().unwrap().port().try_into().unwrap(),
            login: "in".to_owned(),
            password: "out".to_owned(),
        };
        let opens = timeout(LETS_IN * 2, door.opens()).await;
        assert!(!opens.unwrap());
    }

    #[test]
    fn a_program_leaves_the_ports_of_browsers_alone() {
        let all: Vec<u16> = (1..=u16::MAX).collect();
        assert!(Door::new(&all).is_err());
        assert!(Door::new(&[]).is_ok());
    }
}
