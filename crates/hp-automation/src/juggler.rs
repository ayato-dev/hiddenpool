//! The protocol of Firefox as Playwright knows it. It is strict: a field it does not know is an
//! error.

use std::time::Duration;

use hp_platform::process::Channel;
use serde_json::{Value, json};

use crate::wire::{DriveError, Wire, until};
use crate::{BODY, PAGE};

const ANSWERS_IN: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub struct Juggler(Wire);

impl Juggler {
    pub async fn connect(channel: Channel, patience: Duration) -> Result<Self, DriveError> {
        let wire = Wire::new(channel);
        let enable = json!({ "attachToDefaultContext": true });
        wire.call(None, "Browser.enable", enable, patience).await?;
        Ok(Self(wire))
    }

    pub async fn ask_a_page(&self, script: &str, patience: Duration) -> Result<Value, DriveError> {
        let mut events = self.0.events();
        let page = self
            .0
            .call(None, "Browser.newPage", json!({}), ANSWERS_IN)
            .await?;
        let target = page["targetId"].clone();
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
        let world = self.go_to_the_page(&session, frame).await?;
        let evaluate = json!({
            "executionContextId": world,
            "expression": script,
            "returnByValue": true,
        });
        let mut answer = self
            .0
            .call(Some(&session), "Runtime.evaluate", evaluate, patience)
            .await?;
        if let Some(failure) = answer.get("exceptionDetails") {
            let reason = failure["text"].as_str().unwrap_or("?");
            return Err(DriveError::Script(reason.to_owned()));
        }
        Ok(answer["result"]["value"].take())
    }

    /// Answers with the world scripts of the page live in.
    async fn go_to_the_page(&self, session: &str, frame: Value) -> Result<Value, DriveError> {
        let ask = |method, params| self.0.call(Some(session), method, params, ANSWERS_IN);
        let mut events = self.0.events();
        let intercept = json!({ "enabled": true });
        ask("Network.setRequestInterception", intercept).await?;
        let answer = async {
            let request = until(&mut events, "a request", ANSWERS_IN, |event| {
                let is_ours = event.method == "Network.requestWillBeSent"
                    && event.session.as_deref() == Some(session)
                    && event.params["url"] == PAGE;
                is_ours.then(|| event.params["requestId"].clone())
            });
            let answer = json!({
                "requestId": request.await?,
                "status": 200,
                "statusText": "OK",
                "headers": [{ "name": "Content-Type", "value": "text/html" }],
                "base64body": BODY,
            });
            ask("Network.fulfillInterceptedRequest", answer).await?;
            let mut world = Value::Null;
            until(&mut events, "a page", ANSWERS_IN, |event| {
                if event.session.as_deref() != Some(session) {
                    return None;
                }
                let params = &event.params;
                match event.method.as_str() {
                    "Runtime.executionContextCreated" if params["auxData"]["frameId"] == frame => {
                        world = params["executionContextId"].clone();
                    }
                    "Page.eventFired" if params["name"] == "load" => return Some(world.clone()),
                    _ => {}
                }
                None
            })
            .await
        };
        let page = json!({ "frameId": frame, "url": PAGE });
        let (_, world) = tokio::try_join!(ask("Page.navigate", page), answer)?;
        Ok(world)
    }

    pub async fn close(&self) -> Result<(), DriveError> {
        self.0
            .call(None, "Browser.close", json!({}), ANSWERS_IN)
            .await
            .map(|_| ())
    }
}
