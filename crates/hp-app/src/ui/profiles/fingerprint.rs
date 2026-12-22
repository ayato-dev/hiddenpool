//! What sites see of the computer behind a profile (07 §3.9.5): a line that opens into the
//! values, a new fingerprint and the way back to an old one.

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::fingerprints::{
    FingerprintGet, FingerprintOutput, FingerprintRegenerate, FingerprintRestore, FingerprintUpdate,
};
use hp_domain::identity::{Geolocation, IdentityEdit, Machine, Os, OsFamily, ScreenSize, WebRtc};
use hp_domain::profile::EngineId;
use hp_domain::session::SessionState;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::choice::{Choice, Choices};
use hp_ui::components::fold::Fold;
use hp_ui::components::form::{FormRow, Value};
use hp_ui::components::menu::{Entries, MenuCell, MenuEntry};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::store::Changed;
use super::{engine_name, entries, send};
use crate::ui::choose::{self, Offer};
use crate::ui::confirm::{self, Question};
use crate::ui::proxies::{cell_with, words};
use crate::ui::{Ui, format, i18n};

pub struct Fingerprint {
    id: ProfileId,
    shown: Option<FingerprintOutput>,
    /// Shared by all profiles: whoever compares them opens the values once.
    open: Entity<bool>,
    _subscriptions: [Subscription; 2],
}

impl Fingerprint {
    pub fn new(id: ProfileId, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).profiles.clone();
        let open = Ui::global(cx).fingerprint_open.clone();
        let mut this = Self {
            id,
            shown: None,
            _subscriptions: [
                cx.subscribe(&store, |this, _, _: &Changed, cx| this.read(cx)),
                cx.observe(&open, |_, _, cx| cx.notify()),
            ],
            open,
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let answer = Ui::global(cx).core.call(FingerprintGet {
            profile_id: self.id,
        });
        cx.spawn(async move |this, cx| {
            // A profile that has just been deleted has nothing to show.
            let Ok(output) = answer.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.shown = Some(output);
                cx.notify();
            });
        })
        .detach();
    }

    /// The old fingerprints by the moments they were replaced at.
    fn history(&self, output: &FingerprintOutput) -> Entries {
        let profile_id = self.id;
        let history = output.history.clone();
        Rc::new(move |cx| {
            history
                .iter()
                .map(|old| {
                    let request = FingerprintRestore {
                        profile_id,
                        history_id: old.id,
                    };
                    MenuEntry::item(format::moment(old.replaced_at, cx), move |_, cx| {
                        send(request.clone(), cx, |_, window, cx| {
                            tell("profiles.fingerprint.restored", window, cx);
                        });
                    })
                })
                .collect()
        })
    }

    fn buttons(&self, output: &FingerprintOutput, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let id = self.id;
        let half = metrics::SIDE_PANEL / 2.;
        div()
            .flex()
            .h(metrics::FORM_ROW)
            .border_b_1()
            .border_color(t.line.cell)
            .child(div().flex_1().child(Action::new(
                "fingerprint-new",
                i18n::text("profiles.fingerprint.new", cx),
                ActionLook::Quiet,
                move |window, cx| renew(vec![id], window, cx),
            )))
            .when(!output.history.is_empty(), |this| {
                let back = i18n::text("profiles.fingerprint.back", cx);
                this.child(div().w(px(1.)).bg(t.line.cell)).child(
                    MenuCell::new(
                        "fingerprint-back",
                        back.clone(),
                        div().text_role(TextRole::Body).child(back),
                        self.history(output),
                    )
                    .size(half, metrics::FORM_ROW - px(1.)),
                )
            })
    }
}

fn tell(key: &str, window: &mut Window, cx: &mut App) {
    let text = i18n::text(key, cx);
    toast::show(ToastKind::Info, text, None, window, cx);
}

