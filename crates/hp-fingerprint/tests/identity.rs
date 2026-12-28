//! What a seed and a computer make of a profile.
#![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

use std::collections::{BTreeMap, BTreeSet};

use hp_domain::identity::{
    Computer, ComputerChange, Device, DeviceKind, DeviceParts, Geolocation, Identity, IdentityEdit,
    IdentitySeed, Machine, Monitor, Os, OsFamily, ScreenSize, device_of_agent, user_agent,
};
use hp_domain::profile::EngineId;
use hp_fingerprint::{
    Draw, built, choices, covered, edited, generate, grown_into, languages, outgrown, stock_fonts,
    taken_over,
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
            version: "26.1".to_owned(),
        },
        cores: 14,
        monitor: Some(Monitor {
            width: 3456,
            height: 2234,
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

fn of_kind(kind: DeviceKind) -> IdentityEdit {
    let device = Some(kind);
    DeviceParts {
        device,
        ..DeviceParts::default()
    }
    .into()
}

fn of_model(code: &str) -> IdentityEdit {
    let model = Some(code.to_owned());
    DeviceParts {
        model,
        ..DeviceParts::default()
    }
    .into()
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
    // The processor and the memory go with the real graphics card, the fonts tell nothing of the person.
    let machine = Machine::AliasMode {
        cores: None,
        memory: None,
        fonts: stock_fonts(&windows("11"), &computer().fonts),
    };
    assert_eq!(identity.machine, machine);
    assert!(!identity.is_drawn());
    let geo = identity.geo.unwrap();
    assert_eq!(geo.time_zone, "Europe/Berlin");
    assert_eq!(geo.languages[0], "de-DE");
    assert_eq!(identity.created_at, 5);
}

/// Sites know such a profile from version 0.2.2 or older by the machine the engine drew.
#[test]
fn a_profile_the_engine_has_drawn_stays_as_it_is() {
    let old = Identity {
        machine: Machine::ALIASMODE,
        ..generate(
            &EngineId::ALIASMODE,
            DeviceKind::This,
            &computer(),
            seed(1),
            5,
        )
    };
    assert!(old.is_drawn());
    assert_eq!(outgrown(&old, &computer()), []);
    assert_eq!(covered(old.clone(), &computer(), false), old);
    let edit = |edit: &str| {
        let edit: IdentityEdit = serde_json::from_str(edit).unwrap();
        edited(&old, &edit, &computer()).unwrap()
    };
    assert!(edit(r#"{ "cores": 8 }"#).is_drawn());
    let fonts = |identity: &Identity| match &identity.machine {
        Machine::AliasMode { fonts, .. } | Machine::Camoucat { fonts, .. } => fonts.clone(),
    };
    // With words of its own the browser is told everything, and the fonts of the person are not to show.
    let agent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/140.0.0.0 Safari/537.36";
    let own = edit(&format!(r#"{{ "user_agent": "{agent}" }}"#));
    let stock = stock_fonts(&computer().os, &computer().fonts);
    assert_eq!((own.is_drawn(), fonts(&own)), (false, stock.clone()));
    // So is one that no site has seen.
    let unseen = covered(old.clone(), &computer(), true);
    assert_eq!((unseen.is_drawn(), fonts(&unseen)), (false, stock.clone()));
    let from_before = Identity {
        user_agent: own.user_agent.clone(),
        ..old.clone()
    };
    assert_eq!(covered(from_before, &computer(), false), own);
    // The person agrees to a change after the computer has got another Windows.
    let mut updated = old;
    updated.os = windows("10");
    let fitted = grown_into(&updated, &computer());
    assert_eq!((fitted.is_drawn(), fonts(&fitted)), (false, stock));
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
    let other = edited(&phone, &of_model("SM-S911B"), &small).unwrap();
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
                let most = *offered.last().unwrap();
                // Nobody sells a Mac of the first years with so much.
                let is_most = most == told || kind == DeviceKind::Mac && most < told;
                assert!(is_most, "{kind:?} on {real}: {offered:?}");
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
fn a_version_of_windows_goes_with_the_card_and_the_fonts() {
    let on_10 = Computer {
        os: windows("10"),
        cores: 4,
        ..computer()
    };
    let on_11 = Computer {
        cores: 4,
        ..computer()
    };
    let on_mac = Computer { cores: 4, ..mac() };
    let kind = DeviceKind::Windows;
    let versions = |engine: &EngineId, computer: &Computer| {
        let drawn = (0..200).map(|number| {
            let identity = generate(engine, kind, computer, seed(number), 0);
            let name = identity.device.unwrap().gpu.name().to_owned();
            // Of the sixth and the seventh generation of processors.
            let old = [
                "HD Graphics 520",
                "HD Graphics 530",
                "HD Graphics 620",
                "HD Graphics 630",
            ];
            let is_old = old.iter().any(|old| name == format!("Intel(R) {old}"));
            (is_old, identity.os.version)
        });
        drawn.collect::<BTreeSet<_>>()
    };
    let told = |is_old, version: &str| (is_old, version.to_owned());
    let (chrome, fox) = (EngineId::ALIASMODE, EngineId::CAMOUCAT);
    let all = BTreeSet::from([told(false, "10"), told(false, "11"), told(true, "10")]);
    assert_eq!(versions(&chrome, &on_11), all);
    assert_eq!(versions(&chrome, &on_mac), all);
    // The fonts of Windows 11 are not there, and only Camoucat brings them along.
    let old = BTreeSet::from([told(false, "10"), told(true, "10")]);
    assert_eq!(versions(&chrome, &on_10), old);
    let of_fox = BTreeSet::from([told(false, "10"), told(false, "11")]);
    assert_eq!(versions(&fox, &on_10), of_fox);

    let this = generate(&chrome, DeviceKind::This, &on_10, seed(3), 0);
    let other = edited(&this, &of_kind(kind), &on_10).unwrap();
    assert_eq!(choices(&other, &on_10).systems, ["10"]);
    let edit = |edit: &str| serde_json::from_str::<IdentityEdit>(edit).unwrap();
    let newer = edit(r#"{ "system": "11" }"#);
    assert!(edited(&other, &newer, &on_10).is_err());
    // Whoever takes a card of old gets the Windows that goes with it.
    let model = edit(r#"{ "device": "windows", "model": "thinkpad-t480", "system": "11" }"#);
    let laptop = edited(&this, &model, &computer()).unwrap();
    assert_eq!(laptop.os, windows("11"));
    let smaller = edited(&laptop, &edit(r#"{ "cores": 4 }"#), &computer()).unwrap();
    assert_ne!(
        smaller.device.unwrap().gpu,
        laptop.device.clone().unwrap().gpu
    );
    assert_eq!(smaller.os, windows("11"));
    let offered = choices(&laptop, &computer());
    let mut cards = offered.gpus.iter().chain(&offered.other_gpus);
    let card = cards.find(|gpu| gpu.name() == "Intel(R) HD Graphics 620");
    let gpu = card.cloned();
    let card = DeviceParts {
        gpu,
        ..DeviceParts::default()
    };
    let old = edited(&laptop, &card.into(), &computer()).unwrap();
    assert_eq!(old.os, windows("10"));
    let has_new_fonts = |identity: &Identity| match &identity.machine {
        Machine::Camoucat { fonts, .. } | Machine::AliasMode { fonts, .. } => {
            fonts.contains(&"Segoe Fluent Icons".to_owned())
        }
    };
    assert_eq!((has_new_fonts(&laptop), has_new_fonts(&old)), (true, false));
    assert_eq!(choices(&old, &computer()).systems, ["10"]);
}

#[test]
fn a_drawn_battery_is_on_the_mains() {
    for kind in [DeviceKind::Windows, DeviceKind::Mac, DeviceKind::Android] {
        for number in 0..20 {
            let device = drawn(&EngineId::ALIASMODE, kind, number).device.unwrap();
            assert!(device.battery.is_none_or(|charge| charge == Device::FULL));
        }
    }
}

#[test]
fn languages_are_those_of_an_ordinary_browser() {
    for (main, chrome, fox) in [
        ("de-DE", "de-DE,de,en-US,en", "de,en-US,en"),
        ("de-AT", "de-AT,de,en-US,en", "de-AT,de,en-US,en"),
        ("en-US", "en-US,en", "en-US,en"),
        ("en-GB", "en-GB,en-US,en", "en-GB,en"),
        ("en-AU", "en-AU,en", "en-AU,en"),
        ("es-ES", "es-ES,es", "es-ES,es,en-US,en"),
        ("ja-JP", "ja,en-US,en", "ja,en-US,en"),
        ("ru-RU", "ru-RU,ru,en-US,en", "ru-RU,ru,en-US,en"),
        ("zh-CN", "zh-CN,zh", "zh-CN,zh,zh-TW,zh-HK,en-US,en"),
        ("zh-TW", "zh-TW,zh,en-US,en", "zh-TW,zh,en-US,en"),
        // The script is not told, and a region may be a number.
        ("sr-Latn-RS", "sr-RS,sr,en-US,en", "sr-RS,sr,en-US,en"),
        ("es-419", "es-419,es", "es-419,es,en-US,en"),
    ] {
        assert_eq!(languages(main, &EngineId::ALIASMODE).join(","), chrome);
        assert_eq!(languages(main, &EngineId::CAMOUCAT).join(","), fox);
        // The first of a list stands for all of it when the profile gets another browser.
        let of_fox = languages(main, &EngineId::CAMOUCAT);
        assert_eq!(
            languages(&of_fox[0], &EngineId::ALIASMODE).join(","),
            chrome
        );
    }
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
                let has_model = kind.is_phone() || kind == DeviceKind::Mac;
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
                assert!(offered.cores.contains(&cores_of(&identity).unwrap()));
                assert!(offered.cores.len() < 3, "{:?}", offered.cores);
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
        let other = edited(&this, &of_kind(kind), &computer());
        let other = other.unwrap();
        let models = choices(&other, &computer()).models;
        assert!(models.len() > 3, "{kind:?}");
        for model in models {
            let chosen = edited(&other, &of_model(&model.code), &computer()).unwrap();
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

/// A computer that can carry every model there is.
fn large(own: Computer) -> Computer {
    Computer {
        cores: 32,
        memory_gb: Some(64),
        monitor: Some(Monitor {
            width: 3840,
            height: 2160,
            scale_percent: 100,
        }),
        ..own
    }
}

fn memory_of(identity: &Identity) -> Option<u16> {
    match identity.machine {
        Machine::AliasMode { memory, .. } => memory,
        Machine::Camoucat { .. } => None,
    }
}

/// Everything a device has is among what it may have beside the rest.
fn agrees_with_itself(identity: &Identity, computer: &Computer) {
    let offered = choices(identity, computer);
    let device = identity.device.as_ref().unwrap();
    let told = format!("{identity:?}, {offered:?}");
    assert!(offered.gpus.contains(&device.gpu), "{told}");
    let cores = cores_of(identity).unwrap();
    assert!(offered.cores.contains(&cores), "{told}");
    if let Some(memory) = memory_of(identity) {
        assert!(offered.memory.contains(&memory), "{told}");
    }
    let screen = identity.screen.unwrap();
    assert!(offered.screens.contains(&screen), "{told}");
    let densities = &offered.densities;
    assert!(
        densities.is_empty() || densities.contains(&device.density),
        "{told}"
    );
    assert_eq!(outgrown(identity, computer), [], "{told}");
}

#[test]
fn every_model_agrees_with_itself() {
    for computer in [large(computer()), large(mac())] {
        for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
            let this = generate(&engine, DeviceKind::This, &computer, seed(3), 0);
            for kind in DeviceKind::ALL {
                if kind == DeviceKind::This || !kind.fits(&engine) {
                    continue;
                }
                let other = edited(&this, &of_kind(kind), &computer).unwrap();
                let models = choices(&other, &computer).models;
                let least = match kind {
                    DeviceKind::Windows => 150,
                    DeviceKind::Linux if engine == EngineId::ALIASMODE => 50,
                    DeviceKind::Android => 90,
                    _ => 15,
                };
                assert!(models.len() >= least, "{kind:?}: {}", models.len());
                for model in models {
                    let chosen = edited(&other, &of_model(&model.code), &computer).unwrap();
                    let device = chosen.device.as_ref().unwrap();
                    assert_eq!(device.model, model.code);
                    assert!(model.name.starts_with(&model.maker), "{}", model.name);
                    agrees_with_itself(&chosen, &computer);
                }
            }
        }
    }
}

/// The headers of a page tell the scale of the real monitor, and a window can grow to its size.
#[test]
fn a_drawn_computer_has_the_screen_of_the_monitor_here() {
    let with = |own: Computer, (width, height, scale_percent)| Computer {
        monitor: Some(Monitor {
            width,
            height,
            scale_percent,
        }),
        ..own
    };
    let (chrome, fox) = (EngineId::ALIASMODE, EngineId::CAMOUCAT);
    let (windows, linux, a_mac) = (DeviceKind::Windows, DeviceKind::Linux, DeviceKind::Mac);
    for (own, monitor, kinds) in [
        (computer(), (1920, 1080, 100), &[windows, linux, a_mac][..]),
        (computer(), (1920, 1080, 125), &[windows, linux]),
        (computer(), (2560, 1440, 100), &[windows, linux, a_mac]),
        (computer(), (2560, 1600, 150), &[windows, linux]),
        (computer(), (3840, 2160, 150), &[windows, linux]),
        (mac(), (3024, 1964, 200), &[a_mac]),
        (mac(), (3840, 2160, 200), &[a_mac, windows]),
    ] {
        let computer = with(own, monitor);
        let real = computer.monitor.unwrap();
        for (kind, number) in kinds
            .iter()
            .flat_map(|kind| (0..20).map(move |n| (*kind, n)))
        {
            let identity = generate(&chrome, kind, &computer, seed(number), 0);
            assert_eq!(
                identity.screen,
                Some(real.css_size()),
                "{kind:?} on {real:?}"
            );
            let density = u32::from(identity.device.unwrap().density);
            assert_eq!(density, real.scale_percent * 100, "{kind:?} on {real:?}");
        }
    }
    // A monitor of 1920 by 1200 is as good for Firefox, whatever its scale.
    let computer = with(computer(), (2880, 1800, 150));
    for kind in [windows, linux, a_mac] {
        let identity = generate(&fox, kind, &computer, seed(3), 0);
        let real = computer.monitor.map(Monitor::css_size);
        assert_eq!(identity.screen, real, "{kind:?}");
    }
    // A laptop is looked at with one of the scales it has.
    let computer = with(computer, (1920, 1080, 100));
    let this = generate(&chrome, DeviceKind::This, &computer, seed(3), 0);
    let laptop = edited(&this, &of_kind(windows), &computer).unwrap();
    let laptop = edited(&laptop, &of_model("thinkpad-t480"), &computer).unwrap();
    let screen = (laptop.screen.unwrap().width, laptop.device.unwrap().density);
    assert_eq!(screen, (1920, 10_000));
}

/// Laptops come with a scale that needs a larger monitor than that of a `MacBook`.
#[test]
fn a_small_monitor_shows_laptops_at_a_larger_scale() {
    let small = Computer {
        cores: 8,
        memory_gb: Some(16),
        monitor: Some(Monitor {
            width: 2940,
            height: 1912,
            scale_percent: 200,
        }),
        ..mac()
    };
    let engine = EngineId::ALIASMODE;
    let blank = built(
        &engine,
        &DeviceParts::default(),
        &of_kind(DeviceKind::Windows).parts,
        &small,
    );
    let blank = blank.unwrap();
    let models = choices(&blank, &small).models;
    assert!(models.len() > 30, "{}", models.len());
    for model in models {
        let chosen = edited(&blank, &of_model(&model.code), &small).unwrap();
        agrees_with_itself(&chosen, &small);
        assert_eq!(chosen.device.unwrap().model, model.code);
    }
}

/// Whatever a person presses, one thing after the other, the device stays one people have.
#[test]
fn a_device_put_together_step_by_step_agrees_with_itself() {
    let small = Computer {
        cores: 8,
        memory_gb: Some(8),
        ..mac()
    };
    let kinds = [DeviceKind::Windows, DeviceKind::Linux, DeviceKind::Mac];
    // A rented server: few cores, and a monitor nobody has.
    let server = |own: Computer, cores, memory, width, height| Computer {
        cores,
        memory_gb: Some(memory),
        monitor: Some(Monitor {
            width,
            height,
            scale_percent: 100,
        }),
        ..own
    };
    let computers = [
        computer(),
        large(computer()),
        small,
        server(computer(), 4, 16, 1024, 768),
        server(mac(), 3, 7, 1920, 1080),
        server(computer(), 2, 1, 800, 600),
    ];
    for computer in computers {
        for (kind, number) in kinds
            .iter()
            .flat_map(|kind| (0..12).map(move |n| (*kind, n)))
        {
            let mut draw = Draw::new(&seed(number), "steps");
            let engine = EngineId::ALIASMODE;
            let start = of_kind(kind).parts;
            let mut device = built(&engine, &DeviceParts::default(), &start, &computer).unwrap();
            for _ in 0..25 {
                let offered = choices(&device, &computer);
                let mut step = DeviceParts::default();
                match draw.below(6) {
                    0 => step.gpu = offered.gpus.get(draw.below(offered.gpus.len())).cloned(),
                    1 => {
                        let others = &offered.other_gpus;
                        step.gpu = others.get(draw.below(others.len())).cloned();
                    }
                    2 => {
                        let cores = &offered.cores;
                        step.cores = cores.get(draw.below(cores.len())).copied();
                    }
                    3 => {
                        let memory = &offered.memory;
                        step.memory = memory.get(draw.below(memory.len())).copied();
                    }
                    4 => {
                        let screens = &offered.screens;
                        step.screen = screens.get(draw.below(screens.len())).copied();
                    }
                    _ => {
                        let densities = &offered.densities;
                        step.density = densities.get(draw.below(densities.len())).copied();
                    }
                }
                device = built(&engine, &device.parts(), &step, &computer).unwrap();
                agrees_with_itself(&device, &computer);
                let own = device.device.as_ref().unwrap();
                assert!(step.gpu.is_none_or(|gpu| gpu == own.gpu));
                assert!(
                    step.cores
                        .is_none_or(|cores| cores_of(&device) == Some(cores))
                );
                assert!(
                    step.memory
                        .is_none_or(|size| memory_of(&device) == Some(size))
                );
                assert!(
                    step.screen
                        .is_none_or(|screen| device.screen == Some(screen))
                );
                assert!(step.density.is_none_or(|density| own.density == density));
            }
        }
    }
}

/// Whoever moves to a weaker computer gets a device people have, not the rest of the old one.
#[test]
fn a_device_on_a_smaller_computer_agrees_with_itself() {
    let monitor = |width, height| {
        Some(Monitor {
            width,
            height,
            scale_percent: 100,
        })
    };
    let of = |own: Computer, cores, memory, monitor| Computer {
        cores,
        memory_gb: Some(memory),
        monitor,
        ..own
    };
    for own in [computer(), mac()] {
        let before = large(own.clone());
        for now in [
            of(own.clone(), 8, 16, monitor(1920, 1080)),
            of(own.clone(), 4, 8, monitor(1366, 768)),
            of(own.clone(), 32, 64, monitor(1536, 864)),
            of(own, 6, 64, monitor(3840, 2160)),
        ] {
            for kind in [DeviceKind::Windows, DeviceKind::Linux, DeviceKind::Mac] {
                for number in 0..40 {
                    let engine = EngineId::ALIASMODE;
                    let identity = generate(&engine, kind, &before, seed(number), 0);
                    let fitted = grown_into(&identity, &now);
                    agrees_with_itself(&fitted, &now);
                    assert_eq!((fitted.kind(), fitted.seed), (kind, identity.seed));
                    if outgrown(&identity, &now).is_empty() {
                        assert_eq!(fitted, identity);
                    }
                }
            }
        }
    }
}

#[test]
fn one_part_moves_the_others() {
    let change = |identity: &Identity, edit: &str| {
        let edit: IdentityEdit = serde_json::from_str(edit).unwrap();
        edited(identity, &edit, &computer()).unwrap()
    };
    let this = drawn(&EngineId::ALIASMODE, DeviceKind::This, 3);
    let laptop = change(
        &this,
        r#"{ "device": "windows", "model": "latitude-5480" }"#,
    );
    let gpus = choices(&laptop, &computer()).other_gpus;
    let card = gpus
        .iter()
        .find(|gpu| gpu.name() == "NVIDIA GeForce RTX 4070");
    let card = serde_json::json!({ "gpu": card.unwrap() }).to_string();
    let tower = change(&laptop, &card);
    let device = tower.device.as_ref().unwrap();
    assert_eq!((device.battery, &*device.model), (None, ""));
    assert_eq!((cores_of(&tower), memory_of(&tower)), (Some(12), Some(8)));
    // Monitors on desks show as much at this scale too, so there is no need to change it.
    assert_eq!((device.density, tower.screen), (12_500, laptop.screen));
    // A small processor of old needs another card.
    let old = change(&tower, r#"{ "cores": 4 }"#);
    let name = old.device.as_ref().unwrap().gpu.name().to_owned();
    assert!(name.contains("GTX"), "{name}");
    // The same screen shows less at a larger scale.
    let laptop = change(
        &this,
        r#"{ "device": "windows", "model": "thinkpad-t480" }"#,
    );
    let larger = change(&laptop, r#"{ "density": 15000 }"#);
    let size = larger.screen.unwrap();
    assert_eq!((size.width, size.height), (1280, 720));
    // What is told together stays together, whatever anybody thinks of it.
    let odd = r#"{ "cores": 16, "screen": { "width": 1600, "height": 900 }, "density": 20000 }"#;
    let odd = change(&laptop, odd);
    assert_eq!(
        (cores_of(&odd), odd.screen.unwrap().width),
        (Some(16), 1600)
    );
}

/// A person goes on from what was drawn for them, and the presets keep it: it may never be refused.
#[test]
fn a_drawn_device_is_accepted_back_on_any_computer() {
    let monitors = [
        None,
        Some((800, 600, 100)),
        Some((1024, 768, 100)),
        Some((1366, 768, 125)),
        Some((1920, 1080, 100)),
        Some((2560, 1600, 200)),
    ];
    let monitors = monitors.map(|monitor| {
        monitor.map(|(width, height, scale_percent)| Monitor {
            width,
            height,
            scale_percent,
        })
    });
    for own in [computer(), mac()] {
        for cores in [1, 3, 4, 7, 16] {
            for memory_gb in [None, Some(1), Some(7), Some(32)] {
                for monitor in monitors {
                    let computer = Computer {
                        cores,
                        memory_gb,
                        monitor,
                        ..own.clone()
                    };
                    goes_on_from_what_was_drawn(&computer);
                }
            }
        }
    }
}

fn goes_on_from_what_was_drawn(computer: &Computer) {
    let nothing = DeviceParts::default();
    for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
        for kind in DeviceKind::ALL {
            if !kind.fits(&engine) {
                continue;
            }
            for number in 0..4 {
                let drawn = generate(&engine, kind, computer, seed(number), 0);
                // Neither as a step of its own nor as what there is so far.
                let checked = edited(&drawn, &drawn.parts().into(), computer);
                let checked = checked.map(|identity| identity.parts());
                assert_eq!(checked, Ok(drawn.parts()), "{computer:?}");
                let built = built(&engine, &drawn.parts(), &nothing, computer);
                let built = built.map(|identity| identity.parts());
                assert_eq!(built, Ok(drawn.parts()), "{computer:?}");
            }
        }
    }
}

#[test]
fn a_device_is_taken_over_whole() {
    for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT] {
        for kind in DeviceKind::ALL
            .into_iter()
            .filter(|kind| kind.fits(&engine))
        {
            for number in 0..20 {
                let source = drawn(&engine, kind, number);
                let other = drawn(&engine, DeviceKind::ALL[usize::from(number) % 4], 99);
                let copy = taken_over(&source.parts(), &other, &computer());
                assert_eq!(copy.device, source.device);
                assert_eq!((&copy.os, copy.screen), (&source.os, source.screen));
                assert_eq!((&copy.machine, copy.noise), (&source.machine, source.noise));
                assert_eq!((copy.seed, &copy.geo), (other.seed, &other.geo));
            }
        }
    }
    // A smaller computer shows what it can.
    let small = Computer {
        cores: 8,
        memory_gb: Some(8),
        ..computer()
    };
    let this = generate(&EngineId::ALIASMODE, DeviceKind::This, &small, seed(1), 0);
    let source = drawn(&EngineId::ALIASMODE, DeviceKind::This, 1);
    let source = edited(&source, &of_kind(DeviceKind::Windows), &computer()).unwrap();
    let source = edited(&source, &of_model("legion-5-pro"), &computer()).unwrap();
    let copy = taken_over(&source.parts(), &this, &small);
    assert_eq!((cores_of(&copy), memory_of(&copy)), (Some(8), Some(8)));
    assert_eq!(copy.kind(), DeviceKind::Windows);
    // And a person goes on from there.
    let nothing = DeviceParts::default();
    let further = built(&EngineId::ALIASMODE, &source.parts(), &nothing, &small).unwrap();
    assert_eq!(further.parts(), copy.parts());
}

#[test]
fn profiles_with_one_kind_of_device_differ() {
    // There are few Macs with a processor of Intel.
    for (kind, least) in [
        (DeviceKind::Windows, 30),
        (DeviceKind::Android, 30),
        (DeviceKind::Mac, 15),
    ] {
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
        assert!(looks.len() >= least, "{kind:?}: {}", looks.len());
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
    // Another phone does not call itself by the name of this one, nor does another version.
    for edit in [r#"{ "model": "SM-S918B" }"#, r#"{ "system": "16" }"#] {
        assert_eq!(change(&named, edit).unwrap().user_agent, None, "{edit}");
    }
    let foreign = own.replace("SM-S911B", "Pixel 9");
    assert!(change(&phone, &format!(r#"{{ "user_agent": "{foreign}" }}"#)).is_err());

    for (identity, edit) in [
        (&this, r#"{ "density": 20000 }"#),
        (&this, r#"{ "battery": 50 }"#),
        (&this, r#"{ "model": "SM-S911B" }"#),
        (&phone, r#"{ "system": "9" }"#),
        (&phone, r#"{ "cameras": 9 }"#),
        (&phone, r#"{ "memory": 0 }"#),
        (&phone, r#"{ "memory": 4 }"#),
        (&phone, r#"{ "density": 26250 }"#),
        (&phone, r#"{ "screen": { "width": 412, "height": 915 } }"#),
        (
            &phone,
            r#"{ "gpu": { "vendor": "ARM", "renderer": "Mali-G715" } }"#,
        ),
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
            let is_offered = offered.devices.contains(&kind);
            let other = edited(&this, &of_kind(kind), &computer);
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
