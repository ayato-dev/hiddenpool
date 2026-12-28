//! What agents do, in words for people.

use gpui_kit::{App, Hsla, SharedString};
use hp_domain::agent::{Area, Ask, Consent, JournalEntry, Rights, Rule};
use hp_domain::command::CommandName;
use hp_domain::error::ErrorCode;
use hp_domain::profile::{EngineId, ProfileCard, ProfileKind};
use hp_domain::{
    ExtensionId, ExtensionSetId, GroupId, PresetId, ProfileId, RouteId, StageId, SubscriptionId,
};
use hp_ui::Tone;
use serde_json::Value;

use crate::ui::profiles::engine_name;
use crate::ui::{Ui, extensions, i18n, proxies};

/// What a command does: "Open a page".
pub fn does(command: &str, cx: &App) -> SharedString {
    i18n::text(&format!("agents.does.{command}"), cx)
}

pub fn rule(rule: Rule, cx: &App) -> SharedString {
    i18n::text(&format!("agents.rule.{}", rule.as_str()), cx)
}

pub fn rule_color(rule: Rule) -> Hsla {
    let tone = match rule {
        Rule::Allow => Tone::Mint,
        Rule::Ask => Tone::Peach,
        Rule::Deny => Tone::Rose,
    };
    tone.color()
}

/// What an agent may do, in a few words for the list.
pub fn mode(rights: &Rights, cx: &App) -> SharedString {
    if let Some(rule) = rights.only_rule() {
        return i18n::text(&format!("agents.mode.{}", rule.as_str()), cx);
    }
    let allowed = i18n::number(rights.count(Rule::Allow), cx);
    let whole = i18n::number(Area::ALL.len(), cx);
    let values = [("count", &*allowed), ("whole", &*whole)];
    i18n::locale(cx).fill("agents.allowed_of", &values).into()
}

/// The same in a sentence.
pub fn mode_about(rights: &Rights, cx: &App) -> SharedString {
    let key = match rights.only_rule() {
        Some(rule) => rule.as_str(),
        None if *rights == Rights::default() => "usual",
        None => "own",
    };
    i18n::text(&format!("agents.mode_about.{key}"), cx)
}

/// How many names are told before "and more".
const SHOWN: usize = 3;

/// "Shop 1, Shop 2 and 3 more": of so many things. Whatever has no name is one of the others.
fn first_names(names: &[String], whole: usize, cx: &App) -> SharedString {
    let shown = names.join(", ");
    let more = whole.saturating_sub(names.len());
    if more == 0 {
        return shown.into();
    }
    let more = i18n::number(more, cx);
    let values = [("names", &*shown), ("more", &*more)];
    i18n::locale(cx).fill("agents.and_more", &values).into()
}

fn card(id: ProfileId, cx: &App) -> Option<&ProfileCard> {
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let outside = lists.profile(id);
    outside.or_else(|| lists.bin.iter().find(|card| card.id == id))
}

pub fn profiles(ids: &[ProfileId], cx: &App) -> Option<SharedString> {
    let name = |id: &ProfileId| card(*id, cx).map(|card| card.name.to_string());
    let names: Vec<String> = ids.iter().take(SHOWN).filter_map(name).collect();
    if names.is_empty() {
        return (!ids.is_empty()).then(|| i18n::text_counted("agents.profiles", ids.len(), cx));
    }
    Some(first_names(&names, ids.len(), cx))
}

/// What the person calls something with this id, whatever it is: no two things have the same.
pub fn name_of(id: &str, cx: &App) -> Option<SharedString> {
    let RouteId(id) = id.parse().ok()?;
    if RouteId(id) == RouteId::DIRECT {
        return Some(proxies::words::name(RouteId::DIRECT, cx));
    }
    let ui = Ui::global(cx);
    let lists = ui.profiles.read(cx).lists();
    let (proxies, library) = (ui.proxies.read(cx), ui.extensions.read(cx));
    let mut subscriptions = proxies.subscriptions().iter();
    let names = [
        proxies.card(RouteId(id)).map(|card| card.name.to_string()),
        library
            .set(ExtensionSetId(id))
            .map(|set| set.name.to_string()),
        lists.group(GroupId(id)).map(|group| group.name.to_string()),
        lists.stage(StageId(id)).map(|stage| stage.name.to_string()),
        lists
            .preset(PresetId(id))
            .map(|preset| preset.name.to_string()),
        subscriptions
            .find(|card| card.id == SubscriptionId(id))
            .map(|card| card.name.to_string()),
    ];
    let extension = library.card(ExtensionId(id));
    let extension = extension.map(|card| extensions::words::name(card, cx));
    extension.or_else(|| names.into_iter().flatten().next().map(Into::into))
}

