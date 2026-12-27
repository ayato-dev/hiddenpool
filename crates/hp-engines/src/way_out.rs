//! How the program itself goes online: straight, as the system asks every program to, or through
//! a proxy of the person (03 §10). There is no way back from a proxy to the straight one: without
//! the proxy nothing loads.

use std::any::Any;
use std::pin::Pin;
use std::time::Duration;

use hp_domain::host::Host;
use reqwest::redirect::Policy;
use reqwest::{Client, ClientBuilder, Proxy, Url};
use tokio_util::sync::CancellationToken;

/// A server that says nothing for this long is asked again.
const SILENCE: Duration = Duration::from_secs(60);
const CONNECT: Duration = Duration::from_secs(20);
/// Enough for `https` and for the server that has the file.
const MOST_REDIRECTS: usize = 5;

pub type Opening<'a> = Pin<Box<dyn Future<Output = Result<Line, NoLine>> + Send + 'a>>;

/// Knows which way the program goes now. Asked before every attempt to load something.
pub trait WayOut: Send + Sync {
    fn open(&self) -> Opening<'_>;
}

/// Why there is no line: the proxy does not start, or no client can be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{cause}")]
pub struct NoLine {
    pub cause: String,
    /// The person has chosen the proxy, and has to hear that it is to blame.
    pub is_proxied: bool,
}

impl From<reqwest::Error> for NoLine {
    fn from(error: reqwest::Error) -> Self {
        Self {
            cause: error.to_string(),
            is_proxied: false,
        }
    }
}

/// A way to the internet, open until it is dropped.
pub struct Line {
    pub(crate) client: Client,
    /// The person has chosen another way. What goes on along this one has to stop.
    pub(crate) left: CancellationToken,
    /// See [`NoLine::is_proxied`].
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
            // The environment may name a proxy as well, and no profile goes by it.
            client: patient().no_proxy().build()?,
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
        let proxy = Proxy::all(entrance(port))?;
        Ok(Self {
            client: patient().proxy(proxy).build()?,
            left,
            is_proxied: true,
            _held: Some(Box::new(held)),
        })
    }

    /// The same where the system asks every program to use a proxy. As in the others, what is
    /// near is reached past it.
    pub fn as_the_system_asks(
        port: u16,
        left: CancellationToken,
        held: impl Any + Send + Sync,
    ) -> Result<Self, NoLine> {
        let proxy = Proxy::custom(move |url| (!is_near(url)).then(|| entrance(port)));
        Ok(Self {
            client: patient().proxy(proxy).build()?,
            left,
            is_proxied: false,
            _held: Some(Box::new(held)),
        })
    }
}

fn entrance(port: u16) -> String {
    format!("socks5h://127.0.0.1:{port}")
}

fn is_near(url: &Url) -> bool {
    let host = url.host_str().and_then(|host| host.parse::<Host>().ok());
    host.is_some_and(|host| host.is_near())
}

fn patient() -> ClientBuilder {
    Client::builder()
        .connect_timeout(CONNECT)
        .read_timeout(SILENCE)
        // The address of a subscription is a secret, and this would show it to the next server.
        .referer(false)
        .redirect(Policy::custom(|step| {
            match refusal(step.previous(), step.url()) {
                Some(reason) => step.error(reason),
                None => step.follow(),
            }
        }))
}

/// Why a server may not send us to `next` from the last of the `passed` addresses.
fn refusal(passed: &[Url], next: &Url) -> Option<&'static str> {
    let (first, last) = (passed.first()?, passed.last()?);
    if passed.len() > MOST_REDIRECTS {
        Some("too many redirects")
    } else if last.scheme() == "https" && next.scheme() != "https" {
        Some("a redirect to where everybody can read along")
    } else if is_near(next) && !is_near(first) {
        Some("a redirect into the home network")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_sends_us_only_where_it_may() {
        let far = "https://sub.example.com/a";
        let may = |passed: &[&str], next: &str| {
            let passed: Vec<Url> = passed.iter().map(|url| url.parse().unwrap()).collect();
            refusal(&passed, &next.parse().unwrap()).is_none()
        };
        assert!(may(&[far], "https://cdn.example.com/b"));
        assert!(may(&["http://sub.example.com/a"], far));
        assert!(!may(&[far], "http://sub.example.com/a"));
        assert!(!may(
            &["http://a.example/", far],
            "http://sub.example.com/a"
        ));
        for near in [
            "https://192.168.1.1/",
            "https://[::1]:8443/",
            "https://localhost/",
        ] {
            assert!(!may(&[far], near), "{near}");
            // Somebody's own server is where its owner has put it.
            assert!(may(&["http://127.0.0.1:8080/sub"], near), "{near}");
        }
        assert!(may(&[far; 5], far));
        assert!(!may(&[far; 6], far));
    }
}