/// Gives the profiles new fingerprints. Asks first when sites already know one of them.
pub fn renew(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    let known = entries::lists(cx)
        .profiles
        .iter()
        .any(|card| card.last_launch_at.is_some() && ids.contains(&card.id));
    let count = ids.len();
    let run = move |_: &mut Window, cx: &mut App| {
        let request = FingerprintRegenerate {
            profile_ids: ids.clone(),
        };
        send(request, cx, |changed, window, cx| {
            let text = i18n::text_counted("profiles.fingerprint.changed", changed.count, cx);
            toast::show(ToastKind::Info, text, None, window, cx);
        });
    };
    if !known {
        run(window, cx);
        return;
    }
    let question = Question {
        title: i18n::text_counted("profiles.fingerprint.ask", count, cx),
        text: i18n::text("profiles.fingerprint.ask_text", cx),
        yes: i18n::text("profiles.fingerprint.ask_yes", cx),
    };
    confirm::ask(question, run, window, cx);
}

fn system(os: &Os) -> SharedString {
    let family = match os.family {
        OsFamily::Windows => "Windows",
        OsFamily::Macos => "macOS",
        OsFamily::Linux => "Linux",
    };
    format!("{family} {}", os.version)
        .trim_end()
        .to_owned()
        .into()
}

fn text(key: &str, cx: &App) -> SharedString {
    i18n::text(&format!("profiles.fingerprint.{key}"), cx)
}

fn size(screen: ScreenSize) -> String {
    format!("{} × {}", screen.width, screen.height)
}

fn cores(count: u16, cx: &App) -> SharedString {
    i18n::text_counted("profiles.fingerprint.cores", usize::from(count), cx)
}

fn gigabytes(count: u16, cx: &App) -> SharedString {
    i18n::text_with("unit.gigabytes", "count", &count.to_string(), cx)
}

/// `German (Germany)` for `de-DE`; the tag itself when nobody has a word for it.
fn language(tag: &str, cx: &App) -> SharedString {
    let (language, region) = tag.split_once('-').unwrap_or((tag, ""));
    let key = format!("language.{language}");
    let name = i18n::text(&key, cx);
    if *name == *key {
        return tag.to_owned().into();
    }
    if region.is_empty() {
        return name;
    }
    format!("{name} ({})", words::country(region, cx)).into()
}

fn webrtc(mode: WebRtc, cx: &App) -> SharedString {
    text(
        match mode {
            WebRtc::Auto => "webrtc_auto",
            WebRtc::Connections => "webrtc_connections",
            WebRtc::Off => "webrtc_off",
        },
        cx,
    )
}

fn row(name: SharedString, value: impl IntoElement) -> AnyElement {
    FormRow::new(name).child(value).into_any_element()
}

/// Saves a change made by hand.
type Save = Rc<dyn Fn(IdentityEdit, &mut Window, &mut App)>;

