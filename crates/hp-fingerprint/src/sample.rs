//! A writer of tiny bases in the format of `MaxMind` DB, for tests.

use std::net::Ipv4Addr;

const UTF8: u8 = 2;
const DOUBLE: u8 = 3;
const UINT16: u8 = 5;
const UINT32: u8 = 6;
const MAP: u8 = 7;
const SEPARATOR: usize = 16;

/// One address and what the bases know about it.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub ip: Ipv4Addr,
    pub country: &'static str,
    pub city: &'static str,
    /// Longitude and latitude.
    pub point: (f64, f64),
    pub network: &'static str,
}

/// The base of cities and the base of networks.
#[must_use]
pub fn bases(entries: &[Entry]) -> (Vec<u8>, Vec<u8>) {
    let cities = entries.iter().map(|entry| {
        let mut data = map(3);
        data.extend(
            [
                text("country"),
                map(1),
                text("iso_code"),
                text(entry.country),
            ]
            .concat(),
        );
        data.extend([text("city"), map(1), text("names"), map(1)].concat());
        data.extend([text("en"), text(entry.city), text("location"), map(2)].concat());
        data.extend([text("longitude"), double(entry.point.0)].concat());
        data.extend([text("latitude"), double(entry.point.1)].concat());
        (entry.ip, data)
    });
    let networks = entries.iter().map(|entry| {
        let name = text("autonomous_system_organization");
        (entry.ip, [map(1), name, text(entry.network)].concat())
    });
    (
        base("DBIP-City-Lite", cities.collect()),
        base("DBIP-ASN-Lite (compat=GeoLite2-ASN)", networks.collect()),
    )
}

/// Where a branch of the tree leads.
#[derive(Clone, Copy)]
enum Branch {
    Nothing,
    Node(usize),
    Data(usize),
}

fn base(kind: &str, records: Vec<(Ipv4Addr, Vec<u8>)>) -> Vec<u8> {
    let mut nodes = vec![[Branch::Nothing; 2]];
    let mut data = Vec::new();
    for (ip, record) in records {
        // Addresses of IPv4 lie among those of IPv6 that begin with zeros.
        let ip = ip.to_ipv6_compatible();
        let mut node = 0;
        for bit in (0..128).rev() {
            let side = usize::from(ip.to_bits() >> bit & 1 == 1);
            if bit == 0 {
                nodes[node][side] = Branch::Data(data.len());
            } else if let Branch::Node(next) = nodes[node][side] {
                node = next;
            } else {
                nodes.push([Branch::Nothing; 2]);
                let next = nodes.len() - 1;
                nodes[node][side] = Branch::Node(next);
                node = next;
            }
        }
        data.extend(record);
    }
    let count = nodes.len();
    let mut file = Vec::new();
    for branch in nodes.iter().flatten() {
        let value = match branch {
            Branch::Nothing => count,
            Branch::Node(next) => *next,
            Branch::Data(at) => count + SEPARATOR + at,
        };
        let bytes = u32::try_from(value).unwrap_or(u32::MAX).to_be_bytes();
        file.extend(&bytes[1..]);
    }
    file.extend([0; SEPARATOR]);
    file.extend(data);
    file.extend(b"\xab\xcd\xefMaxMind.com");
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    let head = [
        map(9),
        [text("node_count"), number(UINT32, count)].concat(),
        [text("record_size"), number(UINT16, 24)].concat(),
        [text("ip_version"), number(UINT16, 6)].concat(),
        [text("database_type"), text(kind)].concat(),
        // An empty array and an empty map.
        [text("languages"), vec![0, 4]].concat(),
        [text("binary_format_major_version"), number(UINT16, 2)].concat(),
        [text("binary_format_minor_version"), number(UINT16, 0)].concat(),
        // A number of 64 bits without any: zero.
        [text("build_epoch"), vec![0, 2]].concat(),
        [text("description"), map(0)].concat(),
    ];
    file.extend(head.concat());
    file
}

/// The kind and the length. Longer texts have a byte more.
fn control(kind: u8, length: usize) -> Vec<u8> {
    let length = u8::try_from(length).unwrap_or(u8::MAX);
    if length < 29 {
        vec![kind << 5 | length]
    } else {
        vec![kind << 5 | 0x1d, length - 29]
    }
}

fn map(entries: usize) -> Vec<u8> {
    control(MAP, entries)
}

fn text(text: &str) -> Vec<u8> {
    [control(UTF8, text.len()), text.as_bytes().to_vec()].concat()
}

fn double(value: f64) -> Vec<u8> {
    [control(DOUBLE, 8), value.to_be_bytes().to_vec()].concat()
}

fn number(kind: u8, value: u32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let bytes = &bytes[bytes.iter().take_while(|byte| **byte == 0).count()..];
    [control(kind, bytes.len()), bytes.to_vec()].concat()
}
