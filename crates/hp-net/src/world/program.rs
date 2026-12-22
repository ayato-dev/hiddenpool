//! A program that looks like Xray from our side. It speaks nothing of Xray: whatever comes in
//! goes on to the server of its settings, which has to be a `SOCKS5` proxy.

#![allow(clippy::exit, reason = "a program for tests")]

use std::io::Read as _;
use std::net::Ipv4Addr;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};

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
            tokio::spawn(async move {
                let mut stream = let_in(stream, &login, &password).await?;
                let mut server = TcpStream::connect(address).await.ok()?;
                server.write_all(&[5, 1, 0]).await.ok()?;
                let mut hello = [0; 2];
                server.read_exact(&mut hello).await.ok()?;
                copy_bidirectional(&mut stream, &mut server).await.ok()
            });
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

/// `None`: a stranger.
async fn let_in(mut stream: TcpStream, login: &str, password: &str) -> Option<TcpStream> {
    let count = [stream.read_u8().await.ok()?, stream.read_u8().await.ok()?][1];
    stream.read_exact(&mut vec![0; count.into()]).await.ok()?;
    stream.write_all(&[5, 2]).await.ok()?;
    stream.read_u8().await.ok()?;
    let mut told = Vec::new();
    for _ in 0..2 {
        let mut field = vec![0; stream.read_u8().await.ok()?.into()];
        stream.read_exact(&mut field).await.ok()?;
        told.push(field);
    }
    let is_known = told == [login.as_bytes(), password.as_bytes()];
    stream.write_all(&[1, u8::from(!is_known)]).await.ok()?;
    is_known.then_some(stream)
}
