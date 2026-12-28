//! Sockets of this computer only: nobody outside can reach them, and no other program can take
//! their port over while they are open.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, UdpSocket};

use socket2::{Domain, Socket, Type};

const BACKLOG: i32 = 512;

/// Listens on `127.0.0.1`. Port 0 takes any free one. The socket does not block.
pub fn listen_on_loopback(port: u16) -> io::Result<TcpListener> {
    let socket = bound(Type::STREAM, port)?;
    socket.listen(BACKLOG)?;
    Ok(socket.into())
}

/// A datagram socket on any free port of `127.0.0.1`. It does not block.
pub fn loopback_datagrams() -> io::Result<UdpSocket> {
    bound(Type::DGRAM, 0).map(Into::into)
}

/// The address this computer would send from to `to`. Sends nothing: only the system is asked.
fn own_address(to: SocketAddr) -> Option<IpAddr> {
    let any = match to {
        SocketAddr::V4(_) => IpAddr::from(Ipv4Addr::UNSPECIFIED),
        SocketAddr::V6(_) => IpAddr::from(Ipv6Addr::UNSPECIFIED),
    };
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect(to).ok()?;
    let own = socket.local_addr().ok()?.ip();
    (!own.is_unspecified()).then_some(own)
}

/// The address this computer goes online from by IPv4, in its own network or in that of its VPN.
#[must_use]
pub fn own_ipv4() -> Option<IpAddr> {
    own_address((Ipv4Addr::new(8, 8, 8, 8), 53).into())
}

/// The same by IPv6, which not every computer has.
#[must_use]
pub fn own_ipv6() -> Option<IpAddr> {
    let somewhere = Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888);
    own_address((somewhere, 53).into())
}

/// The address this computer goes online from. `None`: it is offline.
#[must_use]
pub fn way_out() -> Option<IpAddr> {
    own_ipv4().or_else(own_ipv6)
}

/// Whether both addresses of this computer belong to one network adapter. `false` when nobody
/// knows.
#[must_use]
pub fn share_adapter(one: IpAddr, other: IpAddr) -> bool {
    let adapter = crate::sys::system::computer::adapter_of;
    adapter(one).is_some_and(|one| adapter(other) == Some(one))
}

/// Whether this address of the computer belongs to no network card but to a program, as that of a
/// VPN does. `false` when nobody knows.
#[must_use]
pub fn is_virtual(own: IpAddr) -> bool {
    crate::sys::system::computer::is_virtual(own)
}

/// The servers for names of the network this address of the computer belongs to: of a VPN, when it
/// brings its own, or of the router. Empty when that network names none.
#[must_use]
pub fn name_servers(own: IpAddr) -> Vec<IpAddr> {
    let mut servers = crate::sys::system::computer::name_servers(own);
    servers.retain(can_be_asked);
    servers
}

fn can_be_asked(server: &IpAddr) -> bool {
    /// What Windows names on an adapter that has no servers in IPv6: `fec0:0:0:ffff::1` to `3`.
    const NOBODY: [u16; 4] = [0xfec0, 0, 0, 0xffff];

    let leads_nowhere = match server {
        IpAddr::V4(_) => false,
        // An address of the link is of no use without the number of its adapter.
        IpAddr::V6(ip) => ip.is_unicast_link_local() || ip.segments()[..4] == NOBODY,
    };
    // A program on this computer would ask by a way of its own.
    !leads_nowhere && !server.is_loopback() && !server.is_unspecified()
}

fn bound(kind: Type, port: u16) -> io::Result<Socket> {
    let socket = Socket::new(Domain::IPV4, kind, None)?;
    // Without it any program may bind the same port with SO_REUSEADDR and take the traffic.
    #[cfg(windows)]
    socket.set_exclusive_address(true)?;
    // On a Mac it means something else: old connections do not keep a port that nobody listens
    // on any more.
    #[cfg(target_os = "macos")]
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)).into())?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_adapter_is_known_by_its_addresses() {
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert!(share_adapter(loopback, loopback));
        // Nobody has it: it is kept for examples.
        assert!(!share_adapter(loopback, [192, 0, 2, 50].into()));
        assert_eq!(name_servers([192, 0, 2, 50].into()), [] as [IpAddr; 0]);
        // No card is behind it, as behind the address of a VPN.
        assert!(is_virtual(loopback));
        assert!(!is_virtual([192, 0, 2, 50].into()));
    }

    #[test]
    fn only_servers_that_can_be_reached_are_asked() {
        for server in ["192.168.1.1", "10.0.0.53", "2001:db8::53", "fd00::1"] {
            assert!(can_be_asked(&server.parse().unwrap()), "{server}");
        }
        for server in [
            "127.0.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fec0:0:0:ffff::1",
            "fec0:0:0:ffff::3",
        ] {
            assert!(!can_be_asked(&server.parse().unwrap()), "{server}");
        }
    }

    #[test]
    fn a_port_belongs_to_one_listener() {
        let first = listen_on_loopback(0).unwrap();
        let port = first.local_addr().unwrap().port();
        assert!(first.local_addr().unwrap().ip().is_loopback());
        assert!(
            listen_on_loopback(port).is_err(),
            "two listeners on one port"
        );

        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let thief = Socket::new(Domain::IPV4, Type::STREAM, None).unwrap();
        thief.set_reuse_address(true).unwrap();
        #[cfg(target_os = "macos")]
        thief.set_reuse_port(true).unwrap();
        assert!(
            thief.bind(&address.into()).is_err(),
            "the port was taken over"
        );
    }

    #[test]
    fn whoever_still_talks_to_the_last_owner_does_not_keep_the_port() {
        let comes_free = || {
            let owner = listen_on_loopback(0).unwrap();
            let address = owner.local_addr().unwrap();
            let guest = std::net::TcpStream::connect(address).unwrap();
            owner.set_nonblocking(false).unwrap();
            let (talk, _) = owner.accept().unwrap();
            drop((owner, talk));
            let next = listen_on_loopback(address.port());
            drop(guest);
            next.is_ok()
        };
        // Another program may take a port in between, but not every time.
        assert!((0..3).any(|_| comes_free()));
    }
}
