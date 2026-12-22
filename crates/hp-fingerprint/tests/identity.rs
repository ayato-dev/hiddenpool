//! What a seed and a computer make of a profile.

use std::collections::{BTreeMap, BTreeSet};

use hp_domain::identity::{
    Computer, Identity, IdentitySeed, Machine, Monitor, Os, OsFamily, ScreenSize,
};
use hp_domain::profile::EngineId;
use hp_fingerprint::{Draw, generate, languages, stock_fonts};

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
        generate(&camoucat, &computer(), seed(7), 5),
        generate(&camoucat, &computer(), seed(7), 5)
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
            let identity = generate(&EngineId::CAMOUCAT, &computer, seed(number), 0);
            let cores = cores_of(&identity).unwrap();
            assert!(cores <= real && cores > 0, "{cores} of {real}");
        }
    }
    // Different profiles look different.
    let different: BTreeSet<_> = (0..40)
        .map(|number| cores_of(&generate(&EngineId::CAMOUCAT, &computer(), seed(number), 0)))
        .collect();
    assert!(different.len() >= 4, "{different:?}");
}

#[test]
fn an_identity_tells_the_truth_about_the_system_and_the_screen() {
    let identity = generate(&EngineId::ALIASMODE, &computer(), seed(1), 5);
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
    let identity = generate(&EngineId::CAMOUCAT, &silent, seed(1), 0);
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
