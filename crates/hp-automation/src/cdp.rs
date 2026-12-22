//! The protocol of Chromium. `Runtime.enable` is never called: pages can notice it.

use std::time::Duration;

use hp_platform::process::Channel;
use serde_json::{Value, json};

use crate::wire::{DriveError, Wire, until};
use crate::{BODY, PAGE};

const ANSWERS_IN: Duration = Duration::from_secs(10);
/// Seen by nobody but us.
const WORLD: &str = "hp";

#[derive(Debug)]
pub struct Cdp(Wire);

impl Cdp {
    pub async fn connect(channel: Channel, patience: Duration) -> Result<Self, DriveError> {
        let wire = Wire::new(channel);
        wire.call(None, "Browser.getVersion", json!({}), patience)
            .await?;
        Ok(Self(wire))
    }

    async fn ask(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, DriveError> {
        self.0.call(session, method, params, ANSWERS_IN).await
    }

    pub async fn ask_a_page(&self, script: &str, patience: Duration) -> Result<Value, DriveError> {
        let page = json!({ "url": "about:blank" });
        let page = self.ask(None, "Target.createTarget", page).await?;
        let target = text(&page["targetId"])?;
        let attach = json!({ "targetId": target, "flatten": true });
        let attached = self.ask(None, "Target.attachToTarget", attach).await?;
        let session = text(&attached["sessionId"])?;
        let session = Some(session.as_str());
        let frame = self.go_to_the_page(session).await?;
        let world = json!({ "frameId": frame, "worldName": WORLD });
        let world = self.ask(session, "Page.createIsolatedWorld", world).await?;
        let evaluate = json!({
            "expression": script,
            "contextId": world["executionContextId"],
            "awaitPromise": true,
            "returnByValue": true,
        });
        let mut answer = self
            .0
            .call(session, "Runtime.evaluate", evaluate, patience)
            .await?;
        if let Some(failure) = answer.get("exceptionDetails") {
            let reason = failure["exception"]["description"].as_str();
            let reason = reason.or(failure["text"].as_str()).unwrap_or("?");
            return Err(DriveError::Script(reason.to_owned()));
        }
        let close = json!({ "targetId": target });
        // The answer is there; a page that stays open closes with the browser.
        let _ = self.ask(None, "Target.closeTarget", close).await;
        Ok(answer["result"]["value"].take())
    }

    /// Answers with the frame of the page.
    async fn go_to_the_page(&self, session: Option<&str>) -> Result<String, DriveError> {
        let mut events = self.0.events();
        self.ask(session, "Page.enable", json!({})).await?;
        let ours = json!({ "patterns": [{ "urlPattern": format!("{PAGE}*") }] });
        self.ask(session, "Fetch.enable", ours).await?;
        let answer = async {
            let request = until(&mut events, "a request", ANSWERS_IN, |event| {
                let is_ours =
                    event.method == "Fetch.requestPaused" && event.session.as_deref() == session;
                is_ours.then(|| event.params["requestId"].clone())
            });
            let answer = json!({
                "requestId": request.await?,
                "responseCode": 200,
                "responseHeaders": [{ "name": "Content-Type", "value": "text/html" }],
                "body": BODY,
            });
            self.ask(session, "Fetch.fulfillRequest", answer).await?;
            until(&mut events, "a page", ANSWERS_IN, |event| {
                let is_ours =
                    event.method == "Page.loadEventFired" && event.session.as_deref() == session;
                is_ours.then_some(())
            })
            .await
        };
        let navigate = self.ask(session, "Page.navigate", json!({ "url": PAGE }));
        let (went, ()) = tokio::try_join!(navigate, answer)?;
        text(&went["frameId"])
    }

    pub async fn close(&self) -> Result<(), DriveError> {
        self.ask(None, "Browser.close", json!({})).await.map(|_| ())
    }
}

fn text(value: &Value) -> Result<String, DriveError> {
    let text = value.as_str().map(str::to_owned);
    text.ok_or(DriveError::Nonsense("an id is missing"))
}
