//! The network process as the application sees it.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use hp_domain::RouteId;
use hp_domain::route::{CheckReport, DatagramCheck};
use hp_ipc::server::HELLO;
use hp_ipc::worker::{
    HEALTH, Hello, LISTENER_ATTACH_HOLDER, LISTENER_CLOSE, LISTENER_OPEN, LISTENER_SHUT,
    LONGEST_FRAME, Listeners, MAJOR, NOT_READY, PORT_UNAVAILABLE, ROUTE_CHECK, ROUTE_FAILED,
    ROUTE_START, SHUTDOWN, STATE_DUMP, STATS_TICK, UNAUTHORIZED, WorkerInit,
};
use hp_ipc::{IpcError, RpcClient, RpcError, RpcRequest};
use hp_net::System;
use hp_net::check::Services;
use hp_net::worker::{self, WorkerExit};
use hp_platform::pipe::{ClientEnd, PipeClient, pipe_name};
use hp_platform::process::{SpawnSpec, spawn};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use uuid::Uuid;

use hp_net::world::{Kind, Outside, SITE, ask, hop, proxy, talk};

const SOON: Duration = Duration::from_secs(5);
const KEY: &str = "the key of this start";

fn start(hops: Vec<hp_domain::route::Hop>) -> (String, JoinHandle<WorkerExit>) {
    start_among(Services::default(), hops)
}

fn start_among(
    services: Services,
    hops: Vec<hp_domain::route::Hop>,
) -> (String, JoinHandle<WorkerExit>) {
    let worker_id = Uuid::new_v4();
    let pipe = pipe_name("0123456789abcdef", &format!("w-{}", worker_id.simple()));
    let init = WorkerInit {
        major: MAJOR,
        worker_id,
        route_id: RouteId::DIRECT,
        pipe_name: pipe.clone(),
        session_key: KEY.to_owned(),
        logs: "logs".into(),
        way: hp_domain::route::FullWay::Proxies(hops),
        program: None,
        folder: "tor".into(),
        is_filtered: false,
    };
    // As it goes through the standard input of a real process.
    let bytes = init.expose_for_bootstrap().unwrap();
    let init = worker::read_init(bytes.expose().as_slice()).unwrap();
    let patience = Duration::from_secs(30);
    let running = worker::run_with(init, Arc::new(|_| Arc::new(System)), services, patience);
    (pipe, tokio::spawn(running))
}

/// A program that lives for a minute.
fn minute() -> SpawnSpec {
    let (program, args): (_, &[&str]) = if cfg!(windows) {
        let system = std::env::var("SystemRoot").unwrap();
        let ping = format!(r"{system}\System32\ping.exe");
        (ping, &["-n", "60", "127.0.0.1"])
    } else {
        ("/bin/sleep".to_owned(), &["60"])
    };
    SpawnSpec {
        program: program.into(),
        args: args.iter().map(Into::into).collect(),
        env: std::env::vars_os().collect(),
    }
}

struct App {
    client: RpcClient<ClientEnd>,
    told: UnboundedReceiver<RpcRequest>,
}

