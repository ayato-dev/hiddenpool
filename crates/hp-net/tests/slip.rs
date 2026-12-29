//! Past a filter of the provider: what a site gets, and which tricks are tried when.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a broken helper must fail its test"
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hp_net::world::{PUBLIC, Spy, browse, entrance, straight, straight_past};
use hp_net::{Entrance, Slips, Trick};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, timeout};

const NAME: &str = "www.blocked.test";
const ANSWER: &[u8] = &[22, 3, 3, 0, 2, b'o', b'k'];

/// The first words of a browser to the site `name`, as far as a filter understands them.
fn words(name: &str) -> Vec<u8> {
    let body = [b"before ", name.as_bytes(), b" after"].concat();
    record(&body)
}

fn record(body: &[u8]) -> Vec<u8> {
    let length = u16::try_from(body.len()).unwrap().to_be_bytes();
    [&[22, 3, 1], &length[..], body].concat()
}

/// The records in what a site has got, put together again.
fn bodies(mut got: &[u8]) -> Vec<Vec<u8>> {
    let mut bodies = Vec::new();
    while let [22, _, _, high, low, rest @ ..] = got {
        let (body, next) = rest.split_at(u16::from_be_bytes([*high, *low]).into());
        bodies.push(body.to_vec());
        got = next;
    }
    bodies
}

/// A site behind a filter that hangs up, or says nothing, on some first words.
#[derive(Clone, Default)]
struct Site {
    got: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Site {
    async fn behind(
        lets: impl Fn(&[u8]) -> bool + Send + Sync + 'static,
        is_silent: bool,
    ) -> (Self, Entrance, Arc<Slips>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let spy = Spy::default();
        for name in [NAME, "img.blocked.test", "open.test"] {
            spy.names(name, &[PUBLIC]);
        }
        spy.leads(PUBLIC, listener.local_addr().unwrap());
        let (site, lets) = (Self::default(), Arc::new(lets));
        let of_site = site.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (site, lets) = (of_site.clone(), Arc::clone(&lets));
                tokio::spawn(async move { site.serve(stream, &*lets, is_silent).await });
            }
        });
        let slips = Arc::new(Slips::default());
        let entrance = entrance(&straight_past(&spy, Some(Arc::clone(&slips))));
        (site, entrance, slips)
    }

    async fn serve(&self, mut stream: TcpStream, lets: &impl Fn(&[u8]) -> bool, is_silent: bool) {
        let mut got = vec![0; 4096];
        let mut length = 0;
        // All there is to come has come when nothing does for a while.
        while let Ok(Ok(more)) =
            timeout(Duration::from_millis(60), stream.read(&mut got[length..])).await
        {
            length += more;
            if more == 0 {
                break;
            }
        }
        got.truncate(length);
        let is_let = lets(&got);
        self.got.lock().unwrap().push(got);
        if is_let {
            stream.write_all(ANSWER).await.unwrap();
        }
        if is_let || is_silent {
            let _ = stream.read(&mut [0]).await;
        }
    }

    fn got(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.got.lock().unwrap())
    }
}

/// Whether the browser gets the answer of the site.
async fn opens(entrance: &Entrance, name: &str) -> bool {
    let mut site = browse(entrance, name, 443).await.unwrap();
    site.write_all(&words(name)).await.unwrap();
    let mut answer = vec![0; ANSWER.len()];
    let heard = timeout(Duration::from_secs(20), site.read_exact(&mut answer)).await;
    heard.is_ok_and(|heard| heard.is_ok()) && answer == ANSWER
}

fn has_name(got: &[u8]) -> bool {
    let name = b"blocked.test";
    got.windows(name.len()).any(|part| part == name)
}

/// What nobody keeps back is not touched, so nobody can tell this browser from others by it.
#[tokio::test]
async fn an_open_site_gets_the_words_as_they_are() {
    let (site, entrance, slips) = Site::behind(|_| true, false).await;
    assert!(opens(&entrance, "open.test").await);
    assert_eq!(site.got(), [words("open.test")]);
    assert_eq!(slips.helps("open.test"), None);
}

