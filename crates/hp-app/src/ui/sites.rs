//! Which sites open without a proxy, and which only past the filter of the provider.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window, div,
};
use hp_domain::command::routes::SitesCheck;
use hp_domain::host::Host;
use hp_domain::route::SiteAnswer;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::Contents;
use hp_ui::components::form::{FormGroup, FormRow, Problem, TextField};

use crate::ui::awaited::{self, Awaited, Awaits};
use crate::ui::settings_store::SettingsStore;
use crate::ui::{Ui, i18n, settings_controls};

/// Those that are kept back most often.
const OFTEN: [(&str, &str); 6] = [
    ("YouTube", "www.youtube.com"),
    ("Discord", "discord.com"),
    ("Instagram", "www.instagram.com"),
    ("Facebook", "www.facebook.com"),
    ("X", "x.com"),
    ("WhatsApp", "web.whatsapp.com"),
];
/// The videos of `YouTube` come from elsewhere, and a filter may have a rule of its own for them.
const VIDEOS: &str = "redirector.googlevideo.com";

struct Site {
    name: SharedString,
    host: Host,
    /// `None`: nobody knows yet.
    answer: Option<SiteAnswer>,
}

struct Sites {
    awaited: Awaited,
    known: Vec<Site>,
    other: Entity<InputState>,
    _subscription: Subscription,
}

impl Awaits for Sites {
    fn awaited(&mut self) -> &mut Awaited {
        &mut self.awaited
    }
}

pub fn open(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let sites = cx.new(|cx| Sites::new(window, cx));
    let title = |_: &Sites, cx: &App| i18n::text("sites.title", cx);
    awaited::open(&sites, title, window, cx);
    sites.update(cx, |sites, cx| sites.look(window, cx));
}

impl Sites {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = i18n::text("sites.other", cx);
        let other = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let subscription =
            cx.subscribe_in(&other, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add(window, cx),
                InputEvent::Change => {
                    this.awaited.forgive();
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => {}
            });
        let mut often = vec![(i18n::text("sites.videos", cx), VIDEOS)];
        often.extend(OFTEN.map(|(name, host)| (name.into(), host)));
        // YouTube itself comes before its videos.
        often.swap(0, 1);
        let known = often.into_iter().filter_map(|(name, host)| {
            let host = host.parse().ok()?;
            Some(Site {
                name,
                host,
                answer: None,
            })
        });
        Self {
            awaited: Awaited::default(),
            known: known.collect(),
            other,
            _subscription: subscription,
        }
    }

    /// Takes the site the person has written, in whatever form it was copied.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awaited.is_busy() {
            return;
        }
        let text = self.other.read(cx).value();
        let Some(host) = site_in(&text) else {
            self.awaited.blame(i18n::text("sites.not_a_site", cx));
            return cx.notify();
        };
        self.other
            .update(cx, |other, cx| other.set_value("", window, cx));
        self.known.retain(|known| known.host != host);
        let site = Site {
            name: host.to_string().into(),
            host,
            answer: None,
        };
        self.known.insert(0, site);
        self.look(window, cx);
    }

    /// Asks about all of them anew.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.awaited.begin() {
            return;
        }
        for site in &mut self.known {
            site.answer = None;
        }
        cx.notify();
        let sites = self.known.iter().map(|site| site.host.clone()).collect();
        let answer = Ui::global(cx).core.call(SitesCheck { sites });
        cx.spawn_in(window, async move |this, cx| {
            let Some(answers) = awaited::hear(&this, answer, cx).await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.take(answers);
                cx.notify();
            });
        })
        .detach();
    }

    fn take(&mut self, answers: Vec<SiteAnswer>) {
        self.awaited.end();
        for (site, answer) in self.known.iter_mut().zip(answers) {
            site.answer = Some(answer);
        }
    }

    fn has(&self, wanted: SiteAnswer) -> bool {
        self.known.iter().any(|site| site.answer == Some(wanted))
    }
}

/// `https://www.example.com/a?b`, `example.com:443` and `example.com` are the same site.
fn site_in(text: &str) -> Option<Host> {
    let text = text.trim();
    let rest = text.split_once("://").map_or(text, |(_, rest)| rest);
    let name = rest.split(['/', '?', '#', ':']).next()?;
    let site = name.parse().ok()?;
    matches!(&site, Host::Name(name) if name.contains('.')).then_some(site)
}

fn told(answer: Option<SiteAnswer>, cx: &App) -> SharedString {
    let key = match answer {
        None => "sites.looking",
        Some(SiteAnswer::Open) => "sites.open",
        Some(SiteAnswer::Slipped) => "sites.slipped",
        Some(SiteAnswer::Stuck) => "sites.stuck",
        Some(SiteAnswer::Replaced) => "sites.replaced",
        Some(SiteAnswer::Closed) => "sites.closed",
        Some(SiteAnswer::NotFound) => "sites.not_found",
    };
    i18n::text(key, cx)
}

impl Render for Sites {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = |site: &Site| FormRow::told(site.name.clone(), told(site.answer, cx));
        let rows = self.known.iter().map(row);
        let again = {
            let this = cx.entity();
            let label = i18n::text("profiles.try_again", cx);
            Action::new(
                "sites-again",
                label,
                ActionLook::Quiet,
                move |window, cx| {
                    this.update(cx, |this, cx| this.look(window, cx));
                },
            )
        };
        let is_wanted =
            self.has(SiteAnswer::Slipped) && !SettingsStore::db(cx).network_past_filters;
        let turn_on = is_wanted.then(|| {
            let label = i18n::text("sites.turn_on", cx);
            Action::new("sites-turn-on", label, ActionLook::Main, |window, cx| {
                window.close_dialog(cx);
                settings_controls::change(cx, |settings, cx| settings.set_past_filters(true, cx));
            })
        });
        let other = TextField::new(&self.other, i18n::text("sites.other", cx));
        let again = again.busy(self.awaited.is_busy());
        Contents::new()
            .child(FormGroup::new(rows))
            .child(div().flex().child(other))
            .children(self.awaited.problem().map(Problem::new))
            .buttons([Some(again), turn_on].into_iter().flatten())
    }
}

/// The answers of a provider that keeps much back, for a picture.
#[cfg(feature = "test-support")]
pub fn pretend(window: &mut Window, cx: &mut App) {
    let sites = cx.new(|cx| {
        let mut sites = Sites::new(window, cx);
        sites.take(vec![
            SiteAnswer::Slipped,
            SiteAnswer::Slipped,
            SiteAnswer::Closed,
            SiteAnswer::Open,
            SiteAnswer::Stuck,
            SiteAnswer::Replaced,
            SiteAnswer::Slipped,
        ]);
        sites
    });
    let title = |_: &Sites, cx: &App| i18n::text("sites.title", cx);
    awaited::open(&sites, title, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_taken_as_it_was_copied() {
        for text in [
            "example.com",
            " https://example.com/watch?v=1 ",
            "http://Example.com:8080",
            "example.com/#top",
        ] {
            assert_eq!(site_in(text), "example.com".parse().ok(), "{text}");
        }
        for text in ["", "example", "https://", "192.0.2.1", "two words.com"] {
            assert_eq!(site_in(text), None, "{text}");
        }
    }
}
