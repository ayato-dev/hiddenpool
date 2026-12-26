//! Ports of this computer for browsers and for the programs next to us.

use std::io;
use std::net::TcpListener;

use hp_platform::net::listen_on_loopback;

/// The system may give out a port that belongs to a browser whose entrance is down.
const TRIES: usize = 16;

/// Listens on any port that is not in `avoid`.
pub fn listen_beside(avoid: &[u16]) -> io::Result<TcpListener> {
    // Refused ports stay taken until the end, or the system would give the same one again.
    let mut refused = Vec::new();
    for _ in 0..TRIES {
        let listener = listen_on_loopback(0)?;
        if !avoid.contains(&listener.local_addr()?.port()) {
            return Ok(listener);
        }
        refused.push(listener);
    }
    Err(io::ErrorKind::AddrInUse.into())
}
