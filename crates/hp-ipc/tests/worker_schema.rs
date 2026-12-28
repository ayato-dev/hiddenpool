//! The messages between the application and its network processes. A process may be older than
//! the application that finds it, so none of this may change by accident.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use hp_domain::route::{FullWay, Hop, HopProblem, NetProblem, Protocol, Proxy};
use hp_domain::{RouteId, Secret};
use hp_ipc::worker::{
    AttachHolder, Hello, Holder, ListenerClose, ListenerOpen, ListenerOpened, ListenerShut,
    ListenerState, Listeners, MAJOR, RouteStart, WorkerInit,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

const ID: Uuid = Uuid::from_u128(7);

fn same<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: &T, json: &Value) {
    assert_eq!(serde_json::to_value(value).unwrap(), *json);
    assert_eq!(serde_json::from_value::<T>(json.clone()).unwrap(), *value);
}

#[test]
fn messages_keep_their_form() {
    let id = "00000000-0000-0000-0000-000000000007";
    same(
        &Hello::current("k"),
        &json!({ "proto": "hp.worker", "major": 5, "minor": 0, "session_key": "k" }),
    );
    same(
        &RouteStart {
            avoid_ports: vec![5],
        },
        &json!({ "avoid_ports": [5] }),
    );
    same(
        &ListenerOpen {
            listener_id: ID,
            port: 0,
            avoid_ports: vec![5],
            datagrams: true,
            ipv6: true,
            is_shut: false,
            approved: Some([198, 51, 100, 1].into()),
        },
        &json!({ "listener_id": id, "port": 0, "avoid_ports": [5], "datagrams": true, "ipv6": true,
            "is_shut": false, "approved": "198.51.100.1" }),
    );
    same(
        &ListenerShut {
            listener_id: ID,
            is_shut: true,
            approved: None,
        },
        &json!({ "listener_id": id, "is_shut": true }),
    );
    same(
        &ListenerShut {
            listener_id: ID,
            is_shut: false,
            approved: Some([198, 51, 100, 1].into()),
        },
        &json!({ "listener_id": id, "is_shut": false, "approved": "198.51.100.1" }),
    );
    same(&ListenerOpened { port: 5 }, &json!({ "port": 5 }));
    same(
        &ListenerClose { listener_id: ID },
        &json!({ "listener_id": id }),
    );
    let holder = Holder { pid: 1, created: 2 };
    same(
        &AttachHolder {
            listener_id: ID,
            holder,
        },
        &json!({ "listener_id": id, "pid": 1, "created": 2 }),
    );
    let state = ListenerState {
        listener_id: ID,
        port: 5,
        holder: Some(holder),
        up_bytes: 1,
        down_bytes: 2,
        active_conns: 3,
        udp_assocs: 4,
        rejected: 5,
        is_shut: true,
        datagrams: true,
        trouble: Some(HopProblem {
            hop: 1,
            problem: NetProblem::Rejected,
        }),
    };
    same(
        &Listeners {
            listeners: vec![state],
        },
        &json!({ "listeners": [{
            "listener_id": id, "port": 5, "holder": { "pid": 1, "created": 2 },
            "up_bytes": 1, "down_bytes": 2, "active_conns": 3, "udp_assocs": 4, "rejected": 5,
            "is_shut": true, "datagrams": true,
            "trouble": { "hop": 1, "problem": "rejected" }
        }] }),
    );
}

#[test]
fn the_password_goes_only_into_the_start() {
    let proxy = Proxy {
        protocol: Protocol::Socks5,
        host: "proxy.example.com".parse().unwrap(),
        port: 1080.try_into().unwrap(),
        login: "alice".to_owned(),
    };
    let init = WorkerInit {
        major: MAJOR,
        worker_id: ID,
        route_id: RouteId::DIRECT,
        pipe_name: "p".to_owned(),
        session_key: "k".to_owned(),
        logs: "l".into(),
        way: FullWay::Proxies(vec![Hop {
            proxy,
            password: Secret::new("s3cret".to_owned()),
        }]),
        program: None,
        folder: "tor".into(),
    };
    assert!(!format!("{init:?}").contains("s3cret"));
    let bytes = init.expose_for_bootstrap().unwrap();
    let json: Value = serde_json::from_slice(bytes.expose()).unwrap();
    assert_eq!(
        json["way"]["proxies"],
        json!([[
            { "protocol": "socks5", "host": "proxy.example.com", "port": 1080, "login": "alice" },
            "s3cret"
        ]])
    );
    let read: WorkerInit = serde_json::from_value(json).unwrap();
    let (read, sent) = (&read.way.proxies()[0], &init.way.proxies()[0]);
    assert_eq!(read.proxy, sent.proxy);
    assert_eq!(read.password.expose(), "s3cret");
}
