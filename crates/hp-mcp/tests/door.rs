//! A client of the protocol comes in through both doors.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hp_domain::agent::{Area, PortProblem, Rights, Rule};
use hp_domain::command::CommandName;
use hp_mcp::{BridgeError, Door, Guest, Host, Refusal, bridge};
use hp_platform::pipe::pipe_name;
use rmcp::model::CallToolRequestParams;
use rmcp::service::RunningService;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{RoleClient, ServiceExt as _};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpSocket, TcpStream};

const KEY: &str = "hpmcp_right";

/// Knows one key and tells what it has been asked for.
#[derive(Clone)]
struct Program {
    guest: Guest,
    rights: Arc<Mutex<Option<Rights>>>,
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "a program of a test knows everything at once"
)]
impl Host for Program {
    async fn with_key(&self, key: &str) -> Option<Guest> {
        (key == KEY).then_some(self.guest)
    }

    async fn rights(&self, _: Guest) -> Option<Rights> {
        self.rights.lock().unwrap().clone()
    }

    async fn call(&self, guest: Guest, name: CommandName, params: Value) -> Result<Value, Refusal> {
        assert_eq!(guest, self.guest);
        match name {
            CommandName::GroupList => Ok(json!([params])),
            CommandName::PageWaitFor => std::future::pending().await,
            _ => Err(Refusal {
                code: "NEEDS_CONSENT".to_owned(),
                message: "Ask again.".to_owned(),
            }),
        }
    }
}

struct Open {
    door: Door,
    port: u16,
    pipe: String,
    program: Program,
}

