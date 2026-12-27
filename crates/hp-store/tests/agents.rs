//! Agents, their rights and their journal.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

mod common;

use std::sync::Arc;

use common::{create_one, seal};
use hp_domain::agent::{AgentCard, Allowed, Consent, JournalEntry, Rights, Rule};
use hp_domain::profile::AgentName;
use hp_domain::{Clock as _, ErrorCode, ProfileId, SystemClock};
use hp_store::{KeyMark, Store, StoreError};
use serde_json::json;

fn key(byte: u8) -> KeyMark {
    KeyMark {
        hash: [byte; 32],
        hint: format!("ab{byte:02}"),
    }
}

fn name(name: &str) -> AgentName {
    AgentName::new(name).unwrap()
}

async fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Arc::new(SystemClock))
        .await
        .unwrap();
    (dir, store)
}

fn entry(agent: &AgentCard, at: i64) -> JournalEntry {
    JournalEntry {
        id: 0,
        at,
        agent_id: Some(agent.id),
        agent: agent.name.to_string(),
        command: "page_click".to_owned(),
        profile_ids: vec![ProfileId::new()],
        site: Some("https://a.example".to_owned()),
        params: "{}".to_owned(),
        consent: Some(Consent::Given),
        error: Some(ErrorCode::Timeout),
        took_ms: 12,
    }
}

#[tokio::test]
async fn an_agent_is_known_by_its_key() {
    let (_dir, store) = store().await;
    let agents = store.agents();
    let claude = agents
        .create(name("Claude"), Rights::default(), key(1))
        .await
        .unwrap();
    assert_eq!((claude.hint.as_str(), claude.last_used_at), ("ab01", None));
    let taken = agents
        .create(name("claude"), Rights::all(Rule::Deny), key(2))
        .await;
    assert!(matches!(taken, Err(StoreError::NameTaken(_))));
    assert_eq!(
        agents.with_key([1; 32]).await.unwrap(),
        Some(claude.clone())
    );
    assert_eq!(agents.with_key([2; 32]).await.unwrap(), None);

    let rights = Some(Rights::all(Rule::Allow));
    let renamed = agents
        .update(claude.id, Some(name("CLAUDE")), rights, None)
        .await
        .unwrap();
    assert_eq!(
        (renamed.name.as_str(), renamed.rights),
        ("CLAUDE", Rights::all(Rule::Allow))
    );
    agents.renew(claude.id, key(3)).await.unwrap();
    assert_eq!(agents.with_key([1; 32]).await.unwrap(), None);
    assert!(agents.with_key([3; 32]).await.unwrap().is_some());
    agents.delete(claude.id).await.unwrap();
    assert_eq!(agents.with_key([3; 32]).await.unwrap(), None);
    let gone = agents.delete(claude.id).await;
    assert!(matches!(gone, Err(StoreError::AgentNotFound(_))));
}

#[tokio::test]
async fn a_word_for_always_can_be_taken_back() {
    let (_dir, store) = store().await;
    let agents = store.agents();
    let claude = agents
        .create(name("Claude"), Rights::default(), key(1))
        .await
        .unwrap();
    for _ in 0..2 {
        agents
            .allow(claude.id, "page_evaluate".to_owned(), None)
            .await
            .unwrap();
    }
    let everywhere = Allowed {
        command: "page_evaluate".to_owned(),
        profile_id: None,
    };
    let allowed = agents.get(claude.id).await.unwrap().allowed;
    assert_eq!(allowed, std::slice::from_ref(&everywhere));
    let card = agents
        .update(claude.id, None, None, Some(everywhere))
        .await
        .unwrap();
    assert_eq!(card.allowed, []);
}

