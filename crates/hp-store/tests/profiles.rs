#![allow(clippy::unwrap_used, reason = "helpers of integration tests")]

use std::sync::Arc;
use std::time::Instant;

use hp_domain::command::profiles::{
    GroupUpdate, ProfileBulkUpdate, ProfileCreate, ProfilePatch, ProfileUpdate, StageUpdate,
};
use hp_domain::profile::{
    EngineId, GroupName, LabelColor, Note, ProfileCard, ProfileKind, ProfileName, StageName, Tag,
};
use hp_domain::{ErrorCode, GroupId, HasErrorCode as _, ProfileId, SystemClock};
use hp_store::{Store, StoreError};
use tempfile::TempDir;

async fn new_store() -> (TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Arc::new(SystemClock))
        .await
        .unwrap();
    (dir, store)
}

fn request(name: &str, count: u32) -> ProfileCreate {
    ProfileCreate {
        name: ProfileName::new(name).unwrap(),
        count,
        engine: EngineId::ALIASMODE,
        engine_version: None,
        group_id: None,
        stage_id: None,
        pinned: false,
        tags: Vec::new(),
        note: Note::default(),
        kind: ProfileKind::Persistent,
        launch_mode: hp_domain::profile::LaunchMode::Normal,
        launch: hp_domain::profile::LaunchOptions::default(),
    }
}

async fn create(store: &Store, request: ProfileCreate) -> Vec<ProfileCard> {
    let version = "159.0".to_owned();
    store.profiles().create(request, version).await.unwrap()
}

fn tags(names: &[&str]) -> Vec<Tag> {
    names.iter().map(|name| Tag::new(name).unwrap()).collect()
}

fn ids(cards: &[ProfileCard]) -> Vec<ProfileId> {
    cards.iter().map(|card| card.id).collect()
}

fn group_name(name: &str) -> GroupName {
    GroupName::new(name).unwrap()
}