/// The names of everything else a call is about, but for the site it names already.
fn things(ask: &Ask, cx: &App) -> Option<SharedString> {
    let mut things = Vec::new();
    find_things(&ask.params, false, &mut things);
    let site = ask.site.as_deref();
    things.retain(|thing| !matches!(thing, Thing::Text(text) if Some(text.as_str()) == site));
    let names = things.iter().filter_map(|thing| match thing {
        Thing::Id(id) => name_of(id, cx),
        Thing::Text(text) => Some(text.into()),
    });
    let names = names.map(|name| in_one_line(&name)).take(SHOWN);
    let names: Vec<String> = names.collect();
    (!names.is_empty()).then(|| first_names(&names, things.len(), cx))
}

enum Thing<'a> {
    /// Of something the person has a name for.
    Id(&'a str),
    Text(String),
}

/// `is_name`: a text here names something by itself.
fn find_things<'a>(params: &'a Value, is_name: bool, things: &mut Vec<Thing<'a>>) {
    // Profiles have a place of their own. Whatever only takes the place of the others would look
    // as if the same happened to it.
    const LEFT_OUT: [&str; 4] = [
        "profile_id",
        "profile_ids",
        "reassign_to",
        "move_to_stage_id",
    ];
    // `servers` and `sites` are those in a text the agent has brought.
    const NAMES: [&str; 11] = [
        "entry", "from", "host", "name", "pages", "path", "servers", "sites", "source", "tag",
        "url",
    ];
    match params {
        Value::String(text) if is_name => things.push(Thing::Text(text.clone())),
        Value::String(text) if text.parse::<RouteId>().is_ok() => things.push(Thing::Id(text)),
        Value::Array(values) => {
            let values = values.iter();
            values.for_each(|value| find_things(value, is_name, things));
        }
        Value::Object(fields) => {
            let text = |field: &str| fields.get(field).and_then(Value::as_str);
            if let (Some(engine), Some(version)) = (text("engine"), text("version"))
                && let Ok(engine) = EngineId::try_from(engine.to_owned())
            {
                let engine = engine_name(&engine);
                things.push(Thing::Text(format!("{engine} {version}")));
            }
            for (field, value) in fields {
                let field = field.as_str();
                if !LEFT_OUT.contains(&field) {
                    find_things(value, NAMES.contains(&field), things);
                }
            }
        }
        _ => {}
    }
}

