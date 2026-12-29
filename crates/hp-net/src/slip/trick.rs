//! Ways to say the same words so that whoever listens on the way does not find a name in them.

use std::io;
use std::time::Duration;

use socket2::SockRef;
use tokio::io::{AsyncWriteExt as _, Interest};
use tokio::net::TcpStream;
use tokio::time::sleep;

use super::words::{HEAD, length};

/// A packet is on its way after this long, and the next one leaves apart from it.
const LEAVES: Duration = Duration::from_millis(5);
/// It dies at the first router.
const SHORT_LIFE: u32 = 1;

/// A record of TLS that warns: "no renegotiation". There is nothing to renegotiate yet.
const WARNING: [u8; HEAD + 2] = [21, 3, 1, 0, 2, 1, 100];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trick {
    /// The beginning comes after the rest: it dies on the way, and the system sends it again.
    /// Servers notice nothing.
    Swapped,
    /// Two records of TLS instead of one, cut within the name.
    Records,
    /// Both of these.
    RecordsSwapped,
    /// Both again, and before them a warning that means nothing. Those of Google and
    /// Cloudflare pass over it, and a filter may take the connection for something else than TLS.
    Warned,
    /// A byte more within the name, out of band. A server leaves it out, and a filter that does
    /// not reads another name.
    Urgent,
}

impl Trick {
    /// What troubles servers least comes first.
    pub const ALL: [Self; 5] = [
        Self::Swapped,
        Self::Records,
        Self::RecordsSwapped,
        Self::Warned,
        Self::Urgent,
    ];

    /// `middle`: where to cut the `words`.
    pub(super) async fn play(
        self,
        site: &mut TcpStream,
        words: &[u8],
        middle: usize,
    ) -> io::Result<()> {
        match self {
            Self::Swapped => swapped(site, words, middle).await,
            Self::Records => site.write_all(&in_two_records(words, middle)).await,
            Self::RecordsSwapped => swapped(site, &in_two_records(words, middle), middle).await,
            Self::Warned => {
                let words = [&WARNING, &in_two_records(words, middle)[..]].concat();
                swapped(site, &words, WARNING.len() + middle).await
            }
            Self::Urgent => {
                let (begin, rest) = words.split_at(middle);
                // The last byte of these goes out of band.
                let begin = [begin, b"a"].concat();
                let send = || SockRef::from(&*site).send_out_of_band(&begin);
                let sent = site.async_io(Interest::WRITABLE, send).await?;
                if sent < begin.len() {
                    return Err(io::ErrorKind::WriteZero.into());
                }
                sleep(LEAVES).await;
                site.write_all(rest).await
            }
        }
    }
}

async fn swapped(site: &mut TcpStream, words: &[u8], middle: usize) -> io::Result<()> {
    let (begin, rest) = words.split_at(middle);
    let life = Life::of(site)?;
    life.set(site, SHORT_LIFE)?;
    let sent = site.write_all(begin).await;
    sleep(LEAVES).await;
    life.set(site, life.whole)?;
    sent?;
    site.write_all(rest).await
}

/// How many routers the packets of a connection live through.
struct Life {
    is_six: bool,
    whole: u32,
}

impl Life {
    fn of(site: &TcpStream) -> io::Result<Self> {
        let is_six = site.peer_addr()?.is_ipv6();
        let socket = SockRef::from(site);
        let whole = if is_six {
            socket.unicast_hops_v6()
        } else {
            socket.ttl_v4()
        }?;
        Ok(Self { is_six, whole })
    }

    fn set(&self, site: &TcpStream, routers: u32) -> io::Result<()> {
        let socket = SockRef::from(site);
        if self.is_six {
            socket.set_unicast_hops_v6(routers)
        } else {
            socket.set_ttl_v4(routers)
        }
    }
}

/// The first record cut into two before `middle`. Whatever follows it stays as it is.
fn in_two_records(words: &[u8], middle: usize) -> Vec<u8> {
    let end = length(words).unwrap_or_default().min(words.len());
    let mut cut = Vec::with_capacity(words.len() + HEAD);
    let kind = &words[..HEAD - 2];
    for part in [&words[HEAD..middle], &words[middle..end]] {
        cut.extend_from_slice(kind);
        // A part is shorter than the record it is from.
        cut.extend_from_slice(&u16::try_from(part.len()).unwrap_or_default().to_be_bytes());
        cut.extend_from_slice(part);
    }
    cut.extend_from_slice(&words[end..]);
    cut
}
