//! The entrance of one profile: a port of this computer that speaks `SOCKS5`.

mod association;
mod handshake;
mod judge;
mod meter;
mod nameless;
mod wire;

use std::io;
use std::net::{IpAddr, TcpListener as StdListener};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::time::Duration;

use hp_domain::route::{HopProblem, NetProblem};
use hp_platform::sync::lock;
use tokio::io::{AsyncWriteExt, copy_bidirectional_with_sizes};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};
use tokio_util::sync::{CancellationToken, DropGuard};

use self::handshake::{Reply, Request};
use self::judge::Judge;
use self::meter::{Meter, Metered};
use crate::check::Probes;
use crate::policy::Closed;
use crate::route::Datagrams;
use crate::{Route, Stream, Target, address};

pub use self::meter::Counts;

const HANDSHAKE: Duration = Duration::from_secs(10);
/// As long as Chrome on Windows waits for a site that says nothing.
const CONNECTED: Duration = Duration::from_secs(21);
const COPY_BUFFER: usize = 16 * 1024;
/// How long a site may be silent after the browser has said its last word.
const LINGERS: Duration = Duration::from_secs(60);
/// What has been opened so shortly before a hold may have come out elsewhere already: a program on
/// the way changes its mind a moment before anybody can notice.
const TOO_NEW: Duration = Duration::from_secs(1);
/// Whoever waits no longer than this has not lost anything, and nobody has to hear of it.
const HICCUP: Duration = Duration::from_secs(1);
/// A pause after a failed accept, which happens when the system runs out of something.
const AFTER_ERROR: Duration = Duration::from_millis(100);

/// How much one entrance, and all of them together, may hold open.
#[derive(Debug, Clone)]
pub struct Limits {
    pub connections: usize,
    pub associations: usize,
    /// Shared by the entrances of a process. Whoever comes in takes from it, before a word is
    /// said about what they want.
    pub everywhere: Arc<Semaphore>,
}

impl Limits {
    pub const CONNECTIONS_EVERYWHERE: usize = 4096;

    pub fn new(everywhere: Arc<Semaphore>) -> Self {
        Self {
            connections: 512,
            associations: 64,
            everywhere,
        }
    }
}

/// Closes with all its connections when dropped.
#[derive(Debug)]
pub struct Entrance {
    port: u16,
    gate: Arc<Gate>,
    _open: DropGuard,
}

/// What an entrance begins with.
#[derive(Debug, Clone, Copy, Default)]
pub struct Opening {
    /// Whether the check of the route saw datagrams come back.
    pub datagrams: bool,
    /// Nothing goes through until [`Entrance::shut`] says otherwise.
    pub is_shut: bool,
    /// Where the route is known to come out. One that may come out elsewhere by now lets nothing
    /// through before it has seen this address itself.
    pub approved: Option<IpAddr>,
}

#[derive(Debug)]
struct Gate {
    route: Arc<Route>,
    judge: Judge,
    /// Whether datagrams go out: the check of the route and every look since saw them come back
    /// from where the way comes out.
    datagrams: watch::Sender<bool>,
    /// Servers that tell the address of datagrams.
    stun: Vec<Target>,
    connections: Semaphore,
    associations: Semaphore,
    everywhere: Arc<Semaphore>,
    meter: Meter,
    /// The log has heard that nobody more fits in.
    is_full: Once,
    /// What is wrong with a proxy, not with a site, until a connection succeeds.
    trouble: watch::Sender<Option<HopProblem>>,
    /// Ends whatever goes through. `None`: the entrance is shut.
    passage: Mutex<Option<CancellationToken>>,
    /// Since when nobody knows where new connections would come out: they wait.
    held: watch::Sender<Option<Instant>>,
    /// When the latest look at the way through this entrance has begun.
    looked: Mutex<Option<Instant>>,
    /// Where the way comes out, as far as the application knows and agrees with it.
    approved: Mutex<Option<IpAddr>>,
}

/// Somebody asks where the way of an entrance comes out.
#[derive(Debug)]
pub struct Look {
    gate: Arc<Gate>,
    since: Instant,
}

impl Look {
    pub fn route(&self) -> &Arc<Route> {
        &self.gate.route
    }

