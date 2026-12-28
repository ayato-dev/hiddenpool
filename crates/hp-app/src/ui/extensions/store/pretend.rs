//! A made-up library with everything that can happen to an extension, for pictures.

use gpui_kit::Context;
use hp_domain::command::extensions::ExtensionListOutput;
use hp_domain::extension::{ExtensionCard, ExtensionSet};
use hp_domain::{ExtensionId, ExtensionSetId};

use super::{Changed, ExtensionsStore};

impl ExtensionsStore {
    /// A library with everything that can happen to an extension, for pictures.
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
