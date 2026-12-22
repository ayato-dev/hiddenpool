//! `SOCKS4a`: names always go to the proxy, they are never looked up here.

use std::net::IpAddr;

use hp_domain::host::Host;
use hp_domain::route::NetProblem;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{Stream, Target};

/// An address that cannot exist: "the name follows".
const NAME_FOLLOWS: [u8; 4] = [0, 0, 0, 1];

pub async fn connect(stream: &mut Stream, login: &str, next: &Target) -> Result<(), NetProblem> {
    let (address, name) = match &next.host {
        Host::Ip(IpAddr::V4(address)) => (address.octets(), None),
        Host::Ip(IpAddr::V6(_)) => return Err(NetProblem::NoNetwork),
        Host::Name(name) => (NAME_FOLLOWS, Some(name)),
    };
    let mut request = vec![4, 1];
    request.extend(next.port.to_be_bytes());
    request.extend(address);
    request.extend(login.as_bytes());
    request.push(0);
    if let Some(name) = name {
        request.extend(name.as_bytes());
        request.push(0);
    }
    stream
        .write_all(&request)
        .await
        .map_err(|_| NetProblem::HungUp)?;
    stream.flush().await.map_err(|_| NetProblem::HungUp)?;

    match stream.read_u8().await {
        Ok(0) => {}
        Ok(b'H') => return Err(NetProblem::SpeaksHttp),
        Ok(5) => return Err(NetProblem::SpeaksSocks5),
        Ok(_) => return Err(NetProblem::Nonsense),
        Err(_) => return Err(NetProblem::HungUp),
    }
    let mut rest = [0; 7];
    stream
        .read_exact(&mut rest)
        .await
        .map_err(|_| NetProblem::HungUp)?;
    match rest[0] {
        90 => Ok(()),
        91 => Err(NetProblem::Unreachable),
        92 | 93 => Err(NetProblem::Rejected),
        _ => Err(NetProblem::Nonsense),
    }
}
