//! Replies of finished requests that change something, so a repeated `request_id` gets the same
//! answer and changes nothing twice (01 §4.5).

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use hp_domain::command::{Caller, Reply};
use hp_domain::id::{AgentId, RequestId};
use tokio::time::Instant;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum CallerKey {
    Ui,
    Cli,
    Mcp(AgentId),
    System,
}

/// The pair (caller, `request_id`): two callers never see each other's replies.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    caller: CallerKey,
    request_id: RequestId,
}

impl CacheKey {
    #[must_use]
    pub fn new(caller: &Caller, request_id: RequestId) -> Self {
        let caller = match caller {
            Caller::Ui => CallerKey::Ui,
            Caller::Cli => CallerKey::Cli,
            Caller::Mcp { agent_id, .. } => CallerKey::Mcp(*agent_id),
            Caller::System => CallerKey::System,
        };
        Self { caller, request_id }
    }
}

#[derive(Debug)]
struct Slot {
    seq: u64,
    at: Instant,
    reply: Reply,
}

/// Bounded in both age and size; the oldest entry goes first.
#[derive(Debug)]
pub struct RequestCache {
    ttl: Duration,
    cap: usize,
    next_seq: u64,
    slots: HashMap<CacheKey, Slot>,
    /// Insertion order, which is also age order.
    order: BTreeMap<u64, CacheKey>,
}

impl RequestCache {
    #[must_use]
    pub fn new(ttl: Duration, cap: usize) -> Self {
        Self {
            ttl,
            cap,
            next_seq: 0,
            slots: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    pub fn get(&mut self, key: &CacheKey) -> Option<Reply> {
        let slot = self.slots.get(key)?;
        if slot.at.elapsed() >= self.ttl {
            self.remove(key);
            return None;
        }
        Some(slot.reply.clone())
    }

    pub fn insert(&mut self, key: CacheKey, reply: Reply) {
        if self.cap == 0 {
            return;
        }
        self.remove(&key);
        self.drop_expired();
        let seq = self.next_seq;
        self.next_seq += 1;
        self.order.insert(seq, key.clone());
        self.slots.insert(
            key,
            Slot {
                seq,
                at: Instant::now(),
                reply,
            },
        );
        while self.slots.len() > self.cap {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            self.slots.remove(&oldest);
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    fn remove(&mut self, key: &CacheKey) {
        if let Some(slot) = self.slots.remove(key) {
            self.order.remove(&slot.seq);
        }
    }

    fn drop_expired(&mut self) {
        while let Some((_, key)) = self.order.first_key_value() {
            let expired = self
                .slots
                .get(key)
                .is_none_or(|slot| slot.at.elapsed() >= self.ttl);
            if !expired {
                break;
            }
            if let Some((_, key)) = self.order.pop_first() {
                self.slots.remove(&key);
            }
        }
    }
}
