//! The protocol of Chromium. `Runtime.enable` is never called: pages can notice it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use hp_domain::identity::PhoneView;
use hp_domain::page::{MouseButton, Point, Stage, Travel};
use hp_platform::sync::lock;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::keys::Key;
use crate::link::{Frame, Link, Mouse, Move};
use crate::tab::{State, Tab, Tabs};
use crate::wire::{Event, Wire};
use crate::{ANSWERS_IN, DriveError, EMPTY, EMPTY_BODY, text};

/// Seen by nobody but us.
const WORLD: &str = "hp";

/// How far a finger reaches around its middle: as far as the one the browser makes of a mouse.
const FINGER: f64 = 11.5;

pub async fn greet(
    wire: &Wire,
    phone: Option<&PhoneView>,
    patience: Duration,
) -> Result<(), DriveError> {
    let greeted = wire.call(None, "Browser.getVersion", json!({}), patience);
    greeted.await?;
    if let Some(phone) = phone {
        // Every new tab stands still until it has got the screen of the phone. Workers that
        // several pages share belong to none of them, so they are told of here as well.
        let kinds: &[&str] = if phone.iphone.is_some() {
            &["page", "shared_worker", "service_worker"]
        } else {
            &["page"]
        };
        let attach = attach(kinds, true);
        let attaches = wire.call(None, "Target.setAutoAttach", attach, ANSWERS_IN);
        attaches.await?;
    }
    let discover = json!({ "discover": true });
    let discovers = wire.call(None, "Target.setDiscoverTargets", discover, ANSWERS_IN);
    discovers.await.map(|_| ())
}

/// Takes away what Safari does not have, before any script of a page or a worker looks, and names
/// the graphics card in its words: the browser may need others.
/// The pages of extensions and of the browser itself need it. A worker that stands still has no
/// address yet, and asking for it would be the end of its process.
const NOT_IN_SAFARI: &str = r"(() => {
  if (globalThis.document && location.protocol.startsWith('chrome')) return;
  const known = Object.getPrototypeOf(navigator);
  for (const name of ['userAgentData', 'deviceMemory', 'getBattery', 'connection', 'keyboard',
    'usb', 'hid', 'serial', 'bluetooth', 'scheduling', 'managed', 'ink']) delete known[name];
  for (const name of ['chrome', 'NavigatorUAData', 'BatteryManager', 'NetworkInformation'])
    delete globalThis[name];
  const card = { 0x9245: 'Apple Inc.', 0x9246: 'Apple GPU' };
  for (const name of ['WebGLRenderingContext', 'WebGL2RenderingContext']) {
    const context = globalThis[name]?.prototype;
    if (!context) continue;
    context.getParameter = new Proxy(context.getParameter, {
      apply: (get, self, args) => {
        const told = Reflect.apply(get, self, args);
        return told && (card[args[0]] ?? told);
      },
    });
  }
  const vendor = Object.getOwnPropertyDescriptor(known, 'vendor');
  if (!vendor) return;
  vendor.get = new Proxy(vendor.get, {
    apply: (get, self, args) => (Reflect.apply(get, self, args), 'Apple Computer, Inc.'),
  });
  Object.defineProperty(known, 'vendor', vendor);
})()";

/// Gives a tab the screen of a phone and lets it go on. Nothing here waits for an answer: a tab
/// that stands still answers only after it has been let go, and then its page would have seen
/// the window of a computer for a moment.
fn dress(wire: &Wire, session: &str, phone: &PhoneView, stands_still: bool, address: &str) {
    let metrics = json!({
        "width": phone.page.width,
        "height": phone.page.height,
        "screenWidth": phone.screen.width,
        "screenHeight": phone.screen.height,
        "deviceScaleFactor": f64::from(phone.density) / 10_000.,
        "scale": f64::from(phone.zoom) / 100.,
        // Otherwise only a piece as large as the page would be shown of the enlarged one.
        "dontSetVisibleSize": true,
        "mobile": true,
        "screenOrientation": { "type": "portraitPrimary", "angle": 0 },
    });
    wire.tell(session, "Emulation.setDeviceMetricsOverride", &metrics);
    let fingers = json!({ "enabled": true, "maxTouchPoints": 5 });
    wire.tell(session, "Emulation.setTouchEmulationEnabled", &fingers);
    make_mouse_a_finger(wire, session);
    if let Some(agent) = &phone.iphone {
        be_an_iphone(wire, session, agent, false);
    }
    if stands_still {
        wire.tell(session, "Runtime.runIfWaitingForDebugger", &json!({}));
    } else if address.starts_with("http") {
        // It was there before us, from the last time: it has to look again.
        wire.tell(session, "Page.reload", &json!({}));
    }
}

