//! The protocol of Firefox as Playwright knows it. It is strict: a field it does not know is an
//! error. Scripts live in a world of their own without asking for it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use hp_domain::page::{Dialog, DialogKind, MouseButton, Point, Stage, Travel};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

use crate::keys::Key;
use crate::link::{Frame, Link, Modifiers, Mouse, Move};
use crate::tab::{State, Tab, Tabs, View};
use crate::wire::{Event, Wire};
use crate::{ANSWERS_IN, DriveError, EMPTY, EMPTY_BODY, text};

pub async fn greet(wire: &Wire, patience: Duration) -> Result<(), DriveError> {
    let enable = json!({ "attachToDefaultContext": true });
    let greeted = wire.call(None, "Browser.enable", enable, patience);
    greeted.await.map(|_| ())
}

/// The target of the new tab.
pub async fn open(wire: &Wire) -> Result<String, DriveError> {
    let page = wire.call(None, "Browser.newPage", json!({}), ANSWERS_IN);
    text(&page.await?["targetId"])
}

#[derive(Debug, Clone)]
struct Known {
    id: String,
    around: Option<String>,
    address: String,
    /// Where scripts of the frame live now. Every document gives another one.
    world: Option<String>,
}

#[derive(Debug)]
pub struct Page {
    wire: Arc<Wire>,
    session: String,
    frames: watch::Sender<Vec<Known>>,
    /// The question that is open now.
    dialog: watch::Sender<Option<String>>,
}

impl Page {
    async fn ask(&self, method: &str, params: Value) -> Result<Value, DriveError> {
        let session = Some(self.session.as_str());
        self.wire.call(session, method, params, ANSWERS_IN).await
    }

    fn main(&self) -> String {
        let frames = self.frames.borrow();
        let main = frames.iter().find(|frame| frame.around.is_none());
        main.map_or_else(String::new, |frame| frame.id.clone())
    }

