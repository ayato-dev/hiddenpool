#![allow(clippy::unwrap_used, reason = "helpers of integration tests")]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{identity, seal};
use hp_domain::command::profiles::{
    GroupUpdate, ProfileBulkUpdate, ProfileCreate, ProfilePart, ProfilePatch, ProfileRevert,
    ProfileUpdate, StageUpdate,
};
use hp_domain::identity::{
    Device, DeviceKind, DeviceParts, Gpu, Identity, ReplaceReason, SelfCheck,
};
use hp_domain::profile::{
    EngineId, GroupName, LabelColor, Note, Picture, ProfileCard, ProfileKind, ProfileName, Shape,
    StageName, Tag, VersionId,
};
use hp_domain::{ErrorCode, GroupId, HasErrorCode as _, ProfileId, SystemClock};
use hp_store::{Store, StoreError};
use tempfile::TempDir;

const REGENERATE: ReplaceReason = ReplaceReason::Regenerate;

async fn new_store() -> (TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Arc::new(SystemClock))
        .await
        .unwrap();
    (dir, store)
}

fn back<const N: usize>(before: &[ProfileCard], parts: [ProfilePart; N]) -> ProfileRevert {
    ProfileRevert {
        profiles: before.to_vec(),
        parts: parts.into(),
    }
}

fn request(name: &str, count: u32) -> ProfileCreate {
    ProfileCreate {
        name: ProfileName::new(name).unwrap(),
        count,
        engine: EngineId::ALIASMODE,
        engine_version: None,
        preset_id: None,
        parts: DeviceParts::default(),
        group_id: None,
        stage_id: None,
        pinned: false,
        tags: Vec::new(),
        note: Note::default(),
        picture: None,
        kind: ProfileKind::Persistent,
        launch_mode: hp_domain::profile::LaunchMode::Normal,
        launch: hp_domain::profile::LaunchOptions::default(),
        route_ids: Vec::new(),
        extensions: hp_domain::extension::Chosen::default(),
    }
}

fn version(text: &str) -> VersionId {
    text.to_owned().try_into().unwrap()
}

async fn create(store: &Store, request: ProfileCreate) -> Vec<ProfileCard> {
    let version = version("159.0");
    let identities = (0..request.count).map(|_| identity("Europe/Berlin"));
    store
        .profiles()
        .create(request, version, identities.collect())
        .await
        .unwrap()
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
    assert_eq!(store.profiles().list(true).await.unwrap(), []);
}

#[tokio::test]
async fn several_profiles_are_read_at_once_and_missing_ones_are_left_out() {
    let (_dir, store) = new_store().await;
    let cards = create(&store, request("Shop", 3)).await;
    let mut wanted = ids(&cards[1..]);
    let mut read = store
        .profiles()
        .get_all([&wanted[..], &[ProfileId::new()]].concat())
        .await
        .map(|cards| ids(&cards))
        .unwrap();
    wanted.sort();
    read.sort();
    assert_eq!(read, wanted);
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
    assert_eq!(store.stages().list().await.unwrap(), []);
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
            version("1"),
            vec![identity("UTC")],
        )
        .await
        .unwrap_err();
    assert_eq!(failed.code(), ErrorCode::GroupNotFound);
    assert_eq!(store.profiles().list(false).await.unwrap(), []);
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
    assert_eq!(untagged.tags, []);
    assert_eq!(untagged, store.profiles().get(before.id).await.unwrap());
    assert_eq!(store.profiles().tags().await.unwrap(), []);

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
    assert_eq!(refused.profile(), Some(before.id));
}

#[tokio::test]
async fn a_picture_is_chosen_changed_and_taken_back() {
    let (_dir, store) = new_store().await;
    let picture = |shape, color| Some(Picture { shape, color });
    let request = ProfileCreate {
        picture: picture(Shape::Mail, LabelColor::Blue),
        ..request("A", 1)
    };
    let made = create(&store, request).await.remove(0);
    assert_eq!(made, store.profiles().get(made.id).await.unwrap());
    for chosen in [picture(Shape::Hare, LabelColor::Red), None] {
        let update = ProfileUpdate {
            profile_id: made.id,
            patch: ProfilePatch {
                picture: Some(chosen),
                ..ProfilePatch::default()
            },
        };
        assert_eq!(
            store.profiles().update(update).await.unwrap().picture,
            chosen
        );
        let read = store.profiles().get(made.id).await.unwrap();
        assert_eq!(read.picture, chosen);
    }
}

