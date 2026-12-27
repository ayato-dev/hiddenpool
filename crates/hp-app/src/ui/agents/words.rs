//! What agents do, in words for people.

use gpui_kit::{App, Hsla, SharedString};
use hp_domain::ProfileId;
use hp_domain::agent::{Area, Ask, Consent, JournalEntry, Rights, Rule};
use hp_domain::error::ErrorCode;
use hp_ui::Tone;

use crate::ui::{Ui, i18n};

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

/// "Shop 1, Shop 2 and 3 more".
pub fn profiles(ids: &[ProfileId], cx: &App) -> Option<SharedString> {
    const SHOWN: usize = 3;
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let name = |id: &ProfileId| {
        let outside = lists.profile(*id);
        let card = outside.or_else(|| lists.bin.iter().find(|card| card.id == *id));
        card.map(|card| card.name.to_string())
    };
    let names: Vec<String> = ids.iter().take(SHOWN).filter_map(name).collect();
    if names.is_empty() {
        return (!ids.is_empty()).then(|| i18n::text_counted("agents.profiles", ids.len(), cx));
    }
    let shown = names.join(", ");
    let more = ids.len().saturating_sub(SHOWN);
    if more == 0 {
        return Some(shown.into());
    }
    let more = i18n::number(more, cx);
    let values = [("names", &*shown), ("more", &*more)];
    Some(i18n::locale(cx).fill("agents.and_more", &values).into())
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
        ask.site.clone().map(Into::into),
    ];
    let about: Vec<SharedString> = about.into_iter().flatten().collect();
    if about.is_empty() {
        return does;
    }
    format!("{does}: {}", about.join(", ")).into()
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
    use hp_domain::command::CommandName;

    use super::*;

    /// A text that is not there would show its key.
    #[gpui_kit::test]
    fn whatever_an_agent_does_has_words(cx: &mut gpui_kit::TestAppContext) {
        let mut page = crate::ui::testing::Page::new(cx);
        page.window.update(|_, cx| {
            let names = CommandName::ALL.iter().filter(|name| name.area().is_some());
            // See `Command::wish`.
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
                "profile_launch_direct",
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