    #[allow(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "the other language has to ask"
    )]
    pub async fn frames(&self) -> Result<Vec<Frame>, DriveError> {
        let known = self.frames.borrow().clone();
        let mut frames: Vec<Frame> = Vec::new();
        for frame in known {
            let place = |id: &String| frames.iter().position(|frame| frame.id == *id);
            let around = frame.around.as_ref().and_then(place);
            if around.is_none() && !frames.is_empty() {
                continue;
            }
            frames.push(Frame {
                id: frame.id,
                session: self.session.clone(),
                around,
                address: frame.address,
            });
        }
        if frames.is_empty() {
            return Err(DriveError::Silent("a page".to_owned()));
        }
        Ok(frames)
    }

    async fn world(&self, id: &str) -> Result<String, DriveError> {
        let world = |frames: &Vec<Known>| {
            let frame = frames.iter().find(|frame| frame.id == id);
            frame.and_then(|frame| frame.world.clone())
        };
        let mut frames = self.frames.subscribe();
        let there_is_one = async {
            let frames = frames.wait_for(|frames| world(frames).is_some()).await;
            frames.ok().and_then(|frames| world(&frames))
        };
        let found = timeout(ANSWERS_IN, there_is_one).await;
        let found = found.map_err(|_| DriveError::Silent("a page".to_owned()))?;
        found.ok_or(DriveError::Gone)
    }

    pub async fn evaluate(
        &self,
        frame: &Frame,
        script: &str,
        patience: Duration,
    ) -> Result<Value, DriveError> {
        let evaluate = json!({
            "executionContextId": self.world(&frame.id).await?,
            "expression": script,
            "returnByValue": true,
        });
        let session = Some(self.session.as_str());
        let answer = self
            .wire
            .call(session, "Runtime.evaluate", evaluate, patience);
        result(answer.await?)
    }

    pub async fn owner(
        &self,
        frame: &Frame,
        around: &Frame,
        function: &str,
    ) -> Result<Value, DriveError> {
        let world = self.world(&around.id).await?;
        let adopt = json!({ "frameId": frame.id, "executionContextId": world });
        let owner = self.ask("Page.adoptNode", adopt).await?;
        let call = json!({
            "executionContextId": world,
            "functionDeclaration": function,
            "args": [{ "objectId": owner["remoteObject"]["objectId"] }],
            "returnByValue": true,
        });
        result(self.ask("Runtime.callFunction", call).await?)
    }

    /// Whether another document is to come.
    pub async fn go(&self, address: &str) -> Result<bool, DriveError> {
        let page = json!({ "frameId": self.main(), "url": address });
        match self.ask("Page.navigate", page).await {
            Ok(went) => Ok(!went["navigationId"].is_null()),
            Err(DriveError::Refused { reason, .. }) => Err(DriveError::NotThere(reason)),
            Err(other) => Err(other),
        }
    }

    /// `false`: there is nothing in that direction.
    pub async fn travel(&self, travel: Travel) -> Result<bool, DriveError> {
        let frame = json!({ "frameId": self.main() });
        let went = match travel {
            Travel::Back => self.ask("Page.goBack", frame).await?,
            Travel::Forward => self.ask("Page.goForward", frame).await?,
            Travel::Reload => return self.ask("Page.reload", json!({})).await.map(|_| true),
        };
        Ok(went["success"] == true)
    }

    pub async fn intercept(&self) -> Result<(), DriveError> {
        let intercept = json!({ "enabled": true });
        let asked = self.ask("Network.setRequestInterception", intercept);
        asked.await.map(|_| ())
    }

    async fn fulfill(&self, request: &Value) -> Result<(), DriveError> {
        let answer = json!({
            "requestId": request["requestId"],
            "status": 200,
            "statusText": "OK",
            "headers": [{ "name": "Content-Type", "value": "text/html" }],
            "base64body": EMPTY_BODY,
        });
        let answered = self.ask("Network.fulfillInterceptedRequest", answer);
        answered.await.map(|_| ())
    }

    pub async fn mouse(&self, mouse: Mouse) -> Result<(), DriveError> {
        let button = match mouse.button {
            None | Some(MouseButton::Left) => 0,
            Some(MouseButton::Middle) => 1,
            Some(MouseButton::Right) => 2,
        };
        let kind = match mouse.what {
            Move::Along => "mousemove",
            Move::Down => "mousedown",
            Move::Up => "mouseup",
        };
        let event = json!({
            "type": kind,
            "button": button,
            "x": mouse.at.x,
            "y": mouse.at.y,
            "modifiers": mouse.modifiers.bits([1, 2, 8, 4]),
            "clickCount": mouse.clicks,
            "buttons": mouse.held,
        });
        self.ask("Page.dispatchMouseEvent", event).await.map(|_| ())
    }

    pub async fn wheel(&self, at: Point, right: f64, down: f64) -> Result<(), DriveError> {
        let event = json!({
            "x": at.x,
            "y": at.y,
            "deltaX": right,
            "deltaY": down,
            "deltaZ": 0,
            "modifiers": 0,
        });
        self.ask("Page.dispatchWheelEvent", event).await.map(|_| ())
    }

    /// The browser itself remembers which modifiers are down.
    pub async fn key(&self, key: &Key, is_down: bool, _: Modifiers) -> Result<(), DriveError> {
        // Firefox has numbers of its own for three keys.
        let number = match key.number {
            186 => 59,
            187 => 61,
            189 => 173,
            number => number,
        };
        let mut event = json!({
            "type": if is_down { "keydown" } else { "keyup" },
            "key": key.name,
            "code": key.code,
            "keyCode": number,
            "location": key.location,
            "repeat": false,
        });
        // It knows by itself what `Enter` types.
        if let Some(typed) = key.text.filter(|typed| is_down && *typed != '\r') {
            event["text"] = json!(typed);
        }
        self.ask("Page.dispatchKeyEvent", event).await.map(|_| ())
    }

    pub async fn paste(&self, text: &str) -> Result<(), DriveError> {
        let text = json!({ "text": text });
        self.ask("Page.insertText", text).await.map(|_| ())
    }

    /// The window of the page as JPEG, in BASE64.
    pub async fn picture(&self, view: &View) -> Result<String, DriveError> {
        let clip = json!({
            "x": view.left,
            "y": view.top,
            "width": view.width,
            "height": view.height,
        });
        let take = json!({ "mimeType": "image/jpeg", "quality": 80, "clip": clip });
        text(&self.ask("Page.screenshot", take).await?["data"])
    }

    pub async fn answer(&self, accept: bool, words: Option<&str>) -> Result<(), DriveError> {
        let dialog = self.dialog.borrow().clone();
        let mut answer = json!({ "dialogId": dialog.unwrap_or_default(), "accept": accept });
        if let Some(words) = words {
            answer["promptText"] = json!(words);
        }
        self.ask("Page.handleDialog", answer).await.map(|_| ())
    }

    pub async fn come_forward(&self) -> Result<(), DriveError> {
        self.ask("Page.bringToFront", json!({})).await.map(|_| ())
    }

    pub async fn close(&self) -> Result<(), DriveError> {
        let close = json!({ "runBeforeUnload": false });
        self.ask("Page.close", close).await.map(|_| ())
    }
}

fn result(mut answer: Value) -> Result<Value, DriveError> {
    if let Some(failure) = answer.get("exceptionDetails") {
        let reason = failure["text"].as_str().unwrap_or("?");
        return Err(DriveError::Script(reason.to_owned()));
    }
    Ok(answer["result"]["value"].take())
}