    pub fn has_datagrams(&self) -> bool {
        self.gate.has_datagrams()
    }

    /// They come out elsewhere by now, or not at all. None go out any more, not even if they would
    /// come out where they should again: a way that has changed its mind may do so once more.
    pub fn ends_datagrams(&self) {
        self.gate.datagrams.send_replace(false);
    }

    /// The answer is there.
    pub fn done(self) {
        *lock(&self.gate.looked) = Some(self.since);
    }
}

impl Entrance {
    /// Lets connections in at `listener`. `probes`: the services that tell an address.
    /// Must be called inside a runtime.
    pub fn open(
        listener: StdListener,
        route: Arc<Route>,
        opening: Opening,
        probes: &Probes,
        limits: Limits,
    ) -> io::Result<Self> {
        let judge = Judge::of(&route);
        Self::judged(listener, route, judge, opening, probes, limits)
    }

    fn judged(
        listener: StdListener,
        route: Arc<Route>,
        judge: Judge,
        opening: Opening,
        probes: &Probes,
        limits: Limits,
    ) -> io::Result<Self> {
        let Opening {
            datagrams,
            is_shut,
            approved,
        } = opening;
        let port = listener.local_addr()?.port();
        let listener = TcpListener::from_std(listener)?;
        let is_watched = route.may_lead_elsewhere() && !probes.v4.is_empty();
        let is_held = is_watched && approved.is_some();
        let gate = Arc::new(Gate {
            datagrams: watch::Sender::new(datagrams && route.carries_datagrams()),
            route,
            judge,
            stun: probes.stun.clone(),
            connections: Semaphore::new(limits.connections),
            associations: Semaphore::new(limits.associations),
            everywhere: limits.everywhere,
            meter: Meter::default(),
            is_full: Once::new(),
            trouble: watch::Sender::new(None),
            passage: Mutex::new((!is_shut).then(CancellationToken::new)),
            held: watch::Sender::new(is_held.then(Instant::now)),
            looked: Mutex::new(None),
            approved: Mutex::new(approved),
        });
        let closing = CancellationToken::new();
        if is_watched {
            let (gate, pages, closing) = (Arc::clone(&gate), probes.v4.clone(), closing.clone());
            let watch = async move { wire::watch(&gate, &pages).await };
            tokio::spawn(closing.run_until_cancelled_owned(watch));
        }
        tokio::spawn(let_in(listener, Arc::clone(&gate), closing.clone()));
        Ok(Self {
            port,
            gate,
            _open: closing.drop_guard(),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Lets nothing through from now on, and ends what is open.
    pub fn shut(&self) {
        if let Some(open) = self.gate.passage().take() {
            open.cancel();
        }
    }

    /// Lets through again: somebody has looked, and the way is good. `approved`: where it comes
    /// out, unless that is another address every time.
    pub fn open_again(&self, approved: Option<IpAddr>) {
        self.gate.passage().get_or_insert_default();
        *lock(&self.gate.approved) = approved;
        self.gate.trouble.send_replace(None);
        self.gate.is_good();
    }

    /// Whether datagrams go through while it is open.
    pub fn has_datagrams(&self) -> bool {
        self.gate.has_datagrams()
    }

    pub fn is_shut(&self) -> bool {
        self.gate.passage().is_none()
    }

    /// Begins a look at where the way through this very entrance comes out.
    pub fn look(&self) -> Look {
        Look {
            gate: Arc::clone(&self.gate),
            since: Instant::now(),
        }
    }

    /// Everything that went through since the entrance opened.
    pub fn counts(&self) -> Counts {
        self.gate.meter.counts()
    }

    /// What is wrong with a proxy behind this entrance now.
    pub fn trouble(&self) -> Option<HopProblem> {
        if self.gate.route.has_moved() {
            let problem = NetProblem::Moved;
            return Some(HopProblem { hop: 0, problem });
        }
        let held = *self.gate.held.borrow();
        if held.is_some_and(|since| since.elapsed() >= HICCUP) {
            let problem = NetProblem::HungUp;
            return Some(HopProblem { hop: 0, problem });
        }
        *self.gate.trouble.borrow()
    }
}

async fn let_in(listener: TcpListener, gate: Arc<Gate>, closing: CancellationToken) {
    loop {
        let accepted = tokio::select! {
            () = closing.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((stream, _)) => {
                // A browser hears at once that there is no way.
                let Some(open) = gate.passage().clone() else {
                    continue;
                };
                let (gate, closing) = (Arc::clone(&gate), closing.clone());
                tokio::spawn(async move {
                    let served = open.run_until_cancelled(gate.serve(stream));
                    closing.run_until_cancelled(served).await;
                });
            }
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "a connection was not accepted");
                sleep(AFTER_ERROR).await;
            }
        }
    }
}

impl Gate {
    fn passage(&self) -> MutexGuard<'_, Option<CancellationToken>> {
        lock(&self.passage)
    }

