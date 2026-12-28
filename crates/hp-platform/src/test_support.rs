//! Running the built binary from integration tests of other crates. The only place besides
//! the dependency-graph test that may start a child process directly (01 §2.3).
#![allow(
    clippy::disallowed_methods,
    reason = "test helper: the production spawn path arrives with profiles"
)]

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub use crate::sys::system::access::open_to_everybody;
pub use crate::sys::system::fake_window::show_until_closed;
#[cfg(target_os = "macos")]
pub use crate::sys::system::fake_window::{names_of, show_until_asked_twice};
pub use crate::sys::system::process::own_channel;
#[cfg(windows)]
pub use crate::sys::windows::fake_window::{Worn, worn_by};

const POLL: Duration = Duration::from_millis(20);

/// Where new folders are not closed to the other accounts of this computer by one above them, once
/// they are open themselves.
#[must_use]
pub fn shared_place() -> PathBuf {
    if cfg!(windows) {
        std::env::temp_dir()
    } else {
        "/tmp".into()
    }
}

#[derive(Debug, Clone)]
pub struct RunOutput {
    /// `-1` when the process was killed (timeout) and has no exit code; its output is then empty.
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

fn command(exe: &Path, args: &[&str], env: &[(&str, &str)]) -> Command {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    for (key, value) in env {
        cmd.env(key, value);
    }
    cmd
}

fn drain<R: Read + Send + 'static>(stream: Option<R>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stream) = stream {
            let _ = stream.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Runs `exe` to completion; a process still running after `timeout` is killed.
pub fn run(
    exe: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
) -> io::Result<RunOutput> {
    let mut child = command(exe, args, env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(POLL);
    };
    let Some(status) = status else {
        // A grandchild may keep the pipes open, so the readers are left to finish on their own.
        return Ok(RunOutput {
            code: -1,
            stdout: String::new(),
            stderr: String::new(),
        });
    };
    Ok(RunOutput {
        code: status.code().unwrap_or(-1),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// Makes a folder at `link` that leads to `folder`. Every person may do that, unlike with links of
/// the other kind.
#[cfg(windows)]
pub fn lead(link: &Path, folder: &Path) -> io::Result<()> {
    let mut shell = Command::new("cmd.exe");
    let made = shell.args(["/C", "mklink", "/J"]).arg(link).arg(folder);
    let made = made.stdout(Stdio::null()).status()?;
    made.success()
        .then_some(())
        .ok_or(io::ErrorKind::Other.into())
}

/// A background process that is killed when dropped.
#[derive(Debug)]
pub struct Spawned {
    child: Child,
}

/// Starts `exe` with its output discarded.
pub fn spawn(exe: &Path, args: &[&str], env: &[(&str, &str)]) -> io::Result<Spawned> {
    let child = command(exe, args, env)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(Spawned { child })
}

impl Spawned {
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// `None` while the process is still running after `timeout`.
    pub fn wait_exit(&mut self, timeout: Duration) -> io::Result<Option<ExitStatus>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(Some(status));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            thread::sleep(POLL);
        }
    }

    /// Tells the program what Windows tells it when it shuts down.
    #[cfg(windows)]
    pub fn end_session(&self) {
        crate::sys::windows::fake_window::end_session(self.child.id());
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Spawned {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHELL: (&str, &str) = if cfg!(windows) {
        ("cmd.exe", "/C")
    } else {
        ("/bin/sh", "-c")
    };
    /// Runs for half a minute. Started without a shell: killing a shell would leave it behind.
    const LONG: (&str, &[&str]) = if cfg!(windows) {
        ("ping.exe", &["-n", "30", "127.0.0.1"])
    } else {
        ("/bin/sleep", &["30"])
    };

    #[test]
    fn run_returns_exit_code_and_output() {
        let out = run(
            Path::new(SHELL.0),
            &[SHELL.1, "echo hello & exit 3"],
            &[],
            Duration::from_secs(10),
        )
        .unwrap();
        assert_eq!(out.code, 3);
        assert!(out.stdout.contains("hello"));
    }

    #[test]
    fn run_kills_a_process_that_outlives_the_timeout() {
        let out = run(Path::new(LONG.0), LONG.1, &[], Duration::from_millis(300)).unwrap();
        assert_eq!(out.code, -1);
    }

    #[test]
    fn spawned_process_is_killed_on_drop() {
        let mut p = spawn(Path::new(LONG.0), LONG.1, &[]).unwrap();
        assert!(p.is_running());
        assert!(p.wait_exit(Duration::from_millis(100)).unwrap().is_none());
    }
}

/// A keychain that forgets everything with the test.
#[derive(Debug, Default)]
pub struct MemoryKeychain {
    entries: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
    /// The person has locked it, or says no when they are asked.
    pub is_locked: std::sync::atomic::AtomicBool,
}

impl MemoryKeychain {
    fn entries(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, Vec<u8>>> {
        crate::sync::lock(&self.entries)
    }

    /// As after a new installation of the system.
    pub fn forget(&self) {
        self.entries().clear();
    }
}

impl crate::keychain::Keychain for MemoryKeychain {
    fn read(&self, name: &str) -> Result<Option<hp_domain::Secret<Vec<u8>>>, crate::PlatformError> {
        if self.is_locked.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(crate::PlatformError::Os {
                call: "keychain",
                message: "it is locked".to_owned(),
            });
        }
        Ok(self
            .entries()
            .get(name)
            .cloned()
            .map(hp_domain::Secret::new))
    }

    fn write(
        &self,
        name: &str,
        secret: &hp_domain::Secret<Vec<u8>>,
    ) -> Result<(), crate::PlatformError> {
        self.entries()
            .insert(name.to_owned(), secret.expose().clone());
        Ok(())
    }

    fn names(&self, beginning: &str) -> Result<Vec<String>, crate::PlatformError> {
        let mut names: Vec<_> = self.entries().keys().cloned().collect();
        names.retain(|name| name.starts_with(beginning));
        Ok(names)
    }

    fn remove(&self, name: &str) -> Result<(), crate::PlatformError> {
        self.entries().remove(name);
        Ok(())
    }
}
