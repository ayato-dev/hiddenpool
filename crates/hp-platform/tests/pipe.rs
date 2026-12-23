//! Channels between the programs of one person.

use std::time::Duration;

use hp_platform::PlatformError;
use hp_platform::pipe::{PipeClient, PipeServer, pipe_name};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn random_inst() -> String {
    // The process id and a counter are unique enough between parallel tests.
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!(
        "{:08x}{:08x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

#[tokio::test]
async fn client_talks_to_server() {
    let name = pipe_name(&random_inst(), "ctl");
    let mut server = PipeServer::bind(&name).unwrap();
    let accept = tokio::spawn(async move { server.accept().await });
    let mut client = PipeClient::connect(&name, Duration::from_secs(1))
        .await
        .unwrap();
    client.write_all(b"ping").await.unwrap();
    let mut conn = accept.await.unwrap().unwrap();
    let mut buf = [0u8; 4];
    conn.read_exact(&mut buf).await.unwrap();
    assert_eq!(&buf, b"ping");
}

#[tokio::test]
async fn server_accepts_several_clients_in_a_row() {
    let name = pipe_name(&random_inst(), "ctl");
    let mut server = PipeServer::bind(&name).unwrap();
    for round in 0u8..3 {
        let accept = tokio::spawn(async move {
            let conn = server.accept().await;
            (server, conn)
        });
        let mut client = PipeClient::connect(&name, Duration::from_secs(1))
            .await
            .unwrap();
        client.write_all(&[round]).await.unwrap();
        let (back, conn) = accept.await.unwrap();
        server = back;
        let mut conn = conn.unwrap();
        let mut buf = [0u8; 1];
        conn.read_exact(&mut buf).await.unwrap();
        assert_eq!(buf[0], round);
    }
}

#[tokio::test]
async fn second_server_on_same_name_fails() {
    let name = pipe_name(&random_inst(), "ctl");
    let _first = PipeServer::bind(&name).unwrap();
    assert!(PipeServer::bind(&name).is_err());
}

#[tokio::test]
async fn connect_without_server_is_pipe_not_found() {
    let err = PipeClient::connect(
        &pipe_name(&random_inst(), "ctl"),
        Duration::from_millis(200),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, PlatformError::PipeNotFound));
}

#[cfg(windows)]
#[test]
fn pipe_name_format() {
    assert_eq!(
        pipe_name("0123456789abcdef", "ctl"),
        r"\\.\pipe\hiddenpool-0123456789abcdef-ctl"
    );
}
