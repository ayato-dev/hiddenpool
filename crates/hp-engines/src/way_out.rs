//! How the program itself goes online: straight, or through a proxy of the person (03 §10).
//! There is no way back from a proxy to the straight one: without the proxy nothing loads.

use std::any::Any;
use std::pin::Pin;
use std::time::Duration;

use reqwest::{Client, ClientBuilder, Proxy};
use tokio_util::sync::CancellationToken;

/// A server that says nothing for this long is asked again.
const SILENCE: Duration = Duration::from_secs(60);
const CONNECT: Duration = Duration::from_secs(20);

pub type Opening<'a> = Pin<Box<dyn Future<Output = Result<Line, NoLine>> + Send + 'a>>;

/// Knows which way the program goes now. Asked before every attempt to load something.
pub trait WayOut: Send + Sync {
    fn open(&self) -> Opening<'_>;
}

/// Why there is no line: the proxy does not start, or no client can be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct NoLine(pub String);

impl From<reqwest::Error> for NoLine {
    fn from(error: reqwest::Error) -> Self {
        Self(error.to_string())
    }
}

/// A way to the internet, open until it is dropped.
pub struct Line {
    pub(crate) client: Client,
    /// The person has chosen another way. What goes on along this one has to stop.
    pub(crate) left: CancellationToken,
    pub(crate) is_proxied: bool,
    _held: Option<Box<dyn Any + Send + Sync>>,
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Line")
            .field("is_proxied", &self.is_proxied)
            .finish_non_exhaustive()
    }
}

impl Line {
    pub fn straight(left: CancellationToken) -> Result<Self, NoLine> {
        Ok(Self {
            client: patient().build()?,
            left,
            is_proxied: false,
            _held: None,
        })
    }

    /// Through a SOCKS5 port of this computer that finds the addresses of names itself.
    /// `held` keeps the port open.
    pub fn through(
        port: u16,
        left: CancellationToken,
        held: impl Any + Send + Sync,
    ) -> Result<Self, NoLine> {
        let proxy = Proxy::all(format!("socks5h://127.0.0.1:{port}"))?;
        Ok(Self {
            client: patient().proxy(proxy).build()?,
            left,
            is_proxied: true,
            _held: Some(Box::new(held)),
        })
    }
}

fn patient() -> ClientBuilder {
    Client::builder()
        .connect_timeout(CONNECT)
        .read_timeout(SILENCE)
}
