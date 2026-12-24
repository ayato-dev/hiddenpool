//! What a seed and a computer make of a profile.

use std::collections::{BTreeMap, BTreeSet};

use hp_domain::identity::{
    Computer, ComputerChange, DeviceKind, Geolocation, Identity, IdentityEdit, IdentitySeed,
    Machine, Monitor, Os, OsFamily, ScreenSize, device_of_agent, user_agent,
};
use hp_domain::profile::EngineId;
use hp_fingerprint::{
    Draw, choices, edited, generate, grown_into, languages, outgrown, stock_fonts,
};

/// What the seed 07…07 draws for its hardware, worked out by a separate implementation of
/// SHA-256 and `ChaCha20`.
const GOLDEN: [usize; 8] = [895, 224, 157, 879, 451, 391, 390, 619];

fn windows(version: &str) -> Os {
    Os {
        family: OsFamily::Windows,
        version: version.to_owned(),
    }
}

fn computer() -> Computer {
    Computer {
        os: windows("11"),
        cores: 16,
        memory_gb: Some(32),
        monitor: Some(Monitor {
            width: 2560,
            height: 1440,
            scale_percent: 125,
        }),
        fonts: ["Arial", "Company Sans", "Segoe Fluent Icons"]
            .map(String::from)
            .into(),
        language: Some("de-DE".to_owned()),
        time_zone: Some("Europe/Berlin".to_owned()),
    }
}

/// A `MacBook` with fonts of its own.
fn mac() -> Computer {
    Computer {
        os: Os {
            family: OsFamily::Macos,
            version: "27.3.1".to_owned(),
        },
        cores: 15,
        monitor: Some(Monitor {
            width: 3472,
            height: 2266,
            scale_percent: 200,
        }),
        fonts: ["Arial", "Company Sans", "Kokonor", "Menlo"]
            .map(String::from)
            .into(),
        ..computer()
    }
}

fn seed(number: u8) -> IdentitySeed {
    IdentitySeed::from_bytes([number; 16])
}

fn cores_of(identity: &Identity) -> Option<u16> {
    match identity.machine {
        Machine::Camoucat { cores, .. } => Some(cores),
        Machine::AliasMode { cores, .. } => cores,
    }
}

#[test]
fn a_seed_means_the_same_forever() {
    // Were these numbers to change, a profile drawn again from its seed would be another one.
    let mut draw = Draw::new(&seed(7), "hardware");
    let drawn: Vec<usize> = (0..8).map(|_| draw.below(1000)).collect();
    assert_eq!(drawn, GOLDEN);
    let camoucat = EngineId::CAMOUCAT;
    assert_eq!(
        generate(&camoucat, DeviceKind::This, &computer(), seed(7), 5),
        generate(&camoucat, DeviceKind::This, &computer(), seed(7), 5)
    );
}

#[test]
fn every_choice_is_equally_likely_and_none_is_no_error() {
    let mut draw = Draw::new(&seed(1), "test");
    let mut counts = BTreeMap::new();
    for _ in 0..30_000 {
        *counts.entry(draw.below(3)).or_insert(0) += 1;
    }
    assert_eq!(counts.len(), 3);
    assert!(
        counts.values().all(|count| (9_600..10_400).contains(count)),
        "{counts:?}"
    );
    assert_eq!(draw.below(0), 0);
    assert_eq!(draw.below(1), 0);
}

#[test]
fn a_profile_never_has_more_cores_than_the_computer() {
    for real in 1..=64 {
        let computer = Computer {
            cores: real,
            ..computer()
        };
        for number in 0..40 {
            let identity = generate(
                &EngineId::CAMOUCAT,
                DeviceKind::This,
                &computer,
                seed(number),
                0,
            );
            let cores = cores_of(&identity).unwrap();
            assert!(cores <= real && cores > 0, "{cores} of {real}");
        }
    }
    // Different profiles look different.
    let different: BTreeSet<_> = (0..40)
        .map(|number| {
            cores_of(&generate(
                &EngineId::CAMOUCAT,
                DeviceKind::This,
                &computer(),
                seed(number),
                0,
            ))
        })
        .collect();
    assert!(different.len() >= 4, "{different:?}");
}