impl Fingerprint {
    fn save(&self, cx: &mut Context<Self>) -> Save {
        let (profile_id, this) = (self.id, cx.weak_entity());
        Rc::new(move |edit, _, cx| {
            let this = this.clone();
            send(
                FingerprintUpdate { profile_id, edit },
                cx,
                move |shown, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.shown = Some(shown);
                        cx.notify();
                    });
                },
            );
        })
    }

    /// What sites see, each thing in a row of its own. While the profile is open it can only
    /// be looked at.
    fn rows(&self, output: &FingerprintOutput, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let is_open = entries::lists(cx)
            .session(self.id)
            .is_some_and(SessionState::is_active);
        let save = self.save(cx);
        let cx: &App = cx;
        let identity = &output.identity;
        let menu = |id: &'static str,
                    name: &str,
                    value: SharedString,
                    offers: Vec<(SharedString, bool, IdentityEdit)>| {
            let name = text(name, cx);
            if is_open || offers.len() < 2 {
                return row(name, Value::new(value));
            }
            let save = Rc::clone(&save);
            let entries: Entries = Rc::new(move |_| {
                let entry = |(label, chosen, edit): &(SharedString, bool, IdentityEdit)| {
                    let (save, edit) = (Rc::clone(&save), edit.clone());
                    MenuEntry::item(label.clone(), move |window, cx| {
                        save(edit.clone(), window, cx);
                    })
                    .chosen(*chosen)
                };
                offers.iter().map(entry).collect()
            });
            row(
                name.clone(),
                MenuCell::new(id, name, super::chosen(value, None), entries),
            )
        };
        let as_computer = text("as_computer", cx);
        let shown = identity
            .screen
            .map_or(as_computer.clone(), |screen| size(screen).into());
        let screens = output.choices.screens.iter().rev().map(|screen| {
            let edit = IdentityEdit {
                screen: Some(*screen),
                ..IdentityEdit::default()
            };
            (size(*screen).into(), identity.screen == Some(*screen), edit)
        });
        let mut rows = vec![
            menu("fingerprint-screen", "screen", shown, screens.collect()),
            row(text("gpu", cx), Value::new(as_computer.clone())),
        ];
        rows.extend(Self::machine_rows(output, &menu, cx));
        rows.extend(place_rows(output, is_open, &save, cx));
        let mut modes = vec![WebRtc::Auto, WebRtc::Connections];
        if matches!(identity.machine, Machine::Camoucat { .. }) {
            modes.push(WebRtc::Off);
        }
        let modes = modes.into_iter().map(|mode| {
            let edit = IdentityEdit {
                webrtc: Some(mode),
                ..IdentityEdit::default()
            };
            (webrtc(mode, cx), identity.webrtc == mode, edit)
        });
        let shown = webrtc(identity.webrtc, cx);
        rows.push(menu("fingerprint-webrtc", "webrtc", shown, modes.collect()));
        rows
    }

    fn machine_rows(
        output: &FingerprintOutput,
        menu: &impl Fn(
            &'static str,
            &str,
            SharedString,
            Vec<(SharedString, bool, IdentityEdit)>,
        ) -> AnyElement,
        cx: &App,
    ) -> Vec<AnyElement> {
        let choices = &output.choices;
        let with_cores = |count: u16| IdentityEdit {
            cores: Some(count),
            ..IdentityEdit::default()
        };
        let offered = |own: Option<u16>| {
            let offer =
                move |count: &u16| (cores(*count, cx), own == Some(*count), with_cores(*count));
            choices.cores.iter().map(offer).collect::<Vec<_>>()
        };
        match &output.identity.machine {
            Machine::Camoucat { cores: own, fonts } => {
                let shown = if fonts.is_empty() {
                    text("as_computer", cx)
                } else {
                    fonts.len().to_string().into()
                };
                vec![
                    menu(
                        "fingerprint-cores",
                        "cpu",
                        cores(*own, cx),
                        offered(Some(*own)),
                    ),
                    row(text("fonts", cx), Value::new(shown)),
                ]
            }
            Machine::AliasMode { cores: own, memory } => {
                let browser = engine_name(&EngineId::ALIASMODE);
                let drawn = i18n::text_with("profiles.fingerprint.drawn", "browser", &browser, cx);
                let mut counts = vec![(drawn.clone(), own.is_none(), with_cores(0))];
                counts.extend(offered(*own));
                let with_memory = |count: u16| IdentityEdit {
                    memory: Some(count),
                    ..IdentityEdit::default()
                };
                let mut sizes = vec![(drawn.clone(), memory.is_none(), with_memory(0))];
                sizes.extend(choices.memory.iter().map(|count| {
                    (
                        gigabytes(*count, cx),
                        *memory == Some(*count),
                        with_memory(*count),
                    )
                }));
                let shown = |own: Option<u16>, words: fn(u16, &App) -> SharedString| {
                    own.map_or(drawn.clone(), |count| words(count, cx))
                };
                vec![
                    menu("fingerprint-cores", "cpu", shown(*own, cores), counts),
                    menu(
                        "fingerprint-memory",
                        "memory",
                        shown(*memory, gigabytes),
                        sizes,
                    ),
                    row(text("fonts", cx), Value::new(drawn.clone())),
                ]
            }
        }
    }
}

