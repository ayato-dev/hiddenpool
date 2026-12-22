//! Addresses as `SOCKS5` writes them: a byte for the kind, the address, the port.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use hp_domain::host::Host;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::Target;

const V4: u8 = 1;
const NAME: u8 = 3;
const V6: u8 = 4;

/// `0.0.0.0:0`: "I would rather not say".
pub const NOWHERE: [u8; 7] = [V4, 0, 0, 0, 0, 0, 0];

#[derive(Debug, thiserror::Error)]
pub enum BadAddress {
    #[error("unknown kind of address")]
    Kind,
    #[error("not a host name")]
    Host,
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub fn put(buffer: &mut Vec<u8>, target: &Target) {
    match &target.host {
        Host::Ip(IpAddr::V4(address)) => {
            buffer.push(V4);
            buffer.extend(address.octets());
        }
        Host::Ip(IpAddr::V6(address)) => {
            buffer.push(V6);
            buffer.extend(address.octets());
        }
        Host::Name(name) => {
            buffer.push(NAME);
            // `Host` keeps names shorter than 254 bytes.
            buffer.push(u8::try_from(name.len()).unwrap_or(u8::MAX));
            buffer.extend(name.as_bytes());
        }
    }
    buffer.extend(target.port.to_be_bytes());
}

/// The address at the beginning of a datagram and what follows it.
pub fn take(bytes: &[u8]) -> Result<(Target, &[u8]), BadAddress> {
    let short = || io::Error::from(io::ErrorKind::UnexpectedEof);
    let (&kind, bytes) = bytes.split_first().ok_or_else(short)?;
    let (host, bytes) = match kind {
        V4 => {
            let (address, rest) = bytes.split_first_chunk::<4>().ok_or_else(short)?;
            (Host::Ip(Ipv4Addr::from(*address).into()), rest)
        }
        V6 => {
            let (address, rest) = bytes.split_first_chunk::<16>().ok_or_else(short)?;
            (Host::Ip(Ipv6Addr::from(*address).into()), rest)
        }
        NAME => {
            let (&length, bytes) = bytes.split_first().ok_or_else(short)?;
            let (name, rest) = bytes.split_at_checked(length.into()).ok_or_else(short)?;
            let name = std::str::from_utf8(name)
                .ok()
                .and_then(|name| name.parse().ok());
            (name.ok_or(BadAddress::Host)?, rest)
        }
        _ => return Err(BadAddress::Kind),
    };
    let (port, rest) = bytes.split_first_chunk::<2>().ok_or_else(short)?;
    Ok((
        Target {
            host,
            port: u16::from_be_bytes(*port),
        },
        rest,
    ))
}

/// Reads exactly one address, not a byte more.
pub async fn read(stream: &mut (impl AsyncRead + Unpin)) -> Result<Target, BadAddress> {
    let mut bytes = vec![stream.read_u8().await?];
    let length = match bytes[0] {
        V4 => 4,
        V6 => 16,
        NAME => {
            let length = stream.read_u8().await?;
            bytes.push(length);
            length.into()
        }
        _ => return Err(BadAddress::Kind),
    };
    let start = bytes.len();
    bytes.resize(start + length + 2, 0);
    stream.read_exact(&mut bytes[start..]).await?;
    take(&bytes).map(|(target, _)| target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn addresses_survive_the_way_there_and_back() {
        for host in ["1.2.3.4", "2606:4700::1111", "example.com"] {
            let target = Target {
                host: host.parse().unwrap(),
                port: 443,
            };
            let mut bytes = Vec::new();
            put(&mut bytes, &target);
            bytes.extend(b"rest");
            assert_eq!(take(&bytes).unwrap(), (target.clone(), &b"rest"[..]));
            let mut stream = bytes.as_slice();
            assert_eq!(read(&mut stream).await.unwrap(), target);
            assert_eq!(stream, b"rest");
        }
    }

    #[test]
    fn a_broken_address_is_told_apart_from_an_unknown_one() {
        assert!(matches!(take(&[2, 0, 0]), Err(BadAddress::Kind)));
        assert!(matches!(
            take(&[NAME, 2, 0xff, 0xfe, 0, 80]),
            Err(BadAddress::Host)
        ));
        for bytes in [
            &[][..],
            &[V4, 1, 2, 3],
            &[V6, 0],
            &[NAME],
            &[NAME, 9, b'a'],
            &[V4, 1, 2, 3, 4, 0],
        ] {
            assert!(matches!(take(bytes), Err(BadAddress::Io(_))), "{bytes:?}");
        }
    }
}