/// The mouse is the finger of whoever sits in front of it.
fn make_mouse_a_finger(wire: &Wire, session: &str) {
    let finger = json!({ "enabled": true, "configuration": "mobile" });
    wire.tell(session, "Emulation.setEmitTouchEventsForMouse", &finger);
}

/// Makes a page, a frame or a worker one of an iPhone while it stands still.
fn be_an_iphone(wire: &Wire, session: &str, agent: &str, is_worker: bool) {
    // Without a word about its brands the browser leaves out the headers with them too.
    let words = json!({ "userAgent": agent, "platform": "iPhone" });
    wire.tell(session, "Emulation.setUserAgentOverride", &words);
    if is_worker {
        let hides = json!({ "expression": NOT_IN_SAFARI });
        wire.tell(session, "Runtime.evaluate", &hides);
    } else {
        wire.tell(session, "Page.enable", &json!({}));
        // Our own world beside the page has to see the same as the page.
        let hides = [
            json!({ "source": NOT_IN_SAFARI }),
            json!({ "source": NOT_IN_SAFARI, "worldName": WORLD }),
        ];
        for hides in hides {
            wire.tell(session, "Page.addScriptToEvaluateOnNewDocument", &hides);
        }
    }
    wire.tell(session, "Target.setAutoAttach", &children(true));
}

/// Which children of a page are told of. Those of an iPhone stand still until they are one too.
fn children(is_iphone: bool) -> Value {
    let kinds: &[&str] = if is_iphone {
        &["iframe", "worker"]
    } else {
        &["iframe"]
    };
    attach(kinds, is_iphone)
}

/// Only these kinds are told of. `stand_still`: until they are let go.
fn attach(kinds: &[&str], stand_still: bool) -> Value {
    let kinds = kinds.iter().map(|kind| json!({ "type": kind }));
    let filter: Vec<Value> = kinds.chain([json!({ "exclude": true })]).collect();
    json!({
        "autoAttach": true,
        "waitForDebuggerOnStart": stand_still,
        "flatten": true,
        "filter": filter,
    })
}

/// The target of the new tab.
pub async fn open(wire: &Wire) -> Result<String, DriveError> {
    let page = json!({ "url": "about:blank" });
    let page = wire.call(None, "Target.createTarget", page, ANSWERS_IN);
    text(&page.await?["targetId"])
}

/// A frame with a process of its own is spoken to through a session of its own.
#[derive(Debug, Clone)]
struct Child {
    session: String,
    frame: String,
    /// The session of the page around it.
    around: String,
}

#[derive(Debug)]
pub struct Page {
    wire: Arc<Wire>,
    session: String,
    target: String,
    children: Mutex<Vec<Child>>,
    /// Its pages know only fingers, and lie enlarged in the window.
    phone: Option<PhoneView>,
    /// The headers the browser has asked for [`EMPTY`] with.
    asked: Mutex<Value>,
}

