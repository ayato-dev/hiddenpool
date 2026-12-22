//! The protocol of Chromium. `Runtime.enable` is never called: pages can notice it.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::wire::{DriveError, Wire, until};
use crate::{ANSWERS_IN, EMPTY, EMPTY_BODY, TALLEST, text};

/// Seen by nobody but us.
const WORLD: &str = "hp";

pub async fn greet(wire: &Wire, patience: Duration) -> Result<(), DriveError> {
    let greeted = wire.call(None, "Browser.getVersion", json!({}), patience);
    greeted.await.map(|_| ())
}

#[derive(Debug)]
pub struct Page {
    wire: Arc<Wire>,
    session: String,
}

impl Page {
    pub async fn open(wire: Arc<Wire>) -> Result<Self, DriveError> {
        let ask = |method, params| wire.call(None, method, params, ANSWERS_IN);
        let page = json!({ "url": "about:blank" });
        let page = ask("Target.createTarget", page).await?;
        let attach = json!({ "targetId": page["targetId"], "flatten": true });
        let attached = ask("Target.attachToTarget", attach).await?;
        let session = text(&attached["sessionId"])?;
        let page = Self { wire, session };
        page.ask("Page.enable", json!({})).await?;
        Ok(page)
    }

    async fn ask(&self, method: &str, params: Value) -> Result<Value, DriveError> {
        let session = Some(self.session.as_str());
        self.wire.call(session, method, params, ANSWERS_IN).await
    }

    pub async fn go(&self, address: &str, patience: Duration) -> Result<(), DriveError> {
        let mut events = self.wire.events();
        let went = self.ask("Page.navigate", json!({ "url": address })).await?;
        if let Some(problem) = went["errorText"].as_str() {
            return Err(DriveError::NotThere(problem.to_owned()));
        }
        until(&mut events, address, patience, |event| {
            let is_ours = event.method == "Page.loadEventFired"
                && event.session.as_deref() == Some(&self.session);
            is_ours.then_some(())
        })
        .await
    }

    pub async fn go_nowhere(&self) -> Result<(), DriveError> {
        let mut events = self.wire.events();
        let ours = json!({ "patterns": [{ "urlPattern": format!("{EMPTY}*") }] });
        self.ask("Fetch.enable", ours).await?;
        let answer = async {
            let request = until(&mut events, "a request", ANSWERS_IN, |event| {
                let is_ours = event.method == "Fetch.requestPaused"
                    && event.session.as_deref() == Some(&self.session);
                is_ours.then(|| event.params["requestId"].clone())
            });
            let answer = json!({
                "requestId": request.await?,
                "responseCode": 200,
                "responseHeaders": [{ "name": "Content-Type", "value": "text/html" }],
                "body": EMPTY_BODY,
            });
            self.ask("Fetch.fulfillRequest", answer).await.map(|_| ())
        };
        tokio::try_join!(self.go(EMPTY, ANSWERS_IN), answer).map(|_| ())
    }

    pub async fn evaluate(&self, script: &str, patience: Duration) -> Result<Value, DriveError> {
        let tree = self.ask("Page.getFrameTree", json!({})).await?;
        let world = json!({
            "frameId": tree["frameTree"]["frame"]["id"],
            "worldName": WORLD,
        });
        let world = self.ask("Page.createIsolatedWorld", world).await?;
        let evaluate = json!({
            "expression": script,
            "contextId": world["executionContextId"],
            "awaitPromise": true,
            "returnByValue": true,
        });
        let session = Some(self.session.as_str());
        let answer = self
            .wire
            .call(session, "Runtime.evaluate", evaluate, patience);
        let mut answer = answer.await?;
        if let Some(failure) = answer.get("exceptionDetails") {
            let reason = failure["exception"]["description"].as_str();
            let reason = reason.or(failure["text"].as_str()).unwrap_or("?");
            return Err(DriveError::Script(reason.to_owned()));
        }
        Ok(answer["result"]["value"].take())
    }

    pub async fn picture(&self) -> Result<String, DriveError> {
        let metrics = self.ask("Page.getLayoutMetrics", json!({})).await?;
        let size = &metrics["cssContentSize"];
        let height = size["height"].as_f64().unwrap_or(0.).min(TALLEST);
        let clip = json!({ "x": 0, "y": 0, "width": size["width"], "height": height, "scale": 1 });
        let take = json!({ "format": "png", "captureBeyondViewport": true, "clip": clip });
        text(&self.ask("Page.captureScreenshot", take).await?["data"])
    }
}
