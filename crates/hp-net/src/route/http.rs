//! The `CONNECT` request of an HTTP proxy.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hp_domain::route::NetProblem;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use zeroize::Zeroizing;

use crate::{Stream, Target};

const LONGEST_ANSWER: u64 = 8 * 1024;

pub async fn connect(
    stream: Stream,
    (login, password): (&str, &str),
    next: &Target,
) -> Result<Stream, NetProblem> {
    let mut request = Zeroizing::new(format!("CONNECT {next} HTTP/1.1\r\nHost: {next}\r\n"));
    if !login.is_empty() || !password.is_empty() {
        let pair = Zeroizing::new(format!("{login}:{password}"));
        request.push_str("Proxy-Authorization: Basic ");
        STANDARD.encode_string(pair.as_bytes(), &mut request);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");

    // What the proxy sends right after its answer already belongs to the site. The reader
    // keeps it.
    let mut stream = BufReader::new(stream);
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|_| NetProblem::HungUp)?;
    stream.flush().await.map_err(|_| NetProblem::HungUp)?;
    read_answer(&mut stream).await?;
    Ok(Box::new(stream))
}

async fn read_answer(stream: &mut BufReader<Stream>) -> Result<(), NetProblem> {
    match stream.fill_buf().await {
        Ok([]) | Err(_) => return Err(NetProblem::HungUp),
        Ok([5, ..]) => return Err(NetProblem::SpeaksSocks5),
        Ok(_) => {}
    }
    let mut head = stream.take(LONGEST_ANSWER);
    let mut status = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = head
            .read_until(b'\n', &mut line)
            .await
            .map_err(|_| NetProblem::HungUp)?;
        if line.last() != Some(&b'\n') {
            return Err(if read == 0 {
                NetProblem::HungUp
            } else {
                NetProblem::Nonsense
            });
        }
        match status {
            None => status = Some(status_of(&line).ok_or(NetProblem::Nonsense)?),
            Some(status) if line.trim_ascii().is_empty() => return judge(status),
            Some(_) => {}
        }
    }
}

/// The number in `HTTP/1.1 200 Connection established`.
fn status_of(line: &[u8]) -> Option<u16> {
    let line = std::str::from_utf8(line).ok()?.strip_prefix("HTTP/1.")?;
    line.split_ascii_whitespace().nth(1)?.parse().ok()
}

fn judge(status: u16) -> Result<(), NetProblem> {
    match status {
        200..=299 => Ok(()),
        407 => Err(NetProblem::Rejected),
        403 => Err(NetProblem::Forbidden),
        504 => Err(NetProblem::SiteSilent),
        _ => Err(NetProblem::Unreachable),
    }
}