impl Page {
    fn children(&self) -> MutexGuard<'_, Vec<Child>> {
        lock(&self.children)
    }

    /// How it introduces itself, if it is one.
    fn iphone(&self) -> Option<&str> {
        self.phone.as_ref()?.iphone.as_deref()
    }

    async fn ask(&self, method: &str, params: Value) -> Result<Value, DriveError> {
        self.ask_in(&self.session, method, params).await
    }

    async fn ask_in(
        &self,
        session: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, DriveError> {
        let asked = self.wire.call(Some(session), method, params, ANSWERS_IN);
        asked.await
    }

    async fn enable(&self, session: &str) -> Result<(), DriveError> {
        let children = children(self.iphone().is_some());
        self.ask_in(session, "Target.setAutoAttach", children)
            .await
            .map(|_| ())
    }

    pub async fn frames(&self) -> Result<Vec<Frame>, DriveError> {
        let tree = self.ask("Page.getFrameTree", json!({})).await?;
        let mut frames = Vec::new();
        collect(&tree["frameTree"], &self.session, None, &mut frames);
        let children = self.children().clone();
        for child in children {
            // It may have left meanwhile.
            let tree = self.ask_in(&child.session, "Page.getFrameTree", json!({}));
            let Ok(tree) = tree.await else { continue };
            let tree = &tree["frameTree"];
            let around = tree["frame"]["parentId"].as_str();
            let around = around.and_then(|id| frames.iter().position(|frame| frame.id == id));
            let around = around.or_else(|| {
                let is_around = |frame: &Frame| frame.session == child.around;
                frames.iter().position(is_around)
            });
            if frames.iter().all(|frame| frame.id != child.frame) {
                collect(tree, &child.session, around, &mut frames);
            }
        }
        Ok(frames)
    }

    async fn world(&self, frame: &Frame) -> Result<Value, DriveError> {
        let world = json!({ "frameId": frame.id, "worldName": WORLD });
        let world = self.ask_in(&frame.session, "Page.createIsolatedWorld", world);
        Ok(world.await?["executionContextId"].take())
    }

    pub async fn evaluate(
        &self,
        frame: &Frame,
        script: &str,
        patience: Duration,
    ) -> Result<Value, DriveError> {
        let evaluate = json!({
            "expression": script,
            "contextId": self.world(frame).await?,
            "awaitPromise": true,
            "returnByValue": true,
        });
        let session = Some(frame.session.as_str());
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
        let session = around.session.as_str();
        let owner = json!({ "frameId": frame.id });
        let owner = self.ask_in(session, "DOM.getFrameOwner", owner).await?;
        let node = json!({
            "backendNodeId": owner["backendNodeId"],
            "executionContextId": self.world(around).await?,
        });
        let node = self.ask_in(session, "DOM.resolveNode", node).await?;
        let call = json!({
            "objectId": node["object"]["objectId"],
            "functionDeclaration": format!("function() {{ return ({function})(this); }}"),
            "returnByValue": true,
        });
        result(self.ask_in(session, "Runtime.callFunctionOn", call).await?)
    }

    /// Whether another document is to come.
    pub async fn go(&self, address: &str) -> Result<bool, DriveError> {
        let went = self.ask("Page.navigate", json!({ "url": address })).await?;
        match went["errorText"].as_str() {
            Some(problem) => Err(DriveError::NotThere(problem.to_owned())),
            None => Ok(went.get("loaderId").is_some()),
        }
    }

    /// `false`: there is nothing in that direction.
    pub async fn travel(&self, travel: Travel) -> Result<bool, DriveError> {
        if travel == Travel::Reload {
            return self.ask("Page.reload", json!({})).await.map(|_| true);
        }
        let history = self.ask("Page.getNavigationHistory", json!({})).await?;
        let now = history["currentIndex"].as_u64().unwrap_or(0);
        let there = match travel {
            Travel::Back => now.checked_sub(1),
            Travel::Forward | Travel::Reload => Some(now + 1),
        };
        let entry = there
            .and_then(|there| usize::try_from(there).ok())
            .and_then(|there| history["entries"].get(there));
        let Some(entry) = entry else {
            return Ok(false);
        };
        let entry = json!({ "entryId": entry["id"] });
        let went = self.ask("Page.navigateToHistoryEntry", entry);
        went.await.map(|_| true)
    }

    pub async fn intercept(&self) -> Result<(), DriveError> {
        let ours = json!({ "patterns": [{ "urlPattern": format!("{EMPTY}*") }] });
        self.ask("Fetch.enable", ours).await.map(|_| ())
    }

    pub fn asked(&self) -> Value {
        lock(&self.asked).clone()
    }

    pub async fn fulfill(&self, request: &Value) -> Result<(), DriveError> {
        if request["resourceType"] == "Document" {
            lock(&self.asked).clone_from(&request["request"]["headers"]);
        }
        let answer = json!({
            "requestId": request["requestId"],
            "responseCode": 200,
            "responseHeaders": [
                { "name": "Content-Type", "value": "text/html" },
                { "name": "Accept-CH", "value": "Sec-CH-DPR" },
            ],
            "body": EMPTY_BODY,
        });
        self.ask("Fetch.fulfillRequest", answer).await.map(|_| ())
    }

    /// Where a point of the page lies in the window, which knows nothing of what enlarges it.
    fn in_window(&self, at: Point) -> (f64, f64) {
        let zoom = self
            .phone
            .as_ref()
            .map_or(1., |phone| f64::from(phone.zoom) / 100.);
        (at.x * zoom, at.y * zoom)
    }

    /// What the mouse does, done with a finger. A finger that touches nothing does nothing.
    async fn finger(&self, mouse: &Mouse) -> Result<(), DriveError> {
        let kind = match mouse.what {
            Move::Along if mouse.held == 0 => return Ok(()),
            Move::Along => "touchMove",
            Move::Down => "touchStart",
            Move::Up => "touchEnd",
        };
        let points = if mouse.what == Move::Up {
            json!([])
        } else {
            let (x, y) = self.in_window(mouse.at);
            json!([{ "x": x, "y": y, "radiusX": FINGER, "radiusY": FINGER }])
        };
        let event = json!({ "type": kind, "touchPoints": points });
        self.ask("Input.dispatchTouchEvent", event)
            .await
            .map(|_| ())
    }

    /// After a finger of ours the browser takes the mouse of the person for a mouse, and phones have
    /// none.
    pub fn give_mouse_back(&self) {
        if self.phone.is_some() {
            make_mouse_a_finger(&self.wire, &self.session);
        }
    }

    pub async fn mouse(&self, mouse: Mouse) -> Result<(), DriveError> {
        if self.phone.is_some() {
            return self.finger(&mouse).await;
        }
        let name = |button| match button {
            MouseButton::Left => "left",
            MouseButton::Middle => "middle",
            MouseButton::Right => "right",
        };
        let kind = match mouse.what {
            Move::Along => "mouseMoved",
            Move::Down => "mousePressed",
            Move::Up => "mouseReleased",
        };
        let event = json!({
            "type": kind,
            "x": mouse.at.x,
            "y": mouse.at.y,
            "button": mouse.button.map_or("none", name),
            "buttons": mouse.held,
            // Of a mouse that does not know how hard it is pressed.
            "force": if mouse.held == 0 { 0. } else { 0.5 },
            "clickCount": mouse.clicks,
            "modifiers": mouse.modifiers.bits([1, 2, 4, 8]),
        });
        self.ask("Input.dispatchMouseEvent", event)
            .await
            .map(|_| ())
    }

    pub async fn wheel(&self, at: Point, right: f64, down: f64) -> Result<(), DriveError> {
        let (x, y) = self.in_window(at);
        let event = json!({
            "type": "mouseWheel",
            "x": x,
            "y": y,
            "deltaX": right,
            "deltaY": down,
        });
        self.ask("Input.dispatchMouseEvent", event)
            .await
            .map(|_| ())
    }

    pub async fn key(
        &self,
        key: &Key,
        is_down: bool,
        modifiers: crate::link::Modifiers,
    ) -> Result<(), DriveError> {
        let typed = key.text.filter(|_| is_down);
        let kind = match (is_down, typed) {
            (true, Some(_)) => "keyDown",
            (true, None) => "rawKeyDown",
            (false, _) => "keyUp",
        };
        let mut event = json!({
            "type": kind,
            "key": key.name,
            "code": key.code,
            "windowsVirtualKeyCode": key.number,
            "location": key.location,
            "modifiers": modifiers.bits([1, 2, 4, 8]),
        });
        if let Some(typed) = typed {
            event["text"] = json!(typed);
        }
        if let Some(command) = command(key, modifiers).filter(|_| is_down) {
            event["commands"] = json!([command]);
        }
        self.ask("Input.dispatchKeyEvent", event).await.map(|_| ())
    }

    pub async fn paste(&self, text: &str) -> Result<(), DriveError> {
        let text = json!({ "text": text });
        self.ask("Input.insertText", text).await.map(|_| ())
    }

    /// The window of the page as JPEG, in BASE64.
    pub async fn picture(&self, _view: &crate::tab::View) -> Result<String, DriveError> {
        let take = json!({ "format": "jpeg", "quality": 80 });
        text(&self.ask("Page.captureScreenshot", take).await?["data"])
    }

    pub async fn answer(&self, accept: bool, words: Option<&str>) -> Result<(), DriveError> {
        let mut answer = json!({ "accept": accept });
        if let Some(words) = words {
            answer["promptText"] = json!(words);
        }
        self.ask("Page.handleJavaScriptDialog", answer)
            .await
            .map(|_| ())
    }

    pub async fn come_forward(&self) -> Result<(), DriveError> {
        let target = json!({ "targetId": self.target });
        let comes = self
            .wire
            .call(None, "Target.activateTarget", target, ANSWERS_IN);
        comes.await.map(|_| ())
    }

    pub async fn close(&self) -> Result<(), DriveError> {
        let target = json!({ "targetId": self.target });
        let closes = self
            .wire
            .call(None, "Target.closeTarget", target, ANSWERS_IN);
        closes.await.map(|_| ())
    }
}

