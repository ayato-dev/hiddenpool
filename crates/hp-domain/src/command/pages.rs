//! Commands of pages in open profiles (06 §7.8). The browser has to listen: a profile that was
//! opened in the usual mode answers with `NOT_MANAGED`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Ack, Command, CommandMeta, Request};
use crate::id::ProfileId;
use crate::page::{
    Dialog, ElementId, Modifier, MouseButton, Outcome, Point, Scroll, Snapshot, Stage, Tab, TabId,
    Target, Travel,
};
use crate::profile::HandOverReason;

/// The longest answer to a script, in bytes of JSON.
pub const LONGEST_RESULT: usize = 64 << 10;
/// The most elements of one snapshot.
pub const MOST_ELEMENTS: usize = 2000;
/// The most characters of one `page_text`.
pub const LONGEST_TEXT: usize = 100_000;

const READ: CommandMeta = CommandMeta::immediate(true).slow();
const WRITE: CommandMeta = CommandMeta::immediate(false).slow();

/// Which page is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Place {
    pub profile_id: ProfileId,
    /// Without it: the tab you used last, or the one in front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<TabId>,
}

/// What is meant on the page: `ref`, or `selector`, or both `x` and `y`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct What {
    /// An element of the last `page_snapshot`, for example `e12`.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub element: Option<ElementId>,
    /// A CSS selector; the first visible match is taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    /// Pixels from the left edge of the page window. Needs `y`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    /// Pixels from the top edge of the page window. Needs `x`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
}

impl What {
    /// `None` when nothing is meant, an error when it is not clear what.
    pub fn target(&self) -> Result<Option<Target>, Unclear> {
        let Self {
            element,
            selector,
            x,
            y,
        } = self;
        match (element, selector, x, y) {
            (None, None, None, None) => Ok(None),
            (Some(element), None, None, None) => Ok(Some(Target::Element(*element))),
            (None, Some(selector), None, None) => Ok(Some(Target::Selector(selector.clone()))),
            (None, None, Some(x), Some(y)) => Ok(Some(Target::Point(Point { x: *x, y: *y }))),
            _ => Err(Unclear),
        }
    }
}

/// More than one thing is meant, or half of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("give exactly one of: ref, selector, x with y")]
pub struct Unclear;

/// Lists the open tabs of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TabList {
    pub profile_id: ProfileId,
}

request!(TabList, "tab_list", READ, Vec<Tab>);

/// Opens a new tab and makes it the one you use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TabOpen {
    pub profile_id: ProfileId,
    /// `http` or `https`. Without it the tab is empty.
    #[serde(default)]
    pub url: Option<String>,
}

request!(TabOpen, "tab_open", WRITE, Tab);

/// Puts a tab in front of the others and makes it the one you use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TabActivate {
    pub profile_id: ProfileId,
    pub tab_id: TabId,
}

request!(TabActivate, "tab_activate", WRITE, Tab);

/// Closes a tab. The last one stays: `profile_stop` closes the browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TabClose {
    pub profile_id: ProfileId,
    pub tab_id: TabId,
}

request!(TabClose, "tab_close", WRITE, Ack);

/// Opens an address in the tab and waits for the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageNavigate {
    #[serde(flatten)]
    pub place: Place,
    /// `http` or `https`.
    pub url: String,
    /// `ready` is enough to work with the page; `loaded` waits for its pictures too.
    #[serde(default)]
    pub wait_until: Stage,
    /// 30 without it, 120 at most.
    #[serde(default)]
    pub timeout_s: Option<u16>,
}

request!(PageNavigate, "page_navigate", WRITE, Tab);

/// Goes back or forward in the history of the tab, or loads the page again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageGo {
    #[serde(flatten)]
    pub place: Place,
    pub direction: Travel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageGoOutput {
    /// `false`: there is no page in that direction.
    pub moved: bool,
    #[serde(flatten)]
    pub tab: Tab,
}

request!(PageGo, "page_go", WRITE, PageGoOutput);

