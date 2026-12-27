//! Enforces the crate dependency matrix (01 §2.2) and where external crates may appear (§2.3).

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions may panic"
)]

#[test]
fn workspace_edges_match_allowed_matrix() {
    let metadata = cargo_metadata();
    let violations = check_edges(&metadata, &ALLOWED_EDGES);
    assert!(violations.is_empty(), "forbidden edges: {violations:?}");
}

/// The network runs in a process of its own, so the core must not have it inside.
#[test]
fn the_core_takes_the_network_only_for_tests() {
    let metadata = cargo_metadata();
    let packages = metadata["packages"].as_array().expect("packages");
    let core = packages.iter().find(|package| package["name"] == "hp-core");
    let dependencies = core.expect("hp-core")["dependencies"].as_array();
    let network = dependencies.expect("dependencies").iter();
    for dependency in network.filter(|dependency| dependency["name"] == "hp-net") {
        assert!(dependency["kind"] == "dev" || dependency["optional"] == true);
    }
}

#[test]
fn external_crates_only_where_allowed() {
    let mut metadata = cargo_metadata();
    // Tests come in as a client of the protocol; the server is only in its own crate.
    for package in metadata["packages"].as_array_mut().into_iter().flatten() {
        if let Some(dependencies) = package["dependencies"].as_array_mut() {
            dependencies.retain(|dep| dep["name"] != "rmcp" || dep["kind"] != "dev");
        }
    }
    let violations = check_external(&metadata, &EXTERNAL_RULES);
    assert!(violations.is_empty(), "misplaced crates: {violations:?}");
}

#[test]
fn build_only_crates_are_only_build_dependencies_of_their_owner() {
    let metadata = cargo_metadata();
    let violations = check_build_only(&metadata, &BUILD_ONLY);
    assert!(violations.is_empty(), "misplaced crates: {violations:?}");
}

#[test]
fn build_only_rule_rejects_a_normal_dependency_and_a_wrong_owner() {
    let fake = json!({ "packages": [
        { "name": "hp-app", "dependencies": [{ "name": "winfsp_wrs_build", "kind": null }] },
        { "name": "hp-core", "dependencies": [{ "name": "winfsp_wrs_build", "kind": "build" }] },
        { "name": "hp-ipc", "dependencies": [{ "name": "winfsp_wrs_build", "kind": "dev" }] },
    ] });
    assert_eq!(
        check_build_only(&fake, &BUILD_ONLY),
        vec![
            ("hp-app".to_owned(), "winfsp_wrs_build".to_owned()),
            ("hp-core".to_owned(), "winfsp_wrs_build".to_owned()),
            ("hp-ipc".to_owned(), "winfsp_wrs_build".to_owned()),
        ]
    );
    let good = json!({ "packages": [
        { "name": "hp-app", "dependencies": [{ "name": "winfsp_wrs_build", "kind": "build" }] },
    ] });
    let violations = check_build_only(&good, &BUILD_ONLY);
    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn matrix_rejects_a_forbidden_edge() {
    let fake = fake_metadata(&[("hp-domain", "hp-core")]);
    assert_eq!(
        check_edges(&fake, &ALLOWED_EDGES),
        vec![("hp-domain".into(), "hp-core".into())]
    );
}

#[test]
fn external_rules_reject_a_misplaced_crate() {
    let fake = fake_metadata(&[("hp-core", "rusqlite"), ("hp-store", "rusqlite")]);
    assert_eq!(
        check_external(&fake, &EXTERNAL_RULES),
        vec![("hp-core".into(), "rusqlite".into())]
    );
}

use std::collections::BTreeSet;

use serde_json::{Value, json};

type Rules<'a> = [(&'a str, &'a [&'a str])];

/// Every allowed edge between our crates (01 §2.2): crate -> crates it may depend on.
/// Members that do not exist yet simply never appear in the metadata.
const ALLOWED_EDGES: [(&str, &[&str]); 15] = [
    ("hp-domain", &[]),
    ("hp-platform", &["hp-domain"]),
    // The names a system takes, and how a file is surely written.
    ("hp-crypto", &["hp-platform"]),
    ("hp-ipc", &["hp-domain", "hp-platform"]),
    ("hp-store", &["hp-domain", "hp-platform", "hp-crypto"]),
    ("hp-fingerprint", &["hp-domain"]),
    (
        "hp-engines",
        &["hp-domain", "hp-fingerprint", "hp-platform"],
    ),
    ("hp-net", &["hp-domain", "hp-ipc", "hp-platform"]),
    (
        "hp-memfs",
        &["hp-domain", "hp-crypto", "hp-ipc", "hp-platform"],
    ),
    ("hp-extensions", &["hp-domain", "hp-platform"]),
    ("hp-automation", &["hp-domain", "hp-platform"]),
    ("hp-mcp", &["hp-domain", "hp-ipc", "hp-platform"]),
    (
        "hp-core",
        &[
            "hp-domain",
            "hp-platform",
            "hp-crypto",
            "hp-ipc",
            "hp-store",
            "hp-fingerprint",
            "hp-engines",
            // Only for the made-up browser of the tests: see the next test.
            "hp-net",
            "hp-extensions",
            "hp-automation",
            "hp-mcp",
        ],
    ),
    ("hp-ui", &["hp-domain"]),
    (
        "hp-app",
        &[
            "hp-domain",
            "hp-platform",
            "hp-crypto",
            "hp-ipc",
            "hp-store",
            "hp-fingerprint",
            "hp-engines",
            "hp-net",
            "hp-memfs",
            "hp-extensions",
            "hp-automation",
            "hp-mcp",
            "hp-core",
            "hp-ui",
        ],
    ),
];

