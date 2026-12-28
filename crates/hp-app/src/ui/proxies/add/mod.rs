//! The window that adds proxies (07 §4.5): one by its fields, or as many as a provider has
//! given. It lives as long as the page, so what was typed is still there when the window opens
//! again.

mod draft;
mod fields;
mod list;

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use hp_domain::RouteId;
use hp_ui::components::Callback;
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::dialog;
use hp_ui::components::tile::Tile;
use hp_ui::{Icon, Tone, metrics};

use crate::ui::card::{self, Refused};
use crate::ui::i18n;
use draft::Group;
use fields::{Fields, Filled};
use list::List;

/// Ten thousand proxies take less.
const LARGEST_FILE: u64 = 4 << 20;

/// `None`: too large for a list, not a text or not to be read.
fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(LARGEST_FILE + 1).read_to_end(&mut bytes).ok()?;
    let fits = u64::try_from(bytes.len()).is_ok_and(|length| length <= LARGEST_FILE);
    fits.then(|| String::from_utf8(bytes).ok()).flatten()
}

/// What has come of the window.
#[derive(Debug, Clone)]
pub enum Added {
    Proxies(Vec<RouteId>),
    Subscription,
}

pub struct Add {
    close: Callback,
    fields: Entity<Fields>,
    list: Entity<List>,
    /// The list is shown and not the fields.
    is_list: bool,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<Added> for Add {}
impl EventEmitter<Refused> for Add {}

impl Add {
    pub fn new(close: Callback, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields = cx.new(|cx| Fields::new(window, cx));
        let list = cx.new(|cx| List::new(window, cx));
        Self {
            _subscriptions: [
                cx.subscribe_in(&fields, window, |this, _, event, window, cx| match event {
                    Filled::Added(id) => cx.emit(Added::Proxies(vec![*id])),
                    Filled::Other(text) => this.take_text(text, window, cx),
                }),
                cx.subscribe(&list, |_, _, event: &Added, cx| cx.emit(event.clone())),
                cx.subscribe(&fields, |_, _, event: &Refused, cx| cx.emit(event.clone())),
                cx.subscribe(&list, |_, _, event: &Refused, cx| cx.emit(event.clone())),
            ],
            close,
            fields,
            list,
            is_list: false,
        }
    }

    /// Call when the window is shown.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_list {
            self.list.update(cx, |list, cx| list.focus(window, cx));
        } else {
            self.fields.update(cx, |fields, cx| fields.open(window, cx));
        }
    }

    /// Something for the list, whatever is shown now.
    pub fn take_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.is_list = true;
        self.list
            .update(cx, |list, cx| list.take_text(text, window, cx));
        cx.notify();
    }

    pub fn take_files(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.is_list = true;
        self.list
            .update(cx, |list, cx| list.take_files(files, window, cx));
        cx.notify();
    }

    /// For pictures and tests: the clipboard belongs to the person at the computer.
    #[cfg(feature = "test-support")]
    pub fn pretend_line(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.is_list = false;
        self.fields
            .update(cx, |fields, cx| fields.take_text(text, window, cx));
    }

    #[cfg(feature = "test-support")]
    pub fn pretend_kind(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.is_list = false;
        self.fields
            .update(cx, |fields, cx| fields.pretend_kind(name, window, cx));
    }

    /// What can be added, all in sight.
    fn tiles(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let present = (!self.is_list).then(|| self.fields.read(cx).group());
        let tile = |icon, tone| Tile::new(icon, tone).size(metrics::TILE_SMALL);
        let of_group = [
            (Group::Proxy, "proxy", Icon::Globe, Tone::Mint),
            (Group::Vpn, "vpn", Icon::Lock, Tone::Sky),
            (Group::Tor, "tor", Icon::EyeClosed, Tone::Lilac),
        ]
        .map(|(group, key, icon, tone)| {
            let this = cx.entity();
            let label = i18n::text(&format!("proxies.what.{key}"), cx);
            Choice::new(label, present == Some(group), move |window, cx| {
                this.update(cx, |this, cx| {
                    this.is_list = false;
                    this.fields
                        .update(cx, |fields, cx| fields.show(group, window, cx));
                    cx.notify();
                });
            })
            .picture(tile(icon, tone))
        });
        let this = cx.entity();
        let label = i18n::text("proxies.what.list", cx);
        let list = Choice::new(label, self.is_list, move |_, cx| {
            this.update(cx, |this, cx| {
                this.is_list = true;
                cx.notify();
            });
        })
        .picture(tile(Icon::Rows, Tone::Peach));
        let name = i18n::text("proxies.new", cx);
        let tiles = Choices::new("new-proxy-what", name, of_group.into_iter().chain([list]));
        tiles.wide()
    }
}

impl Render for Add {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown: AnyElement = if self.is_list {
            self.list.clone().into_any_element()
        } else {
            self.fields.clone().into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(card::head(
                card::title(i18n::text("proxies.new", cx)),
                Rc::clone(&self.close),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .px(metrics::WINDOW_SPACE)
                    .pb(px(12.))
                    .child(self.tiles(cx)),
            )
            .child(shown)
    }
}

/// The same window over whatever is open. What has been added goes to `take`.
pub fn open(
    take: impl Fn(&Added, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let close: Callback = Rc::new(gpui_kit::component::WindowExt::close_dialog);
    let add = cx.new(|cx| Add::new(close, window, cx));
    let shown = add.clone();
    let dialog = window.open_dialog(cx, move |dialog, window, cx| {
        let room = window.viewport_size().height - px(48.);
        dialog::framed(dialog, metrics::WINDOW, cx)
            .centered()
            .p(px(0.))
            .child(div().flex().flex_col().max_h(room).child(shown.clone()))
    });
    let taken = window.subscribe(&add, cx, move |_, event: &Added, window, cx| {
        window.close_dialog_by_id(dialog, cx);
        take(event, window, cx);
    });
    // It ends together with the window itself.
    taken.detach();
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    add.update(cx, |add, cx| add.open(window, cx));
}