    /// New connections wait from now on.
    fn hold(&self) {
        self.held.send_replace(Some(Instant::now()));
    }

    fn free(&self) {
        self.held.send_if_modified(|held| held.take().is_some());
    }

    /// Somebody has looked. A look from before the hold tells where the way came out then.
    fn is_good(&self) {
        let looked = *lock(&self.looked);
        let held = *self.held.borrow();
        if held.is_some_and(|held| looked >= Some(held)) {
            self.free();
        }
    }

    fn approved(&self) -> Option<IpAddr> {
        *lock(&self.approved)
    }

    fn has_datagrams(&self) -> bool {
        *self.datagrams.borrow()
    }

    /// Waits until datagrams go out no more.
    async fn has_no_datagrams(&self) {
        // The sender lives as long as this gate.
        let _ = self.datagrams.subscribe().wait_for(|goes| !goes).await;
    }

    fn is_held(&self) -> bool {
        self.held.borrow().is_some()
    }

    async fn is_free(&self) {
        // The sender lives as long as this gate.
        let _ = self.held.subscribe().wait_for(Option::is_none).await;
    }

    /// Ends when a hold begins right after something was opened. The browser asks once more, and
    /// waits then like everybody else.
    async fn is_held_too_soon(&self) {
        let mut held = self.held.subscribe();
        if timeout(TOO_NEW, held.wait_for(Option::is_some))
            .await
            .is_err()
        {
            std::future::pending::<()>().await;
        }
    }

    /// Opens something by the way, but only while it is known where it leads out.
    async fn beyond<T, F>(&self, open: impl Fn() -> F) -> Result<T, HopProblem>
    where
        F: Future<Output = Result<T, HopProblem>>,
    {
        let mut held = self.held.subscribe();
        loop {
            // The sender lives as long as this gate.
            let _ = held.wait_for(Option::is_none).await;
            // What is being opened when a hold begins may come out elsewhere, even if the hold is
            // over by the time it is open. So nobody waits for it, and it begins anew.
            tokio::select! {
                _ = held.changed() => {}
                opened = open() => {
                    if opened.is_err() || !held.has_changed().unwrap_or(false) {
                        return opened;
                    }
                }
            }
        }
    }

    /// One line is enough: a page may knock for ever.
    fn tell_that_it_is_full(&self) {
        self.is_full
            .call_once(|| tracing::warn!("an entrance takes no more connections"));
    }

    async fn serve(&self, mut stream: TcpStream) {
        let Ok(_everywhere) = self.everywhere.try_acquire() else {
            self.tell_that_it_is_full();
            return;
        };
        // Whoever does not speak SOCKS5 gets no answer at all: a page that knocks on the ports
        // of this computer must not learn what is here.
        let Ok(Some(request)) = timeout(HANDSHAKE, handshake::read(&mut stream)).await else {
            return;
        };
        let served = match request {
            Request::Connect(target) => self.connect(stream, &target).await,
            Request::Associate { port } => self.associate(stream, port).await,
            Request::Refuse(reply) => handshake::answer(&mut stream, reply).await,
        };
        if let Err(error) = served {
            tracing::trace!(kind = ?error.kind(), "a connection ended early");
        }
    }

