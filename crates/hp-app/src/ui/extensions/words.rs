//! What extensions are called and what they may do, in words.

use gpui_kit::{AnyElement, App, IntoElement as _, Pixels, SharedString, Styled as _, img};
use hp_domain::catalogue::ReadyExtension;
use hp_domain::extension::{
    ALL_SITES, ExtensionCard, Family, Misfit, Origin, PackageProblem, Rights,
};
use hp_domain::profile::EngineId;
use hp_ui::components::tile::Tile;
use hp_ui::{Icon, Logo, Tone};

use crate::ui::{Ui, i18n, profiles};

pub fn name(card: &ExtensionCard, cx: &App) -> SharedString {
    let language = i18n::locale(cx).code();
    card.description
        .name
        .in_language(language)
        .to_owned()
        .into()
}

/// In how many profiles an extension is.
pub fn used(count: usize, cx: &App) -> SharedString {
    if count == 0 {
        i18n::text("extensions.unused", cx)
    } else {
        i18n::text_counted("proxies.profiles", count, cx)
    }
}

fn engine(family: Family) -> EngineId {
    match family {
        Family::Chromium => EngineId::ALIASMODE,
        Family::Firefox => EngineId::CAMOUCAT,
    }
}

/// The browser the extension is for. People know its name, not its family.
pub fn browser(family: Family) -> SharedString {
    profiles::engine_name(&engine(family))
}

pub fn logo(family: Family) -> Option<Logo> {
    profiles::engine_logo(&engine(family))
}

pub fn origin(card: &ExtensionCard, cx: &App) -> SharedString {
    match card.origin {
        Origin::ChromeStore => store(Family::Chromium),
        Origin::Mozilla { .. } => store(Family::Firefox),
        Origin::Catalogue { .. } => i18n::text("extensions.ready.title", cx),
        Origin::File => i18n::text("extensions.from_file", cx),
    }
}

/// The store of a family of browsers. Its name is the same in every language.
pub fn store(family: Family) -> SharedString {
    match family {
        Family::Chromium => "Chrome Web Store".into(),
        Family::Firefox => "Firefox Add-ons".into(),
    }
}

/// What the list of ready extensions says about one that has come from there.
pub fn ready<'a>(card: &ExtensionCard, cx: &'a App) -> Option<&'a ReadyExtension> {
    match &card.origin {
        Origin::Catalogue { entry } => Ui::global(cx).extensions.read(cx).ready_one(entry),
        _ => None,
    }
}

/// The page of the extension in its store, or that of its author, and what to call it.
pub fn page(card: &ExtensionCard, cx: &App) -> Option<(SharedString, String)> {
    let in_store = |address| Some((i18n::text("extensions.in_store", cx), address));
    match &card.origin {
        Origin::ChromeStore => {
            let id = &card.description.browser_id;
            in_store(format!("https://chromewebstore.google.com/detail/{id}"))
        }
        Origin::Mozilla { slug } => {
            in_store(format!("https://addons.mozilla.org/firefox/addon/{slug}/"))
        }
        Origin::Catalogue { .. } => {
            let home = ready(card, cx)?.home.clone();
            Some((i18n::text("extensions.home", cx), home))
        }
        Origin::File => None,
    }
}

/// What is good to know about a ready extension before it is given to a profile.
pub fn notice(ready: &ReadyExtension, cx: &App) -> Option<SharedString> {
    let notice = ready.notice.as_ref()?;
    let language = i18n::locale(cx).code();
    Some(notice.in_language(language).to_owned().into())
}

/// The picture its author has drawn, by its file, or ours.
pub fn picture(icon: Option<&str>, size: Pixels) -> AnyElement {
    let ours = move || {
        Tile::new(Icon::Puzzle, Tone::Rose)
            .size(size)
            .into_any_element()
    };
    match icon {
        Some(file) => {
            use gpui_kit::StyledImage as _;
            img(std::path::PathBuf::from(file))
                .size(size)
                .flex_none()
                .rounded(size * 0.25)
                .with_fallback(ours)
                .into_any_element()
        }
        None => ours(),
    }
}

/// What a person should know about, the widest first. The rest harms nobody.
pub fn rights(rights: &Rights, cx: &App) -> Vec<SharedString> {
    const KNOWN: [&str; 17] = [
        "tabs",
        "history",
        "bookmarks",
        "cookies",
        "webRequest",
        "webRequestBlocking",
        "declarativeNetRequest",
        "declarativeNetRequestWithHostAccess",
        "scripting",
        "downloads",
        "clipboardRead",
        "geolocation",
        "management",
        "debugger",
        "nativeMessaging",
        "privacy",
        "browsingData",
    ];
    const SAME: [(&str, &str); 3] = [
        ("webRequestBlocking", "webRequest"),
        ("declarativeNetRequest", "webRequest"),
        ("declarativeNetRequestWithHostAccess", "webRequest"),
    ];
    let mut told = Vec::new();
    if rights.sites.iter().any(|site| site == ALL_SITES) {
        told.push(i18n::text("extensions.rights.all_sites", cx));
    } else if !rights.sites.is_empty() {
        let mut hosts: Vec<&str> = rights.sites.iter().map(|site| host(site)).collect();
        hosts.dedup();
        let hosts = hosts.join(", ");
        told.push(i18n::text_with(
            "extensions.rights.sites",
            "sites",
            &hosts,
            cx,
        ));
    }
    let known = rights.permissions.iter().map(String::as_str);
    for right in known.filter(|right| KNOWN.contains(right)) {
        let same = SAME.iter().find(|(other, _)| *other == right);
        let right = same.map_or(right, |(_, first)| first);
        let text = i18n::text(&format!("extensions.rights.{right}"), cx);
        if !told.contains(&text) {
            told.push(text);
        }
    }
    told
}

/// `example.com` of `*://*.example.com/*`.
fn host(pattern: &str) -> &str {
    let rest = pattern.split_once("://").map_or(pattern, |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or(rest);
    host.strip_prefix("*.").unwrap_or(host)
}

/// What needs a word of the person, or what is wrong: short enough for a line of the list.
pub fn trouble(card: &ExtensionCard, cx: &App) -> Option<SharedString> {
    if card.waiting.is_some() {
        return Some(i18n::text("extensions.waits", cx));
    }
    let key = problem_key(card.problem?);
    Some(i18n::text(&format!("extensions.{key}"), cx))
}

/// The same problem in full, for the window. A waiting version has a question of its own there.
pub fn trouble_in_full(card: &ExtensionCard, cx: &App) -> Option<SharedString> {
    if card.waiting.is_some() {
        return None;
    }
    let key = problem_key(card.problem?);
    Some(i18n::text(&format!("extensions.about_{key}"), cx))
}

/// Why a browser does not take the extension.
pub fn misfit(misfit: Misfit, cx: &App) -> SharedString {
    let key = match misfit {
        Misfit::OtherBrowser => "extensions.other_browser",
        Misfit::OldBrowser => "extensions.old_browser",
        Misfit::NewBrowser => "extensions.new_browser",
    };
    i18n::text(key, cx)
}

fn problem_key(problem: PackageProblem) -> &'static str {
    match problem {
        PackageProblem::NotFound => "gone",
        PackageProblem::ChangesProxy => "wants_proxy",
        PackageProblem::Unreadable => "files_gone",
        _ => "not_updated",
    }
}
