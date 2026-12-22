//! Downloading with the way back after a break (02 §5.6).

use std::path::Path;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncSeekExt as _, AsyncWriteExt as _, BufWriter};
use tokio_util::sync::CancellationToken;

use super::Failure;
use crate::way_out::{Line, WayOut};

const BUFFER: usize = 1024 * 1024;
/// Between attempts that brought nothing. One that brought something starts them over.
const PAUSES: [Duration; 6] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(16),
    Duration::from_secs(32),
];

/// Brings the file at `url` into `part`, going on from what is there. The content is not
/// looked at: whoever calls compares the hash.
pub async fn download(
    way_out: &dyn WayOut,
    url: &str,
    size: u64,
    part: &Path,
    stop: &CancellationToken,
    on_progress: impl Fn(u64),
) -> Result<(), Failure> {
    let mut pauses = PAUSES.iter();
    loop {
        let before = length(part).await;
        let attempt = async {
            let line = way_out.open().await?;
            let gone_on = go_on(&line, url, size, part, stop, &on_progress).await;
            gone_on.map_err(|failure| failure.along(&line))
        };
        let Err(failure) = attempt.await else {
            return Ok(());
        };
        if !matches!(failure, Failure::Network(_) | Failure::Proxy(_)) {
            return Err(failure);
        }
        tracing::info!(%failure, "a download broke off");
        if length(part).await > before {
            pauses = PAUSES.iter();
        }
        let Some(pause) = pauses.next() else {
            return Err(failure);
        };
        tokio::select! {
            () = tokio::time::sleep(*pause) => {}
            () = stop.cancelled() => return Err(Failure::Stopped),
        }
    }
}

async fn length(path: &Path) -> u64 {
    tokio::fs::metadata(path).await.map_or(0, |file| file.len())
}

async fn go_on(
    line: &Line,
    url: &str,
    size: u64,
    part: &Path,
    stop: &CancellationToken,
    on_progress: &impl Fn(u64),
) -> Result<(), Failure> {
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(part)
        .await?;
    let mut done = file.seek(std::io::SeekFrom::End(0)).await?;
    if done > size {
        done = start_over(&mut file).await?;
    }
    on_progress(done);
    if done == size {
        return Ok(());
    }
    let mut request = line.client.get(url);
    if done > 0 {
        request = request.header(RANGE, format!("bytes={done}-"));
    }
    let mut response = tokio::select! {
        response = request.send() => response?,
        () = stop.cancelled() => return Err(Failure::Stopped),
        () = line.left.cancelled() => return Err(left()),
    };
    match response.status() {
        StatusCode::PARTIAL_CONTENT => {
            let expected = format!("bytes {done}-{}/{size}", size - 1);
            let range = response.headers().get(CONTENT_RANGE);
            if range.is_none_or(|range| range.as_bytes() != expected.as_bytes()) {
                return Err(Failure::WrongFile);
            }
        }
        // The server does not continue, it begins again.
        StatusCode::OK => done = start_over(&mut file).await?,
        StatusCode::RANGE_NOT_SATISFIABLE => return Err(Failure::WrongFile),
        status if status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS => {
            return Err(Failure::Refused(status.as_u16()));
        }
        status => return Err(Failure::Network(format!("the server answered {status}"))),
    }
    let mut writer = BufWriter::with_capacity(BUFFER, file);
    let copied = tokio::select! {
        copied = copy(&mut response, &mut writer, done, size, on_progress) => copied,
        () = stop.cancelled() => Err(Failure::Stopped),
        () = line.left.cancelled() => Err(left()),
    };
    // What has arrived is kept whatever ended the attempt.
    writer.flush().await?;
    writer.into_inner().sync_all().await?;
    copied
}

/// The next attempt goes the new way.
fn left() -> Failure {
    Failure::Network("another way out has been chosen".to_owned())
}

async fn copy(
    response: &mut reqwest::Response,
    writer: &mut BufWriter<File>,
    mut done: u64,
    size: u64,
    on_progress: &impl Fn(u64),
) -> Result<(), Failure> {
    while let Some(chunk) = response.chunk().await? {
        done += chunk.len() as u64;
        if done > size {
            return Err(Failure::WrongFile);
        }
        writer.write_all(&chunk).await?;
        on_progress(done);
    }
    if done < size {
        return Err(Failure::Network("the file broke off".to_owned()));
    }
    Ok(())
}

async fn start_over(file: &mut File) -> std::io::Result<u64> {
    file.set_len(0).await?;
    file.rewind().await?;
    Ok(0)
}