    async fn connect(&self, mut stream: TcpStream, target: &Target) -> io::Result<()> {
        if self.route.judge(&target.host) == Err(Closed::Refused) {
            return handshake::answer(&mut stream, Reply::Forbidden).await;
        }
        let Ok(_here) = self.connections.try_acquire() else {
            self.tell_that_it_is_full();
            return handshake::answer(&mut stream, Reply::Failed).await;
        };
        let before = self.meter.counts().down;
        let patience = Instant::now() + CONNECTED;
        let site = self.beyond(|| self.visit(target));
        let site = match timeout_at(patience, site).await {
            Ok(Ok(site)) => {
                self.trouble
                    .send_if_modified(|trouble| trouble.take().is_some());
                site
            }
            Ok(Err(problem)) => {
                if problem.problem == NetProblem::Nowhere {
                    // Nothing has been sent, and the page must not learn that.
                    sleep_until(patience).await;
                }
                self.note(problem);
                return handshake::answer(&mut stream, problem.problem.into()).await;
            }
            Err(_) => {
                // One site may be silent. When nothing at all has come meanwhile, the proxy is.
                if self.meter.counts().down == before
                    && !self.is_held()
                    && let Some(problem) = self.route.silent()
                {
                    self.note(problem);
                }
                return handshake::answer(&mut stream, Reply::Silent).await;
            }
        };
        stream.set_nodelay(true)?;
        handshake::answer(&mut stream, Reply::Done).await?;
        let mut browser = Metered::new(stream, &self.meter);
        let mut site = browser.site(site);
        let is_abandoned = browser.is_abandoned(LINGERS);
        tokio::select! {
            copied = copy_bidirectional_with_sizes(&mut browser, &mut site, COPY_BUFFER, COPY_BUFFER) => {
                copied.map(|_| ())
            }
            () = is_abandoned => Ok(()),
            () = self.is_held_too_soon() => Ok(()),
        }
    }

    async fn visit(&self, target: &Target) -> Result<Stream, HopProblem> {
        let judged = self.judge.lets(&self.route, &target.host).await;
        judged.map_err(|closed| HopProblem {
            hop: 0,
            problem: closed.into(),
        })?;
        self.route.connect(target).await
    }

    async fn associate(&self, mut stream: TcpStream, port: u16) -> io::Result<()> {
        let Ok(_here) = self.associations.try_acquire() else {
            self.tell_that_it_is_full();
            return handshake::answer(&mut stream, Reply::Failed).await;
        };
        let way = async {
            if self.has_datagrams() {
                self.beyond(|| self.route.datagrams()).await
            } else {
                // As in any network that lets none through. A refusal would tell a page more.
                Ok(Datagrams::Nowhere)
            }
        };
        let way = match timeout(CONNECTED, way).await {
            Ok(Ok(way)) => way,
            Ok(Err(problem)) => {
                self.note(problem);
                return handshake::answer(&mut stream, problem.problem.into()).await;
            }
            Err(_) => return handshake::answer(&mut stream, Reply::Silent).await,
        };
        let relay = tokio::net::UdpSocket::from_std(hp_platform::net::loopback_datagrams()?)?;
        let mut answer = vec![5, Reply::Done as u8, 0];
        address::put(&mut answer, &relay.local_addr()?.into());
        stream.write_all(&answer).await?;

        association::serve(stream, &relay, port, way, self).await;
        Ok(())
    }

    fn note(&self, problem: HopProblem) {
        if problem.problem.is_about_the_proxy() {
            self.trouble.send_replace(Some(problem));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::System;
    use crate::check::Services;

    #[tokio::test]
    async fn what_was_opened_during_a_hold_that_is_over_is_opened_again() {
        let route = Arc::new(Route::straight(Arc::new(|_| Arc::new(System)), None));
        let listener = hp_platform::net::listen_on_loopback(0).unwrap();
        let limits = Limits::new(Arc::new(Semaphore::new(1)));
        let probes = Probes {
            v4: Vec::new(),
            ..Services::default().own
        };
        let entrance =
            Entrance::open(listener, route, Opening::default(), &probes, limits).unwrap();
        let (gate, times) = (&entrance.gate, AtomicU32::new(0));
        let open = || async {
            let time = times.fetch_add(1, Ordering::Relaxed);
            if time == 0 {
                gate.hold();
                gate.free();
            }
            Ok(time)
        };
        assert_eq!(gate.beyond(open).await.unwrap(), 1);
    }
}
