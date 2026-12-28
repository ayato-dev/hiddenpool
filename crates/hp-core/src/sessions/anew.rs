//! Browsers that end by themselves, and those that begin anew then: "Relaunch" in their settings
//! does that. The new one has no network, because the entrance has gone with the first, and on a Mac
//! nobody would follow it. So it is ended, and the profile opens again with its pages.

use std::time::Duration;

use hp_domain::ProfileId;
use hp_domain::session::{LaunchProblem, SessionState};
use hp_engines::begins_anew;
use hp_platform::PlatformError;
use tokio::time::{sleep, timeout};

use super::browser::{Browser, LOOK_EVERY};
use super::ready::{is_taken, who_has_taken};
use super::{SessionsService, cannot_follow};

/// A Mac starts the new browser only after the old one has gone.
const COMES_IN: Duration = Duration::from_secs(10);

impl SessionsService {
    /// A browser has ended by itself, with this code.
    pub(super) async fn has_ended(
        &self,
        id: ProfileId,
        browser: &Browser,
        code: Result<u32, PlatformError>,
    ) -> Result<(), LaunchProblem> {
        let code = code.map_err(cannot_follow(id))?;
        self.everybody_left(id, browser).await;
        // It may have fallen over for that before anybody has noticed.
        browser.has_its_files()?;
        match code {
            0 => Ok(()),
            code => Err(LaunchProblem::Crashed { code }),
        }
    }

    /// Call after the main process has ended: nobody may write to the profile afterwards.
    pub(super) async fn everybody_left(&self, id: ProfileId, browser: &Browser) {
        let folder = self.inner.parts.folders.path(id);
        if !begins_anew(&folder) {
            browser.everybody_left().await;
            return;
        }
        self.set(id, SessionState::Closing { stuck: false });
        let program = &browser.identity().program;
        let comes = async {
            while !is_taken(&folder, program) {
                sleep(LOOK_EVERY).await;
            }
        };
        if timeout(COMES_IN, comes).await.is_err() {
            tracing::info!(profile = %id, "a browser has not begun anew");
        }
        if let Some(other) = who_has_taken(&folder, program) {
            let other = Browser::found(other, None, self.inner.windows.clone());
            other.end().await;
        }
        browser.end().await;
        self.open_again(id);
    }

    /// The profile goes on as it was, unless somebody has closed it or the program ends.
    fn open_again(&self, id: ProfileId) {
        let mut entries = self.entries();
        if self.make_sure_not_ending().is_ok()
            && let Some(entry) = entries.get_mut(&id)
            && !entry.wishes.close.is_cancelled()
        {
            entry.next = Some(entry.goes_on());
        }
    }
}
