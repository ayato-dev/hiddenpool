//! The door for programs that start us themselves. They speak to our small helper
//! ([`crate::bridge()`]) over their standard streams, and it carries everything here.

use std::time::Duration;

use hp_platform::pipe::PipeServer;
use rmcp::ServiceExt as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::Host;
use crate::server::Server;

const GREETS_IN: Duration = Duration::from_secs(10);
const LONGEST_GREETING: u64 = 4096;

/// The first line of the helper.
#[derive(Serialize, Deserialize)]
pub struct Greeting {
    pub key: String,
}

/// And what it is answered.
#[derive(Debug, Serialize, Deserialize)]
pub struct Welcome {
    pub is_known: bool,
}

pub async fn serve<H: Host>(
    host: H,
    mut channel: PipeServer,
    version: String,
    stop: CancellationToken,
    tasks: TaskTracker,
) {
    loop {
        let accepted = tokio::select! {
            () = stop.cancelled() => return,
            accepted = channel.accept() => accepted,
        };
        let Ok(stream) = accepted else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (host, version, stop) = (host.clone(), version.clone(), stop.clone());
        tasks.spawn(async move {
            tokio::select! {
                () = stop.cancelled() => {}
                () = speak(host, stream, version) => {}
            }
        });
    }
}

async fn speak<H: Host>(host: H, stream: NamedPipeServer, version: String) {
    let (from, mut to) = tokio::io::split(stream);
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    let mut greeting = (&mut from).take(LONGEST_GREETING);
    let greets = timeout(GREETS_IN, greeting.read_until(b'\n', &mut line));
    let Ok(Ok(1..)) = greets.await else { return };
    let guest = match serde_json::from_slice::<Greeting>(&line) {
        Ok(greeting) => host.with_key(&greeting.key).await,
        Err(_) => None,
    };
    let welcome = Welcome {
        is_known: guest.is_some(),
    };
    let mut welcome = serde_json::to_value(welcome)
        .unwrap_or(Value::Null)
        .to_string();
    welcome.push('\n');
    if to.write_all(welcome.as_bytes()).await.is_err() || guest.is_none() {
        // What has been written has to arrive before the channel closes.
        let _ = to.shutdown().await;
        return;
    }
    let server = Server {
        host,
        version,
        guest,
    };
    match server.serve((from, to)).await {
        Ok(running) => {
            if let Err(error) = running.waiting().await {
                tracing::warn!(%error, "an agent has fallen over");
            }
        }
        Err(error) => tracing::info!(%error, "an agent has gone before it said anything"),
    }
}
