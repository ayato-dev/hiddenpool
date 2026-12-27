//! The door with an address. Every web page the person opens can knock at the ports of this
//! computer, so whoever comes from a browser is sent away before anything is read.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::header::{AUTHORIZATION, HOST, ORIGIN, WWW_AUTHENTICATE};
use http::{HeaderValue, Request, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt as _, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::json;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::server::Server;
use crate::{Host, KEY_PREFIX};

const PATH: &str = "/mcp";
/// A list of cookies or proxies, and some room.
const LARGEST: usize = 4 << 20;
/// Whoever connects and says nothing.
const SPEAKS_IN: Duration = Duration::from_secs(15);

type Answer = Response<BoxBody<Bytes, Infallible>>;
type Service<H> = StreamableHttpService<Server<H>, NeverSessionManager>;

pub async fn serve<H: Host>(
    host: H,
    listener: TcpListener,
    version: String,
    stop: CancellationToken,
    tasks: TaskTracker,
) {
    let port = listener.local_addr().map_or(0, |address| address.port());
    let mut config = StreamableHttpServerConfig::default()
        .with_allowed_hosts(["127.0.0.1", "localhost"])
        .enforce_origin_validation()
        // Every request brings its key, so nothing has to be remembered between them.
        .with_legacy_session_mode(false)
        .with_max_request_body_bytes(LARGEST);
    config.cancellation_token = stop.clone();
    let server = Server {
        host: host.clone(),
        version,
        guest: None,
    };
    let make = move || Ok(server.clone());
    let service: Service<H> = StreamableHttpService::new(make, Arc::default(), config);
    loop {
        let accepted = tokio::select! {
            () = stop.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        let Ok((stream, _)) = accepted else {
            // Too many open connections: some of them end soon.
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (host, service, stop) = (host.clone(), service.clone(), stop.clone());
        tasks.spawn(async move {
            let answer = service_fn(move |request| {
                let (host, service) = (host.clone(), service.clone());
                async move { Ok::<_, Infallible>(enter(request, port, &host, &service).await) }
            });
            let mut builder = http1::Builder::new();
            builder
                .timer(TokioTimer::new())
                .header_read_timeout(SPEAKS_IN);
            tokio::select! {
                () = stop.cancelled() => {}
                served = builder.serve_connection(TokioIo::new(stream), answer) => {
                    if let Err(error) = served {
                        tracing::debug!(%error, "an agent has broken off");
                    }
                }
            }
        });
    }
}

async fn enter<H: Host>(
    mut request: Request<Incoming>,
    port: u16,
    host: &H,
    service: &Service<H>,
) -> Answer {
    if let Err(refused) = look_at(&request, port) {
        return refused.answer();
    }
    let guest = match key(&request) {
        Some(key) => host.with_key(key).await,
        None => return Refused::NoKey.answer(),
    };
    let Some(guest) = guest else {
        return Refused::UnknownKey.answer();
    };
    request.extensions_mut().insert(guest);
    service.handle(request).await
}

/// Why somebody is not let in. A browser does not show the answers to a page without a header we
/// never send, unless the name of its site leads here: that page is told nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refused {
    NothingHere,
    /// Another name leads to this computer: a site tries to pass for it.
    WrongHost,
    FromAPage,
    /// Addresses are written to logs and histories.
    KeyInAddress,
    NoKey,
    UnknownKey,
}

impl Refused {
    fn answer(self) -> Answer {
        let (status, code) = match self {
            Self::NothingHere => (StatusCode::NOT_FOUND, Some("not_found")),
            Self::WrongHost => (StatusCode::FORBIDDEN, None),
            Self::FromAPage => (StatusCode::FORBIDDEN, Some("origin_not_allowed")),
            Self::KeyInAddress => (StatusCode::BAD_REQUEST, Some("key_in_url_forbidden")),
            Self::NoKey => (StatusCode::UNAUTHORIZED, Some("key_required")),
            Self::UnknownKey => (StatusCode::UNAUTHORIZED, Some("invalid_token")),
        };
        let body = code.map_or_default(|code| json!({ "error": code }).to_string());
        let mut answer = Response::new(Full::from(body).boxed());
        *answer.status_mut() = status;
        if status == StatusCode::UNAUTHORIZED {
            let wants = HeaderValue::from_static("Bearer realm=\"hiddenpool\"");
            answer.headers_mut().insert(WWW_AUTHENTICATE, wants);
        }
        answer
    }
}

fn look_at<B>(request: &Request<B>, port: u16) -> Result<(), Refused> {
    let named = request
        .headers()
        .get(HOST)
        .and_then(|host| host.to_str().ok());
    let is_ours = |host: &str| {
        let host = host.strip_suffix(&format!(":{port}"));
        matches!(host, Some("127.0.0.1" | "localhost"))
    };
    if !named.is_some_and(is_ours) {
        return Err(Refused::WrongHost);
    }
    if request.uri().path() != PATH {
        return Err(Refused::NothingHere);
    }
    if request.headers().contains_key(ORIGIN) {
        return Err(Refused::FromAPage);
    }
    if request
        .uri()
        .query()
        .is_some_and(|query| query.contains(KEY_PREFIX))
    {
        return Err(Refused::KeyInAddress);
    }
    Ok(())
}

fn key<B>(request: &Request<B>) -> Option<&str> {
    let value = request.headers().get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, key) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(key.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(address: &str, headers: &[(&str, &str)]) -> Result<(), Refused> {
        let mut request = Request::builder().uri(address);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        look_at(&request.body(()).unwrap(), 47811)
    }

    #[test]
    fn a_web_page_does_not_get_in() {
        let ours = ("host", "127.0.0.1:47811");
        assert_eq!(look("/mcp", &[ours]), Ok(()));
        assert_eq!(look("/mcp?x=1", &[("host", "localhost:47811")]), Ok(()));
        for host in [
            "evil.example:47811",
            "127.0.0.1",
            "127.0.0.1:80",
            "127.0.0.1.evil.example:47811",
        ] {
            assert_eq!(
                look("/mcp", &[("host", host)]),
                Err(Refused::WrongHost),
                "{host}"
            );
        }
        for origin in ["https://evil.example", "null", "http://127.0.0.1:47811"] {
            let page = [ours, ("origin", origin)];
            assert_eq!(look("/mcp", &page), Err(Refused::FromAPage), "{origin}");
        }
        assert_eq!(look("/", &[ours]), Err(Refused::NothingHere));
        let rebound = ("host", "evil.example:47811");
        assert_eq!(look("/", &[rebound]), Err(Refused::WrongHost));
        assert_eq!(
            look("/mcp?key=hpmcp_a", &[ours]),
            Err(Refused::KeyInAddress)
        );
    }

    #[test]
    fn a_key_comes_in_its_header() {
        let request = |value: &str| {
            let request = Request::builder().header("authorization", value);
            let request = request.body(()).unwrap();
            key(&request).map(str::to_owned)
        };
        assert_eq!(request("Bearer hpmcp_a"), Some("hpmcp_a".to_owned()));
        assert_eq!(request("bearer  hpmcp_a "), Some("hpmcp_a".to_owned()));
        assert_eq!(request("Basic aGk="), None);
    }
}
