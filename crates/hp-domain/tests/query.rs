#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use hp_domain::extension::{Chosen, ExtensionSet};
use hp_domain::profile::{
    EngineId, GroupName, LaunchMode, LaunchOptions, Note, ProfileCard, ProfileKind, ProfileName,
    RunState, Seal, Tag,
};
use hp_domain::query::{Names, Now, ProfileQuery, QueryErrorKind, Subject};
use hp_domain::{ExtensionId, ExtensionSetId, GroupId, ProfileId, RouteId};

const DAY: i64 = 24 * 60 * 60 * 1000;
/// 2026-12-22, 21:30 UTC: already the 23rd in Moscow.
const NOW: Now = Now {
    unix_ms: 1_797_975_000_000,
    utc_offset_ms: |_| 3 * 60 * 60 * 1000,
};

fn card() -> ProfileCard {
    ProfileCard {
        id: "0194f0c0-0000-4000-8000-000000000001"
            .parse::<ProfileId>()
            .unwrap(),
        name: ProfileName::new("shop-de-001").unwrap(),
        group_id: None,
        stage_id: None,
        pinned: true,
        tags: vec![Tag::new("ads").unwrap(), Tag::new("warm up").unwrap()],
        note: Note::new("Ещё не прогрет").unwrap(),
        picture: None,
        engine: EngineId::ALIASMODE,
        engine_version: "159.0.8154.34-aliasmode.1".to_owned().try_into().ok(),
        device: hp_domain::identity::DeviceKind::Android,
        route_id: hp_domain::RouteId::DIRECT,
        extensions: hp_domain::extension::Chosen::default(),
        kind: ProfileKind::Persistent,
        launch_mode: LaunchMode::Normal,
        skip_direct_prompt: false,
        ignores_new_address: false,
        launch: LaunchOptions::default(),
        created_at: NOW.unix_ms - 10 * DAY,
        updated_at: NOW.unix_ms,
        last_launch_at: Some(NOW.unix_ms - 2 * DAY),
        last_stop_at: None,
        deleted_at: None,
        seal: None,
    }
}

/// Whether a query finds this closed profile.
fn finds_closed<'a>(card: &'a ProfileCard, names: &'a Names, now: Now) -> impl Fn(&str) -> bool {
    let subject = Subject {
        card,
        state: RunState::Stopped,
        names,
    };
    move |query| ProfileQuery::parse(query).unwrap().matches(&subject, now)
}

fn finds(query: &str) -> bool {
    let (group, route) = (GroupId::new(), RouteId::new());
    let (own, of_set) = (ExtensionId::new(), ExtensionId::new());
    let set = ExtensionSet {
        id: ExtensionSetId::new(),
        name: GroupName::new("Кошельки").unwrap(),
        extensions: vec![of_set],
    };
    let card = ProfileCard {
        group_id: Some(group),
        route_id: route,
        extensions: Chosen {
            sets: vec![set.id],
            added: vec![own],
            ..Chosen::default()
        },
        ..card()
    };
    let text = str::to_owned;
    let names = Names {
        groups: [(group, text("Магазины"))].into(),
        routes: [(route, text("Берлин 1"))].into(),
        extensions: [
            (own, vec![text("uBlock Origin"), text("Блокировщик")]),
            (of_set, vec![text("MetaMask")]),
        ]
        .into(),
        sets: vec![set],
        ..Names::default()
    };
    let subject = Subject {
        card: &card,
        state: RunState::Running,
        names: &names,
    };
    ProfileQuery::parse(query).unwrap().matches(&subject, NOW)
}

#[test]
fn words_and_fields_find_the_profile() {
    for query in [
        "",
        "  ",
        "SHOP",
        "shop 001",
        "\"warm up\"",
        "еще",
        "магаз",
        "0194f0c0",
        "name:de",
        "имя:de",
        "name:=shop-de-001",
        "tag:ads",
        "tag:seo,ads",
        "tag:\"warm up\"",
        "tag:=\"warm up\"",
        "tag:=\"warm up\",\"say \"\"hi\"\"\"",
        "-tag:seo",
        "-spam",
        "group:Магазины",
        "group:any",
        "stage:none",
        "-stage:any",
        "proxy:берлин",
        "прокси:\"=Берлин 1\"",
        "proxy:any",
        "ext:ublock",
        "расширение:\"=uBlock Origin\"",
        // Whatever language it is called in.
        "ext:=Блокировщик",
        "ext:metamask",
        "ext:any",
        "pinned:yes",
        "закреплен:yes",
        "note:прогрет",
        "id:0194",
        "engine:aliasmode",
        "version:159",
        "version:<160",
        "version:>=159",
        "version:<=159.0.8154",
        "state:running",
        "state:error,running",
        "kind:persistent",
        "device:android",
        "устройство:mac,android",
        // Nobody minds the capitals.
        "State:Running",
        "Pinned:YES",
        "kind:Persistent",
        "device:Android",
        "stage:None",
        "tag:ANY",
        "launched:3D",
        // While the rest is still being typed.
        "tag:",
        "shop -",
        "-tag:",
        "tag:ads,",
    ] {
        assert!(finds(query), "{query:?}");
    }
}

