//! Speaks to a browser that was started with a channel (06 §8–§10): CDP to `AliasMode`, Juggler
//! to Camoucat. No port of the computer is opened for it, and scripts live beside the pages, so
//! that these do not notice.

mod act;
mod cdp;
mod cookies;
mod hand;
mod juggler;
mod keys;
mod link;
mod picture;
mod tab;
mod wire;

use std::sync::Arc;
use std::time::Duration;

use hp_domain::identity::PhoneView;
use hp_domain::page::{Dialog, ElementId, Named, TabId};
use hp_platform::process::Channel;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng as _;
use serde_json::Value;
use tokio::task::JoinHandle;

pub use act::Click;
pub use cookies::Jar;
pub use picture::Picture;
pub use tab::{Tab, View};

use hand::Hand;
use tab::Tabs;
use wire::Wire;

/// How long a browser that works may think about something small.
const ANSWERS_IN: Duration = Duration::from_secs(20);
const MAKES_A_TAB_IN: Duration = Duration::from_secs(5);
/// Browsers tell much only to pages of `https`. Names in `.invalid` belong to nobody.
const EMPTY: &str = "https://page.invalid/";
/// `<!doctype html><title></title><body></body>`
const EMPTY_BODY: &str = "PCFkb2N0eXBlIGh0bWw+PHRpdGxlPjwvdGl0bGU+PGJvZHk+PC9ib2R5Pg==";

/// Why something with a page did not work. An agent reads these words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DriveError {
    #[error("the browser does not listen any more")]
    Gone,
    #[error("no answer in time: {0}")]
    Silent(String),
    #[error("the browser refuses {method}: {reason}")]
    Refused { method: String, reason: String },
    #[error("the answer of the browser makes no sense: {0}")]
    Nonsense(&'static str),
    #[error("the script failed: {0}")]
    Script(String),
    #[error("the page does not open: {0}")]
    NotThere(String),
    #[error("the tab is closed")]
    Closed,
    #[error("the page asks something and waits: {:?} {:?}", .0.kind, .0.message)]
    Asks(Dialog),
    #[error("the page does not ask anything")]
    NoQuestion,
    #[error("{0} is not on the page any more: take a new snapshot")]
    Stale(ElementId),
    #[error("nothing on the page matches {0:?}")]
    NoMatch(String),
    #[error("{0} cannot be seen")]
    Hidden(String),
    #[error("something else lies over it: {0}")]
    Covered(Named),
    #[error("{0} is disabled")]
    Disabled(Named),
    #[error("nothing can be typed into {0}")]
    NotEditable(Named),
    #[error("{0} is not a list of options")]
    NotAList(Named),
    #[error("the list has no option {0:?} that can be chosen")]
    NoOption(String),
    #[error("there is no key {0:?}")]
    NoKey(String),
    #[error("what the person has copied is not for pages: write a text with page_type")]
    Clipboard,
}

/// Which language the browser of the channel speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Cdp,
    Juggler,
}

/// A browser at the other end of a channel. It closes when this value, its tabs and its [`Jar`]
/// are gone.
#[derive(Debug)]
pub struct Driver {
    wire: Arc<Wire>,
    language: Language,
    tabs: Arc<Tabs>,
    follower: JoinHandle<()>,
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.follower.abort();
        self.tabs.close();
    }
}

impl Driver {
    /// Waits until the browser answers. The `seed` makes its hand another one every time. Every
    /// tab gets the screen of the `phone`; only Chromium can do it.
    pub async fn connect(
        channel: Channel,
        language: Language,
        phone: Option<PhoneView>,
        seed: [u8; 32],
        patience: Duration,
    ) -> Result<Self, DriveError> {
        let (wire, events) = Wire::open(channel);
        let tabs = Arc::new(Tabs::new(Hand::new(ChaCha8Rng::from_seed(seed))));
        let (speaks, list) = (Arc::clone(&wire), Arc::clone(&tabs));
        let follower = match language {
            Language::Cdp => tokio::spawn(cdp::follow(speaks, events, list, phone.clone())),
            Language::Juggler => tokio::spawn(juggler::follow(speaks, events, list)),
        };
        let driver = Self {
            wire,
            language,
            tabs,
            follower,
        };
        match language {
            Language::Cdp => cdp::greet(&driver.wire, phone.as_ref(), patience).await?,
            Language::Juggler => juggler::greet(&driver.wire, patience).await?,
        }
        Ok(driver)
    }

    /// In the order they have been opened.
    #[must_use]
    pub fn tabs(&self) -> Vec<Arc<Tab>> {
        self.tabs.list()
    }

    #[must_use]
    pub fn tab(&self, id: TabId) -> Option<Arc<Tab>> {
        self.tabs().into_iter().find(|tab| tab.id() == id)
    }

    /// The first tab. A browser that has just opened may still be making it, and one that has
    /// lost all of its tabs gets a new one.
    pub async fn first_tab(&self) -> Result<Arc<Tab>, DriveError> {
        match self.tabs.first(MAKES_A_TAB_IN).await {
            Some(tab) => Ok(tab),
            None => self.open().await,
        }
    }

    /// Opens a new tab with nothing in it.
    pub async fn open(&self) -> Result<Arc<Tab>, DriveError> {
        let target = match self.language {
            Language::Cdp => cdp::open(&self.wire).await?,
            Language::Juggler => juggler::open(&self.wire).await?,
        };
        let tab = self.tabs.with_target(&target).await;
        tab.ok_or_else(|| DriveError::Silent("a new tab".to_owned()))
    }

    /// Opens the pages, the first of them in the tab that is there.
    pub async fn begin_with(&self, addresses: &[String]) -> Result<(), DriveError> {
        for (ix, address) in addresses.iter().enumerate() {
            let tab = if ix == 0 {
                self.first_tab().await?
            } else {
                self.open().await?
            };
            tab.set_out(address).await?;
        }
        Ok(())
    }

    /// Waits until the browser does not listen any more.
    pub async fn gone(&self) {
        self.wire.gone().await;
    }

    pub async fn close(&self) -> Result<(), DriveError> {
        let nothing = Value::Object(<_>::default());
        let closed = self.wire.call(None, "Browser.close", nothing, ANSWERS_IN);
        closed.await.map(|_| ())
    }
}

fn text(value: &Value) -> Result<String, DriveError> {
    let text = value.as_str().map(str::to_owned);
    text.ok_or(DriveError::Nonsense("a text is missing"))
}
