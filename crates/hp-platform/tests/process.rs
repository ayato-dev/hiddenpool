//! Real programs of the system, started and ended.
#![allow(clippy::unwrap_used, reason = "helpers of integration tests")]

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use hp_platform::paths::canonical_root;
use hp_platform::process::{
    Child, Identity, Process, SpawnError, SpawnSpec, environment_without, is_run_from, spawn,
    spawn_with_input, tree,
};
use tokio::io::AsyncReadExt as _;

/// The shell of the system with a line for it.
fn shell(line: &str) -> SpawnSpec {
    let (program, first) = if cfg!(windows) {
        ("cmd.exe", "/c")
    } else {
        ("sh", "-c")
    };
    spec(program, &[first, line])
}

fn system(program: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join(program)
    } else {
        PathBuf::from("/bin").join(program)
    }
}

fn spec(program: &str, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        program: system(program),
        args: args.iter().map(OsString::from).collect(),
        env: environment_without(|_| false),
    }
}

/// A program that does nothing for so long.
const LONG: &str = if cfg!(windows) { "ping.exe" } else { "sleep" };

fn long(seconds: u32) -> SpawnSpec {
    if cfg!(windows) {
        spec(LONG, &["-n", &(seconds + 1).to_string(), "127.0.0.1"])
    } else {
        spec(LONG, &[&seconds.to_string()])
    }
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

/// Waits until the family of this process has a long program in it.
async fn family_with_long(root: &Identity) -> Vec<Process> {
    for _ in 0..500 {
        let family = tree(root);
        if family.iter().any(|one| is(one.identity(), LONG)) {
            return family;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Vec::new()
}

#[tokio::test]
async fn a_program_tells_what_it_prints_and_how_it_ended() {
    let mut child = spawn(shell("echo out& echo err 1>&2& exit 7"), false)
        .await
        .unwrap();
    let output = read_all(&mut child).await;
    assert!(output.contains("out") && output.contains("err"), "{output}");
    assert_eq!(child.process.exited().await.unwrap(), 7);
    // Asking after the end answers at once.
    assert_eq!(child.process.exited().await.unwrap(), 7);
    assert_eq!(child.process.exit_code(), Some(7));
}

#[tokio::test]
async fn a_program_sees_only_the_environment_it_is_given() {
    let mut spec = shell(if cfg!(windows) { "set" } else { "/usr/bin/env" });
    spec.env = vec![
        ("HP_B".into(), "two words".into()),
        ("hp_a".into(), "\u{442}\u{435}\u{441}\u{442}".into()),
    ];
    let mut child = spawn(spec, false).await.unwrap();
    let output = read_all(&mut child).await;
    assert!(output.contains("HP_B=two words"), "{output}");
    assert!(output.contains("hp_a="), "{output}");
    assert!(!output.contains("USERPROFILE"), "{output}");
    assert!(!output.contains("HOME="), "{output}");
}

#[tokio::test]
async fn a_program_reads_what_it_is_told_and_works_in_its_own_folder() {
    let input = hp_domain::Secret::new(b"secret\n".to_vec());
    let line = if cfg!(windows) {
        "findstr . & cd"
    } else {
        "cat; pwd"
    };
    let mut child = spawn_with_input(shell(line), false, input).await.unwrap();
    let output = read_all(&mut child).await;
    assert!(output.contains("secret"), "{output}");
    let folder = system("x").parent().unwrap().to_path_buf();
    let folder = folder.to_string_lossy().to_lowercase();
    assert!(output.to_lowercase().contains(&folder), "{output}");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_program_is_spoken_to_through_its_files_3_and_4() {
    use hp_platform::process::spawn_with_channel;
    use tokio::io::AsyncWriteExt as _;

    let (child, mut channel) = spawn_with_channel(shell("read -r line <&3; echo \"<$line>\" >&4"))
        .await
        .unwrap();
    channel.to.write_all(b"hello\n").await.unwrap();
    let mut answer = String::new();
    channel.from.read_to_string(&mut answer).await.unwrap();
    assert_eq!(answer, "<hello>\n");
    assert_eq!(child.process.exited().await.unwrap(), 0);
}

#[tokio::test]
async fn a_long_lived_program_does_not_hold_the_pipe_of_another() {
    let started = Instant::now();
    let (long, short) = tokio::join!(spawn(long(30), false), spawn(shell("echo done"), false));
    let (long, mut short) = (long.unwrap(), short.unwrap());
    let output = read_all(&mut short).await;
    assert!(output.contains("done"), "{output}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(long.process.exit_code(), None);
}

#[tokio::test]
async fn ending_the_job_ends_what_the_program_has_started() {
    let line = if cfg!(windows) {
        "ping -n 60 127.0.0.1"
    } else {
        "sleep 60 & sleep 60; true"
    };
    for outlives in [true, false] {
        let child = spawn(shell(line), outlives).await.unwrap();
        let root = child.process.identity().clone();
        let family = family_with_long(&root).await;
        let identities: Vec<Identity> = family.iter().map(|one| one.identity().clone()).collect();
        assert!(identities.len() >= 2, "{identities:?}");
        let in_job = child.job.processes();
        for one in &identities {
            assert!(in_job.contains(&one.pid), "{one:?} is outside the job");
        }
        drop(family);
        child.job.terminate().unwrap();
        for one in &identities {
            gone(one).await;
        }
        assert_eq!(tree(&root).len(), 0);
        assert_eq!(child.job.processes(), Vec::<u32>::new());
        // There is nobody left, and that is fine.
        child.job.terminate().unwrap();
        assert_ne!(child.process.exited().await.unwrap(), 0);
    }
}

#[tokio::test]
async fn those_a_program_has_left_behind_are_still_its_family() {
    let line = if cfg!(windows) {
        "start /b cmd /c ping -n 60 127.0.0.1"
    } else {
        "sleep 60 &"
    };
    let child = spawn(shell(line), true).await.unwrap();
    let root = child.process.identity().clone();
    child.process.exited().await.unwrap();
    let family = family_with_long(&root).await;
    assert!(!family.is_empty());
    for one in &family {
        assert_ne!(one.identity().pid, root.pid);
        one.terminate().unwrap();
        gone(one.identity()).await;
        // It has ended already, and that is fine.
        one.terminate().unwrap();
    }
    assert_eq!(tree(&root).len(), 0);
}

#[tokio::test]
async fn a_program_outlives_us_only_when_it_should() {
    for outlives in [false, true] {
        let child = spawn(long(30), outlives).await.unwrap();
        let identity = child.process.identity().clone();
        assert!(is(&identity, LONG), "{identity:?}");
        drop(child);
        if outlives {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let process = identity.find().unwrap();
            process.terminate().unwrap();
            assert_ne!(process.exited().await.unwrap(), 0);
        }
        gone(&identity).await;
    }
}

/// The part of the test below that is killed: it starts a program and tells who it is.
#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "started by the test below"]
async fn starts_a_program_and_waits() {
    let child = spawn(long(30), false).await.unwrap();
    let place = std::env::var_os("HP_TEST_PLACE").unwrap();
    let identity = serde_json::to_string(child.process.identity()).unwrap();
    std::fs::write(place, identity).unwrap();
    child.process.exited().await.unwrap();
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_program_ends_with_us_even_when_we_are_killed() {
    let folder = tempfile::tempdir().unwrap();
    let place = folder.path().join("identity");
    let mut spec = SpawnSpec {
        program: std::env::current_exe().unwrap(),
        args: ["--ignored", "--exact", "starts_a_program_and_waits"]
            .map(OsString::from)
            .to_vec(),
        env: environment_without(|_| false),
    };
    spec.env
        .push(("HP_TEST_PLACE".into(), place.clone().into()));
    let us = spawn(spec, true).await.unwrap();
    let mut identity = None;
    for _ in 0..500 {
        let told = std::fs::read(&place).unwrap_or_default();
        identity = serde_json::from_slice::<Identity>(&told).ok();
        if identity.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let identity = identity.unwrap();
    assert!(identity.find().is_some());
    // Only this one process, as when it crashes.
    us.process.terminate().unwrap();
    gone(&identity).await;
}

#[tokio::test]
async fn a_folder_a_program_runs_from_is_told_apart() {
    let folder = tempfile::tempdir().unwrap();
    // Windows may have a short name for it.
    let place = canonical_root(folder.path(), false).unwrap();
    let program = place.join(LONG);
    std::fs::copy(system(LONG), &program).unwrap();
    assert!(!is_run_from(folder.path()));
    let copy = SpawnSpec {
        program,
        ..long(30)
    };
    let child = spawn(copy, false).await.unwrap();
    assert!(is_run_from(folder.path()));
    child.job.terminate().unwrap();
    child.process.exited().await.unwrap();
    assert!(!is_run_from(folder.path()));
}

#[tokio::test]
async fn another_process_with_the_same_id_is_not_mistaken() {
    let child = spawn(long(30), false).await.unwrap();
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
        program: std::env::temp_dir().join("definitely").join("missing"),
        ..SpawnSpec::default()
    };
    let refused = spawn(missing, false).await;
    assert!(matches!(refused, Err(SpawnError::NotFound)), "{refused:?}");
}
