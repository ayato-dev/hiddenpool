//! One page read whole: what a subscription answers (03 §9.7).

use std::time::Duration;

use hp_domain::subscription::FetchProblem;
use tokio::time::{Instant, timeout};

use crate::way_out::{Line, NoLine, WayOut};

const ANSWERS_IN: Duration = Duration::from_secs(30);
/// So many bytes a second are the least, or whatever comes a byte at a time would come for ever.
const SLOWEST: usize = 8 << 10;
/// Tens of thousands of servers take less.
const LARGEST: usize = 10 << 20;

/// What a server has answered.
#[derive(Debug, Clone)]
pub struct Page {
    pub body: String,
    headers: reqwest::header::HeaderMap,
}

impl Page {
    /// Reads `url` along the way the program goes now. The address is a secret and is in no
    /// log.
    pub async fn read(way_out: &dyn WayOut, url: &str) -> Result<Self, FetchProblem> {
        let agent = concat!("HiddenPool/", env!("CARGO_PKG_VERSION"));
        let answer = load(way_out, url, agent, LARGEST);
        let answer = timeout(ANSWERS_IN, answer).await;
        let answer = answer.unwrap_or(Err(FetchProblem::Network))?;
        Ok(Self {
            body: String::from_utf8_lossy(&answer.body).into_owned(),
            headers: answer.headers,
        })
    }

    /// A header of the answer; some providers write theirs in plain UTF-8.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<String> {
        let value = self.headers.get(name)?;
        Some(String::from_utf8_lossy(value.as_bytes()).into_owned())
    }
}

/// What came, and from where in the end.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub address: reqwest::Url,
    pub body: Vec<u8>,
    headers: reqwest::header::HeaderMap,
}

/// Loads `url` along the way the program goes now, at most `largest` bytes. Begins again when
/// another one is chosen meanwhile. `agent`: whom the server is to see.
pub async fn load(
    way_out: &dyn WayOut,
    url: &str,
    agent: &str,
    largest: usize,
) -> Result<Loaded, FetchProblem> {
    loop {
        let line = way_out
            .open()
            .await
            .map_err(|NoLine { cause, is_proxied }| {
                tracing::warn!(cause, "no way to a server");
                silence(is_proxied)
            })?;
        tokio::select! {
            loaded = load_along(&line, url, agent, largest) => return loaded,
            () = line.left.cancelled() => {}
        }
    }
}

/// See [`NoLine::is_proxied`].
fn silence(is_proxied: bool) -> FetchProblem {
    if is_proxied {
        FetchProblem::Proxy
    } else {
        FetchProblem::Network
    }
}

async fn load_along(
    line: &Line,
    url: &str,
    agent: &str,
    largest: usize,
) -> Result<Loaded, FetchProblem> {
    let silence = silence(line.is_proxied);
    let broken = |error: reqwest::Error| {
        tracing::warn!(error = %error.without_url(), "a page is not read");
        silence
    };
    let since = Instant::now();
    let request = line.client.get(url).header("User-Agent", agent);
    let mut answer = request.send().await.map_err(broken)?;
    let status = answer.status();
    if !status.is_success() {
        let status = status.as_u16();
        return Err(FetchProblem::Refused { status });
    }
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(broken)? {
        if body.len() + chunk.len() > largest {
            return Err(FetchProblem::TooLarge);
        }
        body.extend_from_slice(&chunk);
        if since.elapsed() > ANSWERS_IN + Duration::from_secs((body.len() / SLOWEST) as u64) {
            tracing::warn!("a page comes too slowly");
            return Err(silence);
        }
    }
    Ok(Loaded {
        address: answer.url().clone(),
        body,
        headers: std::mem::take(answer.headers_mut()),
    })
}
