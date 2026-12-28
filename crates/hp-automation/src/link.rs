//! What can be asked of a page in either language.

use std::sync::Arc;
use std::time::Duration;

use hp_domain::page::{Modifier, MouseButton, Point, Travel};
use serde_json::Value;

use crate::keys::Key;
use crate::tab::View;
use crate::{DriveError, cdp, juggler};

/// A page, or a page inside of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub id: String,
    /// Through which session it is spoken to, where that matters.
    pub session: String,
    /// The place of the frame around it in the same list; `None` for the page itself.
    pub around: Option<usize>,
    pub address: String,
}

/// The keys that change what others do.
#[allow(
    clippy::struct_excessive_bools,
    reason = "four keys, each up or down by itself"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub alt: bool,
    pub control: bool,
    pub meta: bool,
    pub shift: bool,
}

impl Modifiers {
    pub fn set(&mut self, modifier: Modifier, is_down: bool) {
        *match modifier {
            Modifier::Alt => &mut self.alt,
            Modifier::Control => &mut self.control,
            Modifier::Meta => &mut self.meta,
            Modifier::Shift => &mut self.shift,
        } = is_down;
    }

    /// Every language has numbers of its own for `Alt`, `Control`, `Meta` and `Shift`.
    pub fn bits(self, [alt, control, meta, shift]: [u8; 4]) -> u8 {
        let held = [
            (self.alt, alt),
            (self.control, control),
            (self.meta, meta),
            (self.shift, shift),
        ];
        held.iter()
            .filter(|(is_down, _)| *is_down)
            .map(|(_, bit)| bit)
            .sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Along,
    Down,
    Up,
}

#[derive(Debug, Clone, Copy)]
pub struct Mouse {
    pub what: Move,
    pub at: Point,
    /// The one that goes down or up, or is held along the way.
    pub button: Option<MouseButton>,
    /// All that are down now: 1 is the left one, 2 the right one, 4 the middle one.
    pub held: u8,
    pub clicks: u8,
    pub modifiers: Modifiers,
}

#[derive(Debug)]
pub enum Link {
    Cdp(cdp::Page),
    Juggler(juggler::Page),
}

macro_rules! either {
    // In a box: these are at the bottom of everything, and what waits for them stays small.
    ($link:expr, $page:ident => $work:expr) => {
        match $link {
            Link::Cdp($page) => Box::pin($work).await,
            Link::Juggler($page) => Box::pin($work).await,
        }
    };
}

impl Link {
    /// The page itself comes first, and every frame after the one around it.
    pub async fn frames(&self) -> Result<Vec<Frame>, DriveError> {
        either!(self, page => page.frames())
    }

    /// The script is an expression; a promise is waited for.
    pub async fn evaluate(
        &self,
        frame: &Frame,
        script: &str,
        patience: Duration,
    ) -> Result<Value, DriveError> {
        either!(self, page => page.evaluate(frame, script, patience))
    }

    /// What the `function` tells of the element that `frame` sits in.
    pub async fn owner(
        &self,
        frame: &Frame,
        around: &Frame,
        function: &str,
    ) -> Result<Value, DriveError> {
        either!(self, page => page.owner(frame, around, function))
    }

    /// Whether another document is to come.
    pub async fn go(&self, address: &str) -> Result<bool, DriveError> {
        either!(self, page => page.go(address))
    }

    /// `false`: there is nothing in that direction.
    pub async fn travel(&self, travel: Travel) -> Result<bool, DriveError> {
        either!(self, page => page.travel(travel))
    }

    /// From now on [`crate::EMPTY`] is answered from here.
    pub async fn intercept(&self) -> Result<(), DriveError> {
        either!(self, page => page.intercept())
    }

    /// The headers of the last request for it. Nothing from Firefox: no page can ask it for more.
    pub fn asked(&self) -> Value {
        match self {
            Self::Cdp(page) => page.asked(),
            Self::Juggler(_) => Value::Null,
        }
    }

    pub async fn mouse(&self, mouse: Mouse) -> Result<(), DriveError> {
        either!(self, page => page.mouse(mouse))
    }

    /// To the person, when nothing is done with it any more.
    pub fn give_mouse_back(&self) {
        if let Self::Cdp(page) = self {
            page.give_mouse_back();
        }
    }

    /// In pixels: to the right and down.
    pub async fn wheel(&self, at: Point, right: f64, down: f64) -> Result<(), DriveError> {
        either!(self, page => page.wheel(at, right, down))
    }

    pub async fn key(
        &self,
        key: &Key,
        is_down: bool,
        modifiers: Modifiers,
    ) -> Result<(), DriveError> {
        either!(self, page => page.key(key, is_down, modifiers))
    }

    /// All at once, as from a clipboard.
    pub async fn paste(&self, text: &str) -> Result<(), DriveError> {
        either!(self, page => page.paste(text))
    }

    /// What can be seen of the page, as JPEG in BASE64.
    pub async fn picture(&self, view: &View) -> Result<String, DriveError> {
        either!(self, page => page.picture(view))
    }

    pub async fn answer(&self, accept: bool, words: Option<&str>) -> Result<(), DriveError> {
        either!(self, page => page.answer(accept, words))
    }

    pub async fn come_forward(&self) -> Result<(), DriveError> {
        either!(self, page => page.come_forward())
    }

    pub async fn close(&self) -> Result<(), DriveError> {
        either!(self, page => page.close())
    }

    /// Answers a request for [`crate::EMPTY`]. Whoever has heard of it goes on at once.
    pub fn answer_from_here(self: &Arc<Self>, request: &Value) {
        let (link, request) = (Arc::clone(self), request.clone());
        tokio::spawn(async move {
            let answered: Result<(), DriveError> = either!(&*link, page => page.fulfill(&request));
            if let Err(error) = answered {
                tracing::warn!(%error, "a request stays without an answer");
            }
        });
    }
}
