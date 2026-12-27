//! What both languages have in common: JSON with a zero byte at the end of each message,
//! questions with numbers, and events between the answers.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hp_platform::pipe::ServerEnd;
use hp_platform::process::Channel;
use hp_platform::sync::lock;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::DriveError;

/// A page may answer with a picture, but not with a film.
const LARGEST: u64 = 64 << 20;

/// Something the browser tells without being asked.
#[derive(Debug, Clone)]
pub struct Event {
    pub method: String,
    pub session: Option<String>,
    pub params: Value,
}

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// A question. Nobody waits for its answer any more when it is dropped.
struct Asked<'a> {
    id: u64,
    waiting: &'a Waiting,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        lock(self.waiting).remove(&self.id);
    }
}

#[derive(Debug)]
pub struct Wire {
    /// Written by a task of its own: a question that nobody waits for any more must not stop in
    /// the middle of a message.
    to: mpsc::UnboundedSender<Vec<u8>>,
    waiting: Waiting,
    next: AtomicU64,
    gone: CancellationToken,
    workers: [JoinHandle<()>; 2],
}

impl Drop for Wire {
    fn drop(&mut self) {
        for worker in &self.workers {
            worker.abort();
        }
    }
}

impl Wire {
    /// Needs a runtime. The second value gives everything the browser tells, in its order.
    pub fn open(channel: Channel) -> (Arc<Self>, mpsc::UnboundedReceiver<Event>) {
        let waiting = Waiting::default();
        let gone = CancellationToken::new();
        let (tell, events) = mpsc::unbounded_channel();
        let (to, messages) = mpsc::unbounded_channel();
        let reader = {
            let (waiting, gone) = (Arc::clone(&waiting), gone.clone());
            tokio::spawn(async move {
                read(channel.from, &waiting, &tell).await;
                gone.cancel();
            })
        };
        let writer = tokio::spawn(write(channel.to, messages));
        let wire = Self {
            to,
            waiting,
            next: AtomicU64::new(1),
            gone,
            workers: [reader, writer],
        };
        (Arc::new(wire), events)
    }

    /// Waits until the browser does not listen any more.
    pub async fn gone(&self) {
        self.gone.cancelled().await;
    }

    fn send(
        &self,
        id: u64,
        session: Option<&str>,
        method: &str,
        params: &Value,
    ) -> Result<(), DriveError> {
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        self.to.send(bytes).map_err(|_| DriveError::Gone)
    }

    /// Says it and does not wait for an answer: a page that stands still gives none.
    pub fn tell(&self, session: &str, method: &str, params: &Value) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        // Whoever follows the browser hears of its end by itself.
        let _ = self.send(id, Some(session), method, params);
    }

    pub async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        patience: Duration,
    ) -> Result<Value, DriveError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        lock(&self.waiting).insert(id, reply);
        let _asked = Asked {
            id,
            waiting: &self.waiting,
        };
        self.send(id, session, method, &params)?;
        let answered = tokio::select! {
            biased;
            answered = timeout(patience, answer) => answered,
            () = self.gone.cancelled() => return Err(DriveError::Gone),
        };
        match answered {
            Ok(Ok(Ok(result))) => Ok(result),
            Ok(Ok(Err(reason))) => Err(DriveError::Refused {
                method: method.to_owned(),
                reason,
            }),
            Ok(Err(_)) => Err(DriveError::Gone),
            Err(_) => Err(DriveError::Silent(method.to_owned())),
        }
    }
}

async fn write(mut to: ServerEnd, mut messages: mpsc::UnboundedReceiver<Vec<u8>>) {
    while let Some(message) = messages.recv().await {
        // The reader hears of the end as well and tells everybody.
        if to.write_all(&message).await.is_err() {
            return;
        }
    }
}

/// Ends with the browser.
async fn read(from: ServerEnd, waiting: &Waiting, events: &mpsc::UnboundedSender<Event>) {
    let mut from = BufReader::new(from);
    let mut message = Vec::new();
    // Of a message that is too long.
    let mut is_rest = false;
    while let Ok(1..) = (&mut from).take(LARGEST).read_until(0, &mut message).await {
        let is_whole = message.pop() == Some(0);
        if !is_whole {
            tracing::warn!("a message of a browser is too long");
        } else if !is_rest {
            match serde_json::from_slice::<Map<String, Value>>(&message) {
                Ok(told) => hear(told, waiting, events),
                Err(error) => tracing::warn!(%error, "a browser speaks nonsense"),
            }
        }
        is_rest = !is_whole;
        message.clear();
    }
}

fn hear(mut told: Map<String, Value>, waiting: &Waiting, events: &mpsc::UnboundedSender<Event>) {
    if let Some(id) = told.get("id").and_then(Value::as_u64) {
        let answer = match told.remove("error") {
            Some(error) => Err(error["message"].as_str().unwrap_or("?").to_owned()),
            None => Ok(told.remove("result").unwrap_or(Value::Null)),
        };
        if let Some(reply) = lock(waiting).remove(&id) {
            // Whoever asked may have stopped waiting.
            let _ = reply.send(answer);
        }
        return;
    }
    let text = |value: Option<Value>| value.and_then(|value| value.as_str().map(str::to_owned));
    if let Some(method) = text(told.remove("method")) {
        let event = Event {
            method,
            session: text(told.remove("sessionId")),
            params: told.remove("params").unwrap_or(Value::Null),
        };
        // Nobody may be listening.
        let _ = events.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_question_nobody_waits_for_any_more_is_forgotten() {
        let (to, _questions) = mpsc::unbounded_channel();
        let nobody = || tokio::spawn(async {});
        let wire = Wire {
            to,
            waiting: Waiting::default(),
            next: AtomicU64::new(1),
            gone: CancellationToken::new(),
            workers: [nobody(), nobody()],
        };
        let asked = wire.call(None, "Page.enable", json!({}), Duration::from_secs(60));
        let left = timeout(Duration::from_millis(10), asked).await;
        assert!(left.is_err() && lock(&wire.waiting).is_empty());
        wire.gone.cancel();
        let asked = wire.call(None, "Page.enable", json!({}), Duration::from_secs(60));
        assert_eq!(asked.await, Err(DriveError::Gone));
        assert!(lock(&wire.waiting).is_empty());
    }
}