#[tokio::test]
async fn whoever_ignores_new_addresses_goes_on_until_they_say_otherwise() {
    let (_dir, store) = new_store().await;
    let cards = create(&store, request("A", 2)).await;
    let profiles = store.profiles();
    let ignores = async || {
        let cards = profiles.list(false).await.unwrap();
        cards.iter().filter(|card| card.ignores_new_address).count()
    };
    assert_eq!(ignores().await, 0);
    let change = ProfileBulkUpdate {
        profile_ids: ids(&cards),
        set_ignores_new_address: Some(true),
        ..ProfileBulkUpdate::default()
    };
    let before = profiles.bulk_update(change).await.unwrap();
    assert_eq!(ignores().await, 2);
    let rename = |name: &str| ProfileUpdate {
        profile_id: cards[0].id,
        patch: ProfilePatch {
            name: Some(ProfileName::new(name).unwrap()),
            ..ProfilePatch::default()
        },
    };
    let renamed = profiles.update(rename("B")).await.unwrap();
    assert!(renamed.ignores_new_address);
    let patch = ProfilePatch {
        ignores_new_address: Some(false),
        ..ProfilePatch::default()
    };
    let profile_id = cards[1].id;
    let update = profiles.update(ProfileUpdate { profile_id, patch });
    assert!(!update.await.unwrap().ignores_new_address);
    let parts = [ProfilePart::NewAddress];
    profiles.revert(back(&before, parts)).await.unwrap();
    assert_eq!(ignores().await, 0);
}

#[tokio::test]
async fn many_profiles_are_not_asked_about_a_proxy_any_more() {
    let (_dir, store) = new_store().await;
    let cards = create(&store, request("A", 3)).await;
    let quiet = ProfileBulkUpdate {
        profile_ids: ids(&cards[..2]),
        set_skip_direct_prompt: Some(true),
        ..ProfileBulkUpdate::default()
    };
    store.profiles().bulk_update(quiet).await.unwrap();
    let all = store.profiles().list(false).await.unwrap();
    let is_quiet = |id| {
        all.iter()
            .any(|card| card.id == id && card.skip_direct_prompt)
    };
    let are_quiet: Vec<_> = cards.iter().map(|card| is_quiet(card.id)).collect();
    assert_eq!(are_quiet, [true, true, false]);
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
    let parts = [ProfilePart::Group, ProfilePart::Pin, ProfilePart::Tags];
    store.profiles().revert(back(&before, parts)).await.unwrap();
    for id in ids(&cards) {
        let card = store.profiles().get(id).await.unwrap();
        assert_eq!((card.group_id, card.pinned), (None, false));
        assert_eq!(card.tags, tags(&["both", "old"]));
    }
}

/// One link that is gone does not keep the rest from coming back.
#[tokio::test]
async fn what_is_undone_comes_back_without_what_is_gone() {
    let (_dir, store) = new_store().await;
    let stage = |name: &str| (StageName::new(name).unwrap(), LabelColor::Gray);
    store
        .stages()
        .add_defaults(vec![stage("New")])
        .await
        .unwrap();
    let groups = store.groups();
    let group = |name| groups.create(group_name(name), LabelColor::Red);
    let (gone, new) = (group("Gone").await.unwrap(), group("New").await.unwrap());
    let of_gone = ProfileCreate {
        group_id: Some(gone.id),
        pinned: true,
        ..request("A", 1)
    };
    let id = create(&store, of_gone).await[0].id;
    let change = ProfileBulkUpdate {
        profile_ids: vec![id],
        set_group_id: Some(Some(new.id)),
        set_stage_id: Some(None),
        set_pinned: Some(false),
        ..ProfileBulkUpdate::default()
    };
    let before = store.profiles().bulk_update(change).await.unwrap();
    groups.delete(gone.id).await.unwrap();
    let parts = [ProfilePart::Group, ProfilePart::Stage, ProfilePart::Pin];
    store.profiles().revert(back(&before, parts)).await.unwrap();
    let card = store.profiles().get(id).await.unwrap();
    assert!(card.pinned && card.stage_id.is_some());
    assert_eq!(
        (card.group_id, card.stage_id),
        (Some(new.id), before[0].stage_id)
    );
}

