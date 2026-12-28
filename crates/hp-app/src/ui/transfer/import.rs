//! What is in a file with profiles, and which of them to take in.

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, uniform_list,
};
use hp_domain::command::transfer::{
    EXTENSION, FileContents, FilePart, FileProfile, ProfileImport, ProfileImportLook,
    ProfileImportOutput,
};
use hp_domain::error::CommandError;
use hp_domain::route::Password;
use hp_domain::{GroupId, ProfileId, RouteId};
use hp_ui::components::Callback;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::form::{FormGroup, FormRow};
use hp_ui::components::menu::{MenuButton, MenuEntry};
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::{Kind, is_busy, parts, run, tell_end};
use crate::ui::files::Wanted;
use crate::ui::password_fields::{PasswordEvent, PasswordFields};
use crate::ui::profiles::{chosen, engine_name, entries, undo};
use crate::ui::proxies::pick::{Offer, ProxyList};
use crate::ui::proxies::words;
use crate::ui::section::{self, Section};
use crate::ui::{Ui, card, files, i18n, window};

enum State {
    /// The file is being read. With a password that takes a second or two.
    Reading,
    Locked,
    Known(FileContents),
    /// Nothing can be done with it.
    Useless(SharedString),
}

/// Where the profiles get their proxies from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Proxies {
    File,
    Nowhere,
    /// Out of those that are here, in turn.
    Own(Vec<RouteId>),
}

struct Import {
    path: PathBuf,
    password: Password,
    fields: Entity<PasswordFields>,
    state: State,
    chosen: HashSet<ProfileId>,
    /// Some of the profiles in the file have no data with them.
    lacks_data: bool,
    /// Some of the chosen ones have a password of their own.
    has_sealed: bool,
    proxies: Proxies,
    /// The person looks for one of their own.
    list: Option<ProxyList>,
    /// `None`: as the file has it.
    group: Option<GroupId>,
    /// Besides the proxies, which have an answer of their own.
    without: BTreeSet<FilePart>,
    problem: Option<SharedString>,
    _subscription: Subscription,
}

/// Whether the file could be one with profiles, by its name.
pub fn is_ours(path: &Path) -> bool {
    let ending = path.extension();
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case(EXTENSION))
}

/// Lets the person choose a file and shows what is in it.
pub fn choose_file(window: &mut Window, cx: &mut App) {
    let chosen = files::choose(Wanted::Files, cx);
    window
        .spawn(cx, async move |cx| {
            if let Some(path) = chosen.await {
                let _ = cx.update(|window, cx| open(path, window, cx));
            }
        })
        .detach();
}

pub fn open(path: PathBuf, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    // There they will be.
    section::open(Section::Profiles, cx);
    // The keyboard comes back from a dialog to where it was, so the page has to have it by then.
    window.defer(cx, move |window, cx| {
        let import = cx.new(|cx| Import::new(path, window, cx));
        show(&import, window, cx);
        import.update(cx, |import, cx| import.look(window, cx));
    });
}

fn show(import: &Entity<Import>, window: &mut Window, cx: &mut App) {
    let import = import.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let title = if import.read(cx).list.is_some() {
            "transfer.import.choose_proxy"
        } else {
            "transfer.import.title"
        };
        let back = import.clone();
        dialog::titled(dialog, i18n::text(title, cx), metrics::WINDOW, cx)
            .child(import.clone())
            // The way out of the list leads back to the file.
            .on_cancel(move |_, _, cx| back.update(cx, |import, cx| !import.leave_list(cx)))
    });
}