fn result(mut answer: Value) -> Result<Value, DriveError> {
    if let Some(failure) = answer.get("exceptionDetails") {
        let reason = failure["exception"]["description"].as_str();
        let reason = reason.or(failure["text"].as_str()).unwrap_or("?");
        return Err(DriveError::Script(reason.to_owned()));
    }
    Ok(answer["result"]["value"].take())
}

fn collect(tree: &Value, session: &str, around: Option<usize>, frames: &mut Vec<Frame>) {
    let Some(id) = tree["frame"]["id"].as_str() else {
        return;
    };
    let here = frames.len();
    frames.push(Frame {
        id: id.to_owned(),
        session: session.to_owned(),
        around,
        address: tree["frame"]["url"].as_str().unwrap_or_default().to_owned(),
    });
    for child in tree["childFrames"].as_array().into_iter().flatten() {
        collect(child, session, Some(here), frames);
    }
}

/// Keeps the list of tabs and what is known of each. Ends with the browser.
pub async fn follow(
    wire: Arc<Wire>,
    mut events: mpsc::UnboundedReceiver<Event>,
    tabs: Arc<Tabs>,
    phone: Option<PhoneView>,
) {
    let mut open: HashMap<String, (Arc<Tab>, Arc<Link>)> = HashMap::new();
    while let Some(event) = events.recv().await {
        let params = &event.params;
        let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        match (event.method.as_str(), event.session.as_deref()) {
            // A phone is told of its tabs by itself, see `greet`.
            ("Target.targetCreated", None)
                if params["targetInfo"]["type"] == "page" && phone.is_none() =>
            {
                let attach =
                    json!({ "targetId": params["targetInfo"]["targetId"], "flatten": true });
                let wire = Arc::clone(&wire);
                // What it answers comes as an event too, in its order among the others.
                tokio::spawn(async move {
                    let attached = wire.call(None, "Target.attachToTarget", attach, ANSWERS_IN);
                    if let Err(error) = attached.await {
                        tracing::info!(%error, "a tab has gone before it was looked at");
                    }
                });
            }
            ("Target.attachedToTarget", None) => {
                let session = word(&params["sessionId"]);
                let target = word(&params["targetInfo"]["targetId"]);
                let address = word(&params["targetInfo"]["url"]);
                if params["targetInfo"]["type"] != "page" {
                    // Those of extensions belong to no site.
                    let iphone = phone.as_ref().and_then(|phone| phone.iphone.as_deref());
                    if let Some(agent) = iphone.filter(|_| !address.starts_with("chrome")) {
                        be_an_iphone(&wire, &session, agent, true);
                    }
                    wire.tell(&session, "Runtime.runIfWaitingForDebugger", &json!({}));
                    continue;
                }
                if let Some(phone) = &phone {
                    let stands_still = params["waitingForDebugger"] == true;
                    dress(&wire, &session, phone, stands_still, &address);
                }
                let link = Arc::new(Link::Cdp(Page {
                    wire: Arc::clone(&wire),
                    session: session.clone(),
                    target: target.clone(),
                    children: Mutex::default(),
                    phone: phone.clone(),
                    asked: Mutex::default(),
                }));
                open.insert(session, begin(&tabs, target, address, link));
            }
            ("Target.detachedFromTarget", None) => {
                let session = params["sessionId"].as_str().unwrap_or_default();
                if let Some((tab, _)) = open.remove(session) {
                    tabs.remove(&tab);
                }
            }
            ("Target.targetCrashed", None) => {
                let is_it = |tab: &Tab| params["targetId"] == tab.target();
                if let Some((tab, _)) = open.values().find(|(tab, _)| is_it(tab)) {
                    tabs.remove(tab);
                }
            }
            // The person has loaded it again.
            ("Inspector.targetReloadedAfterCrash", Some(session)) => {
                if let Some(known) = open.get_mut(session) {
                    let (tab, link) = &*known;
                    let (target, address) = (tab.target().to_owned(), tab.address());
                    *known = begin(&tabs, target, address, Arc::clone(link));
                }
            }
            (method, Some(session)) => {
                let around = open
                    .iter()
                    .find(|(own, (_, link))| own.as_str() == session || has_child(link, session));
                let Some((own, (tab, link))) = around else {
                    continue;
                };
                let Link::Cdp(page) = &**link else { continue };
                if !hear_of_children(method, session, params, page, link) && own == session {
                    if method == "Fetch.requestPaused" {
                        link.answer_from_here(params);
                    } else {
                        tab.note(|state| hear(method, params, page, state));
                    }
                }
            }
            _ => {}
        }
    }
    tabs.close();
}

