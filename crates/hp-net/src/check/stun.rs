//! Asks a server which address our datagrams come from (RFC 5389).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use tokio::time::timeout;
use uuid::Uuid;

use crate::{Route, Target};

/// Some proxies say nothing at all to whoever wants to send datagrams, and somebody waits for a
/// browser meanwhile.
const LIMIT: Duration = Duration::from_secs(3);
/// How long to wait for an answer before the question is sent again: it may be lost.
const PAUSES: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_millis(1500),
];
const COOKIE: [u8; 4] = [0x21, 0x12, 0xa4, 0x42];
const BINDING_REQUEST: [u8; 2] = [0, 1];
const BINDING_ANSWER: [u8; 2] = [1, 1];
const MAPPED: u16 = 0x0001;
const XOR_MAPPED: u16 = 0x0020;

pub(crate) type Transaction = [u8; 12];

/// Nobody has answered.
#[derive(Debug)]
pub struct NoAnswer;

pub async fn ask(route: &Route, server: &Target) -> Result<IpAddr, NoAnswer> {
    let answer = timeout(LIMIT, ask_patiently(route, server)).await;
    answer.unwrap_or(Err(NoAnswer))
}

async fn ask_patiently(route: &Route, server: &Target) -> Result<IpAddr, NoAnswer> {
    let mut way = route.datagrams().await.map_err(|_| NoAnswer)?;
    let server = way.find(server).await.ok_or(NoAnswer)?;
    let mut buffer = vec![0; 2048];
    let id = transaction();
    for pause in PAUSES {
        way.send(&server, &request(id)).await;
        let answer = async {
            loop {
                let (_, packet) = way.receive(&mut buffer).await.map_err(|_| NoAnswer)?;
                if let Some(ip) = address(packet, id) {
                    return Ok(ip);
                }
            }
        };
        if let Ok(answer) = timeout(pause, answer).await {
            return answer;
        }
    }
    Err(NoAnswer)
}

/// The number of a bare question about an address: nothing in it is meant for one server only.
pub(crate) fn question(packet: &[u8]) -> Option<Transaction> {
    let head: &[u8; 20] = packet.try_into().ok()?;
    (head[..4] == [0, 1, 0, 0]).then(|| number(head))?
}

/// The number of the question this is an answer to.
pub(crate) fn answer(packet: &[u8]) -> Option<Transaction> {
    let head = packet.first_chunk::<20>()?;
    (head[..2] == BINDING_ANSWER).then(|| number(head))?
}

fn number(head: &[u8; 20]) -> Option<Transaction> {
    let id = head[4..].strip_prefix(&COOKIE)?;
    id.try_into().ok()
}

fn transaction() -> Transaction {
    let mut id = [0; 12];
    id.copy_from_slice(&Uuid::new_v4().as_bytes()[..12]);
    id
}

fn request(id: Transaction) -> Vec<u8> {
    [&BINDING_REQUEST[..], &[0, 0], &COOKIE, &id].concat()
}

/// The address in an answer to the request `id`.
fn address(packet: &[u8], id: Transaction) -> Option<IpAddr> {
    if answer(packet) != Some(id) {
        return None;
    }
    let mut rest = packet.get(20..)?;
    let mut plain = None;
    while let Some((start, after)) = rest.split_first_chunk::<4>() {
        let kind = u16::from_be_bytes([start[0], start[1]]);
        let length = usize::from(u16::from_be_bytes([start[2], start[3]]));
        let value = after.get(..length)?;
        match kind {
            XOR_MAPPED => return read(value, &[&COOKIE[..], &id].concat()),
            MAPPED => plain = read(value, &[0; 16]),
            _ => {}
        }
        // Every value is filled up to four bytes.
        rest = after.get(length.next_multiple_of(4)..)?;
    }
    plain
}

/// A byte of nothing, the family, the port and the address under `mask`.
fn read(value: &[u8], mask: &[u8]) -> Option<IpAddr> {
    let address = value.get(4..)?;
    let bare: Vec<u8> = address
        .iter()
        .zip(mask)
        .map(|(byte, mask)| byte ^ mask)
        .collect();
    match (value.get(1)?, bare.len()) {
        (1, 4) => <[u8; 4]>::try_from(bare)
            .ok()
            .map(|ip| Ipv4Addr::from(ip).into()),
        (2, 16) => <[u8; 16]>::try_from(bare)
            .ok()
            .map(|ip| Ipv6Addr::from(ip).into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<u32> = hex.chars().filter_map(|c| c.to_digit(16)).collect();
        digits
            .chunks(2)
            .map(|pair| u8::try_from(pair[0] * 16 + pair[1]).unwrap())
            .collect()
    }

    /// The samples of RFC 5769, sections 2.2 and 2.3.
    #[test]
    fn the_samples_of_the_standard_are_read() {
        let id = bytes("b7e7a701 bc34d686 fa87dfae").try_into().unwrap();
        let four = bytes(
            "0101003c 2112a442 b7e7a701 bc34d686 fa87dfae 8022000b 74657374 20766563 746f7220 \
             00200008 0001a147 e112a643 00080014 2b91f599 fd9e90c3 8c7489f9 2af9ba53 f06be7d7 \
             80280004 c07d4c96",
        );
        assert_eq!(address(&four, id), Some("192.0.2.1".parse().unwrap()));
        let six = bytes(
            "01010048 2112a442 b7e7a701 bc34d686 fa87dfae 8022000b 74657374 20766563 746f7220 \
             00200014 0002a147 0113a9fa a5d3f179 bc25f4b5 bed2b9d9 00080014 a382954e 4be67bf1 \
             1784c97c 8292c275 bfe3ed41 80280004 c8fb0b4c",
        );
        let expected = "2001:db8:1234:5678:11:2233:4455:6677".parse().unwrap();
        assert_eq!(address(&six, id), Some(expected));
        assert_eq!(address(&four, [0; 12]), None, "an answer to somebody else");
        assert_eq!(address(&four[..30], id), None);
        assert_eq!(address(&[], id), None);
    }
}