/// A text of the agent or of a stranger. It neither pushes the question out of sight nor passes
/// for a part of it. A long one is cut in the middle: the end of a host tells whose it is.
fn in_one_line(text: &str) -> String {
    const HALF: usize = 40;
    // Those that cannot be seen turn letters around or hide them.
    let is_seen = |c: &char| {
        !matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let seen: String = text.chars().filter(is_seen).collect();
    let words = seen.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let mut line: Vec<char> = words.join(" ").chars().collect();
    if line.len() > 2 * HALF {
        line.splice(HALF..=line.len() - HALF, ['…']);
    }
    line.into_iter().collect()
}

/// What a newer version of an extension wants, when that is what the person is asked about.
pub fn new_rights(ask: &Ask, cx: &App) -> Vec<SharedString> {
    let is_about_it = ask.command == CommandName::ExtensionAcceptUpdate.as_str();
    let id = ask.params["extension_id"].as_str().filter(|_| is_about_it);
    let id = id.and_then(|id| id.parse().ok());
    let library = Ui::global(cx).extensions.read(cx);
    let card = id.and_then(|id| library.card(id));
    let waiting = card.and_then(|card| card.waiting.as_ref());
    // By now another one may wait, and nobody is asked about that.
    let asked = waiting.filter(|waiting| ask.params["version"] == waiting.version.as_str());
    let rights = asked.map(|waiting| extensions::words::rights(&waiting.wants, cx));
    rights.unwrap_or_default()
}

pub fn asks_title(ask: &Ask, cx: &App) -> SharedString {
    i18n::text_with("agents.asks", "name", ask.agent.as_str(), cx)
}

/// "Move profiles to Trash".
pub fn wants(ask: &Ask, cx: &App) -> SharedString {
    does(&ask.command, cx)
}

/// And with what: "Move profiles to Trash: Shop 1".
pub fn asks_about(ask: &Ask, cx: &App) -> SharedString {
    with(ask, things(ask, cx), cx)
}

fn with(ask: &Ask, things: Option<SharedString>, cx: &App) -> SharedString {
    let does = wants(ask, cx);
    let about = [
        profiles(&ask.profile_ids, cx),
        things,
        ask.site.clone().map(Into::into),
    ];
    let about: Vec<SharedString> = about.into_iter().flatten().collect();
    if about.is_empty() {
        return does;
    }
    format!("{does}: {}", about.join(", ")).into()
}

/// Less of it for a notice of the system, which writes it down where everybody finds it. What the
/// journal does not keep is not told there either, and a profile nobody knows yet may be of those.
pub fn notice(ask: &Ask, cx: &App) -> SharedString {
    let may_be_named =
        |card: &ProfileCard| card.seal.is_none() && card.kind != ProfileKind::Disposable;
    let mut ids = ask.profile_ids.iter();
    if ids.all(|id| card(*id, cx).is_some_and(may_be_named)) {
        with(ask, None, cx)
    } else {
        wants(ask, cx)
    }
}

/// Why a call has come to nothing.
pub fn failure(entry: &JournalEntry, cx: &App) -> Option<SharedString> {
    let error = entry.error?;
    Some(match (entry.consent, error) {
        (Some(Consent::Refused), _) => i18n::text("agents.outcome.refused", cx),
        (Some(Consent::Unanswered), _) => i18n::text("agents.outcome.unanswered", cx),
        (_, ErrorCode::NotAllowed) => i18n::text("agents.outcome.not_allowed", cx),
        (_, ErrorCode::Cancelled) => i18n::text("agents.outcome.cancelled", cx),
        (_, error) => i18n::text(&format!("errors.{}", error.as_str()), cx),
    })
}

/// How it has gone well.
pub fn success(entry: &JournalEntry, cx: &App) -> SharedString {
    let key = match entry.consent {
        Some(Consent::Given) => "agents.outcome.given",
        Some(Consent::Remembered) => "agents.outcome.remembered",
        _ => "agents.outcome.done",
    };
    i18n::text(key, cx)
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use hp_domain::command::routes::RouteCreate;
    use hp_domain::profile::AgentName;
    use hp_domain::{AgentId, AskId};
    use serde_json::json;

    use super::*;

    /// An id tells a person nothing.
    #[gpui_kit::test]
    fn a_question_names_what_it_is_about(cx: &mut gpui_kit::TestAppContext) {
        let mut page = crate::ui::testing::Page::new(cx);
        let mut proxy = |name: &str| {
            let new = json!({ "name": name, "kind": "tor" });
            page.ask(serde_json::from_value::<RouteCreate>(new).unwrap())
                .id
        };
        let routes = ["A", "B", "C", "D"].map(&mut proxy);
        let other = proxy("Other");
        page.settle();
        page.window.update(|_, cx| {
            let ask = |params: Value| Ask {
                id: AskId::new(),
                agent_id: AgentId::new(),
                agent: AgentName::new("Claude").unwrap(),
                command: "route_delete".to_owned(),
                profile_ids: Vec::new(),
                site: None,
                params,
                asked_at: 0,
                until: 0,
                can_remember: true,
                is_again: false,
            };
            let two = ask(json!({ "route_ids": routes[..2], "reassign_to": other }));
            let does = wants(&two, cx);
            assert_eq!(asks_about(&two, cx), format!("{does}: A, B"));
            let four = asks_about(&ask(json!({ "route_ids": routes })), cx);
            assert!(four.contains("A, B, C") && !four.contains('D'), "{four}");
            // Whoever is not there any more has no name, and hides nobody else's.
            let gone = [RouteId::new(), RouteId::new(), RouteId::new()];
            let one = [&gone[..], &routes[3..]].concat();
            let one = asks_about(&ask(json!({ "route_ids": one })), cx);
            let more = i18n::locale(cx).fill("agents.and_more", &[("names", "D"), ("more", "3")]);
            assert_eq!(one, format!("{does}: {more}"));
            let gone = ask(json!({ "route_ids": gone }));
            assert_eq!(asks_about(&gone, cx), does);
            assert_eq!(name_of(&other.to_string(), cx).unwrap(), "Other");

            // What the agent has written is told too, and cannot pass for the words around it.
            let told = |params: Value| {
                let told = asks_about(&ask(params), cx);
                told.strip_prefix(&*does).unwrap().to_owned()
            };
            for (params, wanted) in [
                (json!({ "source": "C:\\clock.zip" }), ": C:\\clock.zip"),
                (json!({ "entry": "notes", "families": [] }), ": notes"),
                (json!({ "tag": "shops" }), ": shops"),
                (
                    json!({ "engine": "aliasmode", "version": "159.0" }),
                    ": Chrome 159.0",
                ),
                (
                    json!({ "kind": "proxy", "host": "a.example", "port": 1, "login": "ada" }),
                    ": a.example",
                ),
                (
                    json!({ "text": "… 9", "servers": ["a.example:1", "b.example:2"] }),
                    ": a.example:1, b.example:2",
                ),
                (json!({ "engine": "aliasmode", "count": 3 }), ""),
                (json!({ "source": "a\n\nb \u{202e}c\u{200b}d" }), ": a b cd"),
                // Like an id, but the agent has made it up.
                (
                    json!({ "tag": "01900000-0000-7000-8000-000000000001" }),
                    ": 01900000-0000-7000-8000-000000000001",
                ),
            ] {
                assert_eq!(told(params), wanted);
            }
            let long = format!("a.example.{}.b.example", "x".repeat(500));
            let long = told(json!({ "host": long }));
            assert!(long.starts_with(": a.example.x"), "{long}");
            assert!(long.ends_with("x.b.example"), "{long}");
            assert_eq!(long.chars().count(), ": ".len() + 80);
            // The site is named once.
            let page = Ask {
                site: Some("https://a.example".to_owned()),
                ..ask(json!({ "url": "https://a.example" }))
            };
            assert_eq!(asks_about(&page, cx), format!("{does}: https://a.example"));
        });
    }

    /// A text that is not there would show its key.
    #[gpui_kit::test]
    fn whatever_an_agent_does_has_words(cx: &mut gpui_kit::TestAppContext) {
        let mut page = crate::ui::testing::Page::new(cx);
        page.window.update(|_, cx| {
            let names = CommandName::ALL.iter().filter(|name| name.area().is_some());
            // See `Command::wish` and `Core::wish`.
            let beyond = [
                "cookie_clear_open",
                "cookie_clear_open_direct",
                "cookie_export_open",
                "cookie_export_open_direct",
                "cookie_import_open",
                "cookie_import_open_direct",
                "cookie_list_open",
                "cookie_list_open_direct",
                "profile_create_proxies",
                "profile_create_proxies_use_pages",
                "profile_create_use_pages",
                "profile_launch_delete",
                "profile_launch_direct",
                "profile_launch_direct_delete",
                "profile_launch_edit",
                "profile_launch_edit_delete",
                "profile_launch_edit_direct",
                "profile_launch_edit_direct_delete",
                "profile_reroute_delete",
                "profile_reroute_direct",
                "profile_reroute_direct_delete",
                "profile_stop_delete",
                "profile_update_direct",
                "profile_update_direct_proxies",
                "profile_update_direct_proxies_use_pages",
                "profile_update_direct_use_pages",
                "profile_update_proxies",
                "profile_update_proxies_use_pages",
                "profile_update_use_pages",
                "route_delete_direct_proxies",
                "route_delete_proxies",
                "route_distribute_direct",
            ];
            for name in names.map(|name| name.as_str()).chain(beyond) {
                let words = does(name, cx);
                assert!(!words.contains("agents.does"), "{words}");
            }
            for area in Area::ALL {
                for part in ["area", "area_about"] {
                    let words = i18n::text(&format!("agents.{part}.{}", area.as_str()), cx);
                    assert!(!words.contains("agents."), "{words}");
                }
            }
            let own = Rights::all(Rule::Allow).with(Area::Delete, Rule::Deny);
            for rights in Rule::ALL
                .map(Rights::all)
                .into_iter()
                .chain([own, Rights::default()])
            {
                assert!(!mode(&rights, cx).contains("agents."));
                assert!(!mode_about(&rights, cx).contains("agents."));
            }
        });
    }
}
