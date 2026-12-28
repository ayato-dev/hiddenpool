//! Pages from small servers on this computer.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use std::sync::Mutex;
use std::time::Duration;

use hp_domain::subscription::FetchProblem;
use hp_engines::{Line, Opening, WayOut, load};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

/// No proxy in between.
#[derive(Default)]
struct Straight {
    left: Mutex<CancellationToken>,
}

impl WayOut for Straight {
    fn open(&self) -> Opening<'_> {
        let left = self.left.lock().unwrap().clone();
        Box::pin(async { Line::straight(left) })
    }
}

async fn server() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/list?token=s3cret",
        listener.local_addr().unwrap()
    );
    (listener, url)
}

/// Waits for a request, tells it in lower case and begins to answer.
async fn answer(listener: &TcpListener, with: &str) -> (String, TcpStream) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut request = vec![0; 4096];
    let length = stream.read(&mut request).await.unwrap();
    stream.write_all(with.as_bytes()).await.unwrap();
    let request = String::from_utf8_lossy(&request[..length]).to_lowercase();
    (request, stream)
}

const WHOLE: &str = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nwhole";

#[tokio::test]
async fn the_next_server_is_not_told_who_has_sent_us() {
    let ((first, secret), (second, open)) = (server().await, server().await);
    let there = format!("HTTP/1.1 302 Found\r\nLocation: {open}\r\nContent-Length: 0\r\n\r\n");
    let way = Straight::default();
    let (loaded, _, (request, _)) = tokio::join!(
        load(&way, &secret, "test", 100),
        answer(&first, &there),
        answer(&second, WHOLE),
    );
    assert_eq!(loaded.unwrap().body, b"whole");
    assert!(request.starts_with("get /list"), "{request}");
    assert!(!request.contains("referer"), "{request}");
}

#[tokio::test]
async fn a_page_goes_on_along_the_way_that_is_chosen_meanwhile() {
    let (server, url) = server().await;
    let way = Straight::default();
    let serve = async {
        let half = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nwh";
        let (_, mut left) = answer(&server, half).await;
        std::mem::take(&mut *way.left.lock().unwrap()).cancel();
        let again = answer(&server, WHOLE).await;
        // The first connection is closed, and nothing more is read from it.
        assert_eq!(left.read(&mut [0; 9]).await.unwrap_or(0), 0);
        again
    };
    let (loaded, _) = tokio::join!(load(&way, &url, "test", 100), serve);
    assert_eq!(loaded.unwrap().body, b"whole");
}

/// Nobody waits for ever for a server that never stops and never ends.
#[tokio::test]
async fn a_server_that_sends_a_byte_at_a_time_is_left() {
    let (server, url) = server().await;
    let head = "HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n";
    let serve = async {
        let (_, mut stream) = answer(&server, head).await;
        tokio::time::pause();
        while stream.write_all(b"x").await.is_ok() {
            tokio::time::sleep(Duration::from_secs(20)).await;
        }
    };
    let way = Straight::default();
    let (loaded, ()) = tokio::join!(load(&way, &url, "test", 5000), serve);
    assert_eq!(loaded.unwrap_err(), FetchProblem::Network);
}
