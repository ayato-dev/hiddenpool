//! The library as the core has it. Lives as long as the program.

use std::collections::HashMap;

use gpui_kit::{App, Context, EventEmitter};
use hp_domain::catalogue::ReadyExtension;
use hp_domain::command::extensions::{
    ExtensionCatalogue, ExtensionList, ExtensionListOutput, ExtensionSetUpdate,
};
use hp_domain::extension::{ExtensionCard, ExtensionSet};
use hp_domain::text::natural_key;
use hp_domain::{ExtensionId, ExtensionSetId};

use super::words;
use crate::ui::core_link::CoreLink;
use crate::ui::exchange::{self, Edits, Reading, Reads};

pub struct ExtensionsStore {
    core: CoreLink,
    /// By name as people count.
    library: ExtensionListOutput,
    /// What the program offers by itself.
    ready: Vec<ReadyExtension>,
    reads: Reads,
    edits: Edits,
}

/// The library or a set has changed.
pub struct Changed;

impl EventEmitter<Changed> for ExtensionsStore {}

impl ExtensionsStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            library: ExtensionListOutput::default(),
            ready: Vec::new(),
            reads: Reads::of("extensions"),
            edits: Edits::default(),
        };
        store.refresh(cx);
        store
    }

    pub fn cards(&self) -> &[ExtensionCard] {
        &self.library.extensions
    }

    pub fn card(&self, id: ExtensionId) -> Option<&ExtensionCard> {
        self.cards().iter().find(|card| card.id == id)
    }

    pub fn sets(&self) -> &[ExtensionSet] {
        &self.library.sets
    }

    pub fn set(&self, id: ExtensionSetId) -> Option<&ExtensionSet> {
        self.sets().iter().find(|set| set.id == id)
    }

    pub fn ready(&self) -> &[ReadyExtension] {
        &self.ready
    }

    /// The one the list calls so.
    pub fn ready_one(&self, id: &str) -> Option<&ReadyExtension> {
        self.ready.iter().find(|entry| entry.id == id)
    }

    /// As the search of the profiles knows them.
    pub fn names(&self, cx: &App) -> HashMap<ExtensionId, String> {
        let cards = self.cards().iter();
        cards
            .map(|card| (card.id, words::name(card, cx).to_string()))
            .collect()
    }

    pub fn is_checking(&self) -> bool {
        self.library.is_checking
    }

    pub fn reading(&self) -> &Reading {
        self.reads.reading()
    }

    /// Takes in cards the core has just answered with, before the next reading: a window about a
    /// new extension opens at once.
    pub fn learn(&mut self, cards: Vec<ExtensionCard>, cx: &mut Context<Self>) {
        let mut library = std::mem::take(&mut self.library);
        for card in cards {
            library.extensions.retain(|known| known.id != card.id);
            library.extensions.push(card);
        }
        self.know(library, cx);
    }

    /// The same with what a ready extension has become.
    pub fn learn_ready(&mut self, id: &str, cards: Vec<ExtensionCard>, cx: &mut Context<Self>) {
        let entry = self.ready.iter_mut().find(|entry| entry.id == id);
        for build in entry.into_iter().flat_map(|entry| &mut entry.builds) {
            let added = cards.iter();
            let mut added = added.filter(|card| card.description.family == build.family);
            build.extension_id = added.next().map(|card| card.id).or(build.extension_id);
        }
        self.learn(cards, cx);
    }

    /// The same with a set.
    pub fn learn_set(&mut self, set: ExtensionSet, cx: &mut Context<Self>) {
        let mut library = std::mem::take(&mut self.library);
        library.sets.retain(|known| known.id != set.id);
        library.sets.push(set);
        self.know(library, cx);
    }

    /// Puts an extension into a set or takes it out.
    pub fn tick(&self, set: ExtensionSetId, id: ExtensionId, is_on: bool, cx: &mut Context<Self>) {
        let request = move |this: &Self| {
            let mut inside = this.set(set)?.extensions.clone();
            inside.retain(|known| *known != id);
            inside.extend(is_on.then_some(id));
            Some(ExtensionSetUpdate {
                set_id: set,
                name: None,
                extension_ids: Some(inside),
            })
        };
        exchange::tell(self.edits.make(self, request, Self::learn_set, cx), cx);
    }

    fn know(&mut self, library: ExtensionListOutput, cx: &mut Context<Self>) {
        self.take(library);
        self.reads.learn();
        cx.emit(Changed);
        cx.notify();
    }

    /// Reads everything again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        exchange::read(
            self,
            |this| &mut this.reads,
            |this, _| {
                let library = this.core.call(ExtensionList {});
                let ready = this.core.call(ExtensionCatalogue {});
                async { Ok((library.await?, ready.await?)) }
            },
            |this, lists, cx| {
                if let Some((library, ready)) = lists {
                    this.take(library);
                    this.ready = ready;
                }
                cx.emit(Changed);
                cx.notify();
            },
            Self::refresh,
            cx,
        );
    }

    fn take(&mut self, mut library: ExtensionListOutput) {
        let key = |card: &ExtensionCard| natural_key(&card.description.name.first);
        library.extensions.sort_by_cached_key(key);
        let key = |set: &ExtensionSet| natural_key(set.name.as_str());
        library.sets.sort_by_cached_key(key);
        self.library = library;
    }

    /// A library with everything that can happen to an extension, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend(&mut self, cx: &mut Context<Self>) {
        use serde_json::json;
        let card = |name: &str, family: &str, origin: serde_json::Value| {
            let mut card = json!({
                "id": ExtensionId::new(), "family": family, "browser_id": "a".repeat(32),
                "name": { "first": name }, "version": "1.62.0", "added_at": 0,
                "updated_at": 1_797_930_000_000_i64, "size": 12_400_000, "origin": "file",
                "about": { "first": "Finally, an efficient blocker. Easy on CPU and memory." },
                "rights": { "permissions": ["tabs", "cookies", "storage", "scripting"],
                    "sites": ["<all_urls>"] },
            });
            for (key, value) in origin.as_object().into_iter().flatten() {
                card[key] = value.clone();
            }
            serde_json::from_value::<ExtensionCard>(card).ok()
        };
        let store = json!({ "origin": "chrome_store" });
        let mozilla = json!({ "origin": "mozilla", "slug": "ublock-origin" });
        let waits = json!({ "origin": "chrome_store", "waiting": { "version": "13.0",
            "wants": { "permissions": ["clipboardRead"], "sites": ["https://*.example.com/*"] } } });
        let gone = json!({ "origin": "chrome_store", "problem": "not_found" });
        let cards = [
            card("uBlock Origin Lite", "chromium", store.clone()),
            card("uBlock Origin", "firefox", mozilla),
            card("MetaMask", "chromium", waits),
            card("Cookie-Editor", "chromium", gone),
            card("Наш помощник", "chromium", json!({})),
        ];
        let cards: Vec<ExtensionCard> = cards.into_iter().flatten().collect();
        let blocker = self
            .ready
            .iter_mut()
            .find(|entry| entry.id == "ublock-origin");
        for (build, card) in blocker
            .into_iter()
            .flat_map(|entry| &mut entry.builds)
            .zip(&cards)
        {
            build.extension_id = Some(card.id);
        }
        let set = |name: &str, extensions: &[ExtensionCard]| {
            let extensions: Vec<_> = extensions.iter().map(|card| card.id).collect();
            let set =
                json!({ "id": ExtensionSetId::new(), "name": name, "extensions": extensions });
            serde_json::from_value::<ExtensionSet>(set).ok()
        };
        let sets = [set("Кошельки", &cards[2..3]), set("Реклама", &cards[..2])];
        self.take(ExtensionListOutput {
            sets: sets.into_iter().flatten().collect(),
            extensions: cards,
            is_checking: false,
        });
        cx.emit(Changed);
        cx.notify();
    }
}
