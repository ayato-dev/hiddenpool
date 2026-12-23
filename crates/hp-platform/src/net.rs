//! Sockets of this computer only: nobody outside can reach them, and no other program can take
//! their port over while they are open.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, UdpSocket};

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

        // Somebody who still talks to the last owner does not keep the port.
        let one = std::net::TcpStream::connect(address).unwrap();
        first.set_nonblocking(false).unwrap();
        let (other, _) = first.accept().unwrap();
        drop((first, other));
        listen_on_loopback(port).unwrap();
        drop(one);
    }
}
