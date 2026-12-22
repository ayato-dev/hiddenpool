//! Speaks to a browser that was started with a channel (06 §9, §10): CDP to `AliasMode`,
//! Juggler to Camoucat. No port of the computer is opened for it, and scripts live beside the
//! pages, so that these do not notice.

mod cdp;
mod juggler;
mod wire;

use std::sync::Arc;
use std::time::Duration;

use hp_platform::process::Channel;
use serde_json::Value;

pub use wire::DriveError;
use wire::Wire;

/// How long a browser that works may think about something small.
const ANSWERS_IN: Duration = Duration::from_secs(20);
/// Browsers tell much only to pages of `https`. Names in `.invalid` belong to nobody.
const EMPTY: &str = "https://page.invalid/";
/// `<!doctype html><title></title><body></body>`
const EMPTY_BODY: &str = "PCFkb2N0eXBlIGh0bWw+PHRpdGxlPjwvdGl0bGU+PGJvZHk+PC9ib2R5Pg==";
/// The longest picture of a page, in its pixels.
const TALLEST: f64 = 8000.;

/// Which language the browser of the channel speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Cdp,
    Juggler,
}

/// A browser at the other end of a channel. It closes when this value and its pages are gone.
#[derive(Debug)]
pub struct Driver {
    wire: Arc<Wire>,
    language: Language,
}

impl Driver {
    /// Waits until the browser answers.
    pub async fn connect(
        channel: Channel,
        language: Language,
        patience: Duration,
    ) -> Result<Self, DriveError> {
        let wire = Arc::new(Wire::new(channel));
        match language {
            Language::Cdp => cdp::greet(&wire, patience).await?,
            Language::Juggler => juggler::greet(&wire, patience).await?,
        }
        Ok(Self { wire, language })
    }

    /// Opens a new tab with nothing in it.
    pub async fn page(&self) -> Result<Page, DriveError> {
        let wire = Arc::clone(&self.wire);
        Ok(Page(match self.language {
            Language::Cdp => Kind::Cdp(cdp::Page::open(wire).await?),
            Language::Juggler => Kind::Juggler(juggler::Page::open(wire).await?),
        }))
    }

    pub async fn close(&self) -> Result<(), DriveError> {
        let nothing = Value::Object(<_>::default());
        let closed = self.wire.call(None, "Browser.close", nothing, ANSWERS_IN);
        closed.await.map(|_| ())
    }
}

#[derive(Debug)]
pub struct Page(Kind);

#[derive(Debug)]
enum Kind {
    Cdp(cdp::Page),
    Juggler(juggler::Page),
}

impl Page {
    /// Opens `address` and waits until it has loaded.
    pub async fn go(&self, address: &str, patience: Duration) -> Result<(), DriveError> {
        match &self.0 {
            Kind::Cdp(page) => page.go(address, patience).await,
            Kind::Juggler(page) => page.go(address, patience).await,
        }
    }

    /// Opens an empty page with the address of a real site. The site does not exist: the
    /// browser is answered from here, and nothing goes to the network.
    pub async fn go_nowhere(&self) -> Result<(), DriveError> {
        match &self.0 {
            Kind::Cdp(page) => page.go_nowhere().await,
            Kind::Juggler(page) => page.go_nowhere().await,
        }
    }

    /// The script is an expression; a promise is waited for.
    pub async fn evaluate(&self, script: &str, patience: Duration) -> Result<Value, DriveError> {
        match &self.0 {
            Kind::Cdp(page) => page.evaluate(script, patience).await,
            Kind::Juggler(page) => page.evaluate(script, patience).await,
        }
    }

    /// The whole page as PNG, in BASE64.
    pub async fn picture(&self) -> Result<String, DriveError> {
        match &self.0 {
            Kind::Cdp(page) => page.picture().await,
            Kind::Juggler(page) => page.picture().await,
        }
    }
}

fn text(value: &Value) -> Result<String, DriveError> {
    let text = value.as_str().map(str::to_owned);
    text.ok_or(DriveError::Nonsense("a text is missing"))
}