fn begin(
    tabs: &Arc<Tabs>,
    target: String,
    address: String,
    link: Arc<Link>,
) -> (Arc<Tab>, Arc<Link>) {
    let tab = tabs.make(target, Arc::clone(&link));
    tab.note(|state| state.address = address);
    let settles = settle_in(Arc::clone(&tab), Arc::clone(&link), Arc::clone(tabs));
    tokio::spawn(settles);
    (tab, link)
}

/// A tab is shown to others when it can be worked with.
async fn settle_in(tab: Arc<Tab>, link: Arc<Link>, tabs: Arc<Tabs>) {
    let Link::Cdp(page) = &*link else { return };
    let before = tab.state.borrow().documents;
    let ready = async {
        // It tells when a tab that has crashed is there again.
        page.ask("Inspector.enable", json!({})).await?;
        page.ask("Page.enable", json!({})).await?;
        page.enable(&page.session).await?;
        page.frames().await
    };
    match ready.await {
        Ok(frames) => {
            // What a page opens in a new tab has come before the tab begins to tell.
            tab.note(|state| match frames.into_iter().next() {
                Some(main) if state.documents == before => state.address = main.address,
                _ => {}
            });
            tab.look_at_stage().await;
            tabs.show(tab);
        }
        Err(error) => tracing::info!(%error, "a tab has gone before it was ready"),
    }
}

