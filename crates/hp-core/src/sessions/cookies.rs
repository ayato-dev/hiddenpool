//! Cookies of a profile (06 §8). A browser with a channel is asked for them; a closed profile
//! opens aside for a moment.

use std::collections::BTreeSet;

use hp_automation::{DriveError, Driver};
use hp_domain::ProfileId;
use hp_domain::command::Caller;
use hp_domain::command::cookies::{
    CookieAbout, CookieClear, CookieClearOutput, CookieExport, CookieExportOutput, CookieImport,
    CookieImportOutput, CookieList,
};
use hp_domain::cookie::{Cookie, ReadCookies, parse_cookies, write_cookies};
use hp_domain::profile::ProfileKind;
use hp_domain::session::{LaunchProblem, SessionState};
use tokio::sync::oneshot;

use super::{Entry, Purpose, SessionsService, Wishes};
use crate::error::CoreError;
use crate::pages::PagesError;

const DAY: i64 = 24 * 60 * 60;
/// Without this a cookie that ends with the browser would end with the one we open aside.
const LASTS_FOR: i64 = 30 * DAY;
/// Browsers keep a cookie for 400 days, and Firefox drops one that wants more.
const LONGEST: i64 = 399 * DAY;
const LARGEST_FILE: u64 = 16 << 20;

/// What to do with the cookies of a browser.
#[derive(Debug, Clone)]
pub(crate) enum CookieWork {
    Read,
    Put {
        cookies: Vec<Cookie>,
        replace: bool,
    },
    /// Of these sites; of all when there are none.
    Clear(Vec<String>),
}

/// What has come of it.
#[derive(Debug, Default)]
pub(crate) struct CookiesDone {
    /// All that were there.
    pub cookies: Vec<Cookie>,
    pub refused: usize,
    pub removed: usize,
}

impl CookieWork {
    pub fn is_read(&self) -> bool {
        matches!(self, Self::Read)
    }

    pub async fn run(&self, driver: &Driver) -> Result<CookiesDone, DriveError> {
        Ok(match self {
            Self::Read => CookiesDone {
                cookies: driver.cookies().await?,
                ..CookiesDone::default()
            },
            Self::Put { cookies, replace } => {
                let sites: BTreeSet<String> = cookies
                    .iter()
                    .filter(|_| *replace)
                    .map(|cookie| cookie.site().to_owned())
                    .collect();
                let mut removed = 0;
                if !sites.is_empty() {
                    let sites: Vec<String> = sites.into_iter().collect();
                    removed = clear(driver, &sites).await?;
                }
                driver.put_cookies(cookies).await?;
                // A browser may drop some of them without a word.
                let there = driver.cookies().await?;
                let is_missing = |cookie: &&Cookie| {
                    let same = |other: &Cookie| {
                        (&other.name, &other.path, other.site())
                            == (&cookie.name, &cookie.path, cookie.site())
                    };
                    !there.iter().any(same)
                };
                CookiesDone {
                    refused: cookies.iter().filter(is_missing).count(),
                    removed,
                    ..CookiesDone::default()
                }
            }
            Self::Clear(sites) => CookiesDone {
                removed: clear(driver, sites).await?,
                ..CookiesDone::default()
            },
        })
    }
}

/// Neither browser removes only some of them: the others are put back.
async fn clear(driver: &Driver, sites: &[String]) -> Result<usize, DriveError> {
    let all = driver.cookies().await?;
    let (removed, kept): (Vec<_>, Vec<_>) = all.into_iter().partition(|cookie| cookie.is_of(sites));
    if !removed.is_empty() {
        driver.clear_cookies().await?;
        driver.put_cookies(&kept).await?;
    }
    Ok(removed.len())
}

fn invalid(reason: &'static str) -> CoreError {
    CoreError::Invalid {
        field: "cookies",
        reason,
    }
}

impl SessionsService {
    async fn with_cookies(
        &self,
        id: ProfileId,
        caller: &Caller,
        mut work: CookieWork,
    ) -> Result<CookiesDone, CoreError> {
        let now = self.inner.parts.clock.now_ms() / 1000;
        if let CookieWork::Put { cookies, .. } = &mut work {
            for expires in cookies
                .iter_mut()
                .filter_map(|cookie| cookie.expires.as_mut())
            {
                *expires = (*expires).min(now + LONGEST);
            }
        }
        match self.pages(id, caller) {
            Ok(task) => return Ok(task.cookies(work).await?),
            Err(PagesError::NotOpen) => {}
            Err(problem) => return Err(problem.into()),
        }
        let card = self.inner.parts.store.profiles().get(id).await?;
        if card.deleted_at.is_some() {
            return Err(hp_store::StoreError::ProfileInTrash(id).into());
        }
        if card.is_locked() {
            return Err(hp_store::StoreError::Locked(id).into());
        }
        if card.kind == ProfileKind::Disposable {
            return Err(invalid("cookies_disposable"));
        }
        if let CookieWork::Put { cookies, .. } = &mut work {
            for cookie in cookies {
                cookie.expires.get_or_insert(now + LASTS_FOR);
            }
        }
        self.open_aside(id, work).await
    }