/// Keeps the list of tabs and what is known of each. Ends with the browser.
pub async fn follow(wire: Arc<Wire>, mut events: mpsc::UnboundedReceiver<Event>, tabs: Arc<Tabs>) {
    let mut open: HashMap<String, (Arc<Tab>, Arc<Link>)> = HashMap::new();
    while let Some(event) = events.recv().await {
        let params = &event.params;
        let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        match (event.method.as_str(), event.session.as_deref()) {
            ("Browser.attachedToTarget", None) => {
                let session = word(&params["sessionId"]);
                let link = Arc::new(Link::Juggler(Page {
                    wire: Arc::clone(&wire),
                    session: session.clone(),
                    frames: watch::Sender::default(),
                    dialog: watch::Sender::default(),
                }));
                let target = word(&params["targetInfo"]["targetId"]);
                let tab = tabs.make(target, Arc::clone(&link));
                open.insert(session, (tab, link));
            }
            ("Browser.detachedFromTarget", None) => {
                let session = params["sessionId"].as_str().unwrap_or_default();
                if let Some((tab, _)) = open.remove(session) {
                    tabs.remove(&tab);
                }
            }
            (method, Some(session)) => {
                let Some((tab, link)) = open.get(session) else {
                    continue;
                };
                let Link::Juggler(page) = &**link else {
                    continue;
                };
                match method {
                    // A tab is shown to others when it can be worked with.
                    "Page.ready" => {
                        let (tab, tabs) = (Arc::clone(tab), Arc::clone(&tabs));
                        tokio::spawn(async move {
                            tab.look_at_stage().await;
                            tabs.show(tab);
                        });
                    }
                    "Page.crashed" => tabs.remove(tab),
                    "Network.requestWillBeSent" if params["url"] == EMPTY => {
                        answer_from_here(link, params);
                    }
                    _ => {
                        page.hear(method, params);
                        let is_main = params["frameId"] == page.main().as_str();
                        tab.note(|state| hear(method, params, is_main, state));
                    }
                }
            }
            _ => {}
        }
    }
    tabs.clear();
}

fn answer_from_here(link: &Arc<Link>, request: &Value) {
    let (link, request) = (Arc::clone(link), request.clone());
    tokio::spawn(async move {
        if let Link::Juggler(page) = &*link
            && let Err(error) = page.fulfill(&request).await
        {
            tracing::warn!(%error, "a request stays without an answer");
        }
    });
}

impl Page {
    /// Frames and where their scripts live.
    fn hear(&self, method: &str, params: &Value) {
        let word = |value: &Value| value.as_str().map(str::to_owned);
        let id = &params["frameId"];
        match method {
            "Page.frameAttached" => {
                let frame = Known {
                    id: word(id).unwrap_or_default(),
                    around: word(&params["parentFrameId"]),
                    address: String::new(),
                    world: None,
                };
                self.frames.send_modify(|frames| {
                    frames.retain(|known| known.id != frame.id);
                    if frame.around.is_none() {
                        frames.clear();
                    }
                    frames.push(frame);
                });
            }
            "Page.frameDetached" => self
                .frames
                .send_modify(|frames| frames.retain(|known| known.id != *id)),
            "Page.navigationCommitted" => self.change(id, |frame| {
                frame.address = word(&params["url"]).unwrap_or_default();
            }),
            "Runtime.executionContextCreated" => {
                let about = &params["auxData"];
                if about["name"].as_str().is_none_or(str::is_empty) {
                    self.change(&about["frameId"], |frame| {
                        frame.world = word(&params["executionContextId"]);
                    });
                }
            }
            "Runtime.executionContextDestroyed" => self.frames.send_modify(|frames| {
                for frame in frames {
                    if frame.world == word(&params["executionContextId"]) {
                        frame.world = None;
                    }
                }
            }),
            "Runtime.executionContextsCleared" => self.frames.send_modify(|frames| {
                for frame in frames {
                    frame.world = None;
                }
            }),
            "Page.dialogOpened" => {
                self.dialog.send_replace(word(&params["dialogId"]));
            }
            _ => {}
        }
    }

    fn change(&self, id: &Value, change: impl FnOnce(&mut Known)) {
        self.frames.send_modify(|frames| {
            if let Some(frame) = frames.iter_mut().find(|frame| frame.id == *id) {
                change(frame);
            }
        });
    }
}

fn hear(method: &str, params: &Value, is_main: bool, state: &mut State) {
    match method {
        "Page.navigationStarted" if is_main => state.is_moving = true,
        "Page.navigationAborted" if is_main => {
            state.is_moving = false;
            state.failure = params["errorText"].as_str().map(str::to_owned);
        }
        "Page.navigationCommitted" if is_main => {
            state.begin(params["url"].as_str().unwrap_or_default());
        }
        "Page.sameDocumentNavigation" if is_main => {
            if let Some(address) = params["url"].as_str() {
                address.clone_into(&mut state.address);
            }
        }
        "Page.eventFired" if is_main => {
            state.stage = match params["name"].as_str() {
                Some("load") => Stage::Loaded,
                _ => state.stage.max(Stage::Ready),
            };
        }
        "Page.dialogOpened" => {
            state.dialog = Some(Dialog {
                kind: match params["type"].as_str() {
                    Some("confirm") => DialogKind::Confirm,
                    Some("prompt") => DialogKind::Prompt,
                    Some("beforeunload") => DialogKind::BeforeUnload,
                    _ => DialogKind::Alert,
                },
                message: params["message"].as_str().unwrap_or_default().to_owned(),
            });
        }
        "Page.dialogClosed" => state.dialog = None,
        _ => {}
    }
}
