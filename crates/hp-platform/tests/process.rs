//! Real programs of Windows, started and ended.
#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "helpers of integration tests")]

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use hp_platform::process::{
    Child, Identity, Process, SpawnError, SpawnSpec, environment_without, spawn, tree,
};
use tokio::io::AsyncReadExt as _;

fn system(program: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join(program)
}

fn spec(program: &str, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        program: system(program),
        args: args.iter().map(OsString::from).collect(),
        env: environment_without(|_| false),
    }
}

/// Runs for `seconds` and prints something each second.
fn ping(seconds: u32) -> SpawnSpec {
    spec("ping.exe", &["-n", &(seconds + 1).to_string(), "127.0.0.1"])
}

/// Windows writes its own folder now in one case and now in another.
fn is(identity: &Identity, program: &str) -> bool {
    let name = identity.program.file_name().unwrap();
    name.eq_ignore_ascii_case(program)
}

async fn read_all(child: &mut Child) -> String {
    let mut text = Vec::new();
    // A pipe whose writers are gone ends with an error on Windows.
    let _ = child.output.read_to_end(&mut text).await;
    String::from_utf8_lossy(&text).into_owned()
}

async fn gone(identity: &Identity) {
    for _ in 0..500 {
        if identity.find().is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(identity.find().map(|_| "it still runs"), None);
}

#[tokio::test]
async fn a_program_tells_what_it_prints_and_how_it_ended() {
    let mut child = spawn(
        spec("cmd.exe", &["/c", "echo out& echo err 1>&2& exit 7"]),
        false,
    )
    .await
    .unwrap();
    let output = read_all(&mut child).await;
    assert!(output.contains("out") && output.contains("err"), "{output}");
    assert_eq!(child.process.exited().await.unwrap(), 7);
    // Asking after the end answers at once.
    assert_eq!(child.process.exited().await.unwrap(), 7);
    assert!(is(child.process.identity(), "cmd.exe"));
}

#[tokio::test]
async fn a_program_sees_only_the_environment_it_is_given() {
    let mut spec = spec("cmd.exe", &["/c", "set"]);
    spec.env = vec![
        ("HP_B".into(), "two words".into()),
        ("hp_a".into(), "\u{442}\u{435}\u{441}\u{442}".into()),
    ];
    let mut child = spawn(spec, false).await.unwrap();
    let output = read_all(&mut child).await;
    assert!(output.contains("HP_B=two words"), "{output}");
    assert!(output.contains("hp_a="), "{output}");
    assert!(!output.contains("USERPROFILE"), "{output}");
}

#[tokio::test]
async fn a_long_lived_program_does_not_hold_the_pipe_of_another() {
    let started = Instant::now();
    let (long, short) = tokio::join!(
        spawn(ping(30), false),
        spawn(spec("cmd.exe", &["/c", "echo done"]), false)
    );
    let (long, mut short) = (long.unwrap(), short.unwrap());
    let output = read_all(&mut short).await;
    assert!(output.contains("done"), "{output}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(long.process.exit_code(), None);
}

#[tokio::test]
async fn ending_the_job_ends_what_the_program_has_started() {
    let child = spawn(spec("cmd.exe", &["/c", "ping -n 60 127.0.0.1"]), true)
        .await
        .unwrap();
    let root = child.process.identity().clone();
    let mut family = Vec::new();
    for _ in 0..500 {
        family = tree(&root);
        if family
            .iter()
            .any(|process| is(process.identity(), "ping.exe"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let identities: Vec<Identity> = family.iter().map(|one| one.identity().clone()).collect();
    assert!(identities.len() >= 2, "{identities:?}");
    let mut in_job = child.job.processes();
    in_job.sort_unstable();
    for one in &identities {
        assert!(in_job.contains(&one.pid), "{one:?} is outside the job");
    }
    drop(family);
    child.job.terminate().unwrap();
    for one in &identities {
        gone(one).await;
    }
    assert_eq!(tree(&root).len(), 0);
}

#[tokio::test]
async fn a_program_outlives_us_only_when_it_should() {
    for outlives in [false, true] {
        let child = spawn(ping(30), outlives).await.unwrap();
        let identity = child.process.identity().clone();
        drop(child);
        if outlives {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let process = identity.find().unwrap();
            process.terminate().unwrap();
            assert_eq!(process.exited().await.unwrap(), 1);
        }
        gone(&identity).await;
    }
}

#[tokio::test]
async fn another_process_with_the_same_id_is_not_mistaken() {
    let child = spawn(ping(30), false).await.unwrap();
    let identity = child.process.identity().clone();
    assert!(identity.find().is_some());
    let later = Identity {
        created: identity.created + 1,
        ..identity.clone()
    };
    assert!(later.find().is_none());
    assert!(Process::open(0).is_none());
}

#[tokio::test]
async fn a_missing_program_is_told_apart() {
    let missing = SpawnSpec {
        program: PathBuf::from(r"C:\definitely\missing\browser.exe"),
        ..SpawnSpec::default()
    };
    let refused = spawn(missing, false).await;
    assert!(matches!(refused, Err(SpawnError::NotFound)), "{refused:?}");
}