fn has_child(link: &Link, session: &str) -> bool {
    let Link::Cdp(page) = link else { return false };
    let children = page.children();
    children.iter().any(|child| child.session == session)
}

/// Frames with processes of their own come and go.
fn hear_of_children(
    method: &str,
    around: &str,
    params: &Value,
    page: &Page,
    link: &Arc<Link>,
) -> bool {
    let Some(session) = params["sessionId"].as_str() else {
        return false;
    };
    match method {
        "Target.attachedToTarget" => {
            let is_worker = params["targetInfo"]["type"] == "worker";
            if let Some(agent) = page.iphone() {
                be_an_iphone(&page.wire, session, agent, is_worker);
                page.wire
                    .tell(session, "Runtime.runIfWaitingForDebugger", &json!({}));
            }
            if is_worker {
                return true;
            }
            let frame = params["targetInfo"]["targetId"].as_str();
            page.children().push(Child {
                session: session.to_owned(),
                frame: frame.unwrap_or_default().to_owned(),
                around: around.to_owned(),
            });
            let (link, session) = (Arc::clone(link), session.to_owned());
            tokio::spawn(async move {
                if let Link::Cdp(page) = &*link {
                    // Gone again: nothing to look into.
                    let _ = page.enable(&session).await;
                }
            });
        }
        "Target.detachedFromTarget" => page.children().retain(|child| child.session != session),
        _ => return false,
    }
    true
}

fn hear(method: &str, params: &Value, page: &Page, state: &mut State) {
    let is_main = params["frameId"] == page.target.as_str();
    match method {
        "Page.frameNavigated" if params["frame"].get("parentId").is_none() => {
            let address = params["frame"]["url"].as_str();
            state.begin(address.unwrap_or_default());
            // Such a page has been there all the time, and nothing of it loads again.
            if params["type"] == "BackForwardCacheRestore" {
                state.stage = Stage::Loaded;
            }
        }
        "Page.navigatedWithinDocument" if is_main => {
            if let Some(address) = params["url"].as_str() {
                address.clone_into(&mut state.address);
            }
        }
        "Page.frameStartedLoading" if is_main => state.is_moving = true,
        "Page.frameStoppedLoading" if is_main => state.is_moving = false,
        "Page.domContentEventFired" => state.stage = state.stage.max(Stage::Ready),
        "Page.loadEventFired" => state.stage = Stage::Loaded,
        "Page.javascriptDialogOpening" => {
            state.ask(params);
        }
        "Page.javascriptDialogClosed" => state.dialog = None,
        _ => {}
    }
}

/// On a Mac the menu of the browser does what these keys ask for, and it does not hear ours.
fn command(key: &Key, held: crate::link::Modifiers) -> Option<&'static str> {
    if !cfg!(target_os = "macos") || !held.meta {
        return None;
    }
    Some(match (key.code.as_str(), held.shift) {
        ("KeyA", false) => "selectAll",
        ("KeyC", false) => "copy",
        ("KeyX", false) => "cut",
        ("KeyZ", false) => "undo",
        ("KeyZ", true) => "redo",
        _ => return None,
    })
}