impl App {
    async fn knock(pipe: &str) -> Self {
        let io = loop {
            if let Ok(io) = PipeClient::connect(pipe, SOON).await {
                break io;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        let (client, told) = RpcClient::with_notices(io, LONGEST_FRAME);
        Self { client, told }
    }

    async fn enter(pipe: &str) -> Self {
        let app = Self::knock(pipe).await;
        let hello = serde_json::to_value(Hello::current(KEY)).unwrap();
        app.call(HELLO, hello).await.unwrap();
        app.call(ROUTE_START, json!({})).await.unwrap();
        app
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        match self
            .client
            .call(method, params, Duration::from_secs(10))
            .await
        {
            Ok(answer) => Ok(answer),
            Err(IpcError::Rpc(error)) => Err(error),
            Err(error) => Err(RpcError::new(0, error.to_string())),
        }
    }

    async fn open(&self, id: Uuid, port: u16, avoid: &[u16]) -> Result<u16, RpcError> {
        let params = json!({ "listener_id": id, "port": port, "avoid_ports": avoid, "datagrams": true, "ipv6": true,
                "is_shut": false });
        let opened = self.call(LISTENER_OPEN, params).await?;
        Ok(opened["port"].as_u64().unwrap().try_into().unwrap())
    }

    async fn dump(&self) -> Listeners {
        serde_json::from_value(self.call(STATE_DUMP, json!({})).await.unwrap()).unwrap()
    }
}

#[tokio::test]
async fn only_the_one_who_started_it_is_served() {
    let (pipe, _running) = start(Vec::new());
    let stranger = App::knock(&pipe).await;
    let refused = stranger.call(HEALTH, json!({})).await.unwrap_err();
    assert_eq!(refused.code, RpcError::HANDSHAKE_REQUIRED);
    let hello = serde_json::to_value(Hello::current("a guess")).unwrap();
    let refused = stranger.call(HELLO, hello).await.unwrap_err();
    assert_eq!(refused.code, UNAUTHORIZED);
    let refused = stranger.call(STATE_DUMP, json!({})).await.unwrap_err();
    assert_eq!(refused.code, RpcError::HANDSHAKE_REQUIRED);
    App::enter(&pipe)
        .await
        .call(HEALTH, json!({}))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_route_starts_when_its_proxies_are_known() {
    let outside = Outside::with_a_site().await;
    let server = proxy(&outside, Kind::Http, "", "").await;
    let mut unknown = hop(Kind::Socks5, server, "", "");
    unknown.proxy.protocol = hp_domain::route::Protocol::Unknown;
    let (pipe, _running) = start(vec![unknown]);
    let app = App::knock(&pipe).await;
    let hello = serde_json::to_value(Hello::current(KEY)).unwrap();
    app.call(HELLO, hello).await.unwrap();
    let early = app.open(Uuid::new_v4(), 0, &[]).await.unwrap_err();
    assert_eq!(early.code, NOT_READY);
    let started = app.call(ROUTE_START, json!({})).await.unwrap();
    let kind = json!({ "hop": 0, "kind": { "protocol": "http" } });
    assert_eq!(started, json!({ "found": [kind] }));
    app.open(Uuid::new_v4(), 0, &[]).await.unwrap();
    assert_eq!(
        app.call(ROUTE_START, json!({})).await.unwrap(),
        json!({ "found": [] })
    );
}

#[tokio::test]
async fn a_route_that_cannot_start_tells_which_proxy_is_to_blame() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut unknown = hop(Kind::Socks5, closed, "", "");
    unknown.proxy.protocol = hp_domain::route::Protocol::Unknown;
    let (pipe, _running) = start(vec![unknown]);
    let app = App::knock(&pipe).await;
    let hello = serde_json::to_value(Hello::current(KEY)).unwrap();
    app.call(HELLO, hello).await.unwrap();
    let failed = app.call(ROUTE_START, json!({})).await.unwrap_err();
    assert_eq!(failed.code, ROUTE_FAILED);
    assert_eq!(
        failed.data.unwrap(),
        json!({ "hop": 0, "problem": "server_refused" })
    );
}

#[tokio::test]
async fn an_entrance_opens_counts_and_closes() {
    let outside = Outside::with_a_site().await;
    let server = proxy(&outside, Kind::Socks5, "alice", "s3cret").await;
    let (pipe, running) = start(vec![hop(Kind::Socks5, server, "alice", "s3cret")]);
    let mut app = App::enter(&pipe).await;
    let id = Uuid::new_v4();
    let port = app.open(id, 0, &[]).await.unwrap();

    let name = u8::try_from(SITE.len()).unwrap();
    let request = [&[5, 1, 0, 3, name], SITE.as_bytes(), &[0, 80]].concat();
    let (mut stream, _) = ask(port, &request).await.unwrap();
    // A connection without a byte is no news.
    let silence = timeout(Duration::from_millis(1500), app.told.recv()).await;
    assert!(silence.is_err(), "{silence:?}");
    talk(&mut stream, b"hello").await;
    let news = timeout(SOON, app.told.recv()).await.unwrap().unwrap();
    assert_eq!(news.method, STATS_TICK);
    let state = app.dump().await.listeners.remove(0);
    assert_eq!(
        (state.listener_id, state.port, state.holder),
        (id, port, None)
    );
    assert_eq!((state.up_bytes, state.down_bytes), (5, 5));

    let shut = |id: Uuid| json!({ "listener_id": id, "is_shut": true });
    app.call(LISTENER_SHUT, shut(id)).await.unwrap();
    let mut rest = Vec::new();
    let ended = tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut rest);
    assert!(timeout(SOON, ended).await.is_ok() && rest.is_empty());
    assert_eq!(app.dump().await.listeners.remove(0).port, port);
    assert!(app.call(LISTENER_SHUT, shut(Uuid::new_v4())).await.is_err());

    // Exactly this port again: it is taken as long as the first entrance is open.
    let other = App::enter(&pipe).await;
    let opening = tokio::spawn(async move { other.open(Uuid::new_v4(), port, &[]).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    app.call(LISTENER_CLOSE, json!({ "listener_id": id }))
        .await
        .unwrap();
    assert_eq!(opening.await.unwrap().unwrap(), port);

    app.call(SHUTDOWN, json!({})).await.unwrap();
    assert_eq!(
        timeout(SOON, running).await.unwrap().unwrap(),
        WorkerExit::Done
    );
}

/// A glance is enough to see that a program beside us sends datagrams past its server by now.
#[tokio::test]
async fn a_glance_follows_the_datagrams_of_a_program_beside_us() {
    let (server, ours) = (
        Ipv4Addr::new(198, 51, 100, 1),
        Ipv4Addr::new(203, 0, 113, 7),
    );
    let outside = Outside::default();
    outside.exits_at(server).await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    let (pipe, _running) = start_among(Outside::services(), vec![hop(Kind::Socks5, socks, "", "")]);
    let app = App::enter(&pipe).await;
    let id = Uuid::new_v4();
    app.open(id, 0, &[]).await.unwrap();
    let looks = async |depth: &str| {
        let wanted = json!({ "depth": depth, "now_ms": 1, "listener_id": id });
        let report = app.call(ROUTE_CHECK, wanted).await.unwrap();
        let report: CheckReport = serde_json::from_value(report).unwrap();
        assert_eq!(report.ip(), Some(server.into()));
        (report.datagrams, app.dump().await.listeners[0].datagrams)
    };
    assert_eq!(looks("glance").await, (DatagramCheck::Yes, true));
    outside.stun("stun.test", ours).await;
    let elsewhere = DatagramCheck::OtherAddress { ip: ours.into() };
    assert_eq!(looks("glance").await, (elsewhere, false));
    // Whoever they show this computer to is not asked again and again.
    outside.asked();
    assert_eq!(looks("glance").await, (DatagramCheck::No, false));
    let asked = outside.asked();
    assert!(!asked.iter().any(|name| name == "stun.test"), "{asked:?}");
    // What is written down of the proxy has to be true all the same.
    assert_eq!(looks("launch").await, (elsewhere, false));
}

/// They end for good, so a hiccup of the way must not be enough.
#[tokio::test]
async fn one_silence_does_not_end_the_datagrams() {
    let outside = Outside::default();
    let server = Ipv4Addr::new(198, 51, 100, 1);
    outside.exits_at(server).await;
    let socks = proxy(&outside, Kind::Socks5, "", "").await;
    let (pipe, _running) = start_among(Outside::services(), vec![hop(Kind::Socks5, socks, "", "")]);
    let app = App::enter(&pipe).await;
    let id = Uuid::new_v4();
    app.open(id, 0, &[]).await.unwrap();
    let nobody = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    for comes_back in [true, false] {
        outside.names("stun.test", nobody.local_addr().unwrap());
        let wanted = json!({ "depth": "glance", "now_ms": 1, "listener_id": id });
        let back = async {
            // By then nobody waits for the first answer any more.
            tokio::time::sleep(Duration::from_millis(3500)).await;
            if comes_back {
                outside.stun("stun.test", server).await;
            }
        };
        let (report, ()) = tokio::join!(app.call(ROUTE_CHECK, wanted), back);
        report.unwrap();
        assert_eq!(app.dump().await.listeners[0].datagrams, comes_back);
    }
}

#[tokio::test]
async fn a_port_of_somebody_else_is_told_apart() {
    let (pipe, _running) = start(Vec::new());
    let app = App::enter(&pipe).await;
    let thief = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = thief.local_addr().unwrap().port();
    let refused = app.open(Uuid::new_v4(), port, &[]).await.unwrap_err();
    assert_eq!(refused.code, PORT_UNAVAILABLE);
    // Every port there is, but for the one just let go.
    drop(thief);
    let all: Vec<u16> = (1..=u16::MAX).collect();
    let refused = app.open(Uuid::new_v4(), 0, &all).await.unwrap_err();
    assert_eq!(refused.code, PORT_UNAVAILABLE);
}

/// Without the application an entrance lives exactly as long as its browser, and the process
/// as long as its entrances.
#[tokio::test]
async fn without_the_application_it_ends_when_nobody_needs_it() {
    let (pipe, running) = start(Vec::new());
    let app = App::enter(&pipe).await;
    let (held, forgotten) = (Uuid::new_v4(), Uuid::new_v4());
    let held_port = app.open(held, 0, &[]).await.unwrap();
    let forgotten_port = app.open(forgotten, 0, &[held_port]).await.unwrap();
    let browser = spawn(minute(), false).await.unwrap();
    let identity = browser.process.identity();
    let params = json!({ "listener_id": held, "pid": identity.pid, "created": identity.created });
    app.call(LISTENER_ATTACH_HOLDER, params).await.unwrap();
    drop(app);

    let is_open = |port: u16| hp_platform::net::listen_on_loopback(port).is_err();
    // The clock jumps ahead whenever there is nothing to do.
    tokio::time::pause();
    tokio::time::sleep(Duration::from_secs(40)).await;
    assert!(is_open(held_port), "the browser has lost its network");
    assert!(!is_open(forgotten_port), "nobody came for it");
    assert!(!running.is_finished());

    tokio::time::resume();
    browser.process.terminate().unwrap();
    let closed = async {
        while is_open(held_port) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(SOON, closed).await.unwrap();
    tokio::time::pause();
    let ended = timeout(Duration::from_secs(60), running).await;
    assert_eq!(ended.unwrap().unwrap(), WorkerExit::Done);
}
