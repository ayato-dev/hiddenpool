//! What both languages have in common: JSON with a zero byte at the end of each message,
//! questions with numbers, and events between the answers.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hp_platform::process::Channel;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::{Mutex as AsyncMutex, broadcast, oneshot};
use tokio::task::JoinHandle;
use tokio::time::timeout;

/// A page may answer with a picture, but not with a film.
const LARGEST: u64 = 64 << 20;
const EVENTS: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DriveError {
    #[error("the browser does not listen any more")]
    Gone,
    #[error("the browser does not answer {0}")]
    Silent(String),
    #[error("the browser refuses {method}: {reason}")]
    Refused { method: String, reason: String },
    #[error("the answer of the browser makes no sense: {0}")]
    Nonsense(&'static str),
    #[error("the script failed: {0}")]
    Script(String),
    #[error("the page does not open: {0}")]
    NotThere(String),
}

/// Something the browser tells without being asked.
#[derive(Debug, Clone)]
pub struct Event {
    pub method: String,
    pub session: Option<String>,
    pub params: Value,
}

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

#[derive(Debug)]
pub struct Wire {
    to: AsyncMutex<NamedPipeServer>,
    waiting: Waiting,
    next: AtomicU64,
    events: broadcast::Sender<Event>,
    reader: JoinHandle<()>,
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Wire {
    /// Needs a runtime.
    pub fn new(channel: Channel) -> Self {
        let waiting = Waiting::default();
        let events = broadcast::Sender::new(EVENTS);
        let reader = tokio::spawn(read(channel.from, Arc::clone(&waiting), events.clone()));
        Self {
            to: AsyncMutex::new(channel.to),
            waiting,
            next: AtomicU64::new(1),
            events,
            reader,
        }
    }

    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        patience: Duration,
    ) -> Result<Value, DriveError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let (reply, answer) = oneshot::channel();
        lock(&self.waiting).insert(id, reply);
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        let asked = async {
            self.to.lock().await.write_all(&bytes).await?;
            Ok::<_, std::io::Error>(answer.await)
        };
        let answered = timeout(patience, asked).await;
        lock(&self.waiting).remove(&id);
        match answered {
            Ok(Ok(Ok(Ok(result)))) => Ok(result),
            Ok(Ok(Ok(Err(reason)))) => Err(DriveError::Refused {
                method: method.to_owned(),
                reason,
            }),
            Ok(Ok(Err(_)) | Err(_)) => Err(DriveError::Gone),
            Err(_) => Err(DriveError::Silent(method.to_owned())),
        }
    }
}

/// The first of the events that `wanted` finds something in.
pub async fn until<T>(
    events: &mut broadcast::Receiver<Event>,
    what: &str,
    patience: Duration,
    mut wanted: impl FnMut(&Event) -> Option<T>,
) -> Result<T, DriveError> {
    let look = async {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if let Some(found) = wanted(&event) {
                        return Ok(found);
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return Err(DriveError::Gone),
            }
        }
    };
    let found = timeout(patience, look).await;
    found.unwrap_or_else(|_| Err(DriveError::Silent(what.to_owned())))
}

/// Ends with the browser: whoever still waits hears that it is gone.
async fn read(from: NamedPipeServer, waiting: Waiting, events: broadcast::Sender<Event>) {
    let mut from = BufReader::new(from);
    let mut message = Vec::new();
    while let Ok(1..) = (&mut from).take(LARGEST).read_until(0, &mut message).await {
        if message.pop() != Some(0) {
            tracing::warn!("a message of a browser is too long");
            break;
        }
        match serde_json::from_slice::<Map<String, Value>>(&message) {
            Ok(told) => hear(told, &waiting, &events),
            Err(error) => tracing::warn!(%error, "a browser speaks nonsense"),
        }
        message.clear();
    }
    lock(&waiting).clear();
}

fn hear(mut told: Map<String, Value>, waiting: &Waiting, events: &broadcast::Sender<Event>) {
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

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}
