//! The helper other programs start: carries their messages between its standard streams and
//! the running program. Nothing but the protocol may go to the output.

use std::time::Duration;

use hp_platform::PlatformError;
use hp_platform::pipe::PipeClient;
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader, copy};
use tokio::time::timeout;

use crate::pipe::{Greeting, Welcome};

const CONNECTS_IN: Duration = Duration::from_secs(3);
const ANSWERS_IN: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum BridgeError {
    /// The program does not run, or agents are switched off in it.
    #[error("nobody listens")]
    Closed,
    #[error("this key opens nothing")]
    UnknownKey,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Platform(PlatformError),
}

impl From<PlatformError> for BridgeError {
    fn from(error: PlatformError) -> Self {
        match error {
            PlatformError::PipeNotFound => Self::Closed,
            error => Self::Platform(error),
        }
    }
}

/// Until one of the sides has nothing more to say.
pub async fn bridge(
    pipe: &str,
    key: &str,
    mut input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> Result<(), BridgeError> {
    let stream = PipeClient::connect(pipe, CONNECTS_IN).await?;
    let (from, mut to) = tokio::io::split(stream);
    let mut from = BufReader::new(from);
    let greeting = Greeting {
        key: key.to_owned(),
    };
    let mut greeting = serde_json::to_string(&greeting).map_err(std::io::Error::from)?;
    greeting.push('\n');
    to.write_all(greeting.as_bytes()).await?;
    let mut line = String::new();
    let answered = timeout(ANSWERS_IN, from.read_line(&mut line)).await;
    answered.map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??;
    let welcome: Welcome = serde_json::from_str(&line).map_err(|_| BridgeError::Closed)?;
    if !welcome.is_known {
        return Err(BridgeError::UnknownKey);
    }
    let carried = tokio::select! {
        carried = copy(&mut input, &mut to) => carried,
        carried = async {
            // Message by message: nobody waits for a full buffer.
            let mut line = Vec::new();
            while from.read_until(b'\n', &mut line).await? > 0 {
                output.write_all(&line).await?;
                output.flush().await?;
                line.clear();
            }
            Ok(0)
        } => carried,
    };
    match carried {
        // On Windows a channel whose other side has gone ends with an error.
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}