#[test]
fn an_identity_tells_the_truth_about_the_system_and_the_screen() {
    let identity = generate(
        &EngineId::ALIASMODE,
        DeviceKind::This,
        &computer(),
        seed(1),
        5,
    );
    assert_eq!(identity.os, windows("11"));
    assert_eq!(
        identity.screen,
        Some(ScreenSize {
            width: 2048,
            height: 1152
        })
    );
    assert_eq!(identity.machine, Machine::ALIASMODE);
    let geo = identity.geo.unwrap();
    assert_eq!(geo.time_zone, "Europe/Berlin");
    assert_eq!(geo.languages[0], "de-DE");
    assert_eq!(identity.created_at, 5);
}

#[test]
fn what_the_computer_does_not_tell_stays_with_the_browser() {
    let silent = Computer {
        monitor: None,
        fonts: BTreeSet::new(),
        language: None,
        ..computer()
    };
    let identity = generate(&EngineId::CAMOUCAT, DeviceKind::This, &silent, seed(1), 0);
    assert_eq!(identity.screen, None);
    assert_eq!(identity.geo, None);
    // Without a list Camoucat would show fonts of other systems.
    let has_all = |fonts: &[String]| fonts.len() > 90 && fonts.contains(&"Segoe UI Light".into());
    assert!(matches!(identity.machine, Machine::Camoucat { fonts, .. } if has_all(&fonts)));
}

#[test]
fn fonts_a_person_installed_are_not_told() {
    let installed = &computer().fonts;
    assert_eq!(
        stock_fonts(&windows("11"), installed),
        ["Arial", "Segoe Fluent Icons"]
    );
    // This one came with Windows 11.
    assert_eq!(stock_fonts(&windows("10"), installed), ["Arial"]);
    let linux = Os {
        family: OsFamily::Linux,
        version: String::new(),
    };
    assert_eq!(stock_fonts(&linux, installed), [""; 0]);
    // The last of them macOS has and does not tell of.
    let of_mac = [
        "Arial",
        "Kokonor",
        "Menlo",
        "Rockwell",
        "STIXGeneral",
        "Times",
    ];
    assert_eq!(stock_fonts(&mac().os, &mac().fonts), of_mac);
}

#[test]
fn no_device_promises_more_cores_than_the_computer_has() {
    // An old laptop. No Mac and no phone in the lists has so few.
    let small = Computer {
        cores: 4,
        ..computer()
    };
    for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
        for kind in DeviceKind::ALL
            .into_iter()
            .filter(|kind| kind.fits(&engine))
        {
            let identity = generate(&engine, kind, &small, seed(3), 0);
            assert!(
                cores_of(&identity).is_none_or(|cores| cores <= 4),
                "{kind:?}"
            );
            assert_eq!(outgrown(&identity, &small), [], "{kind:?}");
            // A person sees it in the list, even one so short.
            let old = Computer {
                cores: 2,
                ..small.clone()
            };
            let identity = generate(&engine, kind, &old, seed(3), 0);
            assert_eq!(choices(&identity, &old).cores, [2], "{kind:?}");
        }
    }
    let phone = drawn(&EngineId::ALIASMODE, DeviceKind::Android, 3);
    let model = IdentityEdit {
        model: Some("SM-S911B".to_owned()),
        ..IdentityEdit::default()
    };
    let other = edited(&phone, &model, &small).unwrap();
    assert_eq!(cores_of(&other), Some(4));
    // One from a larger computer: the browser would show the real number, and not tell.
    let own = cores_of(&phone).unwrap();
    let change = ComputerChange::Cores { own, real: 4 };
    assert_eq!(outgrown(&phone, &small), [change]);
    assert_eq!(cores_of(&grown_into(&phone, &small)), Some(4));
}

#[test]
fn no_browser_tells_more_memory_than_it_can() {
    let engine = EngineId::ALIASMODE;
    let memory_of = |identity: &Identity| match identity.machine {
        Machine::AliasMode { memory, .. } => memory,
        Machine::Camoucat { .. } => None,
    };
    // What is told of another device, and of this computer with its 7.9 GB of 8.
    for (real, told, own) in [
        (4, 4, 2),
        (6, 4, 4),
        (7, 8, 4),
        (8, 8, 4),
        (12, 8, 8),
        (16, 16, 8),
        (64, 32, 32),
    ] {
        let computer = Computer {
            memory_gb: Some(real),
            ..computer()
        };
        for kind in [DeviceKind::Windows, DeviceKind::Mac, DeviceKind::Linux] {
            for number in 0..20 {
                let identity = generate(&engine, kind, &computer, seed(number), 0);
                assert!(memory_of(&identity).unwrap() <= told, "{kind:?} on {real}");
                assert_eq!(outgrown(&identity, &computer), [], "{kind:?} on {real}");
                let offered = choices(&identity, &computer).memory;
                assert_eq!(offered.last(), Some(&told), "{kind:?} on {real}");
            }
        }
        let this = generate(&engine, DeviceKind::This, &computer, seed(3), 0);
        assert_eq!(
            choices(&this, &computer).memory.last(),
            Some(&own),
            "{real}"
        );
    }
}

