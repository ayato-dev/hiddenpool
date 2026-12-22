//! The library as the core has it. Lives as long as the program.

use std::collections::HashMap;

use gpui_kit::{App, Context, EventEmitter};
use hp_domain::command::extensions::{ExtensionList, ExtensionListOutput};
use hp_domain::error::CommandError;
use hp_domain::extension::{ExtensionCard, ExtensionSet};
use hp_domain::text::natural_key;
use hp_domain::{ExtensionId, ExtensionSetId};

use super::words;
use crate::ui::core_link::{CoreLink, Turns};

/// Whether the list can be shown.
pub enum Reading {
    First,
    Done,
    Failed(CommandError),
}

pub struct ExtensionsStore {
    core: CoreLink,
    /// By name as people count.
    library: ExtensionListOutput,
    reading: Reading,
    turns: Turns,
}

/// The library or a set has changed.
pub struct Changed;

impl EventEmitter<Changed> for ExtensionsStore {}

impl ExtensionsStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            library: ExtensionListOutput::default(),
            reading: Reading::First,
            turns: Turns::default(),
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
        &self.reading
    }

    /// Reads everything again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.turns.begin() {
            return;
        }
        let answer = self.core.call(ExtensionList {});
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            // The store lives as long as the program; there is nobody to tell after its end.
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(library) => this.take(library),
                    Err(error) => {
                        tracing::error!(%error, "cannot read the extensions");
                        this.reading = Reading::Failed(error);
                    }
                }
                cx.emit(Changed);
                cx.notify();
                if this.turns.end() {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn take(&mut self, mut library: ExtensionListOutput) {
        let key = |card: &ExtensionCard| natural_key(&card.description.name.first);
        library.extensions.sort_by_cached_key(key);
        let key = |set: &ExtensionSet| natural_key(set.name.as_str());
        library.sets.sort_by_cached_key(key);
        self.library = library;
        self.reading = Reading::Done;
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