    /// Opens the browser of a closed profile with its own data. Nobody sees its window, and it
    /// visits no site.
    async fn open_aside(&self, id: ProfileId, work: CookieWork) -> Result<CookiesDone, CoreError> {
        let wishes = Wishes {
            purpose: Purpose::Cookies,
            ..Wishes::default()
        };
        {
            let mut entries = self.entries();
            if entries
                .get(&id)
                .is_some_and(|entry| entry.state.is_active())
            {
                return Err(CoreError::ProfileRunning);
            }
            entries.insert(id, Entry::new(SessionState::Starting, wishes.clone()));
        }
        self.tell();
        let (told, hears) = oneshot::channel();
        self.see_to_the_end(id, move |this| async move {
            let done = this.work_aside(id, &wishes, work).await;
            let ended = done.as_ref().map(|_| ()).map_err(Clone::clone);
            // Whoever has asked may not wait any more.
            let _ = told.send(done);
            // A person who has changed their mind has not met a problem.
            if wishes.close.is_cancelled() {
                return Ok(());
            }
            ended
        });
        let done = hears.await.unwrap_or(Err(LaunchProblem::Internal));
        // Whoever goes on at once must not find the profile busy.
        self.wait_while(&[id], SessionState::is_active).await;
        done.map_err(|problem| {
            tracing::warn!(profile = %id, ?problem, "nobody gets to the cookies");
            invalid("cookies_not_opened")
        })
    }

    async fn work_aside(
        &self,
        id: ProfileId,
        wishes: &Wishes,
        work: CookieWork,
    ) -> Result<CookiesDone, LaunchProblem> {
        let parts = &self.inner.parts;
        let unsealing = |done, whole| SessionState::Unsealing { done, whole };
        let close = wishes.close.clone();
        let hears = self.hears(id, unsealing, move || !close.is_cancelled());
        let ready = parts.make_ready(id, wishes, hears).await?;
        self.set(id, SessionState::Starting);
        parts.seals.touched(id);
        let work = async move |driver: Driver| {
            let done = work.run(&driver).await;
            // It writes everything down before it ends, and may be gone before it answers.
            let _ = driver.close().await;
            done
        };
        self.unseen(ready, parts.folders.path(id), &wishes.close, work)
            .await
    }

    pub async fn cookie_list(
        &self,
        request: CookieList,
        caller: &Caller,
    ) -> Result<Vec<CookieAbout>, CoreError> {
        let done = self.with_cookies(request.profile_id, caller, CookieWork::Read);
        let mut cookies = done.await?.cookies;
        cookies.retain(|cookie| cookie.is_of(&request.sites));
        let about = |cookie: Cookie| CookieAbout {
            name: cookie.name,
            domain: cookie.domain,
            path: cookie.path,
            expires: cookie.expires,
            http_only: cookie.http_only,
            secure: cookie.secure,
            same_site: cookie.same_site,
        };
        Ok(cookies.into_iter().map(about).collect())
    }

    pub async fn cookie_import(
        &self,
        request: CookieImport,
        caller: &Caller,
    ) -> Result<CookieImportOutput, CoreError> {
        let text = match (request.text, request.path) {
            (Some(text), _) => text,
            (None, Some(path)) => {
                let is_small = tokio::fs::metadata(&path).await;
                let is_small = is_small.is_ok_and(|file| file.len() <= LARGEST_FILE);
                let read = tokio::fs::read(&path).await.ok().filter(|_| is_small);
                let read = read.ok_or_else(|| invalid("cookies_unreadable"))?;
                String::from_utf8_lossy(&read).into_owned()
            }
            (None, None) => String::new(),
        };
        let ReadCookies { cookies, skipped } = parse_cookies(&text);
        if cookies.is_empty() {
            return Err(invalid("cookies_none"));
        }
        let count = cookies.len();
        let put = CookieWork::Put {
            cookies,
            replace: request.replace,
        };
        let done = self.with_cookies(request.profile_id, caller, put).await?;
        Ok(CookieImportOutput {
            count: count - done.refused,
            skipped: skipped + done.refused,
        })
    }

    pub async fn cookie_export(
        &self,
        request: CookieExport,
        caller: &Caller,
    ) -> Result<CookieExportOutput, CoreError> {
        let done = self.with_cookies(request.profile_id, caller, CookieWork::Read);
        let mut cookies = done.await?.cookies;
        cookies.retain(|cookie| cookie.is_of(&request.sites));
        let count = cookies.len();
        let text = write_cookies(&cookies, request.format);
        let Some(path) = request.path else {
            return Ok(CookieExportOutput {
                count,
                text: Some(text),
            });
        };
        if count == 0 {
            // An empty file would only look like a success.
            return Err(invalid("cookies_nothing"));
        }
        let written = tokio::fs::write(&path, text).await;
        written.map_err(|error| {
            tracing::info!(%error, "cookies cannot be written there");
            invalid("cookies_unwritable")
        })?;
        Ok(CookieExportOutput { count, text: None })
    }

    pub async fn cookie_clear(
        &self,
        request: CookieClear,
        caller: &Caller,
    ) -> Result<CookieClearOutput, CoreError> {
        let clear = CookieWork::Clear(request.sites);
        let done = self.with_cookies(request.profile_id, caller, clear).await?;
        Ok(CookieClearOutput {
            count: done.removed,
        })
    }
}
