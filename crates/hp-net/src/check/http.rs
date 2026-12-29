//! One small page through a route.

use std::str::FromStr;

use hp_domain::route::{HopProblem, NetProblem};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1::SendRequest;
use hyper::{Request, StatusCode, header};
use hyper_util::rt::TokioIo;
use tokio::time::Instant;

use super::{ADDRESS_LENGTH, Page};
use crate::tls::{self, Trust};
use crate::{Route, Stream};

/// What the most ordinary program of this kind says.
pub const AGENT: &str = "curl/8.9.1";

pub struct Answer {
    pub first_byte: Instant,
    pub body: Vec<u8>,
}

fn site(problem: NetProblem) -> HopProblem {
    HopProblem { hop: 0, problem }
}

/// A connection to the server of the page, ready to be asked.
pub async fn open(route: &Route, page: &Page) -> Result<Stream, HopProblem> {
    let mut stream = route.connect(&page.target).await?;
    if page.secure {
        let connector = tls::connector(Trust::System).map_err(|_| site(NetProblem::SiteSilent))?;
        let wrapped = tls::wrap(&connector, &page.target.host, stream).await;
        stream = Box::new(wrapped.map_err(|_| site(NetProblem::SiteSilent))?);
    }
    Ok(stream)
}

fn request(page: &Page) -> Option<Request<Empty<Bytes>>> {
    Request::get(&page.path)
        .header(header::HOST, page.target.host.to_string())
        .header(header::USER_AGENT, AGENT)
        .header(header::ACCEPT, "*/*")
        .body(Empty::new())
        .ok()
}

/// The address an open connection to the page is seen under.
pub async fn ask_address<A: FromStr>(
    sender: &mut SendRequest<Empty<Bytes>>,
    page: &Page,
) -> Option<A> {
    let response = sender.send_request(request(page)?).await.ok()?;
    if response.status() != StatusCode::OK {
        return None;
    }
    let body = Limited::new(response.into_body(), ADDRESS_LENGTH).collect();
    read_address(&body.await.ok()?.to_bytes())
}

/// An address and perhaps a line break.
pub fn read_address<A: FromStr>(body: &[u8]) -> Option<A> {
    std::str::from_utf8(body).ok()?.trim().parse().ok()
}

/// Fails with the site when the answer is not a success or longer than `limit`.
pub async fn get(route: &Route, page: &Page, limit: usize) -> Result<Answer, HopProblem> {
    ask(open(route, page).await?, page, limit)
        .await
        .ok_or(site(NetProblem::SiteSilent))
}

async fn ask(stream: Stream, page: &Page, limit: usize) -> Option<Answer> {
    let handshake = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await;
    let (mut sender, connection) = handshake.ok()?;
    let request = request(page)?;
    let talk = async {
        let response = sender.send_request(request).await.ok()?;
        let first_byte = Instant::now();
        let is_good = matches!(response.status(), StatusCode::OK | StatusCode::NO_CONTENT);
        let body = Limited::new(response.into_body(), limit)
            .collect()
            .await
            .ok()?;
        is_good.then(|| Answer {
            first_byte,
            body: body.to_bytes().to_vec(),
        })
    };
    // The connection has to be driven while the answer is on its way. It may end first: what
    // it has read is still there.
    let mut talk = std::pin::pin!(talk);
    tokio::select! {
        biased;
        answer = &mut talk => answer,
        _ = connection => talk.await,
    }
}
