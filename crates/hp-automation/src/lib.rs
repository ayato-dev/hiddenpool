//! Speaks to a browser that was started with a channel (06 §9, §10): CDP to `AliasMode`,
//! Juggler to Camoucat. No port of the computer is opened for it, and pages are never touched
//! in their own world, so they do not notice.

mod cdp;
mod juggler;
mod wire;

use std::time::Duration;

use hp_platform::process::Channel;
use serde_json::Value;

use cdp::Cdp;
use juggler::Juggler;
pub use wire::DriveError;

/// Browsers tell much only to pages of `https`. Names in `.invalid` belong to nobody.
const PAGE: &str = "https://page.invalid/";
/// `<!doctype html><title></title><body></body>`
const BODY: &str = "PCFkb2N0eXBlIGh0bWw+PHRpdGxlPjwvdGl0bGU+PGJvZHk+PC9ib2R5Pg==";

/// Which language the browser of the channel speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Cdp,
    Juggler,
}

/// A browser at the other end of a channel. When this value is dropped, the browser closes.
#[derive(Debug)]
pub struct Driver(Kind);

#[derive(Debug)]
enum Kind {
    Cdp(Cdp),
    Juggler(Juggler),
}

impl Driver {
    /// Waits until the browser answers.
    pub async fn connect(
        channel: Channel,
        language: Language,
        patience: Duration,
    ) -> Result<Self, DriveError> {
        Ok(Self(match language {
            Language::Cdp => Kind::Cdp(Cdp::connect(channel, patience).await?),
            Language::Juggler => Kind::Juggler(Juggler::connect(channel, patience).await?),
        }))
    }

    /// Opens an empty page with the address of a real site and evaluates `script` there. The
    /// script is an expression; a promise is waited for. The site does not exist: the browser is
    /// answered from here, and nothing goes to the network.
    pub async fn ask_a_page(&self, script: &str, patience: Duration) -> Result<Value, DriveError> {
        match &self.0 {
            Kind::Cdp(cdp) => cdp.ask_a_page(script, patience).await,
            Kind::Juggler(juggler) => juggler.ask_a_page(script, patience).await,
        }
    }

    pub async fn close(&self) -> Result<(), DriveError> {
        match &self.0 {
            Kind::Cdp(cdp) => cdp.close().await,
            Kind::Juggler(juggler) => juggler.close().await,
        }
    }
}
