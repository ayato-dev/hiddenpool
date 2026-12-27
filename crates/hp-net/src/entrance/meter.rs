//! Counts what goes through an entrance.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::sleep;

/// What went through an entrance since it opened, and what is open now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    /// Bytes from the browser to sites.
    pub up: u64,
    /// Bytes from sites to the browser.
    pub down: u64,
    pub connections: u32,
    pub associations: u32,
    /// Requests over the limits.
    pub turned_away: u64,
}

#[derive(Debug, Default)]
pub struct Meter {
    up: AtomicU64,
    down: AtomicU64,
    connections: AtomicU32,
    associations: AtomicU32,
    turned_away: AtomicU64,
}

/// Counts something open until dropped.
pub struct Open<'a>(&'a AtomicU32);

impl<'a> Open<'a> {
    fn new(count: &'a AtomicU32) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Meter {
    pub fn counts(&self) -> Counts {
        Counts {
            up: self.up.load(Ordering::Relaxed),
            down: self.down.load(Ordering::Relaxed),
            connections: self.connections.load(Ordering::Relaxed),
            associations: self.associations.load(Ordering::Relaxed),
            turned_away: self.turned_away.load(Ordering::Relaxed),
        }
    }

    pub fn connection(&self) -> Open<'_> {
        Open::new(&self.connections)
    }

    pub fn association(&self) -> Open<'_> {
        Open::new(&self.associations)
    }

    pub fn turn_away(&self) {
        self.turned_away.fetch_add(1, Ordering::Relaxed);
    }

    pub fn up(&self, bytes: usize) {
        self.up.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub fn down(&self, bytes: usize) {
        self.down.fetch_add(bytes as u64, Ordering::Relaxed);
    }
}

/// The connection of a browser with a meter on it.
pub struct Metered<'a> {
    stream: TcpStream,
    meter: &'a Meter,
    talk: Arc<Talk>,
}

/// How a connection goes on.
#[derive(Debug, Default)]
struct Talk {
    /// The browser has said its last word.
    is_over: AtomicBool,
    /// Bytes from the site.
    heard: AtomicU64,
}

impl<'a> Metered<'a> {
    pub fn new(stream: TcpStream, meter: &'a Meter) -> Self {
        Self {
            stream,
            meter,
            talk: Arc::default(),
        }
    }

    /// Waits until the browser has said its last word and the site has not said any for at least
    /// so long. A site that never closes its side would keep the connection for ever.
    pub fn is_abandoned(&self, silence: Duration) -> impl Future<Output = ()> + use<> {
        let talk = Arc::clone(&self.talk);
        async move {
            let mut before = None;
            loop {
                sleep(silence).await;
                let is_over = talk.is_over.load(Ordering::Relaxed);
                let heard = is_over.then(|| talk.heard.load(Ordering::Relaxed));
                if heard.is_some() && heard == before {
                    return;
                }
                before = heard;
            }
        }
    }
}

impl AsyncRead for Metered<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(context, buffer))?;
        let length = buffer.filled().len() - before;
        if length == 0 {
            self.talk.is_over.store(true, Ordering::Relaxed);
        }
        self.meter.up(length);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Metered<'_> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = ready!(Pin::new(&mut self.stream).poll_write(context, bytes))?;
        self.meter.down(written);
        self.talk.heard.fetch_add(written as u64, Ordering::Relaxed);
        Poll::Ready(Ok(written))
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;
    use tokio::time::timeout;

    use super::*;

    const SILENCE: Duration = Duration::from_millis(50);
    const LONG: Duration = Duration::from_millis(200);

    #[tokio::test]
    async fn a_connection_is_abandoned_when_the_browser_has_left_and_the_site_is_silent() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut browser = TcpStream::connect(address).await.unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        let meter = Meter::default();
        let mut metered = Metered::new(stream, &meter);
        let mut buffer = [0; 8];

        browser.write_all(b"get").await.unwrap();
        assert_eq!(metered.read(&mut buffer).await.unwrap(), 3);
        let waits = timeout(LONG, metered.is_abandoned(SILENCE)).await;
        assert!(waits.is_err(), "the browser may say more");

        browser.shutdown().await.unwrap();
        assert_eq!(metered.read(&mut buffer).await.unwrap(), 0);
        let mut is_abandoned = std::pin::pin!(metered.is_abandoned(SILENCE));
        for _ in 0..8 {
            let waits = timeout(SILENCE / 2, &mut is_abandoned).await;
            assert!(waits.is_err(), "the site goes on");
            metered.write_all(b"more").await.unwrap();
        }
        timeout(LONG, is_abandoned).await.unwrap();
    }
}