/// The language, the time zone and what follows them.
fn place_rows(output: &FingerprintOutput, is_open: bool, save: &Save, cx: &App) -> Vec<AnyElement> {
    let identity = &output.identity;
    let geo = identity.geo.as_ref();
    let as_computer = text("as_computer", cx);
    let tag = geo.and_then(|geo| geo.languages.first()).cloned();
    let zone = geo.map(|geo| geo.time_zone.clone());
    let languages = output.choices.languages.iter().map(|tag| Offer {
        value: tag.clone(),
        label: language(tag, cx),
    });
    let mut languages: Vec<Offer> = languages.collect();
    languages.sort_by(|one, other| one.label.cmp(&other.label));
    let zones = output.choices.time_zones.iter().map(|zone| Offer {
        value: zone.clone(),
        label: zone.replace('_', " ").into(),
    });
    let shown = tag
        .as_deref()
        .map_or(as_computer.clone(), |tag| language(tag, cx));
    let by_language: fn(String) -> IdentityEdit = |language| IdentityEdit {
        language: Some(language),
        ..IdentityEdit::default()
    };
    let by_zone: fn(String) -> IdentityEdit = |time_zone| IdentityEdit {
        time_zone: Some(time_zone),
        ..IdentityEdit::default()
    };
    let zone_shown = zone
        .clone()
        .map_or(as_computer, |zone| zone.replace('_', " ").into());
    let mut rows = Vec::new();
    for (id, name, shown, offers, current, edit) in [
        (
            "fingerprint-language",
            "languages",
            shown,
            languages,
            tag,
            by_language,
        ),
        (
            "fingerprint-zone",
            "time_zone",
            zone_shown,
            zones.collect(),
            zone,
            by_zone,
        ),
    ] {
        let name = text(name, cx);
        if is_open {
            rows.push(row(name, Value::new(shown)));
            continue;
        }
        let (save, title) = (Rc::clone(save), name.clone());
        let press = move |window: &mut Window, cx: &mut App| {
            let save = Rc::clone(&save);
            let choose = move |value, window: &mut Window, cx: &mut App| {
                save(edit(value), window, cx);
            };
            choose::open(
                title.clone(),
                offers.clone(),
                current.clone(),
                choose,
                window,
                cx,
            );
        };
        rows.push(row(name, cell_with(id, shown, None, cx, press)));
    }
    if identity.has_own_place && !is_open {
        let save = Rc::clone(save);
        let back = Action::new(
            "fingerprint-follow",
            text("follow", cx),
            ActionLook::Quiet,
            move |window, cx| {
                let edit = IdentityEdit {
                    has_own_place: Some(false),
                    ..IdentityEdit::default()
                };
                save(edit, window, cx);
            },
        );
        let t = tokens(cx);
        rows.push(
            div()
                .h(metrics::FORM_ROW)
                .border_b_1()
                .border_color(t.line.cell)
                .child(back)
                .into_any_element(),
        );
    }
    let answers = [
        (Geolocation::Blocked, "geolocation_blocked"),
        (Geolocation::Exit, "geolocation_exit"),
    ];
    let own = geo.map_or_default(|geo| geo.geolocation);
    if is_open {
        let (_, key) = answers[usize::from(own == Geolocation::Exit)];
        rows.push(row(text("geolocation", cx), Value::new(text(key, cx))));
    } else {
        let answers = answers.map(|(geolocation, key)| {
            let save = Rc::clone(save);
            Choice::new(text(key, cx), own == geolocation, move |window, cx| {
                let edit = IdentityEdit {
                    geolocation: Some(geolocation),
                    ..IdentityEdit::default()
                };
                save(edit, window, cx);
            })
        });
        let name = text("geolocation", cx);
        rows.push(row(
            name.clone(),
            Choices::new("fingerprint-geolocation", name, answers).wide(),
        ));
    }
    rows
}

impl Render for Fingerprint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.open.clone();
        let is_open = *open.read(cx);
        let summary = match &self.shown {
            Some(output) => system(&output.identity.os),
            None => SharedString::default(),
        };
        let details = self.shown.clone().filter(|_| is_open).map(|output| {
            div()
                .children(self.rows(&output, cx))
                .child(self.buttons(&output, cx))
        });
        div()
            .child(Fold::new(
                "fingerprint",
                i18n::text("profiles.fingerprint.title", cx),
                summary,
                is_open,
                move |_, cx| {
                    open.update(cx, |open, cx| {
                        *open = !*open;
                        cx.notify();
                    });
                },
            ))
            .children(details)
    }
}
