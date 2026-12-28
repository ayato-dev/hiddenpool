//! What has changed in the core, for whoever listens (01 §4.7).

use hp_domain::event::CoreEvent;
use tokio::sync::broadcast;

/// Whoever falls behind by more than this misses the oldest ones.
const CAPACITY: usize = 4096;

/// A cheap handle; clones share one channel.
#[derive(Debug, Clone)]
pub(crate) struct Events(broadcast::Sender<CoreEvent>);

impl Events {
    pub fn new() -> Self {
        Self(broadcast::Sender::new(CAPACITY))
    }

    /// Nobody listening is no error.
    pub fn tell(&self, event: CoreEvent) {
        let _ = self.0.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.0.subscribe()
    }
}