/// Lists what can be used on the page: links, buttons, fields and their state, each with a
/// `ref` for the other page tools. Take it before you act and after the page has changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageSnapshot {
    #[serde(flatten)]
    pub place: Place,
    /// Show the texts of the page too.
    #[serde(default)]
    pub full: bool,
    /// The most lines: 400 without it, 2000 at most.
    #[serde(default)]
    pub limit: Option<usize>,
}

request!(PageSnapshot, "page_snapshot", READ, Snapshot);

/// The text of the page as a person reads it, in Markdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageText {
    #[serde(flatten)]
    pub place: Place,
    /// The first character to give, from `next` of the last answer.
    #[serde(default)]
    pub offset: usize,
    /// The most characters: 20000 without it, 100000 at most.
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageTextOutput {
    pub url: String,
    pub text: String,
    /// How many characters the whole text has.
    pub total: usize,
    /// Where the rest begins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<usize>,
}

request!(PageText, "page_text", READ, PageTextOutput);

/// A picture of what the window of the page shows now. Its pixels are the `x` and `y` of the other
/// page tools, unless the answer tells what to multiply them by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageScreenshot {
    #[serde(flatten)]
    pub place: Place,
    /// In pixels: 1280 without it, from 200 to 2560.
    #[serde(default)]
    pub max_width: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// `image/jpeg`.
    pub mime: String,
    /// In BASE64.
    pub data: String,
    /// More than 1 when the picture is smaller than the page: a place in it times this is the
    /// `x` and `y` on the page.
    pub scale: f64,
}

request!(PageScreenshot, "page_screenshot", READ, Picture);

/// Clicks an element or a point with the mouse, as a person does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageClick {
    #[serde(flatten)]
    pub place: Place,
    #[serde(flatten)]
    pub what: What,
    #[serde(default)]
    pub button: MouseButton,
    /// 2 for a double click.
    #[serde(default)]
    #[schemars(range(min = 1, max = 3))]
    pub count: Option<u8>,
    /// Keys to hold meanwhile.
    #[serde(default)]
    pub modifiers: Vec<Modifier>,
}

request!(PageClick, "page_click", WRITE, Outcome);

/// Types a text into a field key by key. Without a field: wherever the cursor stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageType {
    #[serde(flatten)]
    pub place: Place,
    #[serde(flatten)]
    pub what: What,
    pub text: String,
    /// Take away what the field holds first.
    #[serde(default)]
    pub clear: bool,
    /// Press `Enter` afterwards.
    #[serde(default)]
    pub submit: bool,
}

request!(PageType, "page_type", WRITE, Outcome);

/// Presses a key or several at once, for example `Enter`, `Escape`, `Shift+Tab`, `Control+a`
/// (on a Mac `Command+a`). Nothing can be pasted: `page_type` writes a text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PagePressKey {
    #[serde(flatten)]
    pub place: Place,
    pub keys: String,
    /// How many times.
    #[serde(default)]
    #[schemars(range(min = 1, max = 50))]
    pub repeat: Option<u8>,
}

request!(PagePressKey, "page_press_key", WRITE, Outcome);

/// Chooses options of a `<select>` list by the words on them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageSelect {
    #[serde(flatten)]
    pub place: Place,
    #[serde(flatten)]
    pub what: What,
    /// More than one only where the list allows it.
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSelectOutput {
    /// What is chosen now.
    pub chosen: Vec<String>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

request!(PageSelect, "page_select", WRITE, PageSelectOutput);

/// Brings the mouse over something without a click, for menus that open by themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageHover {
    #[serde(flatten)]
    pub place: Place,
    #[serde(flatten)]
    pub what: What,
}

request!(PageHover, "page_hover", WRITE, Outcome);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Top,
    Bottom,
}