#[tokio::test]
async fn only_what_a_change_has_touched_comes_back() {
    let (_dir, store) = new_store().await;
    let id = create(&store, request("A", 1)).await[0].id;
    let profiles = store.profiles();
    let change = |patch| {
        profiles.update(ProfileUpdate {
            profile_id: id,
            patch,
        })
    };
    let before = profiles.get(id).await.unwrap();
    let first = ProfilePatch {
        name: Some(ProfileName::new("B").unwrap()),
        pinned: Some(true),
        ..ProfilePatch::default()
    };
    change(first).await.unwrap();
    let later = ProfilePatch {
        note: Some(Note::new("later").unwrap()),
        tags: Some(tags(&["later"])),
        ..ProfilePatch::default()
    };
    let later = change(later).await.unwrap();
    let parts = [ProfilePart::Pin];
    profiles.revert(back(&[before], parts)).await.unwrap();
    let card = profiles.get(id).await.unwrap();
    assert!(!card.pinned);
    assert_eq!(
        (card.name, card.note, card.tags),
        (later.name, later.note, later.tags)
    );
}

#[tokio::test]
async fn the_bin_gives_back_and_deletes_for_good() {
    let (_dir, store) = new_store().await;
    let cards = create(&store, request("A", 3)).await;
    let profiles = store.profiles();
    assert_eq!(profiles.trash(ids(&cards)).await.unwrap(), 3);
    assert_eq!(profiles.trash(ids(&cards)).await.unwrap(), 0);
    assert_eq!(profiles.list(false).await.unwrap(), []);

    let edit = ProfileUpdate {
        profile_id: cards[0].id,
        patch: ProfilePatch::default(),
    };
    let refused = profiles.update(edit).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::ProfileInTrash);

    assert_eq!(profiles.restore(vec![cards[0].id]).await.unwrap(), 1);
    // The restored one is asked for as well, and stays.
    let mut gone = profiles.delete(ids(&cards)).await.unwrap();
    gone.sort();
    let mut wanted = ids(&cards[1..]);
    wanted.sort();
    assert_eq!(gone, wanted);
    assert_eq!(ids(&profiles.list(false).await.unwrap()), [cards[0].id]);
    assert_eq!(profiles.list(true).await.unwrap(), []);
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
    assert_eq!(profiles.tags().await.unwrap(), []);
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

#[tokio::test]
async fn every_profile_has_its_own_identity_and_keeps_the_last_five() {
    let (_dir, store) = new_store().await;
    let cards = create(&store, request("Shop", 2)).await;
    let identities = store.identities();
    let (first, history) = identities.get(cards[0].id).await.unwrap();
    let (other, _) = identities.get(cards[1].id).await.unwrap();
    assert_ne!(first.seed, other.seed);
    assert_eq!(history, []);

    let new: Vec<Identity> = (0..7).map(|n| identity(&format!("Etc/{n}"))).collect();
    for new in &new {
        let count = identities
            .replace_all(vec![(cards[0].id, new.clone())], REGENERATE)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }
    let (present, history) = identities.get(cards[0].id).await.unwrap();
    assert_eq!(present, new[6]);
    assert_eq!(history.len(), 5);
    assert!(
        history
            .iter()
            .all(|old| old.reason == ReplaceReason::Regenerate)
    );
    // The other profile has nothing to do with it.
    assert_eq!(identities.get(cards[1].id).await.unwrap().0, other);

    // The latest is the first: it is the one before the present.
    identities
        .restore(cards[0].id, history[0].id)
        .await
        .unwrap();
    let (restored, after) = identities.get(cards[0].id).await.unwrap();
    assert_eq!(restored, new[5]);
    assert_eq!(after.len(), 5);
    assert_eq!(after[0].reason, ReplaceReason::Restore);
    // And the way back again.
    identities.restore(cards[0].id, after[0].id).await.unwrap();
    assert_eq!(identities.get(cards[0].id).await.unwrap().0, new[6]);
}