#[test]
fn words_and_fields_leave_the_others_out() {
    for query in [
        "shop spam",
        "-shop",
        "warm-up",
        "name:=shop",
        "tag:seo",
        "-tag:ads",
        "tag:none",
        "tag:None",
        // This is one that is called so.
        "stage:=None",
        "group:none",
        "stage:any",
        "proxy:none",
        "proxy:варшава",
        "ext:adblock",
        "ext:none",
        "-ext:=Блокировщик",
        "metamask",
        "берлин",
        "pinned:no",
        "version:<159",
        "version:>159",
        "version:>159.0.8154.34",
        "state:stopped",
        "kind:disposable",
        "device:this",
        "id:94f0",
        // The id begins with it, but so few characters are a number from a name.
        "019",
    ] {
        assert!(!finds(query), "{query:?}");
    }
}

#[test]
fn dates_are_ages_or_days_on_the_clock_on_the_wall() {
    for query in [
        "created:>7d",
        "created:<=2w",
        "created:1m",
        "created:<1y",
        "launched:3d",
        "launched:<72h",
        "-launched:30m",
        "launched:any",
        // Ten days before the 23rd, which it is in Moscow.
        "created:2026-12-13",
        "created:2026-12-01..2026-12-13",
        "created:>2026-12-12",
        "created:>=2026-12-13",
        "created:<2026-12-14",
        "создан:2026-12-13",
    ] {
        assert!(finds(query), "{query:?}");
    }
    for query in [
        "created:7d",
        "created:<=1w",
        "launched:>7d",
        "launched:none",
        "created:2026-12-12",
        "created:>2026-12-13",
        "created:<2026-12-13",
        "created:2026-12-14..2026-12-20",
    ] {
        assert!(!finds(query), "{query:?}");
    }
}

#[test]
fn a_day_in_summer_is_found_in_winter() {
    // 2026-07-09, 22:30 UTC: half past midnight of the 10th in Berlin.
    const NIGHT: i64 = 1_783_636_200_000;
    let mut in_summer = card();
    in_summer.created_at = NIGHT;
    let in_berlin = Now {
        utc_offset_ms: |moment| if moment < NIGHT + 90 * DAY { 2 } else { 1 } * 60 * 60 * 1000,
        ..NOW
    };
    let names = Names::default();
    let finds = finds_closed(&in_summer, &names, in_berlin);
    assert!(finds("created:2026-07-10") && finds("created:>=2026-07-10"));
    assert!(!finds("created:2026-07-09"));
}

#[test]
fn a_profile_that_never_ran_has_no_launch_date() {
    let mut never = card();
    never.last_launch_at = None;
    let names = Names::default();
    let finds = finds_closed(&never, &names, NOW);
    assert!(finds("launched:none"));
    assert!(!finds("launched:any"));
    assert!(!finds("launched:>1d"));
    assert!(!finds("launched:<1d"));
}

#[test]
fn a_profile_without_a_version_is_found_by_that() {
    let mut without = card();
    without.engine_version = None;
    let names = Names::default();
    let finds = finds_closed(&without, &names, NOW);
    assert!(finds("version:none"));
    assert!(!finds("version:any") && !finds("version:<160"));
}

#[test]
fn a_locked_profile_tells_nothing_but_its_name_and_group() {
    let group = GroupId::new();
    let mut locked = card();
    locked.group_id = Some(group);
    locked.seal = Some(Seal {
        is_locked: true,
        size: 1,
        sealed_at: 0,
    });
    let locked = locked.concealed();
    let names = Names {
        groups: [(group, "Магазины".to_owned())].into(),
        ..Names::default()
    };
    let finds = finds_closed(&locked, &names, NOW);
    for query in [
        "shop",
        "group:магаз",
        "locked:yes",
        "state:stopped",
        "-engine:aliasmode",
    ] {
        assert!(finds(query), "{query}");
    }
    for query in [
        "прогрет",
        "engine:aliasmode",
        "proxy:none",
        "pinned:no",
        "launched:none",
    ] {
        assert!(!finds(query), "{query}");
    }
    assert!(!finds("locked:no"));
}

#[test]
fn an_error_says_what_and_where() {
    let error = |query: &str| {
        let error = ProfileQuery::parse(query).unwrap_err();
        (query[error.at].to_owned(), error.kind)
    };
    assert_eq!(
        error("shop grup:Ads"),
        (
            "grup:Ads".to_owned(),
            QueryErrorKind::UnknownField {
                field: "grup".to_owned(),
                suggestion: Some("group"),
            }
        )
    );
    assert!(matches!(
        error("xyzzy:1").1,
        QueryErrorKind::UnknownField {
            suggestion: None,
            ..
        }
    ));
    let (at, kind) = error("-state:Runing");
    assert_eq!(at, "-state:Runing");
    assert_eq!(
        kind,
        QueryErrorKind::BadValue {
            field: "state",
            value: "Runing".to_owned(),
            allowed: &["running", "stopped", "starting", "error"],
        }
    );
    for bad in ["7дн", "7ДН", "2026-13-01", "2026-02-30", "0d", "01.12.2026"] {
        assert_eq!(
            error(&format!("created:{bad}")).1,
            QueryErrorKind::BadDate(bad.to_owned())
        );
    }
    assert_eq!(
        error("tag:ads \"warm up"),
        ("\"warm up".to_owned(), QueryErrorKind::UnclosedQuote)
    );
}
