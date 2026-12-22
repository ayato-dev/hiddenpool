//! The protocol of Firefox as Playwright knows it. It is strict: a field it does not know is an
//! error.

use std::time::Duration;

use hp_platform::process::Channel;
use serde_json::{Value, json};

use crate::wire::{DriveError, Wire, until};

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
        let world = until(&mut events, "a world", ANSWERS_IN, |event| {
            let is_ours = event.method == "Runtime.executionContextCreated"
                && event.session.as_deref() == Some(&session);
            is_ours.then(|| event.params["executionContextId"].clone())
        })
        .await?;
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

    pub async fn close(&self) -> Result<(), DriveError> {
        self.0
            .call(None, "Browser.close", json!({}), ANSWERS_IN)
            .await
            .map(|_| ())
    }
}
