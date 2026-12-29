//! Past a filter of the provider that looks for names of sites in the first words of a browser
//! (03 §6.4). The site gets the very same bytes: only the packets they come in are cut otherwise,
//! so that the filter does not find the name. Nobody else stands on the way, and the site sees the
//! address of this computer.
//!
//! The tricks are those of zapret (`tpws`) by bol-van and of `ByeDPI` by hufrea that work without
//! a driver and without the rights of an administrator.

mod trick;
mod words;

use std::collections::HashMap;
use std::io;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::Duration;

use futures::StreamExt as _;
use hp_platform::sync::lock;
use tokio::io::{
    AsyncRead, AsyncWrite, DuplexStream, ReadBuf, copy_bidirectional_with_sizes, duplex,
};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout};
use tokio_util::task::AbortOnDropHandle;

pub use self::trick::Trick;
use self::words::Words;
use crate::dial::in_turn;

/// How long a site has to answer before the next trick is tried beside it.
const HEAD_START: Duration = Duration::from_millis(700);
/// How long each of them is waited for.
const ANSWERS: Duration = Duration::from_secs(10);
/// Where no trick helps, none is tried for a while.
const HOPELESS: Duration = Duration::from_secs(60);
/// More sites than this are forgotten at once.
const MOST_KNOWN: usize = 4096;
const BUFFER: usize = 16 * 1024;
/// What a TLS record that tells of an error begins with.
const ALERT: u8 = 21;

#[derive(Debug, Clone, Copy)]
enum Known {
    Helps(Trick),
    Hopeless(Instant),
}

/// What has helped so far. It is never written down: that would be a list of visited sites.
#[derive(Debug, Default)]
pub struct Slips {
    known: Mutex<HashMap<String, Known>>,
    /// Another site of the same filter most likely needs the same.
    latest: Mutex<Option<Trick>>,
    /// Nothing else is tried: to find out what this one does to a filter.
    only: Option<Trick>,
}

impl Slips {
    pub fn only(trick: Trick) -> Self {
        Self {
            only: Some(trick),
            ..Self::default()
        }
    }

    /// A connection to the site `name` by what `open` opens. `first`: the first of these.
    pub fn slip<F>(
        self: Arc<Self>,
        name: String,
        first: TcpStream,
        open: impl Fn() -> F + Send + Sync + 'static,
    ) -> Slipping
    where
        F: Future<Output = io::Result<TcpStream>> + Send,
    {
        let (near, browser) = duplex(BUFFER);
        let work = async move {
            if let Err(error) = self.carry(&name, browser, first, open).await {
                tracing::trace!(kind = ?error.kind(), "a connection past a filter ended early");
            }
        };
        Slipping {
            near,
            _work: AbortOnDropHandle::new(tokio::spawn(work)),
        }
    }

    /// The trick the site `name` has been opened with.
    pub fn helps(&self, name: &str) -> Option<Trick> {
        match self.known().get(site_of(name)) {
            Some(Known::Helps(trick)) => Some(*trick),
            _ => None,
        }
    }

    async fn carry<F>(
        &self,
        name: &str,
        mut browser: DuplexStream,
        mut first: TcpStream,
        open: impl Fn() -> F,
    ) -> io::Result<()>
    where
        F: Future<Output = io::Result<TcpStream>>,
    {
        let words = tokio::select! {
            biased;
            // Some servers speak first.
            _ = first.readable() => Words::default(),
            words = Words::read(&mut browser, name) => words?,
        };
        let mut site = if words.has_name() {
            self.reach(name, &words, first, open).await?
        } else {
            words.say(&mut first, None).await?;
            first
        };
        copy_bidirectional_with_sizes(&mut browser, &mut site, BUFFER, BUFFER).await?;
        Ok(())
    }