/// Turns the wheel of the mouse: until an element can be seen (`ref` or `selector`), to an edge
/// (`to`), or by so many pixels (`down`, `right`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageScroll {
    #[serde(flatten)]
    pub place: Place,
    #[serde(flatten)]
    pub what: What,
    #[serde(default)]
    pub to: Option<Edge>,
    /// Pixels; below zero is up.
    #[serde(default)]
    pub down: Option<f64>,
    /// Pixels; below zero is to the left.
    #[serde(default)]
    pub right: Option<f64>,
}

impl PageScroll {
    pub fn scroll(&self) -> Result<Scroll, Unclear> {
        match (self.what.target()?, self.to, self.down, self.right) {
            (Some(Target::Point(_)), ..) => Err(Unclear),
            (Some(target), None, None, None) => Ok(Scroll::To(target)),
            (None, Some(Edge::Top), None, None) => Ok(Scroll::Top),
            (None, Some(Edge::Bottom), None, None) => Ok(Scroll::Bottom),
            (None, None, down, right) if down.is_some() || right.is_some() => Ok(Scroll::By {
                down: down.unwrap_or_default(),
                right: right.unwrap_or_default(),
            }),
            _ => Err(Unclear),
        }
    }
}

/// Where the page is now, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub top: f64,
    /// The height of the window of the page.
    pub window: f64,
    /// The height of the whole page.
    pub page: f64,
}

request!(PageScroll, "page_scroll", WRITE, Position);

/// Takes something with the mouse and lets it go somewhere else: sliders, canvases, lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageDrag {
    #[serde(flatten)]
    pub place: Place,
    pub from: What,
    pub to: What,
}

request!(PageDrag, "page_drag", WRITE, Outcome);

/// Waits until one thing is so: a text is there or gone, a selector can be seen or not, or the
/// address contains something. Give exactly one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageWaitFor {
    #[serde(flatten)]
    pub place: Place,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub text_gone: Option<String>,
    #[serde(default)]
    pub selector: Option<String>,
    #[serde(default)]
    pub selector_gone: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// 10 without it, 45 at most.
    #[serde(default)]
    pub timeout_s: Option<u16>,
}

request!(PageWaitFor, "page_wait_for", READ, Tab);

/// Answers a question of the page (`alert`, `confirm`, `prompt`, leaving the page). Nothing else
/// works in the tab until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DialogRespond {
    #[serde(flatten)]
    pub place: Place,
    /// `true` for OK, `false` for Cancel.
    pub accept: bool,
    /// What to write into a `prompt`.
    #[serde(default)]
    pub text: Option<String>,
}

request!(DialogRespond, "dialog_respond", WRITE, Dialog);

/// Runs JavaScript beside the page: it sees the document, not the variables of the page. The
/// other tools look like a person to a site, a script does not: use it only when they are not
/// enough.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageEvaluate {
    #[serde(flatten)]
    pub place: Place,
    /// The body of an async function: `return` gives the answer.
    pub script: String,
    /// 10 without it, 30 at most.
    #[serde(default)]
    pub timeout_s: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageEvaluateOutput {
    pub result: serde_json::Value,
}

request!(
    PageEvaluate,
    "page_evaluate",
    CommandMeta {
        dangerous: true,
        ..WRITE
    },
    PageEvaluateOutput
);

impl Command {
    /// The page it is for. A command for whole tabs is for none.
    #[must_use]
    pub fn place(&self) -> Option<Place> {
        match self {
            Self::PageNavigate(PageNavigate { place, .. })
            | Self::PageGo(PageGo { place, .. })
            | Self::PageSnapshot(PageSnapshot { place, .. })
            | Self::PageText(PageText { place, .. })
            | Self::PageScreenshot(PageScreenshot { place, .. })
            | Self::PageClick(PageClick { place, .. })
            | Self::PageType(PageType { place, .. })
            | Self::PagePressKey(PagePressKey { place, .. })
            | Self::PageSelect(PageSelect { place, .. })
            | Self::PageHover(PageHover { place, .. })
            | Self::PageScroll(PageScroll { place, .. })
            | Self::PageDrag(PageDrag { place, .. })
            | Self::PageWaitFor(PageWaitFor { place, .. })
            | Self::PageEvaluate(PageEvaluate { place, .. })
            | Self::DialogRespond(DialogRespond { place, .. }) => Some(*place),
            _ => None,
        }
    }
}