#[test]
fn another_windows_has_the_fonts_the_browser_can_draw() {
    let fonts = |engine: &EngineId, computer: &Computer| {
        let identity = generate(engine, DeviceKind::Windows, computer, seed(3), 0);
        match identity.machine {
            Machine::Camoucat { fonts, .. } | Machine::AliasMode { fonts, .. } => fonts,
        }
    };
    // The letters of Windows come with Camoucat itself, those of a person never show.
    let brought = fonts(&EngineId::CAMOUCAT, &mac());
    assert_eq!(brought, fonts(&EngineId::CAMOUCAT, &computer()));
    assert!(brought.contains(&"Segoe UI".to_owned()));
    assert!(!brought.contains(&"Company Sans".to_owned()));
    // AliasMode draws with what is here.
    assert_eq!(fonts(&EngineId::ALIASMODE, &mac()), ["Arial"]);
}

#[test]
fn languages_are_those_of_an_ordinary_browser() {
    let lists: BTreeSet<Vec<String>> = (0..40).map(|n| languages("de-DE", &seed(n))).collect();
    let short = vec!["de-DE".to_owned(), "de".to_owned()];
    let mut long = short.clone();
    long.extend(["en-US".to_owned(), "en".to_owned()]);
    assert_eq!(lists, BTreeSet::from([short, long]));

    assert_eq!(languages("en-US", &seed(1)), ["en-US", "en"]);
    assert_eq!(languages("en-GB", &seed(1)), ["en-GB", "en"]);
    // The script is not told, and a region may be missing or a number.
    assert_eq!(languages("sr-Latn-RS", &seed(1))[..2], ["sr-RS", "sr"]);
    assert_eq!(languages("es-419", &seed(1))[..2], ["es-419", "es"]);
    assert_eq!(languages("ru", &seed(1))[0], "ru");
}

fn drawn(engine: &EngineId, kind: DeviceKind, number: u8) -> Identity {
    generate(engine, kind, &computer(), seed(number), 0)
}

#[test]
fn a_device_is_whole_and_the_browser_can_show_it() {
    let engines = [EngineId::ALIASMODE, EngineId::CAMOUCAT];
    let computers = [computer(), mac()];
    let pairs = engines
        .iter()
        .flat_map(|engine| computers.iter().map(move |computer| (engine, computer)));
    for (engine, computer) in pairs {
        let fits = |kind: &DeviceKind| kind.fits(engine);
        for kind in DeviceKind::ALL.into_iter().filter(fits) {
            for number in 0..60 {
                let draw = || generate(engine, kind, computer, seed(number), 0);
                let identity = draw();
                assert_eq!(identity.kind(), kind);
                assert_eq!(identity, draw());
                let Some(device) = &identity.device else {
                    assert_eq!((kind, identity.noise), (DeviceKind::This, false));
                    continue;
                };
                assert_eq!(identity.noise, *engine == EngineId::ALIASMODE);
                assert!(device.gpu.is_sane());
                assert_eq!(Some(identity.os.family), kind.family());
                let agent = user_agent(None, &identity.os, engine, "159.0");
                assert_eq!(device_of_agent(&agent, engine), Ok(identity.os.family));
                assert_eq!(outgrown(&identity, computer), []);
                // Everything drawn is among what a person may choose.
                let offered = choices(&identity, computer);
                assert!(
                    offered.screens.contains(&identity.screen.unwrap()),
                    "{identity:?}"
                );
                assert!(
                    offered
                        .gpus
                        .iter()
                        .any(|gpu| gpu.name() == device.gpu.name())
                );
                assert!(cores_of(&identity).is_some_and(|cores| cores <= 16));
                let has_model = matches!(kind, DeviceKind::Android | DeviceKind::Mac);
                assert_eq!(has_model, !device.model.is_empty());
            }
        }
    }
}

