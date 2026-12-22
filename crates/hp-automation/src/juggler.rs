//! The protocol of Firefox as Playwright knows it. It is strict: a field it does not know is an
//! error.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::wire::{DriveError, Event, Wire, until};
use crate::{ANSWERS_IN, EMPTY, EMPTY_BODY, TALLEST, text};

pub async fn greet(wire: &Wire, patience: Duration) -> Result<(), DriveError> {
    let enable = json!({ "attachToDefaultContext": true });
    let greeted = wire.call(None, "Browser.enable", enable, patience);
    greeted.await.map(|_| ())
}

#[derive(Debug)]
pub struct Page {
    wire: Arc<Wire>,
    session: String,
    frame: Value,
    /// Where scripts of the page live now. Every navigation gives another one.
    world: watch::Receiver<Value>,
    listener: JoinHandle<()>,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.listener.abort();
    }
}

impl Page {
    pub async fn open(wire: Arc<Wire>) -> Result<Self, DriveError> {
        let mut events = wire.events();
        let page = wire.call(None, "Browser.newPage", json!({}), ANSWERS_IN);
        let target = page.await?["targetId"].take();
        let session = until(&mut events, "a page", ANSWERS_IN, |event| {
            let is_ours = event.method == "Browser.attachedToTarget"
                && event.params["targetInfo"]["targetId"] == target;
            is_ours.then(|| event.params["sessionId"].as_str().map(str::to_owned))?
        })
        .await?;
        let frame = until(&mut events, "a frame", ANSWERS_IN, |event| {
            let is_ours =
                event.method == "Page.frameAttached" && event.session.as_deref() == Some(&session);
            is_ours.then(|| event.params["frameId"].clone())
        })
        .await?;
        let (tell, world) = watch::channel(Value::Null);
        let listener = tokio::spawn(follow(events, session.clone(), frame.clone(), tell));
        Ok(Self {
            wire,
            session,
            frame,
            world,
            listener,
        })
    }

    async fn ask(&self, method: &str, params: Value) -> Result<Value, DriveError> {
        let session = Some(self.session.as_str());
        self.wire.call(session, method, params, ANSWERS_IN).await
    }

    pub async fn go(&self, address: &str, patience: Duration) -> Result<(), DriveError> {
        let mut events = self.wire.events();
        let page = json!({ "frameId": self.frame, "url": address });
        self.ask("Page.navigate", page).await?;
        let is_ours = |event: &Event| {
            event.session.as_deref() == Some(&self.session) && event.params["frameId"] == self.frame
        };
        let loaded = until(&mut events, address, patience, |event| {
            match event.method.as_str() {
                _ if !is_ours(event) => None,
                "Page.eventFired" => (event.params["name"] == "load").then_some(Ok(())),
                "Page.navigationAborted" => {
                    let problem = event.params["errorText"].as_str().unwrap_or("?");
                    Some(Err(DriveError::NotThere(problem.to_owned())))
                }
                _ => None,
            }
        });
        loaded.await?
    }

    pub async fn go_nowhere(&self) -> Result<(), DriveError> {
        let mut events = self.wire.events();
        let intercept = json!({ "enabled": true });
        self.ask("Network.setRequestInterception", intercept)
            .await?;
        let answer = async {
            let request = until(&mut events, "a request", ANSWERS_IN, |event| {
                let is_ours = event.method == "Network.requestWillBeSent"
                    && event.session.as_deref() == Some(&self.session)
                    && event.params["url"] == EMPTY;
                is_ours.then(|| event.params["requestId"].clone())
            });
            let answer = json!({
                "requestId": request.await?,
                "status": 200,
                "statusText": "OK",
                "headers": [{ "name": "Content-Type", "value": "text/html" }],
                "base64body": EMPTY_BODY,
            });
            let answered = self.ask("Network.fulfillInterceptedRequest", answer);
            answered.await.map(|_| ())
        };
        tokio::try_join!(self.go(EMPTY, ANSWERS_IN), answer).map(|_| ())
    }

    pub async fn evaluate(&self, script: &str, patience: Duration) -> Result<Value, DriveError> {
        let mut world = self.world.clone();
        let there_is_one = async {
            let world = world.wait_for(|world| !world.is_null()).await;
            world.map(|world| world.clone())
        };
        let world = timeout(ANSWERS_IN, there_is_one).await;
        let world = world.map_err(|_| DriveError::Silent("a page".to_owned()))?;
        let world = world.map_err(|_| DriveError::Gone)?;
        let evaluate = json!({
            "executionContextId": world,
            "expression": script,
            "returnByValue": true,
        });
        let session = Some(self.session.as_str());
        let answer = self
            .wire
            .call(session, "Runtime.evaluate", evaluate, patience);
        let mut answer = answer.await?;
        if let Some(failure) = answer.get("exceptionDetails") {
            let reason = failure["text"].as_str().unwrap_or("?");
            return Err(DriveError::Script(reason.to_owned()));
        }
        Ok(answer["result"]["value"].take())
    }

    pub async fn picture(&self) -> Result<String, DriveError> {
        let size = "[document.documentElement.scrollWidth, document.documentElement.scrollHeight]";
        let size = self.evaluate(size, ANSWERS_IN).await?;
        let height = size[1].as_f64().unwrap_or(0.).min(TALLEST);
        let clip = json!({ "x": 0, "y": 0, "width": size[0], "height": height });
        let take = json!({ "mimeType": "image/png", "clip": clip });
        text(&self.ask("Page.screenshot", take).await?["data"])
    }
}

/// Tells in which world the scripts of the page live.
async fn follow(
    mut events: broadcast::Receiver<Event>,
    session: String,
    frame: Value,
    world: watch::Sender<Value>,
) {
    loop {
        let event = match events.recv().await {
            Ok(event) if event.session.as_deref() == Some(&session) => event,
            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        let params = &event.params;
        match event.method.as_str() {
            "Runtime.executionContextCreated" if params["auxData"]["frameId"] == frame => {
                world.send_replace(params["executionContextId"].clone());
            }
            "Runtime.executionContextDestroyed" => {
                world.send_if_modified(|world| {
                    let is_ours = *world == params["executionContextId"];
                    if is_ours {
                        *world = Value::Null;
                    }
                    is_ours
                });
            }
            "Runtime.executionContextsCleared" => {
                world.send_replace(Value::Null);
            }
            _ => {}
        }
    }
}