/// There are only five places, and what sites have seen is worth more than a step of the person or of
/// a proxy that moves.
#[tokio::test]
async fn small_changes_do_not_push_out_what_sites_have_seen() {
    let (_dir, store) = new_store().await;
    let (identities, profiles) = (store.identities(), store.profiles());
    for is_sealed in [false, true] {
        let id = create(&store, request("Shop", 1)).await[0].id;
        if is_sealed {
            seal(&store, id).await;
        }
        let open = async || {
            tokio::time::sleep(Duration::from_millis(3)).await;
            profiles.note_session(id, true).await.unwrap();
            tokio::time::sleep(Duration::from_millis(3)).await;
        };
        let edit = async |own_place: bool| {
            let mut new = identities.get(id).await.unwrap().0;
            new.noise = !new.noise;
            new.has_own_place = own_place;
            let replaced = identities.replace(id, new, ReplaceReason::Edit);
            replaced.await.unwrap();
        };
        let count = async || identities.get(id).await.unwrap().1.len();
        open().await;
        for _ in 0..7 {
            edit(false).await;
        }
        assert_eq!(count().await, 1);
        let elsewhere = |zone: &str| identity(zone).geo.unwrap();
        for zone in ["Etc/1", "Etc/2"] {
            open().await;
            identities.fit(id, elsewhere(zone)).await.unwrap();
        }
        assert_eq!(count().await, 1);
        // Sites have seen it since, and then the person has set a place themselves.
        edit(true).await;
        assert_eq!(count().await, 2);
        identities.fit(id, elsewhere("Etc/3")).await.unwrap();
        assert_eq!(count().await, 3);
        // What comes back has left the history, and sites know it all the same.
        let (_, history) = identities.get(id).await.unwrap();
        identities.restore(id, history[2].id).await.unwrap();
        let (known, _) = identities.get(id).await.unwrap();
        for _ in 0..2 {
            edit(false).await;
        }
        let (_, history) = identities.get(id).await.unwrap();
        assert_eq!(history.len(), 4);
        identities.restore(id, history[0].id).await.unwrap();
        assert_eq!(identities.get(id).await.unwrap().0, known);
    }
}

/// Neither in the tables nor, once it has a password, in what that hides.
#[tokio::test]
async fn nobody_knows_what_a_disposable_profile_has_passed_for() {
    let (_dir, store) = new_store().await;
    let disposable = ProfileCreate {
        kind: ProfileKind::Disposable,
        ..request("Shop", 1)
    };
    let id = create(&store, disposable).await[0].id;
    let identities = store.identities();
    for is_sealed in [false, true] {
        if is_sealed {
            seal(&store, id).await;
        }
        let new = identity("Etc/1");
        let replaced = identities.replace(id, new.clone(), REGENERATE);
        replaced.await.unwrap();
        assert_eq!(identities.get(id).await.unwrap(), (new, Vec::new()));
    }
}

#[tokio::test]
async fn an_identity_comes_back_only_to_its_own_profile() {
    let (_dir, store) = new_store().await;
    let cards = create(&store, request("Shop", 2)).await;
    let identities = store.identities();
    identities
        .replace_all(vec![(cards[0].id, identity("UTC"))], REGENERATE)
        .await
        .unwrap();
    let (present, history) = identities.get(cards[0].id).await.unwrap();
    let stolen = identities.restore(cards[1].id, history[0].id).await;
    assert!(matches!(stolen, Err(StoreError::HistoryGone)), "{stolen:?}");
    assert_eq!(identities.get(cards[0].id).await.unwrap().1, history);

    // One missing profile leaves the others as they were.
    let missing = ProfileId::new();
    let failed = identities
        .replace_all(
            vec![
                (cards[0].id, identity("Etc/1")),
                (missing, identity("Etc/2")),
            ],
            REGENERATE,
        )
        .await;
    assert!(
        matches!(failed, Err(StoreError::ProfileNotFound(id)) if id == missing),
        "{failed:?}"
    );
    assert_eq!(identities.get(cards[0].id).await.unwrap().0, present);
}

