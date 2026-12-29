//! Whether a site opens for this computer, and how: the provider may keep it back.

use std::io;
use std::time::Duration;

use hp_domain::host::Host;
use hp_domain::route::{NetProblem, SiteAnswer};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::timeout;

use super::http::AGENT;
use crate::tls::{self, NoTls, Trust};
use crate::{Route, Target};

const HTTPS: u16 = 443;
const OPENS_IN: Duration = Duration::from_secs(20);
/// How long a site has to open by itself. A slow one is not taken for one that is kept back.
const OPENS_BY_ITSELF_IN: Duration = Duration::from_secs(10);
/// How long a site may say nothing in the middle of its page.
const SILENCE: Duration = Duration::from_secs(6);
/// Some filters let the beginning of a page through, about 16 KB, and nothing after it.
const ENOUGH: usize = 64 * 1024;

/// Opens the first page of `site` by the `plain` way and by the one `past` the filters.
pub async fn visit(plain: &Route, past: &Route, site: &Host) -> SiteAnswer {
    let by_itself = timeout(OPENS_BY_ITSELF_IN, open(plain, site, Trust::System));
    let (by_itself, slipping) = tokio::join!(by_itself, open_soon(past, site));
    match (by_itself, slipping) {
        (Ok(SiteAnswer::Open), _) => SiteAnswer::Open,
        (_, SiteAnswer::Open) => SiteAnswer::Slipped,
        (_, answer) => answer,
    }
}

/// Opens the first page of `site` this very way.
pub async fn open_soon(route: &Route, site: &Host) -> SiteAnswer {
    let opened = timeout(OPENS_IN, open(route, site, Trust::System)).await;
    opened.unwrap_or(SiteAnswer::Closed)
}

async fn open(route: &Route, site: &Host, trust: Trust) -> SiteAnswer {
    let target = Target {
        host: site.clone(),
        port: HTTPS,
    };
    let stream = match route.connect(&target).await {
        Ok(stream) => stream,
        Err(problem) if problem.problem == NetProblem::SiteNotFound => return SiteAnswer::NotFound,
        Err(_) => return SiteAnswer::Closed,
    };
    let Ok(connector) = tls::connector(trust) else {
        return SiteAnswer::Closed;
    };
    let mut stream = match tls::wrap(&connector, site, stream).await {
        Ok(stream) => stream,
        Err(NoTls::Certificate) => return SiteAnswer::Replaced,
        Err(NoTls::Other) => return SiteAnswer::Closed,
    };
    let request = format!(
        "GET / HTTP/1.1\r\nHost: {site}\r\nUser-Agent: {AGENT}\r\nAccept: */*\r\n\
         Connection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).await.is_err() {
        return SiteAnswer::Closed;
    }
    match read(&mut stream).await {
        Page::Whole => SiteAnswer::Open,
        Page::Part => SiteAnswer::Stuck,
        Page::Nothing => SiteAnswer::Closed,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Page {
    /// Or at least so much of it that the rest would come as well.
    Whole,
    Part,
    Nothing,
}

async fn read(stream: &mut (impl AsyncRead + Unpin)) -> Page {
    let mut page = Vec::with_capacity(ENOUGH);
    while page.len() < ENOUGH && !is_whole(&page) {
        let read = match timeout(SILENCE, stream.read_buf(&mut page)).await {
            Ok(Ok(read)) => read,
            // Many a server hangs up without a word about it.
            Ok(Err(error)) if error.kind() == io::ErrorKind::UnexpectedEof => 0,
            Ok(Err(_)) | Err(_) if page.is_empty() => return Page::Nothing,
            Ok(Err(_)) | Err(_) => return Page::Part,
        };
        if read == 0 {
            break;
        }
    }
    if page.is_empty() {
        Page::Nothing
    } else {
        Page::Whole
    }
}

/// Whether nothing more is to come, although the server has not hung up as it was asked to.
fn is_whole(page: &[u8]) -> bool {
    const HEAD_ENDS: &[u8] = b"\r\n\r\n";
    let head = page
        .windows(HEAD_ENDS.len())
        .position(|four| four == HEAD_ENDS);
    let Some(head) = head else {
        return false;
    };
    let body = &page[head + HEAD_ENDS.len()..];
    let lines = String::from_utf8_lossy(&page[..head]).to_ascii_lowercase();
    let length = lines
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"));
    match length.and_then(|length| length.trim().parse().ok()) {
        Some(length) => body.len() >= length,
        None => body.ends_with(b"\r\n0\r\n\r\n"),
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;
    use tokio::time::sleep;

    use super::*;

    /// What is read when the server says this and then nothing, or hangs up.
    async fn read_of(said: Vec<u8>, hangs_up: bool) -> Page {
        let (mut server, mut stream) = duplex(ENOUGH * 2);
        server.write_all(&said).await.unwrap();
        let silent = async {
            if hangs_up {
                drop(server);
            } else {
                sleep(SILENCE * 2).await;
            }
        };
        tokio::join!(read(&mut stream), silent).0
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_that_stops_in_the_middle_is_told_from_a_short_one() {
        let head = |rest: &str| format!("HTTP/1.1 200 OK\r\n{rest}\r\n\r\n").into_bytes();
        let body = vec![b'x'; 16 * 1024];
        let long = [head("Content-Length: 90000"), body.clone()].concat();
        let short = [head("content-length: 16384"), body.clone()].concat();
        let in_parts = [
            head("Transfer-Encoding: chunked"),
            b"2\r\nok\r\n0\r\n\r\n".into(),
        ];
        for (said, hangs_up, page) in [
            (long, false, Page::Part),
            (short, false, Page::Whole),
            (in_parts.concat(), false, Page::Whole),
            ([head("A: b"), body].concat(), true, Page::Whole),
            (vec![b'x'; ENOUGH], false, Page::Whole),
            (Vec::new(), false, Page::Nothing),
            (Vec::new(), true, Page::Nothing),
        ] {
            assert_eq!(read_of(said, hangs_up).await, page);
        }
    }
}