#[tokio::test]
async fn what_is_created_is_what_is_read() {
    let (_dir, store) = new_store().await;
    let group = store
        .groups()
        .create(group_name("Shop"), LabelColor::Blue)
        .await
        .unwrap();
    let created = create(
        &store,
        ProfileCreate {
            group_id: Some(group.id),
            pinned: true,
            tags: tags(&["seo", "Ads", "ads"]),
            note: Note::new("a\nb").unwrap(),
            kind: ProfileKind::Disposable,
            ..request("Shop", 2)
        },
    )
    .await;
    assert_eq!(created[0].tags, tags(&["Ads", "seo"]));
    let mut listed = store.profiles().list(false).await.unwrap();
    listed.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    assert_eq!(listed, created);
    assert_eq!(
        store.profiles().get(created[1].id).await.unwrap(),
        created[1]
    );
    assert!(store.profiles().list(true).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_profile_starts_at_the_first_stage_unless_told_otherwise() {
    let (_dir, store) = new_store().await;
    assert_eq!(create(&store, request("A", 1)).await[0].stage_id, None);

    let stage = |name: &str| (StageName::new(name).unwrap(), LabelColor::Gray);
    let defaults = vec![stage("New"), stage("Ready")];
    store.stages().add_defaults(defaults.clone()).await.unwrap();
    let stages = store.stages().list().await.unwrap();
    assert_eq!(stages.len(), 2);
    let first = create(&store, request("B", 1)).await;
    assert_eq!(first[0].stage_id, Some(stages[0].id));
    let none = ProfileCreate {
        stage_id: Some(None),
        ..request("C", 1)
    };
    assert_eq!(create(&store, none).await[0].stage_id, None);

    // An emptied list stays empty.
    for stage in &stages {
        store.stages().delete(stage.id, None).await.unwrap();
    }
    store.stages().add_defaults(defaults).await.unwrap();
    assert!(store.stages().list().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_unknown_group_creates_nothing() {
    let (_dir, store) = new_store().await;
    let gone = GroupId::new();
    let failed = store
        .profiles()
        .create(
            ProfileCreate {
                group_id: Some(gone),
                ..request("A", 3)
            },
            "1".to_owned(),
        )
        .await
        .unwrap_err();
    assert_eq!(failed.code(), ErrorCode::GroupNotFound);
    assert!(store.profiles().list(false).await.unwrap().is_empty());
}

#[tokio::test]
async fn an_update_changes_only_what_it_names() {
    let (_dir, store) = new_store().await;
    let before = create(
        &store,
        ProfileCreate {
            tags: tags(&["ads"]),
            ..request("A", 1)
        },
    )
    .await
    .remove(0);
    let profiles = store.profiles();
    let update = |patch| {
        profiles.update(ProfileUpdate {
            profile_id: before.id,
            patch,
        })
    };
    let renamed = update(ProfilePatch {
        name: Some(ProfileName::new("B").unwrap()),
        ..ProfilePatch::default()
    })
    .await
    .unwrap();
    assert_eq!(renamed.name.as_str(), "B");
    assert_eq!(renamed.tags, before.tags);
    let untagged = update(ProfilePatch {
        tags: Some(Vec::new()),
        ..ProfilePatch::default()
    })
    .await
    .unwrap();
    assert!(untagged.tags.is_empty());
    assert_eq!(untagged, store.profiles().get(before.id).await.unwrap());
    assert!(store.profiles().tags().await.unwrap().is_empty());

    let refused = update(ProfilePatch {
        kind: Some(ProfileKind::Disposable),
        ..ProfilePatch::default()
    })
    .await
    .unwrap_err();
    assert_eq!(refused.reason(), Some("kind_is_final"));
    let too_many: Vec<Tag> = (0..21).map(|n| Tag::new(&n.to_string()).unwrap()).collect();
    let refused = update(ProfilePatch {
        tags: Some(too_many),
        ..ProfilePatch::default()
    })
    .await
    .unwrap_err();
    assert_eq!(refused.reason(), Some("too_many_tags"));
}

#[tokio::test]
async fn a_change_of_many_is_all_or_nothing_and_can_be_undone() {
    let (_dir, store) = new_store().await;
    let group = store
        .groups()
        .create(group_name("Shop"), LabelColor::Red)
        .await
        .unwrap();
    let cards = create(
        &store,
        ProfileCreate {
            tags: tags(&["old", "both"]),
            ..request("A", 3)
        },
    )
    .await;
    let change = |profile_ids| ProfileBulkUpdate {
        profile_ids,
        set_group_id: Some(Some(group.id)),
        set_pinned: Some(true),
        add_tags: tags(&["new"]),
        remove_tags: tags(&["OLD"]),
        ..ProfileBulkUpdate::default()
    };

    let mut with_unknown = ids(&cards);
    with_unknown.push(ProfileId::new());
    let failed = store.profiles().bulk_update(change(with_unknown)).await;
    assert!(matches!(failed, Err(StoreError::ProfileNotFound(_))));
    assert!(
        store
            .profiles()
            .get(cards[0].id)
            .await
            .unwrap()
            .group_id
            .is_none()
    );

    let before = store
        .profiles()
        .bulk_update(change(ids(&cards)))
        .await
        .unwrap();
    for id in ids(&cards) {
        let card = store.profiles().get(id).await.unwrap();
        assert_eq!(card.group_id, Some(group.id));
        assert!(card.pinned);
        assert_eq!(card.tags, tags(&["both", "new"]));
    }
    store.profiles().revert(before).await.unwrap();
    for id in ids(&cards) {
        let card = store.profiles().get(id).await.unwrap();
        assert_eq!((card.group_id, card.pinned), (None, false));
        assert_eq!(card.tags, tags(&["both", "old"]));
    }
}

#[tokio::test]
async fn the_bin_gives_back_and_deletes_for_good() {
    let (_dir, store) = new_store().await;
    let cards = create(&store, request("A", 3)).await;
    let profiles = store.profiles();
    assert_eq!(profiles.trash(ids(&cards)).await.unwrap(), 3);
    assert_eq!(profiles.trash(ids(&cards)).await.unwrap(), 0);
    assert!(profiles.list(false).await.unwrap().is_empty());

    let edit = ProfileUpdate {
        profile_id: cards[0].id,
        patch: ProfilePatch::default(),
    };
    let refused = profiles.update(edit).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::ProfileInTrash);

    assert_eq!(profiles.restore(vec![cards[0].id]).await.unwrap(), 1);
    // The restored one is asked for as well, and stays.
    assert_eq!(profiles.delete(ids(&cards)).await.unwrap(), 2);
    assert_eq!(ids(&profiles.list(false).await.unwrap()), [cards[0].id]);
    assert!(profiles.list(true).await.unwrap().is_empty());
}

#[tokio::test]
async fn groups_keep_their_order_and_their_names_apart() {
    let (_dir, store) = new_store().await;
    let groups = store.groups();
    let mut created = Vec::new();
    for name in ["A", "B", "C"] {
        let group = groups.create(group_name(name), LabelColor::Gray).await;
        created.push(group.unwrap());
    }
    let taken = groups
        .create(group_name("b"), LabelColor::Gray)
        .await
        .unwrap_err();
    assert_eq!(taken.reason(), Some("name_taken"));

    let update = |group: &hp_domain::profile::Group| GroupUpdate {
        group_id: group.id,
        name: None,
        color: None,
        order: None,
    };
    let to_front = GroupUpdate {
        order: Some(0),
        color: Some(LabelColor::Green),
        // Its own name in another case is free.
        name: Some(group_name("c")),
        ..update(&created[2])
    };
    let moved = groups.update(to_front).await.unwrap();
    assert_eq!((moved.name.as_str(), moved.color), ("c", LabelColor::Green));
    let to_end = GroupUpdate {
        order: Some(99),
        ..update(&created[0])
    };
    groups.update(to_end).await.unwrap();
    let names = |groups: Vec<hp_domain::profile::Group>| -> Vec<String> {
        groups.iter().map(|group| group.name.to_string()).collect()
    };
    assert_eq!(names(groups.list().await.unwrap()), ["c", "B", "A"]);

    let member = ProfileCreate {
        group_id: Some(created[1].id),
        ..request("P", 2)
    };
    let members = create(&store, member).await;
    assert_eq!(groups.delete(created[1].id).await.unwrap(), 2);
    let left = store.profiles().get(members[0].id).await.unwrap();
    assert_eq!(left.group_id, None);
    let gone = groups.delete(created[1].id).await.unwrap_err();
    assert_eq!(gone.code(), ErrorCode::GroupNotFound);
}

#[tokio::test]
async fn a_deleted_stage_hands_its_profiles_over() {
    let (_dir, store) = new_store().await;
    let stages = store.stages();
    let mut created = Vec::new();
    for n in 0..20 {
        let name = StageName::new(&format!("S{n}")).unwrap();
        created.push(stages.create(name, LabelColor::Gray).await.unwrap());
    }
    let one_more = stages
        .create(StageName::new("S20").unwrap(), LabelColor::Gray)
        .await
        .unwrap_err();
    assert_eq!(one_more.reason(), Some("too_many_stages"));

    let card = create(&store, request("A", 1)).await.remove(0);
    assert_eq!(card.stage_id, Some(created[0].id));
    let moved = stages
        .delete(created[0].id, Some(created[5].id))
        .await
        .unwrap();
    assert_eq!(moved, 1);
    let card = store.profiles().get(card.id).await.unwrap();
    assert_eq!(card.stage_id, Some(created[5].id));
    let renamed = StageUpdate {
        stage_id: created[0].id,
        name: None,
        color: None,
        order: None,
    };
    let gone = stages.update(renamed).await.unwrap_err();
    assert_eq!(gone.code(), ErrorCode::StageNotFound);
}

#[tokio::test]
async fn a_tag_is_renamed_merged_and_taken_away_everywhere() {
    let (_dir, store) = new_store().await;
    let tagged = |names: &[&str]| ProfileCreate {
        tags: tags(names),
        ..request("A", 1)
    };
    let one = create(&store, tagged(&["ads", "seo"])).await.remove(0);
    create(&store, tagged(&["ads"])).await;
    let profiles = store.profiles();
    let tag = |name: &str| Tag::new(name).unwrap();
    let used = |list: Vec<hp_domain::command::profiles::TagUse>| -> Vec<(String, u32)> {
        list.into_iter()
            .map(|used| (used.tag.to_string(), used.count))
            .collect()
    };

    assert_eq!(
        profiles
            .replace_tag(tag("ads"), Some(tag("ADS")))
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        used(profiles.tags().await.unwrap()),
        [("ADS".to_owned(), 2), ("seo".to_owned(), 1)]
    );
    assert_eq!(
        profiles
            .replace_tag(tag("ADS"), Some(tag("seo")))
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        used(profiles.tags().await.unwrap()),
        [("seo".to_owned(), 2)]
    );
    assert_eq!(profiles.get(one.id).await.unwrap().tags, tags(&["seo"]));
    assert_eq!(profiles.replace_tag(tag("seo"), None).await.unwrap(), 2);
    assert!(profiles.tags().await.unwrap().is_empty());
}

#[tokio::test]
async fn ten_thousand_profiles_are_read_quickly() {
    let (_dir, store) = new_store().await;
    for _ in 0..20 {
        let batch = ProfileCreate {
            tags: tags(&["ads", "seo", "warm"]),
            ..request("Shop", 500)
        };
        create(&store, batch).await;
    }
    let started = Instant::now();
    let cards = store.profiles().list(false).await.unwrap();
    let took = started.elapsed();
    assert_eq!(cards.len(), 10_000);
    // An unoptimized build under load; the plan asks for 200 ms from the release build.
    assert!(took.as_millis() < 2_000, "{took:?}");
    eprintln!("10 000 profiles in {took:?}");
}