#[tokio::test]
async fn a_site_kept_back_opens_with_the_first_trick_that_helps() {
    for is_silent in [false, true] {
        let (site, entrance, slips) = Site::behind(|got| !has_name(got), is_silent).await;
        assert!(opens(&entrance, NAME).await);
        assert_eq!(slips.helps(NAME), Some(Trick::Records));
        let got = site.got();
        let [whole, swapped, records] = &got[..] else {
            panic!("{got:?}");
        };
        assert_eq!((whole, swapped), (&words(NAME), &words(NAME)));
        assert_eq!(bodies(records).concat(), words(NAME)[5..]);
        assert_eq!(bodies(records).len(), 2);

        // Nothing is tried in vain any more, not for other names of the same site either.
        let begun = Instant::now();
        assert!(opens(&entrance, NAME).await && opens(&entrance, "img.blocked.test").await);
        assert!(begun.elapsed() < Duration::from_secs(1));
        assert!(site.got().iter().all(|got| bodies(got).len() == 2));
        // An open one is still left alone.
        assert!(opens(&entrance, "open.test").await);
        assert_eq!(site.got(), [words("open.test")]);
    }
}

/// A byte out of band is for the filter alone.
#[tokio::test]
async fn a_site_never_sees_the_byte_that_misleads_a_filter() {
    let tried = Arc::new(AtomicUsize::new(0));
    let tries = Arc::clone(&tried);
    let is_last = move |_: &[u8]| tries.fetch_add(1, Ordering::Relaxed) == Trick::ALL.len();
    let (site, entrance, slips) = Site::behind(is_last, false).await;
    assert!(opens(&entrance, NAME).await);
    assert_eq!(slips.helps(NAME), Some(Trick::Urgent));
    assert_eq!(site.got().last(), Some(&words(NAME)));
}

#[tokio::test]
async fn a_site_nothing_helps_with_is_not_tried_again_at_once() {
    let (site, entrance, slips) = Site::behind(|_| false, false).await;
    assert!(!opens(&entrance, NAME).await);
    assert_eq!(site.got().len(), 1 + Trick::ALL.len());
    assert!(!opens(&entrance, NAME).await);
    assert_eq!(site.got(), [words(NAME)]);
    assert_eq!(slips.helps(NAME), None);
}

#[tokio::test]
async fn whoever_speaks_first_is_heard() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let spy = Spy::default();
    spy.names(NAME, &[PUBLIC]);
    spy.leads(PUBLIC, listener.local_addr().unwrap());
    let entrance = entrance(&straight_past(&spy, Some(Arc::default())));
    let mut browser = browse(&entrance, NAME, 22).await.unwrap();
    let (mut site, _) = listener.accept().await.unwrap();
    site.write_all(b"hello").await.unwrap();
    let mut heard = [0; 5];
    browser.read_exact(&mut heard).await.unwrap();
    assert_eq!(&heard, b"hello");
    browser.write_all(b"hi").await.unwrap();
    let mut heard = [0; 2];
    site.read_exact(&mut heard).await.unwrap();
    assert_eq!(&heard, b"hi");
}

/// Whoever has not asked for it goes straight, whatever happens.
#[tokio::test]
async fn nothing_is_tried_without_the_wish_of_the_person() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let spy = Spy::default();
    spy.names(NAME, &[PUBLIC]);
    spy.leads(PUBLIC, listener.local_addr().unwrap());
    let entrance = entrance(&straight(&spy));
    let mut browser = browse(&entrance, NAME, 443).await.unwrap();
    browser.write_all(&words(NAME)).await.unwrap();
    drop(listener.accept().await.unwrap());
    let next = timeout(Duration::from_secs(3), listener.accept()).await;
    assert!(next.is_err());
}
