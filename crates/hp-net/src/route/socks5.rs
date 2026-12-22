//! `SOCKS5` (RFC 1928) with a login and a password (RFC 1929).

use hp_domain::host::Host;
use hp_domain::route::NetProblem;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zeroize::Zeroizing;

use crate::address::{self, BadAddress};
use crate::{Stream, Target};

const VERSION: u8 = 5;
const NO_LOGIN: u8 = 0;
const LOGIN: u8 = 2;
const NOTHING_FITS: u8 = 0xff;

#[derive(Clone, Copy)]
enum Command {
    Connect = 1,
    Associate = 3,
}

pub async fn connect(
    stream: &mut Stream,
    login: (&str, &str),
    next: &Target,
) -> Result<(), NetProblem> {
    ask(stream, login, Command::Connect, next).await.map(|_| ())
}

/// Asks for a place to send datagrams to. It lives as long as `stream` does.
pub async fn associate(stream: &mut Stream, login: (&str, &str)) -> Result<Target, NetProblem> {
    let anyone = Target {
        host: Host::Ip([0, 0, 0, 0].into()),
        port: 0,
    };
    ask(stream, login, Command::Associate, &anyone).await
}

async fn ask(
    stream: &mut Stream,
    login: (&str, &str),
    command: Command,
    target: &Target,
) -> Result<Target, NetProblem> {
    greet(stream, login).await?;
    let mut request = vec![VERSION, command as u8, 0];
    address::put(&mut request, target);
    send(stream, &request).await?;

    let [version, reply, _] = receive(stream).await?;
    if version != VERSION {
        return Err(NetProblem::Nonsense);
    }
    match reply {
        0 => {}
        2 => return Err(NetProblem::Forbidden),
        3 => return Err(NetProblem::NoNetwork),
        4 => return Err(NetProblem::SiteNotFound),
        5 => return Err(NetProblem::SiteRefused),
        6 => return Err(NetProblem::SiteSilent),
        _ => return Err(NetProblem::Unreachable),
    }
    address::read(stream).await.map_err(|bad| match bad {
        BadAddress::Io(_) => NetProblem::HungUp,
        _ => NetProblem::Nonsense,
    })
}

/// Comes in and asks for nothing yet.
pub async fn greet(stream: &mut Stream, (login, password): (&str, &str)) -> Result<(), NetProblem> {
    let has_login = !login.is_empty() || !password.is_empty();
    let greeting: &[u8] = if has_login {
        &[VERSION, 2, NO_LOGIN, LOGIN]
    } else {
        &[VERSION, 1, NO_LOGIN]
    };
    send(stream, greeting).await?;
    match receive(stream).await? {
        [VERSION, NO_LOGIN] => Ok(()),
        [VERSION, LOGIN] if has_login => {
            let mut request = Zeroizing::new(vec![1]);
            for field in [login, password] {
                // `Proxy::check` keeps both within 255 bytes.
                request.push(u8::try_from(field.len()).unwrap_or(u8::MAX));
                request.extend(field.as_bytes());
            }
            send(stream, &request).await?;
            let [_, status] = receive(stream).await?;
            if status == 0 {
                Ok(())
            } else {
                Err(NetProblem::Rejected)
            }
        }
        [VERSION, NOTHING_FITS | LOGIN] => Err(NetProblem::Rejected),
        [b'H', b'T'] => Err(NetProblem::SpeaksHttp),
        _ => Err(NetProblem::Nonsense),
    }
}

async fn send(stream: &mut Stream, bytes: &[u8]) -> Result<(), NetProblem> {
    stream
        .write_all(bytes)
        .await
        .map_err(|_| NetProblem::HungUp)?;
    stream.flush().await.map_err(|_| NetProblem::HungUp)
}

async fn receive<const N: usize>(stream: &mut Stream) -> Result<[u8; N], NetProblem> {
    let mut bytes = [0; N];
    stream
        .read_exact(&mut bytes)
        .await
        .map_err(|_| NetProblem::HungUp)?;
    Ok(bytes)
}