/// External crate -> workspace members that may depend on it directly (01 §2.3).
const EXTERNAL_RULES: [(&str, &[&str]); 26] = [
    ("windows", &["hp-platform"]),
    ("windows-sys", &["hp-platform"]),
    ("gpui", &["hp-ui", "hp-app"]),
    ("gpui_platform", &["hp-ui", "hp-app"]),
    ("gpui-kit", &["hp-ui", "hp-app"]),
    ("gpui-component", &["hp-ui", "hp-app"]),
    ("gpui-base", &["hp-ui", "hp-app"]),
    ("gpui-kit-assets", &["hp-ui", "hp-app"]),
    ("tray-icon", &["hp-app"]),
    ("rfd", &["hp-app"]),
    ("rust-i18n", &["hp-app"]),
    ("anyhow", &["hp-app"]),
    ("clap", &["hp-app"]),
    ("rusqlite", &["hp-store", "hp-engines"]),
    ("rmcp", &["hp-mcp"]),
    ("sysinfo", &["hp-platform"]),
    ("argon2", &["hp-crypto"]),
    ("aes-gcm", &["hp-crypto"]),
    ("aead-stream", &["hp-crypto"]),
    ("hkdf", &["hp-crypto"]),
    ("secrecy", &["hp-crypto"]),
    ("tar", &["hp-crypto", "hp-engines"]),
    ("unicode-normalization", &["hp-crypto"]),
    ("zxcvbn", &["hp-crypto"]),
    ("winfsp_wrs", &["hp-memfs"]),
    ("winfsp_wrs_sys", &["hp-memfs"]),
];

/// Crates that may appear only as `[build-dependencies]` of one member (01 §2.3):
/// crate -> that member.
const BUILD_ONLY: [(&str, &str); 1] = [("winfsp_wrs_build", "hp-app")];

fn check_build_only(metadata: &Value, rules: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut violations = Vec::new();
    let packages = metadata["packages"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    for package in packages {
        let Some(member) = package["name"].as_str() else {
            continue;
        };
        let deps = package["dependencies"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        for dep in deps {
            let Some(name) = dep["name"].as_str() else {
                continue;
            };
            let allowed = rules
                .iter()
                .find(|(krate, _)| *krate == name)
                .map(|(_, owner)| *owner);
            if let Some(owner) = allowed
                && (owner != member || dep["kind"].as_str() != Some("build"))
            {
                violations.push((member.to_owned(), name.to_owned()));
            }
        }
    }
    violations.sort();
    violations.dedup();
    violations
}

#[allow(
    clippy::disallowed_methods,
    reason = "dependency graph test runs cargo metadata"
)]
fn cargo_metadata() -> Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml");
    let out = std::process::Command::new(cargo)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
            manifest,
        ])
        .output()
        .expect("cargo metadata must start");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("cargo metadata prints JSON")
}

fn fake_metadata(edges: &[(&str, &str)]) -> Value {
    let owners: BTreeSet<&str> = edges.iter().map(|(from, _)| *from).collect();
    let packages: Vec<Value> = owners
        .into_iter()
        .map(|owner| {
            let deps: Vec<Value> = edges
                .iter()
                .filter(|(from, _)| *from == owner)
                .map(|(_, to)| json!({ "name": to, "kind": null }))
                .collect();
            json!({ "name": owner, "dependencies": deps })
        })
        .collect();
    json!({ "packages": packages })
}

/// Direct dependencies of every workspace member as `(member, dependency)` pairs.
fn direct_dependencies(metadata: &Value) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let packages = metadata["packages"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    for package in packages {
        let Some(name) = package["name"].as_str() else {
            continue;
        };
        let deps = package["dependencies"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        for dep in deps {
            if let Some(dep_name) = dep["name"].as_str() {
                pairs.push((name.to_owned(), dep_name.to_owned()));
            }
        }
    }
    pairs
}

fn check_edges(metadata: &Value, allowed: &Rules<'_>) -> Vec<(String, String)> {
    let mut violations: Vec<(String, String)> = direct_dependencies(metadata)
        .into_iter()
        .filter(|(_, dep)| dep.starts_with("hp-"))
        .filter(|(member, dep)| {
            let permitted = allowed.iter().find(|(name, _)| name == member);
            !permitted.is_some_and(|(_, list)| list.contains(&dep.as_str()))
        })
        .collect();
    violations.sort();
    violations.dedup();
    violations
}

fn check_external(metadata: &Value, rules: &Rules<'_>) -> Vec<(String, String)> {
    let mut violations: Vec<(String, String)> = direct_dependencies(metadata)
        .into_iter()
        .filter(|(member, dep)| {
            rules
                .iter()
                .find(|(name, _)| name == dep)
                .is_some_and(|(_, members)| !members.contains(&member.as_str()))
        })
        .collect();
    violations.sort();
    violations.dedup();
    violations
}
