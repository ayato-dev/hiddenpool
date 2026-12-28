//! The first words between a browser and its entrance (RFC 1928).

use std::io;

use hp_domain::route::NetProblem;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::Target;
use crate::address::{self, BadAddress};

const VERSION: u8 = 5;
const NO_LOGIN: u8 = 0;
const NOTHING_FITS: u8 = 0xff;

pub enum Request {
    Connect(Target),
    /// The browser will send its datagrams from `port`; 0 means it does not know yet.
    Associate {
        port: u16,
    },
    Refuse(Reply),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Done = 0,
    Failed = 1,
    Forbidden = 2,
    NoNetwork = 3,
    NotFound = 4,
    Refused = 5,
    Silent = 6,
    NotSupported = 7,
    UnknownAddress = 8,
}

impl From<NetProblem> for Reply {
    fn from(problem: NetProblem) -> Self {
        match problem {
            NetProblem::Forbidden => Self::Forbidden,
            NetProblem::NoNetwork => Self::NoNetwork,
            NetProblem::SiteNotFound => Self::NotFound,
            NetProblem::SiteRefused => Self::Refused,
            NetProblem::SiteSilent | NetProblem::ServerSilent | NetProblem::Nowhere => Self::Silent,
            NetProblem::ServerNotFound
            | NetProblem::ServerRefused
            | NetProblem::Rejected
            | NetProblem::Certificate
            | NetProblem::Tls
            | NetProblem::SpeaksHttp
            | NetProblem::SpeaksSocks5
            | NetProblem::Nonsense
            | NetProblem::UnknownKind
            | NetProblem::HungUp
            | NetProblem::ProgramMissing
            | NetProblem::ProgramBlocked
            | NetProblem::ProgramFailed
            | NetProblem::Open
            | NetProblem::TorSilent
            | NetProblem::TransportMissing
            | NetProblem::Moved
            | NetProblem::Unreachable => Self::Failed,
        }
    }
}

/// What the browser asks for. `None` when it is not a browser that speaks `SOCKS5`.
pub async fn read(stream: &mut TcpStream) -> Option<Request> {
    if stream.read_u8().await.ok()? != VERSION {
        return None;
    }
    let mut methods = vec![0; stream.read_u8().await.ok()?.into()];
    stream.read_exact(&mut methods).await.ok()?;
    if !methods.contains(&NO_LOGIN) {
        stream.write_all(&[VERSION, NOTHING_FITS]).await.ok()?;
        return None;
    }
    stream.write_all(&[VERSION, NO_LOGIN]).await.ok()?;

    let mut head = [0; 3];
    stream.read_exact(&mut head).await.ok()?;
    let [VERSION, command, _] = head else {
        return None;
    };
    let target = match address::read(stream).await {
        Ok(target) => target,
        Err(BadAddress::Kind) => return Some(Request::Refuse(Reply::UnknownAddress)),
        Err(BadAddress::Host) => return Some(Request::Refuse(Reply::Failed)),
        Err(BadAddress::Io(_)) => return None,
    };
    Some(match command {
        1 if target.port == 0 => Request::Refuse(Reply::Failed),
        1 => Request::Connect(target),
        3 => Request::Associate { port: target.port },
        _ => Request::Refuse(Reply::NotSupported),
    })
}

/// Answers without telling the address the connection leaves from.
pub async fn answer(stream: &mut TcpStream, reply: Reply) -> io::Result<()> {
    let mut bytes = vec![VERSION, reply as u8, 0];
    bytes.extend(address::NOWHERE);
    stream.write_all(&bytes).await
}
