//! Questions about our own address from a browser that cannot send names in datagrams.
//!
//! `AliasMode` would look the name of the server up by itself, past the proxy, and a site would
//! see whose servers of names this computer asks. So every name is [`NAMELESS`] for it, and
//! such a question goes to servers of ours: all of them give the same answer.

use std::collections::VecDeque;

use hp_domain::host::{Host, NAMELESS};

use crate::Target;
use crate::check::stun;

/// A page asks a few servers at once, and each of them a few times.
const REMEMBERED: usize = 64;

#[derive(Debug, Default)]
pub struct Nameless {
    asked: VecDeque<(stun::Transaction, u16)>,
}

impl Nameless {
    pub fn is(target: &Target) -> bool {
        target.host == Host::Ip(NAMELESS.into())
    }

    /// Whether the datagram is a question that any server answers. The port is where the
    /// browser believes to have sent it.
    pub fn remembers(&mut self, data: &[u8], port: u16) -> bool {
        let Some(id) = stun::question(data) else {
            return false;
        };
        if !self.asked.contains(&(id, port)) {
            self.asked.truncate(REMEMBERED - 1);
            self.asked.push_front((id, port));
        }
        true
    }

    /// Whom the browser expects this answer from, if it is one to its question.
    pub fn answers(&self, data: &[u8]) -> Option<Target> {
        let id = stun::answer(data)?;
        let (_, port) = self.asked.iter().find(|(asked, _)| *asked == id)?;
        Some(Target {
            host: Host::Ip(NAMELESS.into()),
            port: *port,
        })
    }
}