#[tokio::test]
async fn a_card_tells_which_device_its_fingerprint_shows() {
    let (_dir, store) = new_store().await;
    let id = create(&store, request("Shop", 1)).await[0].id;
    let device = async || store.profiles().get(id).await.unwrap().device;
    assert_eq!(device().await, DeviceKind::This);
    let phone = Identity {
        device: Some(Device {
            kind: DeviceKind::Android,
            model: "Pixel 8".to_owned(),
            gpu: Gpu {
                vendor: "ARM".to_owned(),
                renderer: "Mali-G715".to_owned(),
            },
            density: 26_250,
            battery: Some(50),
            cameras: 2,
            microphones: 1,
        }),
        ..identity("UTC")
    };
    let identities = store.identities();
    identities
        .replace_all(vec![(id, phone)], REGENERATE)
        .await
        .unwrap();
    assert_eq!(device().await, DeviceKind::Android);
    let (_, history) = identities.get(id).await.unwrap();
    identities.restore(id, history[0].id).await.unwrap();
    assert_eq!(device().await, DeviceKind::This);
}

#[tokio::test]
async fn an_identity_is_deleted_with_its_profile() {
    let (_dir, store) = new_store().await;
    let id = create(&store, request("Shop", 1)).await[0].id;
    store.profiles().trash(vec![id]).await.unwrap();
    assert!(store.identities().get(id).await.is_ok());
    store.profiles().delete(vec![id]).await.unwrap();
    let gone = store.identities().get(id).await;
    assert!(
        matches!(gone, Err(StoreError::ProfileNotFound(_))),
        "{gone:?}"
    );
}

/// Earlier versions took any text for a version of a browser. Such a profile is as good as the
/// others, only without one, until it gets another.
#[tokio::test]
async fn an_odd_version_of_the_past_does_not_hide_the_profiles() {
    let (dir, store) = new_store().await;
    let cards = create(&store, request("Shop", 2)).await;
    let conn = rusqlite::Connection::open(dir.path().join("hiddenpool.db")).unwrap();
    let odd = "UPDATE profile SET engine_version = '../../profiles' WHERE id = ?1";
    conn.execute(odd, [cards[0].id.to_string()]).unwrap();
    drop(conn);

    let profiles = store.profiles();
    let versions = async || {
        let mut listed = profiles.list(false).await.unwrap();
        listed.sort_by_key(|card| card.name.key());
        let versions = listed.into_iter().map(|card| card.engine_version);
        versions.collect::<Vec<_>>()
    };
    assert_eq!(versions().await, [None, Some(version("159.0"))]);
    // Those in the bin may come back.
    profiles.trash(vec![cards[1].id]).await.unwrap();
    let pin = |version| (EngineId::ALIASMODE, version);
    let pins = [(pin(None), 1), (pin(Some(version("159.0"))), 1)];
    assert_eq!(profiles.pins().await.unwrap(), pins.into());
    profiles.restore(vec![cards[1].id]).await.unwrap();
    let change =
        |old, only| profiles.change_version(EngineId::ALIASMODE, old, version("160.0"), only);
    change(None, None).await.unwrap();
    let (new, old) = (Some(version("160.0")), Some(version("159.0")));
    assert_eq!(versions().await, [new.clone(), old.clone()]);
    change(old.clone(), Some(vec![cards[0].id])).await.unwrap();
    assert_eq!(versions().await, [new.clone(), old.clone()]);
    change(old, Some(vec![cards[1].id])).await.unwrap();
    assert_eq!(versions().await, [new.clone(), new]);
}

/// It was about another browser.
#[tokio::test]
async fn a_check_does_not_outlive_the_version_it_was_made_in() {
    let (_dir, store) = new_store().await;
    let id = create(&store, request("Shop", 1)).await[0].id;
    let check = SelfCheck {
        checked_at: 5,
        findings: Vec::new(),
    };
    let identities = store.identities();
    let (own, _) = identities.get(id).await.unwrap();
    identities.note_check(id, own, check.clone()).await.unwrap();
    assert_eq!(identities.last_check(id).await.unwrap(), Some(check));
    let (old, new) = (Some(version("159.0")), version("160.0"));
    let profiles = store.profiles();
    let changed = profiles.change_version(EngineId::ALIASMODE, old, new, None);
    let changed = changed.await;
    changed.unwrap();
    assert_eq!(identities.last_check(id).await.unwrap(), None);
}