    /// The connection the site has answered on. The `first` is open already.
    async fn reach<F>(
        &self,
        name: &str,
        words: &Words,
        first: TcpStream,
        open: impl Fn() -> F,
    ) -> io::Result<TcpStream>
    where
        F: Future<Output = io::Result<TcpStream>>,
    {
        let ways = self.ways(name);
        let is_only = ways.len() == 1;
        let (mut first, open) = (Some(first), &open);
        let tries = ways.into_iter().map(|trick| {
            let ready = first.take();
            async move {
                let mut site = match ready {
                    Some(site) => site,
                    None => open().await?,
                };
                words.say(&mut site, trick).await?;
                if !is_only {
                    timeout(ANSWERS, is_answered(&site, trick)).await??;
                }
                Ok::<_, io::Error>((site, trick))
            }
        });
        let mut tries = pin!(in_turn(tries, HEAD_START));
        let mut failure = io::Error::from(io::ErrorKind::TimedOut);
        while let Some(tried) = tries.next().await {
            match tried {
                Ok((site, _)) if is_only => return Ok(site),
                Ok((site, trick)) => {
                    self.learn(name, trick);
                    return Ok(site);
                }
                Err(error) => failure = error,
            }
        }
        self.remember(name, Known::Hopeless(Instant::now() + HOPELESS));
        Err(failure)
    }

    /// In which order the words are said. `None`: as they are.
    fn ways(&self, name: &str) -> Vec<Option<Trick>> {
        if self.only.is_some() {
            return vec![self.only];
        }
        let mut ways = match self.known().get(site_of(name)) {
            Some(Known::Hopeless(until)) if Instant::now() < *until => return vec![None],
            Some(Known::Helps(trick)) => vec![Some(*trick), None],
            _ => vec![None],
        };
        for trick in lock(&self.latest).into_iter().chain(Trick::ALL) {
            if !ways.contains(&Some(trick)) {
                ways.push(Some(trick));
            }
        }
        ways
    }

    fn learn(&self, name: &str, trick: Option<Trick>) {
        match trick {
            Some(trick) => {
                *lock(&self.latest) = Some(trick);
                self.remember(name, Known::Helps(trick));
            }
            None => {
                self.known().remove(site_of(name));
            }
        }
    }

    fn remember(&self, name: &str, known: Known) {
        let mut sites = self.known();
        if sites.len() >= MOST_KNOWN {
            sites.clear();
        }
        sites.insert(site_of(name).to_owned(), known);
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, Known>> {
        lock(&self.known)
    }
}

/// Waits for the first word of the site. A filter says nothing or hangs up, and a server that does
/// not understand a trick tells of an error.
async fn is_answered(site: &TcpStream, trick: Option<Trick>) -> io::Result<()> {
    let mut word = [0];
    match site.peek(&mut word).await? {
        0 => Err(io::ErrorKind::UnexpectedEof.into()),
        _ if word[0] == ALERT && trick.is_some() => Err(io::ErrorKind::InvalidData.into()),
        _ => Ok(()),
    }
}

/// What all the names of one site have in common: `rr1.googlevideo.com` and `rr2.googlevideo.com`
/// are behind the same rule.
fn site_of(name: &str) -> &str {
    /// `co.uk` and the like belong to nobody.
    const SHARED: usize = 3;
    let dots: Vec<usize> = name.rmatch_indices('.').map(|(at, _)| at).collect();
    let begin = match dots[..] {
        [last, second, ..] if last - second - 1 > SHARED => Some(second),
        [_, _, third, ..] => Some(third),
        _ => None,
    };
    begin.map_or(name, |dot| &name[dot + 1..])
}

/// A connection somebody carries past a filter. It ends when this goes.
#[derive(Debug)]
pub struct Slipping {
    near: DuplexStream,
    _work: AbortOnDropHandle<()>,
}

impl AsyncRead for Slipping {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.near).poll_read(context, buffer)
    }
}

impl AsyncWrite for Slipping {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.near).poll_write(context, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.near).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.near).poll_shutdown(context)
    }
}
