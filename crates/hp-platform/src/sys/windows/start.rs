//! Starting programs with the ends of their pipes (01 §3.2).

use std::io::Write as _;
use std::os::windows::io::OwnedHandle;

use hp_domain::Secret;

use super::pipe::PipeServer;
use super::process::{Job, spawn};
use crate::PlatformError;
use crate::process::{Channel, Child, SpawnError, SpawnSpec};

pub async fn start_with_channel(spec: SpawnSpec) -> Result<(Child, Channel), SpawnError> {
    let name = |end: &str| {
        let id = uuid::Uuid::new_v4().simple();
        format!(r"\\.\pipe\hiddenpool-{end}-{id}")
    };
    let names = [name("to"), name("from")];
    let mut to = PipeServer::bind(&names[0])?;
    let mut from = PipeServer::bind(&names[1])?;
    // It ends by itself with the channel. Its job would take along what a person has opened from it.
    let child = start_with_pipes(spec, true, Secret::new(Vec::new()), Some(names)).await?;
    // The child has opened its ends already, so this does not wait.
    let channel = Channel {
        to: to.accept().await?,
        from: from.accept().await?,
    };
    Ok((child, channel))
}

pub async fn start(
    spec: SpawnSpec,
    outlives_us: bool,
    input: Secret<Vec<u8>>,
) -> Result<Child, SpawnError> {
    start_with_pipes(spec, outlives_us, input, None).await
}

async fn start_with_pipes(
    spec: SpawnSpec,
    outlives_us: bool,
    input: Secret<Vec<u8>>,
    channel: Option<[String; 2]>,
) -> Result<Child, SpawnError> {
    let name = format!(
        r"\\.\pipe\hiddenpool-output-{}",
        uuid::Uuid::new_v4().simple()
    );
    let mut server = PipeServer::bind(&name)?;
    let job = Job::new(!outlives_us)?;
    let starting = tokio::task::spawn_blocking(move || {
        let (reader, mut writer) = std::io::pipe().map_err(PlatformError::from)?;
        let reader = OwnedHandle::from(reader);
        let process = spawn(&spec, &job, &reader, &name, channel.as_ref())?;
        // From now on a write ends when the program does.
        drop(reader);
        // A program that does not want its input is not a failure.
        if let Err(e) = writer.write_all(input.expose()) {
            tracing::debug!(error = %e, "a program did not read its input");
        }
        Ok::<_, SpawnError>((process, job))
    });
    let (process, job) = starting.await.map_err(|e| PlatformError::Os {
        call: "spawn",
        message: e.to_string(),
    })??;
    // The child has opened its end already, so this does not wait.
    let output = server.accept().await?;
    Ok(Child {
        process,
        job,
        output,
    })
}
