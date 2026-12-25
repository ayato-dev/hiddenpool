//! Which profiles get which extensions: a person ticks them at a profile, at a set, or gives an
//! extension to many profiles at once.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{App, IntoElement as _, SharedString, Window};
use hp_domain::command::extensions::{ExtensionSetUpdate, ProfileExtensions};
use hp_domain::command::profiles::ProfileRevert;
use hp_domain::extension::{Chosen, ExtensionCard, ExtensionSet, Family, Misfit};
use hp_domain::profile::{EngineId, ProfileCard};
use hp_domain::{ExtensionId, ExtensionSetId, ProfileId};
use hp_ui::components::Callback;
use hp_ui::components::tile::Tile;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, Tone, metrics};

use super::store::ExtensionsStore;
use super::words;
use crate::ui::choose::{self, Offer, Sign};
use crate::ui::core_link::send;
use crate::ui::engines;
use crate::ui::tick::{self, Line, Part};
use crate::ui::{Ui, i18n, profiles};

/// What a line of a list is about.
#[derive(Clone, Copy)]
enum Item {
    Set(ExtensionSetId),
    Extension(ExtensionId),
}

impl Item {
    fn read(line: &str) -> Option<Self> {
        let set = line.strip_prefix("set-").and_then(|id| id.parse().ok());
        set.map(Self::Set)
            .or_else(|| Some(Self::Extension(line.parse().ok()?)))
    }
}

fn store(cx: &App) -> &ExtensionsStore {
    Ui::global(cx).extensions.read(cx)
}

fn line(card: &ExtensionCard, is_on: bool, cx: &App) -> Line {
    Line {
        id: card.id.to_string().into(),
        label: words::name(card, cx),
        detail: Some(words::browser(card.description.family)),
        picture: words::picture(card, metrics::TILE_SMALL),
        is_on,
        is_enabled: true,
    }
}

/// A browser extensions are chosen for, and its version, if it is known.
#[derive(PartialEq)]
struct Target {
    engine: EngineId,
    version: Option<String>,
}

impl Target {
    fn of(engine: &EngineId, version: Option<&str>, cx: &App) -> Self {
        Self {
            engine: engine.clone(),
            version: engines::browser_version(engine, version, cx),
        }
    }

    fn misfit(&self, card: &ExtensionCard) -> Option<Misfit> {
        let version = self.version.as_ref()?;
        card.description.misfit(&self.engine, version)
    }
}

/// The sets and the extensions for these browsers. `is_on` tells what is chosen now.
fn parts(
    targets: &[Target],
    is_set_on: impl Fn(ExtensionSetId) -> bool,
    is_on: impl Fn(ExtensionId) -> bool,
    cx: &App,
) -> Vec<Part> {
    let store = store(cx);
    let mut families: Vec<Family> = Vec::new();
    for family in targets.iter().map(|target| Family::of(&target.engine)) {
        if !families.contains(&family) {
            families.push(family);
        }
    }
    // Why none of the browsers takes it. A tick that is there already can be taken away.
    let misfit = |card: &ExtensionCard| {
        let family = card.description.family;
        let of_family = |target: &&Target| Family::of(&target.engine) == family;
        let answers = targets.iter().filter(of_family);
        let answers: Option<Vec<_>> = answers.map(|target| target.misfit(card)).collect();
        answers?.first().copied()
    };
    let fits = |card: &&ExtensionCard| families.contains(&card.description.family);
    let sets = store.sets().iter().map(|set| Line {
        id: format!("set-{}", set.id).into(),
        label: set.name.to_string().into(),
        // Only what these browsers can take: the rest of the set stays out of them.
        detail: Some({
            let inside = set.extensions.iter().filter_map(|id| store.card(*id));
            match inside.filter(fits).count() {
                0 => i18n::text("extensions.sets.nothing_fits", cx),
                count => i18n::text_counted("extensions.count", count, cx),
            }
        }),
        picture: Tile::new(Icon::Folder, Tone::Peach)
            .size(metrics::TILE_SMALL)
            .into_any_element(),
        is_on: is_set_on(set.id),
        is_enabled: true,
    });
    let sets: Vec<Line> = sets.collect();
    let cards = store.cards().iter().filter(fits);
    let lines = cards.map(|card| {
        let (misfit, is_on) = (misfit(card), is_on(card.id));
        // In a list for one browser its name would only repeat.
        let browser = (families.len() > 1).then(|| words::browser(card.description.family));
        Line {
            detail: misfit.map(|misfit| words::misfit(misfit, cx)).or(browser),
            is_enabled: misfit.is_none() || is_on,
            ..line(card, is_on, cx)
        }
    });
    let lines = lines.collect();
    let has_sets = !sets.is_empty();
    let titled = |key: &str| has_sets.then(|| i18n::text(key, cx));
    let mut parts = Vec::new();
    if has_sets {
        parts.push(Part {
            title: titled("extensions.sets.title"),
            lines: sets,
        });
    }
    parts.push(Part {
        title: titled("section.extensions"),
        lines,
    });
    parts
}