/// A page tells the processors of Apple from all others by how they count.
#[test]
fn a_mac_has_the_processor_of_this_computer() {
    for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
        for (computer, is_apple) in [(computer(), false), (mac(), true)] {
            for number in 0..20 {
                let identity = generate(&engine, DeviceKind::Mac, &computer, seed(number), 0);
                let device = identity.device.as_ref().unwrap();
                let has_chip = device.gpu.renderer.contains("Apple");
                assert_eq!(has_chip, is_apple, "{}", device.gpu.renderer);
                let offered = choices(&identity, &computer);
                assert_eq!(offered.cores, [cores_of(&identity).unwrap()]);
                assert_eq!(offered.gpus, std::slice::from_ref(&device.gpu));
                assert!(offered.systems.contains(&identity.os.version));
            }
        }
    }
}

#[test]
fn a_model_brings_everything_with_it() {
    let edit = |edit: &str| serde_json::from_str::<IdentityEdit>(edit).unwrap();
    let this = drawn(&EngineId::ALIASMODE, DeviceKind::This, 3);
    for kind in [DeviceKind::Windows, DeviceKind::Mac, DeviceKind::Linux] {
        let other = edited(
            &this,
            &IdentityEdit {
                device: Some(kind),
                ..IdentityEdit::default()
            },
            &computer(),
        );
        let other = other.unwrap();
        let models = choices(&other, &computer()).models;
        assert!(models.len() > 3, "{kind:?}");
        for model in models {
            let change = IdentityEdit {
                model: Some(model.code.clone()),
                ..IdentityEdit::default()
            };
            let chosen = edited(&other, &change, &computer()).unwrap();
            let device = chosen.device.as_ref().unwrap();
            assert_eq!((&device.model, device.kind), (&model.code, kind));
            assert_eq!(outgrown(&chosen, &computer()), [], "{}", model.name);
        }
    }
    let change = edit(r#"{ "device": "windows", "model": "tuf-f15" }"#);
    let laptop = edited(&this, &change, &computer()).unwrap();
    assert_eq!(cores_of(&laptop), Some(12));
    let device = laptop.device.as_ref().unwrap();
    assert!(device.gpu.name().contains("RTX 3050 Laptop"));
    assert!(device.battery.is_some());
    // With another processor it is not that laptop any more, with another charge it is.
    let charged = edited(&laptop, &edit(r#"{ "battery": 40 }"#), &computer()).unwrap();
    assert_eq!(charged.device.unwrap().model, "tuf-f15");
    let faster = edited(&laptop, &edit(r#"{ "cores": 16 }"#), &computer()).unwrap();
    assert_eq!(faster.device.unwrap().model, "");
}

#[test]
fn profiles_with_one_kind_of_device_differ() {
    for kind in [DeviceKind::Windows, DeviceKind::Android, DeviceKind::Mac] {
        let looks: BTreeSet<String> = (0..40)
            .map(|number| {
                let identity = drawn(&EngineId::ALIASMODE, kind, number);
                format!(
                    "{:?}{:?}{:?}",
                    identity.device,
                    identity.screen,
                    cores_of(&identity)
                )
            })
            .collect();
        assert!(looks.len() > 30, "{kind:?}: {}", looks.len());
    }
}

#[test]
fn a_device_is_changed_by_hand_within_reason() {
    let this = drawn(&EngineId::ALIASMODE, DeviceKind::This, 3);
    let change = |identity: &Identity, edit: &str| {
        let edit: IdentityEdit = serde_json::from_str(edit).unwrap();
        edited(identity, &edit, &computer())
    };
    let phone = change(
        &this,
        r#"{ "device": "android", "model": "SM-S911B", "system": "15" }"#,
    );
    let phone = phone.unwrap();
    let device = phone.device.as_ref().unwrap();
    assert_eq!(
        (device.gpu.name(), device.density),
        ("Adreno (TM) 740", 30_000)
    );
    assert_eq!(phone.os.version, "15");
    assert_eq!(phone.screen.unwrap().width, 360);
    // The way back is the way it was: sites that know the profile notice nothing.
    let back = change(&phone, r#"{ "device": "this" }"#).unwrap();
    assert_eq!(back, this);

    let own = "Mozilla/5.0 (Linux; Android 15; SM-S911B) AppleWebKit/537.36 (KHTML, like Gecko) \
               Chrome/140.0.0.0 Mobile Safari/537.36";
    let named = change(&phone, &format!(r#"{{ "user_agent": "{own}" }}"#)).unwrap();
    assert_eq!(named.user_agent.as_deref(), Some(own));
    let usual = change(&named, r#"{ "user_agent": "" }"#).unwrap();
    assert_eq!(usual, phone);

    for (identity, edit) in [
        (&this, r#"{ "density": 20000 }"#),
        (&this, r#"{ "battery": 50 }"#),
        (&this, r#"{ "model": "SM-S911B" }"#),
        (&phone, r#"{ "system": "9" }"#),
        (&phone, r#"{ "cameras": 9 }"#),
        (&phone, r#"{ "memory": 0 }"#),
        (
            &phone,
            r#"{ "user_agent": "Mozilla/5.0 (X11; Linux x86_64) Chrome/1.0" }"#,
        ),
    ] {
        assert!(change(identity, edit).is_err(), "{edit}");
    }
    let fox = drawn(&EngineId::CAMOUCAT, DeviceKind::This, 3);
    assert!(change(&fox, r#"{ "device": "android" }"#).is_err());
}

#[test]
fn a_mac_passes_for_every_device() {
    let computer = mac();
    for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
        let this = generate(&engine, DeviceKind::This, &computer, seed(3), 0);
        let offered = choices(&this, &computer);
        let fitting = DeviceKind::ALL
            .into_iter()
            .filter(|kind| kind.fits(&engine));
        assert!(offered.devices.iter().copied().eq(fitting));
        // Nobody has seen a Mac with the screen of a cheap laptop.
        assert!(offered.screens.iter().all(|screen| screen.width >= 1440));
        for kind in [DeviceKind::Windows, DeviceKind::Linux, DeviceKind::Android] {
            let edit = IdentityEdit {
                device: Some(kind),
                ..IdentityEdit::default()
            };
            let is_offered = offered.devices.contains(&kind);
            let other = edited(&this, &edit, &computer);
            assert_eq!(other.is_ok(), is_offered, "{kind:?}");
            assert_eq!(other.map_or(kind, |other| other.kind()), kind);
        }
        // AliasMode has no way to tell another place, and the real one is nobody's business.
        let edit = IdentityEdit {
            geolocation: Some(Geolocation::Exit),
            ..IdentityEdit::default()
        };
        let named = edited(&this, &edit, &computer);
        assert_eq!(offered.geolocation, engine == EngineId::CAMOUCAT);
        assert_eq!(named.is_ok(), offered.geolocation, "{engine:?}");
    }
}

#[test]
fn a_profile_from_a_computer_with_another_system_is_fitted() {
    let (here, there) = (mac(), computer());
    let engine = EngineId::ALIASMODE;
    let own = |kind| generate(&engine, kind, &there, seed(3), 0);
    let identity = own(DeviceKind::This);
    let fitted = grown_into(&identity, &here);
    let change = ComputerChange::System {
        own: identity.os.clone(),
        real: here.os.clone(),
    };
    assert_eq!(outgrown(&identity, &here), [change]);
    assert_eq!(outgrown(&fitted, &here), []);
    assert_eq!(
        (fitted.kind(), fitted.seed),
        (DeviceKind::This, identity.seed)
    );
    assert_eq!(fitted.os, here.os);
    // Where it is stays: sites know the person from there.
    assert_eq!(fitted.geo, identity.geo);
    // Another device is the same everywhere, and sites that know it notice nothing.
    let mut large = here.clone();
    large.cores = there.cores;
    large.monitor = there.monitor;
    for kind in [DeviceKind::Windows, DeviceKind::Linux, DeviceKind::Android] {
        assert_eq!(outgrown(&own(kind), &large), [], "{kind:?}");
        assert_eq!(grown_into(&own(kind), &large), own(kind), "{kind:?}");
    }
    // The way back.
    let this = generate(&engine, DeviceKind::This, &here, seed(3), 0);
    assert_eq!(grown_into(&this, &there), own(DeviceKind::This));
    let mut updated = here.clone();
    updated.os.version = "27.4".to_owned();
    assert_eq!(outgrown(&this, &updated), []);
}
