//! A running browser: the processes it consists of and what it prints.

use std::collections::VecDeque;
use std::time::Duration;

use hp_engines::refusal;
use hp_platform::PlatformError;
use hp_platform::pipe::ServerEnd;
use hp_platform::process::{self, Child, Identity, Job, Process};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::windows::Windows;

/// How often something without a signal is looked at.
pub const LOOK_EVERY: Duration = Duration::from_millis(250);
/// The helpers of a browser end a little later than the browser.
const HELPERS_LEAVE_IN: Duration = Duration::from_secs(10);
/// The system needs a moment to end a process.
const ENDS_IN: Duration = Duration::from_secs(5);
/// The last lines before a refusal, for the log.
const TAIL: usize = 20;
/// On a Mac a browser goes on without windows. How often somebody looks whether it still has one,
/// and how long the person may take to open another.
#[cfg(target_os = "macos")]
const GLANCES_EVERY: Duration = Duration::from_secs(1);
#[cfg(target_os = "macos")]
const STAYS_WITHOUT_WINDOWS: Duration = Duration::from_secs(2);
/// A page may print a line of any length.
const LINE: u64 = 4096;

pub struct Browser {
    main: Process,
    /// `None` for one that was found again after a crash of HiddenPool.
    job: Option<Job>,
    windows: Windows,
    /// Tests keep theirs away from the person at the computer.
    is_unseen: bool,
}

impl Browser {
    /// The browser and the first reason to refuse it prints.
    pub fn started(child: Child, windows: Windows) -> (Self, oneshot::Receiver<String>) {
        let (tell, told) = oneshot::channel();
        tokio::spawn(listen(child.output, tell));
        let browser = Self {
            main: child.process,
            job: Some(child.job),
            windows,
            is_unseen: false,
        };
        (browser, told)
    }

    pub fn found(main: Process, windows: Windows) -> Self {
        Self {
            main,
            job: None,
            windows,
            is_unseen: false,
        }
    }

    /// It was started without a window, so nobody has to wait for one.
    pub fn unseen(self, is_unseen: bool) -> Self {
        Self { is_unseen, ..self }
    }

    pub fn identity(&self) -> &Identity {
        self.main.identity()
    }

    /// The browser and its helpers. A program the person has opened a document with from the browser
    /// is not among them: it asks whether to save, and goes on without the browser.
    fn processes(&self) -> Vec<Process> {
        let Some(job) = &self.job else {
            return process::tree(self.identity());
        };
        let all = job.processes().into_iter().filter_map(Process::open);
        all.filter(|one| one.identity().is_part_of(self.identity()))
            .collect()
    }

    fn pids(&self) -> Vec<u32> {
        let processes = self.processes().into_iter();
        processes.map(|one| one.identity().pid).collect()
    }

    pub async fn has_window(&self) -> bool {
        self.had_window(LOOK_EVERY).await
    }

    async fn had_window(&self, within: Duration) -> bool {
        self.is_unseen || self.windows.are_of(&self.pids(), within).await
    }

    /// Waits until the person has closed the last window. Where a browser ends by itself then,
    /// there is nothing to wait for.
    pub async fn abandoned(&self) {
        #[cfg(target_os = "macos")]
        loop {
            tokio::time::sleep(GLANCES_EVERY).await;
            // One look of the system is enough for all browsers.
            if self.had_window(GLANCES_EVERY).await {
                continue;
            }
            tokio::time::sleep(STAYS_WITHOUT_WINDOWS).await;
            if !self.has_window().await {
                return;
            }
        }
        #[cfg(not(target_os = "macos"))]
        std::future::pending::<()>().await;
    }

    /// Keeps every window it opens out of sight. Does not end.
    pub async fn stay_aside(&self) {
        const GLIMPSE: Duration = Duration::from_millis(30);
        loop {
            process::put_windows_aside(&self.pids());
            tokio::time::sleep(GLIMPSE).await;
        }
    }

    pub fn ask_to_close(&self) {
        process::close_windows(&self.pids());
    }

    /// Waits for the main process.
    pub async fn exited(&self) -> Result<u32, PlatformError> {
        self.main.exited().await
    }

    /// Ends the browser and waits until nobody of it is left.
    pub async fn end(&self) {
        let end = |left: &[Process]| {
            // Children first: a parent would start them again. One that stays must not save the
            // others.
            let ended = left.iter().rev().map(Process::terminate);
            if let Err(error) = ended.fold(Ok(()), Result::and) {
                tracing::warn!(%error, "cannot end a browser");
            }
        };
        if timeout(ENDS_IN, self.until_empty(end)).await.is_err() {
            tracing::error!("a browser does not end");
        }
    }

    /// Call after the main process has ended: nobody may write to the profile afterwards.
    pub async fn everybody_left(&self) {
        if timeout(HELPERS_LEAVE_IN, self.until_empty(|_| {}))
            .await
            .is_err()
        {
            self.end().await;
        }
    }

    /// Waits for the end of all its processes, also of those that begin meanwhile. `see` those that
    /// are left.
    async fn until_empty(&self, see: impl Fn(&[Process])) {
        loop {
            let left = self.processes();
            if left.is_empty() {
                return;
            }
            see(&left);
            for one in &left {
                if one.exited().await.is_err() {
                    tokio::time::sleep(LOOK_EVERY).await;
                }
            }
        }
    }
}

/// Reads what the browser prints to its end, so that it never waits for a reader.
async fn listen(output: ServerEnd, tell: oneshot::Sender<String>) {
    let mut output = BufReader::new(output);
    let mut tell = Some(tell);
    let mut tail = VecDeque::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        // On Windows a pipe whose writers are gone ends with an error.
        match (&mut output).take(LINE).read_until(b'\n', &mut line).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if tell.is_none() {
            continue;
        }
        let text = String::from_utf8_lossy(&line);
        if let Some(reason) = refusal(&text) {
            for line in &tail {
                tracing::info!(line, "a browser before it refused");
            }
            if let Some(tell) = tell.take() {
                let _ = tell.send(reason.to_owned());
            }
            continue;
        }
        if tail.len() == TAIL {
            tail.pop_front();
        }
        tail.push_back(text.trim_end().to_owned());
    }
}