/// Without a library there is nothing to tick: leads to the place where one begins.
fn has_library(window: &mut Window, cx: &mut App) -> bool {
    let is_there = !store(cx).cards().is_empty();
    if !is_there {
        let text = i18n::text("extensions.nothing_yet", cx);
        toast::show(ToastKind::Info, text, None, window, cx);
    }
    is_there
}

/// Changes what these profiles have. A line is on when all of them have it.
pub fn for_profiles(ids: Vec<ProfileId>, window: &mut Window, cx: &mut App) {
    if !has_library(window, cx) {
        return;
    }
    let title = i18n::text_counted("extensions.of_profiles", ids.len(), cx);
    let profiles = ids.clone();
    let parts = move |cx: &App| {
        let lists = Ui::global(cx).profiles.read(cx).lists();
        let cards: Vec<&ProfileCard> = profiles
            .iter()
            .filter_map(|id| lists.profile(*id))
            .collect();
        let mut targets: Vec<Target> = Vec::new();
        for card in &cards {
            let target = Target::of(&card.engine, Some(&card.engine_version), cx);
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
        let sets = store(cx).sets();
        let is_set_on = |id| cards.iter().all(|card| card.extensions.sets.contains(&id));
        let has = |card: &ProfileCard, id| card.extensions.all(sets).contains(&id);
        // A profile of another browser cannot have it, so it is not asked.
        let is_on = |id| {
            let family = store(cx).card(id).map(|card| card.description.family);
            let mut able = cards
                .iter()
                .filter(|card| Some(Family::of(&card.engine)) == family);
            able.all(|card| has(card, id))
        };
        self::parts(&targets, is_set_on, is_on, cx)
    };
    let on_tick = move |line: &str, is_on: bool, _: &mut Window, cx: &mut App| {
        let mut wish = ProfileExtensions {
            profile_ids: ids.clone(),
            ..ProfileExtensions::default()
        };
        match (Item::read(line), is_on) {
            (Some(Item::Set(id)), true) => wish.add_sets.push(id),
            (Some(Item::Set(id)), false) => wish.remove_sets.push(id),
            (Some(Item::Extension(id)), true) => wish.add.push(id),
            (Some(Item::Extension(id)), false) => wish.remove.push(id),
            (None, _) => return,
        }
        send(wish, cx, |_, _, _| {});
    };
    tick::open(title, parts, on_tick, window, cx);
}

/// The same for a profile that is not there yet.
pub fn for_new(
    engine: &EngineId,
    chosen: Chosen,
    on_change: impl Fn(Chosen, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if !has_library(window, cx) {
        return;
    }
    let engine = engine.clone();
    let chosen = Rc::new(RefCell::new(chosen));
    let shown = Rc::clone(&chosen);
    let parts = move |cx: &App| {
        let chosen = shown.borrow();
        let all = chosen.all(store(cx).sets());
        let is_set_on = |id| chosen.sets.contains(&id);
        let target = Target::of(&engine, None, cx);
        self::parts(&[target], is_set_on, |id| all.contains(&id), cx)
    };
    let on_tick = move |line: &str, is_on: bool, _: &mut Window, cx: &mut App| {
        let mut new = chosen.borrow().clone();
        match Item::read(line) {
            Some(Item::Set(id)) if is_on => new.sets.push(id),
            Some(Item::Set(id)) => new.sets.retain(|set| *set != id),
            Some(Item::Extension(id)) => new.want(id, is_on, store(cx).sets()),
            None => return,
        }
        chosen.replace(new.clone());
        on_change(new, cx);
    };
    let title = i18n::text_counted("extensions.of_profiles", 1, cx);
    tick::open(title, parts, on_tick, window, cx);
}

/// What a profile has chosen, in a word: the names, or how many.
pub fn summary(engine: &EngineId, chosen: &Chosen, cx: &App) -> SharedString {
    let store = store(cx);
    let family = Family::of(engine);
    let all = chosen.all(store.sets());
    let cards = all.iter().filter_map(|id| store.card(*id));
    let fits: Vec<_> = cards
        .filter(|card| card.description.family == family)
        .collect();
    match fits[..] {
        [] => i18n::text("extensions.none", cx),
        [one] => words::name(one, cx),
        _ => i18n::text_counted("extensions.count", fits.len(), cx),
    }
}

/// Changes what is in a set.
pub fn for_set(set: &ExtensionSet, window: &mut Window, cx: &mut App) {
    let (set_id, title) = (set.id, set.name.to_string().into());
    if !has_library(window, cx) {
        return;
    }
    let parts = move |cx: &App| {
        let store = store(cx);
        let inside = store.set(set_id).map(|set| set.extensions.clone());
        let inside = inside.unwrap_or_default();
        let lines = store.cards().iter();
        let lines = lines.map(|card| line(card, inside.contains(&card.id), cx));
        vec![Part {
            title: None,
            lines: lines.collect(),
        }]
    };
    let on_tick = move |line: &str, is_on: bool, _: &mut Window, cx: &mut App| {
        let (Some(Item::Extension(id)), Some(set)) = (Item::read(line), store(cx).set(set_id))
        else {
            return;
        };
        let mut inside = set.extensions.clone();
        inside.retain(|known| *known != id);
        if is_on {
            inside.push(id);
        }
        let request = ExtensionSetUpdate {
            set_id,
            name: None,
            extension_ids: Some(inside),
        };
        send(request, cx, |_, _, _| {});
    };
    tick::open(title, parts, on_tick, window, cx);
}

/// What is given to profiles.
#[derive(Clone, Copy)]
pub enum Gift {
    Extension(ExtensionId),
    Set(ExtensionSetId),
}

/// Asks for whom: everybody, a group, or one profile found by its name.
pub fn give(gift: Gift, window: &mut Window, cx: &mut App) {
    let family = match gift {
        Gift::Extension(id) => store(cx).card(id).map(|card| card.description.family),
        Gift::Set(_) => None,
    };
    let lists = Ui::global(cx).profiles.read(cx).lists();
    let fits = |card: &&ProfileCard| family.is_none_or(|family| Family::of(&card.engine) == family);
    let able: Vec<&ProfileCard> = lists.profiles.iter().filter(fits).collect();
    if able.is_empty() {
        let text = i18n::text("extensions.no_profiles", cx);
        toast::show(ToastKind::Info, text, None, window, cx);
        return;
    }
    let mut targets: Vec<(SharedString, Sign, Vec<ProfileId>)> = Vec::new();
    let counted = |name: SharedString, count: usize| -> SharedString {
        format!("{name}, {}", i18n::number(count, cx)).into()
    };
    let all: Vec<ProfileId> = able.iter().map(|card| card.id).collect();
    let everybody = i18n::text("extensions.everybody", cx);
    let label = counted(everybody, all.len());
    targets.push((label, Sign::Icon(Icon::Users), all));
    for group in lists.groups.iter() {
        let of_group = able.iter().filter(|card| card.group_id == Some(group.id));
        let of_group: Vec<ProfileId> = of_group.map(|card| card.id).collect();
        if !of_group.is_empty() {
            let name = i18n::text_with("extensions.group", "name", group.name.as_str(), cx);
            let color = profiles::label_color(group.color, cx);
            targets.push((counted(name, of_group.len()), Sign::Color(color), of_group));
        }
    }
    let mut single: Vec<&ProfileCard> = able;
    single.sort_by_cached_key(|card| hp_domain::text::natural_key(card.name.as_str()));
    let single = single.into_iter();
    targets.extend(single.map(|card| {
        let portrait = Sign::Portrait(profiles::picture(card, cx));
        (card.name.to_string().into(), portrait, vec![card.id])
    }));
    let offers = targets
        .iter()
        .enumerate()
        .map(|(ix, (label, sign, _))| Offer {
            value: ix.to_string(),
            label: label.clone(),
            sign: Some(*sign),
            note: None,
        });
    let offers = offers.collect();
    let placeholder = i18n::text("extensions.for_whom", cx);
    let choose = move |value: String, _: &mut Window, cx: &mut App| {
        let ix = value.parse::<usize>().ok();
        let Some((_, _, profile_ids)) = ix.and_then(|ix| targets.get(ix)) else {
            return;
        };
        let count = profile_ids.len();
        let mut wish = ProfileExtensions {
            profile_ids: profile_ids.clone(),
            ..ProfileExtensions::default()
        };
        match gift {
            Gift::Extension(id) => wish.add.push(id),
            Gift::Set(id) => wish.add_sets.push(id),
        }
        send(wish, cx, move |before, window, cx| {
            let undo = undo_button(before.profiles, cx);
            let text = i18n::text_counted("extensions.given", count, cx);
            toast::show(ToastKind::Info, text, Some(undo), window, cx);
        });
    };
    choose::open(placeholder, offers, choose, window, cx);
}

fn undo_button(before: Vec<ProfileCard>, cx: &App) -> (SharedString, Callback) {
    let run: Callback = Rc::new(move |_, cx| {
        let profiles = before.clone();
        send(ProfileRevert { profiles }, cx, |_, _, _| {});
    });
    (i18n::text("profiles.undo", cx), run)
}