#[tokio::test]
async fn the_journal_outlives_its_agent() {
    let (_dir, store) = store().await;
    let agents = store.agents();
    let claude = agents
        .create(name("Claude"), Rights::default(), key(1))
        .await
        .unwrap();
    let cursor = agents
        .create(name("Cursor"), Rights::default(), key(2))
        .await
        .unwrap();
    for at in 1..=5 {
        agents.note(entry(&claude, at)).await.unwrap();
    }
    agents.note(entry(&cursor, 6)).await.unwrap();
    assert_eq!(agents.get(claude.id).await.unwrap().last_used_at, Some(5));

    let last = agents.journal(Some(claude.id), None, 2).await.unwrap();
    assert_eq!(
        last.iter().map(|entry| entry.at).collect::<Vec<_>>(),
        [5, 4]
    );
    let mut expected = entry(&claude, 5);
    (expected.id, expected.profile_ids) = (last[0].id, last[0].profile_ids.clone());
    assert_eq!(last[0], expected);
    let older = agents
        .journal(Some(claude.id), Some(last[1].id), 10)
        .await
        .unwrap();
    assert_eq!(older.len(), 3);

    agents.delete(claude.id).await.unwrap();
    // It was still at work when it was shown out.
    agents.note(entry(&claude, 7)).await.unwrap();
    let all = agents.journal(None, None, 10).await.unwrap();
    assert_eq!(all.len(), 7);
    assert_eq!((all[0].agent_id, all[0].agent.as_str()), (None, "Claude"));
    agents.clear_journal().await.unwrap();
    assert_eq!(agents.journal(None, None, 10).await.unwrap(), []);
}

async fn profile(store: &Store, kind: &str) -> ProfileId {
    let new = json!({ "name": "Shop", "count": 1, "engine": "aliasmode", "kind": kind });
    create_one(store, new, "Europe/Berlin").await.id
}

#[tokio::test]
async fn the_journal_does_not_tell_what_a_profile_hides() {
    let (_dir, store) = store().await;
    let agents = store.agents();
    let claude = agents
        .create(name("Claude"), Rights::default(), key(1))
        .await
        .unwrap();
    let plain = profile(&store, "persistent").await;
    let disposable = profile(&store, "disposable").await;
    let sealed = profile(&store, "persistent").await;
    let visit = async |profile_ids: Vec<ProfileId>| {
        let entry = JournalEntry {
            profile_ids,
            params: "{\"script\":\"1\"}".to_owned(),
            ..entry(&claude, 1)
        };
        agents.note(entry).await.unwrap();
    };
    let told = async || {
        let entries = agents.journal(None, None, 10).await.unwrap().into_iter();
        let entries = entries.rev();
        let entries = entries.map(|entry| {
            (
                entry.profile_ids,
                entry.site.is_some(),
                entry.params == "{}",
            )
        });
        entries.collect::<Vec<_>>()
    };
    visit(vec![plain]).await;
    visit(vec![sealed]).await;
    visit(vec![disposable]).await;
    visit(vec![plain, disposable]).await;
    assert_eq!(
        told().await,
        [
            (vec![plain], true, false),
            (vec![sealed], true, false),
            (vec![plain], false, true),
        ]
    );
    // What was written before the password is not told any more either.
    seal(&store, sealed).await;
    store.seals().lock(sealed);
    visit(vec![sealed]).await;
    assert_eq!(
        told().await,
        [
            (vec![plain], true, false),
            (vec![sealed], false, true),
            (vec![plain], false, true),
            (vec![sealed], false, true),
        ]
    );
}

#[tokio::test]
async fn the_journal_forgets_in_time_even_when_no_agent_comes() {
    const DAY: i64 = 24 * 60 * 60 * 1000;
    let (_dir, store) = store().await;
    let agents = store.agents();
    let claude = agents
        .create(name("Claude"), Rights::default(), key(1))
        .await
        .unwrap();
    let now = SystemClock.now_ms();
    for days in [91, 89] {
        agents.note(entry(&claude, now - days * DAY)).await.unwrap();
    }
    agents.tidy_journal().await.unwrap();
    let kept = agents.journal(None, None, 10).await.unwrap();
    let kept: Vec<_> = kept.iter().map(|entry| entry.at).collect();
    assert_eq!(kept, [now - 89 * DAY]);
}