/// Hands the profile over to the person at the computer: for a captcha, a code from a phone or
/// anything else only they can do. Page tools refuse until they give it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileHandOver {
    pub profile_id: ProfileId,
    /// What they should do, in their language: one line, 300 characters at most.
    pub reason: HandOverReason,
}

request!(ProfileHandOver, "profile_hand_over", WRITE, Ack);

/// Waits until the person gives the profile back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileWaitForPerson {
    pub profile_id: ProfileId,
    /// 45 without it and at most. Call again while the answer is `false`.
    #[serde(default)]
    pub timeout_s: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GivenBack {
    pub given_back: bool,
}

request!(
    ProfileWaitForPerson,
    "profile_wait_for_person",
    READ,
    GivenBack
);

/// The person takes the profile from the agent, or gives it back. What the agent does at that
/// moment is broken off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileTake {
    pub profile_id: ProfileId,
    /// `false`: agents may work with it again.
    pub is_taken: bool,
}

request!(
    ProfileTake,
    "profile_take",
    CommandMeta {
        ui_only: true,
        ..CommandMeta::immediate(false)
    },
    Ack
);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::command::{Caller, CommandName};

    /// Whoever adds one has to name it in `Command::place`: the person is asked about its site.
    #[test]
    fn a_command_for_a_page_tells_which() {
        let all = json!({ "profile_id": ProfileId::new(), "tab_id": "t7", "url": "https://a.example",
            "direction": "back", "text": "a", "keys": "a", "options": [], "from": {}, "to": {},
            "script": "", "accept": true });
        for name in CommandName::ALL
            .iter()
            .filter(|name| name.is_about_a_page())
        {
            let schema = name.schema();
            let needed = schema["required"].as_array().unwrap();
            let has_tab = schema["properties"].get("tab_id").is_some();
            let is_wanted = |field: &str| match field {
                "tab_id" => has_tab,
                _ => needed.contains(&json!(field)),
            };
            let mut params = all.clone();
            let fields = params.as_object_mut().unwrap();
            fields.retain(|field, _| is_wanted(field));
            let command = Command::from_json(name.as_str(), params, &Caller::Ui);
            let tab = command.unwrap().place().map(|place| place.tab_id);
            let is_of_tabs = name.as_str().starts_with("tab_");
            let wanted = (!is_of_tabs).then_some(Some(TabId(7)));
            assert_eq!(tab, wanted, "{}", name.as_str());
        }
    }

    #[test]
    fn one_thing_is_meant_or_none() {
        let what = |value| serde_json::from_value::<What>(value).unwrap().target();
        assert_eq!(what(json!({})), Ok(None));
        assert_eq!(
            what(json!({ "ref": "e7" })),
            Ok(Some(Target::Element(ElementId(7))))
        );
        assert_eq!(what(json!({ "x": 1.0 })), Err(Unclear));
        assert_eq!(what(json!({ "ref": "e7", "selector": "a" })), Err(Unclear));
    }

    #[test]
    fn a_page_is_scrolled_in_one_way() {
        let id = ProfileId::new();
        let scroll = |mut value: serde_json::Value| {
            value["profile_id"] = json!(id);
            serde_json::from_value::<PageScroll>(value)
                .unwrap()
                .scroll()
        };
        assert_eq!(scroll(json!({ "to": "bottom" })), Ok(Scroll::Bottom));
        let by = Scroll::By {
            down: -300.,
            right: 0.,
        };
        assert_eq!(scroll(json!({ "down": -300 })), Ok(by));
        for unclear in [
            json!({}),
            json!({ "to": "top", "down": 1 }),
            json!({ "x": 1, "y": 2 }),
        ] {
            assert_eq!(scroll(unclear), Err(Unclear));
        }
    }
}