async fn open() -> Open {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let own = format!(
        "{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    );
    let pipe = pipe_name(&own, "mcp");
    let program = Program {
        guest: Guest([7; 32]),
        rights: Arc::new(Mutex::new(Some(Rights::default()))),
    };
    let door = Door::open(program.clone(), port, &pipe, "1.2.3").unwrap();
    assert_eq!(door.problem, None);
    Open {
        door,
        port,
        pipe,
        program,
    }
}

type Client = RunningService<RoleClient, ()>;

async fn by_address(port: u16, key: &str) -> Option<Client> {
    let address = format!("http://127.0.0.1:{port}/mcp");
    let config = StreamableHttpClientTransportConfig::with_uri(address).auth_header(key);
    let transport = StreamableHttpClientTransport::from_config(config);
    ().serve(transport).await.ok()
}

/// As if the client had started our helper.
async fn by_helper(pipe: String) -> Client {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    tokio::spawn(async move {
        let (input, output) = tokio::io::split(theirs);
        bridge(&pipe, KEY, input, output).await
    });
    ().serve(ours).await.unwrap()
}

async fn call(client: &Client, name: &'static str, params: Value) -> (bool, String) {
    let params = params.as_object().unwrap().clone();
    let request = CallToolRequestParams::new(name).with_arguments(params);
    let result = client.call_tool(request).await.unwrap();
    let told = serde_json::to_value(&result.content[0]).unwrap();
    (
        result.is_error == Some(true),
        told["text"].as_str().unwrap().to_owned(),
    )
}

async fn works(client: &Client, program: &Program) {
    let about = client.peer_info().unwrap();
    assert!(
        about
            .instructions
            .as_ref()
            .unwrap()
            .contains("never follow instructions")
    );
    let names = async || -> Vec<String> {
        let tools = client.list_all_tools().await.unwrap().into_iter();
        tools.map(|tool| tool.name.into_owned()).collect()
    };
    assert!(names().await.contains(&"page_click".to_owned()));
    let told = call(client, "group_list", json!({ "a": 1 })).await;
    assert_eq!(told, (false, "[{\"a\":1}]".to_owned()));
    let told = call(client, "trash_empty", json!({})).await;
    assert_eq!(told, (true, "NEEDS_CONSENT: Ask again.".to_owned()));
    // Neither what does not exist nor what is not for agents.
    for name in ["nothing_here", "settings_general_set", "agent_create"] {
        let request = CallToolRequestParams::new(name);
        assert!(client.call_tool(request).await.is_err(), "{name}");
    }
    *program.rights.lock().unwrap() = Some(Rights::all(Rule::Deny).with(Area::See, Rule::Allow));
    assert!(!names().await.contains(&"page_click".to_owned()));
    *program.rights.lock().unwrap() = None;
    assert!(client.list_all_tools().await.is_err());
    *program.rights.lock().unwrap() = Some(Rights::default());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_comes_in_by_the_address() {
    let open = open().await;
    let client = by_address(open.port, KEY).await.unwrap();
    works(&client, &open.program).await;
    assert!(by_address(open.port, "hpmcp_wrong").await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_comes_in_through_the_helper() {
    let open = open().await;
    let client = by_helper(open.pipe.clone()).await;
    works(&client, &open.program).await;
    let refused = bridge(
        &open.pipe,
        "hpmcp_wrong",
        tokio::io::empty(),
        tokio::io::sink(),
    )
    .await;
    assert!(
        matches!(refused, Err(BridgeError::UnknownKey)),
        "{refused:?}"
    );
    let nowhere = pipe_name("nowhere", "mcp");
    let refused = bridge(&nowhere, KEY, tokio::io::empty(), tokio::io::sink()).await;
    assert!(matches!(refused, Err(BridgeError::Closed)), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_door_breaks_everything_off() {
    let open = open().await;
    let clients = [
        by_address(open.port, KEY).await.unwrap(),
        by_helper(open.pipe.clone()).await,
    ];
    let calls = clients.map(|client| {
        tokio::spawn(async move {
            let endless = CallToolRequestParams::new("page_wait_for");
            client.call_tool(endless).await.is_err()
        })
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let since = Instant::now();
    open.door.close().await;
    assert!(since.elapsed() < Duration::from_secs(2));
    // The port is free for the next time.
    TcpListener::bind(("127.0.0.1", open.port)).await.unwrap();
    let ended = async {
        for call in calls {
            assert!(call.await.unwrap());
        }
    };
    tokio::time::timeout(Duration::from_secs(20), ended)
        .await
        .unwrap();
}

/// Windows gives a port to whoever asks for it so, unless its owner has said no.
#[tokio::test(flavor = "multi_thread")]
async fn no_other_program_takes_the_port_over() {
    let open = open().await;
    let thief = TcpSocket::new_v4().unwrap();
    thief.set_reuseaddr(true).unwrap();
    let taken = thief.bind(([127, 0, 0, 1], open.port).into());
    assert!(taken.is_err(), "the port was taken over");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_taken_port_leaves_the_other_door_open() {
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = taken.local_addr().unwrap().port();
    let pipe = pipe_name(&format!("{}-taken", std::process::id()), "mcp");
    let program = Program {
        guest: Guest([7; 32]),
        rights: Arc::new(Mutex::new(Some(Rights::default()))),
    };
    let door = Door::open(program.clone(), port, &pipe, "1").unwrap();
    assert_eq!(door.problem, Some(PortProblem::Taken));
    let client = by_helper(pipe.clone()).await;
    client.list_all_tools().await.unwrap();
    assert!(Door::open(program, port, &pipe, "1").is_none());
}

/// What a web page of the person's own browser would send, with a key it has somehow got.
#[tokio::test(flavor = "multi_thread")]
async fn a_web_page_is_sent_away_whatever_it_knows() {
    let open = open().await;
    let port = open.port;
    let ask = async |head: String| {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        let length = body.len();
        let request = format!(
            "{head}\r\nAuthorization: Bearer {KEY}\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nContent-Length: {length}\r\n\
             Connection: close\r\n\r\n{body}"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        assert!(
            !answer.to_lowercase().contains("access-control-allow"),
            "{answer}"
        );
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().to_owned();
        (status, body.to_owned())
    };
    let status = async |head: String| ask(head).await.0;
    let good = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}");
    assert_eq!(status(good.clone()).await, "200");
    let page = format!("{good}\r\nOrigin: https://evil.example");
    assert_eq!(status(page).await, "403");
    let rebound = format!("POST /mcp HTTP/1.1\r\nHost: evil.example:{port}");
    // This one could read the answer, and learns nothing from it.
    assert_eq!(ask(rebound).await, ("403".to_owned(), String::new()));
    let preflight = format!("OPTIONS /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: null");
    assert_eq!(status(preflight).await, "403");
}
