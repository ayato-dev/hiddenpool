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

/// So many times longer than for its last word somebody waits for a site to take what is there.
const PATIENCE_WITH_A_STUCK_SITE: u32 = 5;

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
    /// Bytes wait for a site that takes none. Until they are gone nobody hears the browser, not
    /// even that it has left.
    is_stuck: AtomicBool,
    /// Counts whatever happens, in both directions.
    steps: AtomicU64,
}

impl Talk {
    fn goes_on(&self) {
        self.steps.fetch_add(1, Ordering::Relaxed);
    }
}

impl<'a> Metered<'a> {
    pub fn new(stream: TcpStream, meter: &'a Meter) -> Self {
        Self {
            stream,
            meter,
            talk: Arc::default(),
        }
    }

    /// The other end of the connection.
    pub fn site<S>(&self, stream: S) -> Site<S> {
        Site {
            stream,
            talk: Arc::clone(&self.talk),
        }
    }

    /// Waits until the browser has said its last word and the site has not said any for at least
    /// so long, or until the site has not taken what waits for it for several times as long. Such
    /// a connection would stay for ever.
    pub fn is_abandoned(&self, silence: Duration) -> impl Future<Output = ()> + use<> {
        let talk = Arc::clone(&self.talk);
        async move {
            let (mut before, mut quiet) = (0, 0);
            loop {
                sleep(silence).await;
                let steps = talk.steps.load(Ordering::Relaxed);
                quiet = if steps == before { quiet + 1 } else { 0 };
                before = steps;
                let is_over = talk.is_over.load(Ordering::Relaxed);
                let is_stuck = talk.is_stuck.load(Ordering::Relaxed);
                if is_over && quiet > 0 || is_stuck && quiet >= PATIENCE_WITH_A_STUCK_SITE {
                    return;
                }
            }
        }
    }
}

/// The connection of a site, which tells whether the site takes what it is sent.
pub struct Site<S> {
    stream: S,
    talk: Arc<Talk>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Site<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Site<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write(context, bytes);
        self.talk
            .is_stuck
            .store(written.is_pending(), Ordering::Relaxed);
        if written.is_ready() {
            self.talk.goes_on();
        }
        written
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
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
        self.talk.goes_on();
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
        self.talk.goes_on();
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

    #[tokio::test]
    async fn a_site_that_takes_nothing_is_not_waited_for_for_ever() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let browser = TcpStream::connect(address).await.unwrap();
        let _accepted = listener.accept().await.unwrap();
        let sent = TcpStream::connect(address).await.unwrap();
        let (taken, _) = listener.accept().await.unwrap();
        let meter = Meter::default();
        let metered = Metered::new(browser, &meter);
        let mut site = metered.site(sent);

        // Windows takes a piece of any size at once, as long as nothing waits before it.
        let mut piece = vec![0; 1 << 16];
        let mut fill = async |time| {
            let all = async {
                loop {
                    site.write_all(&[0; 1 << 12]).await.unwrap();
                }
            };
            let is_full: Result<(), _> = timeout(time, all).await;
            is_full.unwrap_err();
        };
        fill(LONG).await;
        let mut is_abandoned = std::pin::pin!(metered.is_abandoned(SILENCE));
        for _ in 0..8 {
            let waits = timeout(SILENCE, &mut is_abandoned).await;
            assert!(waits.is_err(), "it takes a little now and then");
            taken.readable().await.unwrap();
            while taken.try_read(&mut piece).is_ok_and(|read| read > 0) {}
            fill(SILENCE / 2).await;
        }
        timeout(SILENCE * 8, is_abandoned).await.unwrap();
    }
}