impl Import {
    fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields = cx.new(|cx| PasswordFields::new(&["password.password"], window, cx));
        let subscription =
            cx.subscribe_in(&fields, window, |this, _, event, window, cx| match event {
                PasswordEvent::Changed => {
                    this.problem = None;
                    cx.notify();
                }
                PasswordEvent::Done => this.unlock(window, cx),
            });
        Self {
            path,
            password: Password::default(),
            fields,
            state: State::Reading,
            chosen: HashSet::new(),
            lacks_data: false,
            has_sealed: false,
            proxies: Proxies::Nowhere,
            list: None,
            group: None,
            without: BTreeSet::new(),
            problem: None,
            _subscription: subscription,
        }
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Locked) {
            return;
        }
        let password = self.fields.read(cx).read(0, cx);
        if password.is_empty() {
            self.problem = Some(i18n::text("password.empty", cx));
            cx.notify();
            return;
        }
        self.password = password;
        self.look(window, cx);
    }

    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = State::Reading;
        cx.notify();
        let answer = Ui::global(cx).core.call(ProfileImportLook {
            path: self.path.display().to_string(),
            password: self.password.clone(),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| this.take(answer, window, cx));
        })
        .detach();
    }

    fn take(
        &mut self,
        answer: Result<FileContents, CommandError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(contents) if contents.is_locked => self.ask_again(window, cx),
            Ok(contents) => {
                let new = contents.profiles.iter().filter(|profile| !profile.is_here);
                self.chosen = new.map(|profile| profile.id).collect();
                if contents.parts.contains(&FilePart::Proxies) {
                    self.proxies = Proxies::File;
                }
                self.lacks_data = contents.profiles.iter().any(|profile| !profile.has_data);
                self.state = State::Known(contents);
                self.look_for_sealed();
            }
            // Only the password can be wrong once it has been given.
            Err(error) if !self.password.is_empty() => {
                self.problem = Some(window::explain(&error, cx));
                self.ask_again(window, cx);
            }
            Err(error) => self.state = State::Useless(window::explain(&error, cx)),
        }
        cx.notify();
    }

    /// After every change of the choice. There may be thousands: no frame looks through them all.
    fn look_for_sealed(&mut self) {
        if let State::Known(contents) = &self.state {
            let mut profiles = contents.profiles.iter();
            let is_sealed = |profile: &FileProfile| {
                profile.engine.is_none() && self.chosen.contains(&profile.id)
            };
            self.has_sealed = profiles.any(is_sealed);
        }
    }

    fn ask_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state = State::Locked;
        self.fields.update(cx, |fields, cx| {
            fields.clear(0, window, cx);
            fields.focus(0, window, cx);
        });
    }

    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chosen.is_empty() {
            return;
        }
        let mut without = self.without.clone();
        let route_ids = match &self.proxies {
            Proxies::File => Vec::new(),
            Proxies::Nowhere => {
                without.insert(FilePart::Proxies);
                Vec::new()
            }
            Proxies::Own(route_ids) => route_ids.clone(),
        };
        let request = ProfileImport {
            path: self.path.display().to_string(),
            password: self.password.clone(),
            profile_ids: self.chosen.iter().copied().collect(),
            without,
            route_ids,
            group_id: self.group,
        };
        if is_busy(window, cx) {
            return;
        }
        window.close_dialog(cx);
        let count = self.chosen.len();
        let tell = |done: ProfileImportOutput, window: &mut Window, cx: &mut App| {
            undo::forget(cx);
            let imported = i18n::text_counted("transfer.imported", done.profile_ids.len(), cx);
            let lost = ("transfer.missing_extensions", &*done.lost_extensions);
            tell_end(vec![imported], lost, None, window, cx);
        };
        run(Kind::Import(count), request, cx, tell);
    }

    /// The list of all, which may be thousands: only those in sight are drawn.
    fn profiles(count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        /// So many rows are in sight at once.
        const MOST: usize = 6;
        let rows = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
            let State::Known(contents) = &this.state else {
                return Vec::new();
            };
            let shown = range.filter_map(|ix| Some((ix, contents.profiles.get(ix)?)));
            let row = |(ix, profile)| {
                let row = this.profile(ix, profile, cx);
                // What lies between the rows belongs to them: all are of one height.
                div().w_full().pb(metrics::LINE_SPACE).child(row)
            };
            shown.map(row).collect()
        });
        uniform_list("file-profiles", count, rows)
            .h((metrics::CONTROL + metrics::LINE_SPACE) * count.min(MOST))
            // Under the last one there is nothing to be apart from.
            .mb(-metrics::LINE_SPACE)
    }

    fn profile(&self, ix: usize, profile: &FileProfile, cx: &mut Context<Self>) -> CheckRow {
        let t = tokens(cx);
        let (this, id) = (cx.entity(), profile.id);
        let about = if profile.is_in_trash {
            i18n::text("transfer.import.is_in_trash", cx)
        } else if profile.is_here {
            i18n::text("transfer.import.is_here", cx)
        } else if let Some(engine) = &profile.engine {
            engine_name(engine)
        } else {
            i18n::text("transfer.import.sealed", cx)
        };
        let name: SharedString = profile.name.to_string().into();
        CheckRow::new(
            ("file-profile", ix),
            name.clone(),
            self.chosen.contains(&id),
            move |is_on, _, cx| {
                this.update(cx, |this, cx| {
                    if is_on {
                        this.chosen.insert(id);
                    } else {
                        this.chosen.remove(&id);
                    }
                    this.look_for_sealed();
                    cx.notify();
                });
            },
        )
        .enabled(!profile.is_here)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_role(TextRole::Name)
                .child(name),
        )
        .child(
            div()
                .flex_none()
                .text_role(TextRole::Small)
                .text_color(t.text.secondary)
                .child(about),
        )
    }

    fn take_along(&mut self, part: FilePart, is_on: bool) {
        parts::put(&mut self.without, part, is_on);
    }

    fn set_proxies(&mut self, proxies: Proxies, cx: &mut Context<Self>) {
        self.proxies = proxies;
        cx.notify();
    }

    fn open_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The list is kept in here, so it must not keep the window with the file.
        let this = cx.weak_entity();
        let done: Callback = {
            let this = this.clone();
            Rc::new(move |_, cx| {
                let _ = this.update(cx, Self::leave_list);
            })
        };
        let take = move |ids: Vec<RouteId>, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.set_proxies(Proxies::Own(ids), cx));
        };
        let list = ProxyList::new(Offer::Others, None, done, Rc::new(take), window, cx);
        list.focus(window, cx);
        self.list = Some(list);
        cx.notify();
    }

    /// Tells whether the list was open.
    fn leave_list(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.list.take().is_some()
    }

    fn proxy_field(&self, contents: &FileContents, cx: &mut Context<Self>) -> MenuButton {
        let name = match &self.proxies {
            Proxies::File => i18n::text("transfer.import.from_file", cx),
            Proxies::Nowhere => i18n::text("proxies.none", cx),
            Proxies::Own(ids) => match ids[..] {
                [id] => words::name(id, cx),
                _ => i18n::text_counted("transfer.import.in_turn", ids.len(), cx),
            },
        };
        let (this, current) = (cx.entity(), self.proxies.clone());
        let are_in_file = contents.parts.contains(&FilePart::Proxies);
        let entries = Rc::new(move |cx: &App| {
            let entry = |key: &str, proxies: Proxies| {
                let (this, is_current) = (this.clone(), proxies == current);
                MenuEntry::item(i18n::text(key, cx), move |_, cx| {
                    this.update(cx, |this, cx| this.set_proxies(proxies.clone(), cx));
                })
                .chosen(is_current)
            };
            let from_file = are_in_file.then(|| entry("transfer.import.from_file", Proxies::File));
            let choose = {
                let this = this.clone();
                let label = i18n::text("transfer.import.choose_proxy", cx);
                MenuEntry::item(label, move |window, cx| {
                    this.update(cx, |this, cx| this.open_list(window, cx));
                })
                .chosen(matches!(current, Proxies::Own(_)))
            };
            let mut entries: Vec<MenuEntry> = from_file.into_iter().collect();
            entries.extend([entry("proxies.none", Proxies::Nowhere), choose]);
            entries
        });
        MenuButton::new("import-proxies", name.clone(), chosen(name, None), entries)
    }

    /// What to take in besides the profiles, and how.
    fn wishes(&self, contents: &FileContents, cx: &mut Context<Self>) -> FormGroup {
        let this = cx.entity();
        let labels = &FilePart::Labels;
        let none = if contents.parts.contains(labels) && !self.without.contains(labels) {
            "transfer.import.as_in_file"
        } else {
            "groups.none"
        };
        let group = entries::group_field_in_window(
            "import-group",
            none,
            self.group,
            cx,
            move |id, _, cx| {
                this.update(cx, |this, cx| {
                    this.group = id;
                    cx.notify();
                });
            },
        );
        let rows = [
            FormRow::new(
                i18n::text("transfer.parts.proxies", cx),
                self.proxy_field(contents, cx),
            ),
            FormRow::new(i18n::text("profiles.group", cx), group),
        ];
        let is_switch = |part: &&FilePart| {
            **part != FilePart::Proxies && parts::is_offered(**part, &self.without)
        };
        let switches = contents.parts.iter().filter(is_switch);
        let switches = switches.map(|part| parts::row(*part, &self.without, Self::take_along, cx));
        FormGroup::new(rows.into_iter().chain(switches))
    }

    /// What comes along with the profiles, and what does not.
    fn besides(&self, contents: &FileContents, cx: &App) -> Vec<SharedString> {
        let mut lines = Vec::new();
        if contents.new_routes > 0 && self.proxies == Proxies::File {
            let key = "transfer.import.routes";
            lines.push(i18n::text_counted(key, contents.new_routes, cx));
        }
        if !contents.new_extensions.is_empty() && !self.without.contains(&FilePart::Extensions) {
            let names = contents.new_extensions.join(", ");
            let key = "transfer.import.extensions";
            lines.push(i18n::text_with(key, "names", &names, cx));
        }
        if !contents.parts.contains(&FilePart::BrowserData) {
            lines.push(i18n::text("transfer.import.no_data", cx));
        } else if !self.without.contains(&FilePart::BrowserData) && self.lacks_data {
            lines.push(i18n::text("transfer.import.some_data", cx));
        }
        if self.proxies != Proxies::File && self.has_sealed {
            lines.push(i18n::text("transfer.import.sealed_proxies", cx));
        }
        if self.has_sealed && parts::stay_under_a_password(&self.without) {
            lines.push(i18n::text("transfer.stay_sealed", cx));
        }
        lines
    }

    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.state {
            State::Reading if self.password.is_empty() => {
                card::words(i18n::text("transfer.import.reading", cx), cx).into_any_element()
            }
            State::Useless(problem) => card::trouble(problem.clone(), cx).into_any_element(),
            State::Reading | State::Locked => self.fields.clone().into_any_element(),
            State::Known(contents) => {
                let wishes = self.wishes(contents, cx);
                let besides = self.besides(contents, cx);
                let besides = besides.into_iter().map(|text| card::words(text, cx));
                div()
                    .flex()
                    .flex_col()
                    .gap(metrics::PART_SPACE)
                    .child(wishes)
                    .children(besides)
                    .child(Self::profiles(contents.profiles.len(), cx))
                    .into_any_element()
            }
        }
    }

    fn main_action(&self, cx: &mut Context<Self>) -> Option<Action> {
        let this = cx.entity();
        match &self.state {
            State::Reading if self.password.is_empty() => None,
            State::Reading | State::Locked => {
                let unlock = Action::new(
                    "import-unlock",
                    i18n::text("transfer.import.unlock", cx),
                    ActionLook::Main,
                    move |window, cx| this.update(cx, |this, cx| this.unlock(window, cx)),
                );
                Some(unlock.busy(matches!(self.state, State::Reading)))
            }
            State::Known(_) => {
                let count = self.chosen.len();
                let (label, look) = if count == 0 {
                    (i18n::text("transfer.import.nothing", cx), ActionLook::Quiet)
                } else {
                    let label = i18n::text_counted("transfer.import.add", count, cx);
                    (label, ActionLook::Main)
                };
                Some(Action::new("import-add", label, look, move |window, cx| {
                    this.update(cx, |this, cx| this.begin(window, cx));
                }))
            }
            State::Useless(_) => None,
        }
    }
}

impl Render for Import {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(list) = &self.list {
            let (this, label) = (cx.entity(), i18n::text("transfer.import.back", cx));
            let back = Action::new("import-back", label, ActionLook::Quiet, move |_, cx| {
                this.update(cx, Self::leave_list);
            });
            return Contents::new().child(list.show(window, cx)).buttons([back]);
        }
        let cancel = card::cancel("import-cancel", cx);
        Contents::new()
            .child(self.content(cx))
            .children(self.problem.clone().map(|text| card::trouble(text, cx)))
            .buttons(std::iter::once(cancel).chain(self.main_action(cx)))
    }
}

/// A file with a few profiles for a picture; `None`: one that has a password. `has_list`: the
/// person looks for a proxy.
#[cfg(feature = "test-support")]
pub fn pretend(contents: Option<FileContents>, has_list: bool, window: &mut Window, cx: &mut App) {
    let import = cx.new(|cx| Import::new(PathBuf::from("shops.hiddenpool"), window, cx));
    show(&import, window, cx);
    import.update(cx, |import, cx| {
        match contents {
            Some(contents) => import.take(Ok(contents), window, cx),
            None => import.ask_again(window, cx),
        }
        if has_list {
            import.open_list(window, cx);
        }
    });
}
