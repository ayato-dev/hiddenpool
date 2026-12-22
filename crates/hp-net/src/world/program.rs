//! A program that looks like Xray from our side. It speaks nothing of Xray: whatever comes in
//! goes on to the server of its settings, which has to be a `SOCKS5` proxy.

#![allow(clippy::exit, clippy::print_stdout, reason = "a program for tests")]

use std::io::Read as _;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream, ToSocketAddrs};

/// The secret that makes the program refuse its settings.
pub const REFUSED: &str = "refused";
/// The secret of a program that ends by itself soon.
pub const BRIEF: &str = "brief";
const SOON: Duration = Duration::from_millis(700);

/// Reads the settings from the standard input and works until it is ended.
pub fn pretend_xray() {
    let mut settings = Vec::new();
    std::io::stdin().read_to_end(&mut settings).unwrap();
    let settings: Value = serde_json::from_slice(&settings).unwrap();
    let door = &settings["inbounds"][0];
    let account = &door["settings"]["accounts"][0];
    let word = |value: &Value| value.as_str().unwrap().to_owned();
    let (login, password) = (word(&account["user"]), word(&account["pass"]));
    let out = &settings["outbounds"][0]["settings"];
    let server = out["vnext"].get(0).or(out["servers"].get(0)).unwrap();
    if server["password"] == REFUSED {
        std::process::exit(23);
    }
    let is_brief = server["password"] == BRIEF;
    let address = (
        word(&server["address"]),
        u16::try_from(server["port"].as_u64().unwrap()).unwrap(),
    );
    let port = u16::try_from(door["port"].as_u64().unwrap()).unwrap();
    let serve = async move {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        while let Ok((stream, _)) = listener.accept().await {
            let (login, password, address) = (login.clone(), password.clone(), address.clone());
            tokio::spawn(
                async move { go_on(let_in(stream, &login, &password).await?, address).await },
            );
        }
    };
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        if is_brief {
            let _ = tokio::time::timeout(SOON, serve).await;
        } else {
            serve.await;
        }
    });
}

/// Tor from our side: it lets in anybody at the port of its settings. Its bridges are `SOCKS5`
/// proxies, and every new login gets the next of them, as if it had circuits of its own.
pub fn pretend_tor() {
    let mut settings = String::new();
    std::io::stdin().read_to_string(&mut settings).unwrap();
    let after = |start: &'static str| {
        let lines = settings
            .lines()
            .filter_map(move |line| line.strip_prefix(start));
        lines.map(|rest| rest.split(' ').next().unwrap().to_owned())
    };
    let port = after("SocksPort 127.0.0.1:").next().unwrap();
    let port: u16 = port.parse().unwrap();
    let exits: Vec<String> = after("Bridge ").collect();
    let serve = async move {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        tokio::time::sleep(SOON / 2).await;
        println!("Dec 22 15:26:07.000 [notice] Bootstrapped 100% (done): Done");
        let logins = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        while let Ok((stream, _)) = listener.accept().await {
            let (exits, logins) = (exits.clone(), Arc::clone(&logins));
            tokio::spawn(async move {
                let (mut stream, login) = hear(stream).await?;
                stream.write_all(&[1, 0]).await.ok()?;
                // Whoever only looks whether somebody is here gets no circuits.
                if stream.peek(&mut [0]).await.ok()? == 0 {
                    return None;
                }
                let place = {
                    let mut logins = logins.lock().unwrap();
                    let known = logins.iter().position(|known| *known == login);
                    known.unwrap_or_else(|| {
                        logins.push(login);
                        logins.len() - 1
                    })
                };
                go_on(stream, exits.get(place % exits.len())?).await
            });
        }
    };
    tokio::runtime::Runtime::new().unwrap().block_on(serve);
}

async fn go_on(mut stream: TcpStream, server: impl ToSocketAddrs) -> Option<(u64, u64)> {
    let mut server = TcpStream::connect(server).await.ok()?;
    server.write_all(&[5, 1, 0]).await.ok()?;
    let mut hello = [0; 2];
    server.read_exact(&mut hello).await.ok()?;
    copy_bidirectional(&mut stream, &mut server).await.ok()
}

/// `None`: a stranger.
async fn let_in(stream: TcpStream, login: &str, password: &str) -> Option<TcpStream> {
    let (mut stream, told) = hear(stream).await?;
    let is_known = told == [login, password].concat().as_bytes();
    stream.write_all(&[1, u8::from(!is_known)]).await.ok()?;
    is_known.then_some(stream)
}

/// The login and the password, one after the other.
async fn hear(mut stream: TcpStream) -> Option<(TcpStream, Vec<u8>)> {
    let count = [stream.read_u8().await.ok()?, stream.read_u8().await.ok()?][1];
    stream.read_exact(&mut vec![0; count.into()]).await.ok()?;
    stream.write_all(&[5, 2]).await.ok()?;
    stream.read_u8().await.ok()?;
    let mut told = Vec::new();
    for _ in 0..2 {
        let mut field = vec![0; stream.read_u8().await.ok()?.into()];
        stream.read_exact(&mut field).await.ok()?;
        told.extend(field);
    }
    Some((stream, told))
}
