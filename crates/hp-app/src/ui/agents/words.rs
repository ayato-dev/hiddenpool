//! What agents do, in words for people.

use gpui_kit::{App, Hsla, SharedString};
use hp_domain::agent::{Area, Ask, Consent, JournalEntry, Rights, Rule};
use hp_domain::command::CommandName;
use hp_domain::error::ErrorCode;
use hp_domain::profile::{ProfileCard, ProfileKind};
use hp_domain::{
    ExtensionId, ExtensionSetId, GroupId, PresetId, ProfileId, RouteId, StageId, SubscriptionId,
};
use hp_ui::Tone;
use serde_json::Value;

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

/// The names of everything else a call is about.
fn things(params: &Value, cx: &App) -> Option<SharedString> {
    let mut ids = Vec::new();
    find_ids(params, &mut ids);
    let names = ids.iter().filter_map(|id| name_of(id, cx)).take(SHOWN);
    let names: Vec<String> = names.map(|name| name.to_string()).collect();
    (!names.is_empty()).then(|| first_names(&names, ids.len(), cx))
}

fn find_ids<'a>(params: &'a Value, ids: &mut Vec<&'a str>) {
    // Profiles have a place of their own. Whatever only takes the place of the others would look
    // as if the same happened to it.
    const LEFT_OUT: [&str; 4] = [
        "profile_id",
        "profile_ids",
        "reassign_to",
        "move_to_stage_id",
    ];
    match params {
        Value::String(text) if text.parse::<RouteId>().is_ok() => ids.push(text),
        Value::Array(values) => values.iter().for_each(|value| find_ids(value, ids)),
        Value::Object(fields) => {
            let fields = fields.iter();
            let told = fields.filter(|(field, _)| !LEFT_OUT.contains(&field.as_str()));
            told.for_each(|(_, value)| find_ids(value, ids));
        }
        _ => {}
    }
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
    let does = wants(ask, cx);
    let about = [
        profiles(&ask.profile_ids, cx),
        things(&ask.params, cx),
        ask.site.clone().map(Into::into),
    ];
    let about: Vec<SharedString> = about.into_iter().flatten().collect();
    if about.is_empty() {
        return does;
    }
    format!("{does}: {}", about.join(", ")).into()
}

/// The same for a notice of the system, which writes it down where everybody finds it. What the
/// journal does not keep is not told there either, and a profile nobody knows yet may be of those.
pub fn notice(ask: &Ask, cx: &App) -> SharedString {
    let may_be_named =
        |card: &ProfileCard| card.seal.is_none() && card.kind != ProfileKind::Disposable;
    let mut ids = ask.profile_ids.iter();
    if ids.all(|id| card(*id, cx).is_some_and(may_be_named)) {
        asks_about(ask, cx)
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
